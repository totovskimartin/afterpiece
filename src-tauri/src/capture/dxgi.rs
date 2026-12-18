#![cfg(windows)]

use anyhow::{bail, Context, Result};
use windows::core::Interface;
use windows::Win32::Foundation::{HMODULE, HWND, RECT};
use windows::Win32::Graphics::Direct3D::{
    D3D_DRIVER_TYPE_HARDWARE, D3D_FEATURE_LEVEL_10_0, D3D_FEATURE_LEVEL_10_1, D3D_FEATURE_LEVEL_11_0,
};
use windows::Win32::Graphics::Direct3D11::{
    D3D11CreateDevice, ID3D11Device, ID3D11DeviceContext, ID3D11Texture2D, D3D11_CPU_ACCESS_READ,
    D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_MAPPED_SUBRESOURCE, D3D11_MAP_FLAG_DO_NOT_WAIT,
    D3D11_MAP_READ, D3D11_SDK_VERSION,
    D3D11_TEXTURE2D_DESC, D3D11_USAGE_STAGING,
};
use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_EXTENDED_FRAME_BOUNDS};
use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_FORMAT_R16G16B16A16_FLOAT, DXGI_SAMPLE_DESC};
use windows::Win32::Graphics::Dxgi::{
    IDXGIDevice, IDXGIOutput1, IDXGIOutput5, IDXGIOutputDuplication, IDXGIResource, DXGI_ERROR_ACCESS_LOST,
    DXGI_ERROR_WAIT_TIMEOUT, DXGI_OUTDUPL_FRAME_INFO, DXGI_OUTPUT_DESC,
};
use windows::Win32::UI::WindowsAndMessaging::{GetDesktopWindow, GetForegroundWindow, IsIconic};

use crate::models::GameInfo;

use super::frame::{EncodedFrame, Frame};
use super::h264::HwEncoder;
use super::source::FrameSource;
use super::video::{clock, Codec, VideoOptions};
use super::wgc::WindowCapture;

/// After window capture fails for a window, wait this long before opening it again.
const WINDOW_RETRY: std::time::Duration = std::time::Duration::from_secs(2);
/// A game window that sends no frames for this long gets a fresh capture session.
const WINDOW_SILENCE: std::time::Duration = std::time::Duration::from_secs(3);
/// After monitor capture is refused for a game, wait this long before asking again.
const MONITOR_RETRY: std::time::Duration = std::time::Duration::from_secs(2);

pub struct DxgiSource {
    device: ID3D11Device,
    context: ID3D11DeviceContext,
    duplication: Option<IDXGIOutputDuplication>,
    staging: Option<ID3D11Texture2D>,
    staging_w: u32,
    staging_h: u32,
    output_rect: RECT,
    bound_key: String,
    encoder: Option<HwEncoder>,
    encoder_failed: bool,
    wgc_supported: bool,
    window: Option<WindowCapture>,
    window_failed: Option<(u64, std::time::Instant)>,
    monitor_retry: Option<std::time::Instant>,
    window_error: String,
    /// The GPU has no hardware HEVC encoder: record H.264 instead.
    hevc_unavailable: bool,
    /// Set while the duplicated monitor is in HDR.
    monitor_tone: Option<super::tonemap::ToneMapper>,
    /// The HDR monitor picture mapped to 8-bit, for the encoder.
    monitor_sdr: Option<(ID3D11Texture2D, u32, u32)>,
}

impl DxgiSource {
    pub fn open() -> Result<Self> {
        // Start on the GPU that drives the monitor in front of the user.
        let monitor = unsafe {
            windows::Win32::Graphics::Gdi::MonitorFromWindow(
                GetForegroundWindow(),
                windows::Win32::Graphics::Gdi::MONITOR_DEFAULTTOPRIMARY,
            )
        };
        let (device, context) = create_device(adapter_for_monitor(monitor).as_ref())?;
        let mut src = Self {
            device,
            context,
            duplication: None,
            staging: None,
            staging_w: 0,
            staging_h: 0,
            output_rect: RECT::default(),
            bound_key: String::new(),
            encoder: None,
            encoder_failed: false,
            wgc_supported: wgc_available(),
            window: None,
            window_failed: None,
            monitor_retry: None,
            window_error: String::new(),
            hevc_unavailable: false,
            monitor_tone: None,
            monitor_sdr: None,
        };
        // Monitor capture is refused while a fullscreen game owns the display
        // ("Access is denied"). That must not cost us the source: game windows
        // are captured without it, and it is retried on the next grab that
        // needs it.
        if let Err(err) = src.recreate(None) {
            eprintln!("monitor capture not available yet ({err:#}); will retry");
        }
        Ok(src)
    }

    /// On a PC with two GPUs (most gaming laptops), each monitor is driven
    /// by one of them, and only that GPU can duplicate it. Move capture and
    /// encoding to the GPU behind `monitor` when it is not the current one.
    fn follow_monitor(&mut self, monitor: windows::Win32::Graphics::Gdi::HMONITOR) -> Result<()> {
        let Some(adapter) = adapter_for_monitor(monitor) else {
            return Ok(());
        };
        let wanted = unsafe { adapter.GetDesc1()? }.AdapterLuid;
        let dxgi_device: IDXGIDevice = self.device.cast()?;
        let current = unsafe { dxgi_device.GetAdapter()?.GetDesc()? }.AdapterLuid;
        if wanted.LowPart == current.LowPart && wanted.HighPart == current.HighPart {
            return Ok(());
        }
        let (device, context) = create_device(Some(&adapter))?;
        let name = String::from_utf16_lossy(&unsafe { adapter.GetDesc1()? }.Description);
        eprintln!("capturing on {}", name.trim_end_matches('\0'));
        self.duplication = None;
        self.window = None;
        self.encoder = None;
        self.staging = None;
        self.monitor_tone = None;
        self.monitor_sdr = None;
        self.device = device;
        self.context = context;
        Ok(())
    }

    fn recreate(&mut self, target: Option<&GameInfo>) -> Result<()> {
        self.duplication = None;
        let monitor = match desktop_origin(target) {
            Some((x, y)) => unsafe {
                windows::Win32::Graphics::Gdi::MonitorFromPoint(
                    windows::Win32::Foundation::POINT { x, y },
                    windows::Win32::Graphics::Gdi::MONITOR_DEFAULTTONEAREST,
                )
            },
            None => {
                let hwnd = target
                    .map(|g| HWND(g.hwnd as *mut _))
                    .filter(|h| !h.0.is_null())
                    .unwrap_or_else(|| unsafe { GetForegroundWindow() });
                unsafe {
                    windows::Win32::Graphics::Gdi::MonitorFromWindow(
                        hwnd,
                        windows::Win32::Graphics::Gdi::MONITOR_DEFAULTTOPRIMARY,
                    )
                }
            }
        };
        self.follow_monitor(monitor)?;
        let output = if let Some((x, y)) = desktop_origin(target) {
            output_for_origin(&self.device, x, y)?
        } else {
            let hwnd = target
                .map(|g| HWND(g.hwnd as *mut _))
                .filter(|h| !h.0.is_null())
                .unwrap_or_else(|| unsafe { GetForegroundWindow() });
            let hwnd = if hwnd.0.is_null() {
                unsafe { GetDesktopWindow() }
            } else {
                hwnd
            };
            output_for_window(&self.device, hwnd)?
        };
        let desc: DXGI_OUTPUT_DESC = unsafe { output.GetDesc()? };
        self.output_rect = desc.DesktopCoordinates;
        // An HDR monitor is duplicated in 16-bit float and mapped to SDR
        // here; the 8-bit copy Windows would hand out looks washed out.
        self.monitor_tone = None;
        let hdr = super::tonemap::hdr_for_monitor(desc.Monitor)
            .and_then(|info| super::tonemap::ToneMapper::new(&self.device, &self.context, info).ok());
        let duplication = match (hdr, output.cast::<IDXGIOutput5>()) {
            (Some(tone), Ok(output5)) => {
                let formats = [DXGI_FORMAT_R16G16B16A16_FLOAT, DXGI_FORMAT_B8G8R8A8_UNORM];
                let duplication = unsafe { output5.DuplicateOutput1(&self.device, 0, &formats)? };
                self.monitor_tone = Some(tone);
                duplication
            }
            _ => {
                let output1: IDXGIOutput1 = output.cast()?;
                unsafe { output1.DuplicateOutput(&self.device)? }
            }
        };
        self.duplication = Some(duplication);
        self.bound_key = binding_key(target);
        Ok(())
    }

    fn ensure_staging(&mut self, width: u32, height: u32) -> Result<()> {
        if self.staging.is_some() && self.staging_w == width && self.staging_h == height {
            return Ok(());
        }
        let desc = D3D11_TEXTURE2D_DESC {
            Width: width,
            Height: height,
            MipLevels: 1,
            ArraySize: 1,
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            Usage: D3D11_USAGE_STAGING,
            BindFlags: 0,
            CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
            MiscFlags: 0,
        };
        let mut tex = None;
        unsafe {
            self.device
                .CreateTexture2D(&desc, None, Some(&mut tex))
                .context("CreateTexture2D staging")?;
        }
        self.staging = Some(tex.context("staging texture")?);
        self.staging_w = width;
        self.staging_h = height;
        Ok(())
    }

    fn encode_gpu(
        &mut self,
        texture: &ID3D11Texture2D,
        input_w: u32,
        input_h: u32,
        crop: RECT,
        out_w: u32,
        out_h: u32,
        options: &VideoOptions,
        pts_ms: u64,
    ) -> Result<Option<EncodedFrame>> {
        let mut options = *options;
        if self.hevc_unavailable {
            options.codec = Codec::H264;
        }
        let bitrate = options.bitrate(out_w, out_h);
        let ready = self.encoder.as_ref().is_some_and(|encoder| {
            encoder.matches(input_w, input_h, out_w, out_h, options.fps, bitrate, options.codec)
        });
        if !ready {
            super::phase::set("open video encoder");
            self.encoder = None;
            let (device, context) = (self.device.clone(), self.context.clone());
            let base = options;
            let open = |codec: Codec| {
                let mut options = base;
                options.codec = codec;
                HwEncoder::open(
                    &device,
                    &context,
                    input_w,
                    input_h,
                    out_w,
                    out_h,
                    options.fps,
                    options.bitrate(out_w, out_h),
                    codec,
                )
            };
            let encoder = match open(options.codec) {
                Ok(encoder) => encoder,
                Err(err) if options.codec == Codec::Hevc => {
                    eprintln!("HEVC encoder unavailable ({err:#}); recording H.264");
                    self.hevc_unavailable = true;
                    options.codec = Codec::H264;
                    open(Codec::H264)?
                }
                Err(err) => return Err(err),
            };
            eprintln!(
                "encoding {out_w}x{out_h} at {} fps, {:?}, {:.1} Mbit/s",
                options.fps,
                options.codec,
                options.bitrate(out_w, out_h) as f64 / 1e6
            );
            self.encoder = Some(encoder);
        }
        super::phase::set("encode frame");
        self.encoder
            .as_mut()
            .context("encoder")?
            .encode(texture, crop, pts_ms)
    }

    /// An HDR monitor frame drawn into an 8-bit texture of the same size.
    fn map_monitor_hdr(&mut self, hdr: &ID3D11Texture2D, width: u32, height: u32) -> Result<ID3D11Texture2D> {
        let fits = self.monitor_sdr.as_ref().is_some_and(|(_, w, h)| *w == width && *h == height);
        if !fits {
            let desc = D3D11_TEXTURE2D_DESC {
                Width: width,
                Height: height,
                MipLevels: 1,
                ArraySize: 1,
                Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                Usage: windows::Win32::Graphics::Direct3D11::D3D11_USAGE_DEFAULT,
                BindFlags: (windows::Win32::Graphics::Direct3D11::D3D11_BIND_RENDER_TARGET.0
                    | windows::Win32::Graphics::Direct3D11::D3D11_BIND_SHADER_RESOURCE.0) as u32,
                CPUAccessFlags: 0,
                MiscFlags: 0,
            };
            let mut texture = None;
            unsafe { self.device.CreateTexture2D(&desc, None, Some(&mut texture)) }.context("HDR monitor copy")?;
            self.monitor_sdr = Some((texture.context("HDR monitor copy")?, width, height));
        }
        let sdr = self.monitor_sdr.as_ref().map(|(texture, _, _)| texture.clone()).context("HDR monitor copy")?;
        self.monitor_tone
            .as_mut()
            .context("HDR monitor frame without a tone mapper")?
            .run(hdr, &sdr, width, height)?;
        Ok(sdr)
    }

    fn window_target(&self, target: Option<&GameInfo>) -> Option<u64> {
        if !self.wgc_supported {
            return None;
        }
        let game = target?;
        if game.hwnd == 0 || desktop_origin(target).is_some() {
            return None;
        }
        // A minimized window draws nothing; show the monitor until it is back.
        if unsafe { IsIconic(HWND(game.hwnd as *mut _)).as_bool() } {
            return None;
        }
        if let Some((failed, at)) = self.window_failed {
            if failed == game.hwnd && at.elapsed() < WINDOW_RETRY {
                return None;
            }
        }
        Some(game.hwnd)
    }

    fn grab_window(
        &mut self,
        hwnd: u64,
        options: &VideoOptions,
        pts_ms: u64,
    ) -> Result<Option<EncodedFrame>> {
        if self.window.as_ref().map(WindowCapture::hwnd) != Some(hwnd) {
            super::phase::set("open window capture");
            let monitor = unsafe {
                windows::Win32::Graphics::Gdi::MonitorFromWindow(
                    HWND(hwnd as *mut _),
                    windows::Win32::Graphics::Gdi::MONITOR_DEFAULTTONEAREST,
                )
            };
            self.follow_monitor(monitor)?;
            self.window = Some(WindowCapture::open(&self.device, &self.context, hwnd)?);
            self.encoder = None;
            // Let go of monitor capture while the window is captured, so a
            // display mode change in the game cannot stall it.
            self.duplication = None;
            self.bound_key.clear();
        }
        let window = self.window.as_mut().context("window capture")?;
        super::phase::set("window frame");
        let Some((texture, width, height, drawn_at)) = window.next_frame()? else {
            // A game draws all the time. A silent session (seen when the game
            // switches in or out of exclusive fullscreen) is reopened.
            if window.silent_for() > WINDOW_SILENCE {
                anyhow::bail!("no frames for {}s", WINDOW_SILENCE.as_secs());
            }
            return Ok(None);
        };
        let crop = RECT {
            left: 0,
            top: 0,
            right: width as i32,
            bottom: height as i32,
        };
        let (out_w, out_h) = fit_size(width, height, options.max_w, options.max_h);
        // Time the frame by when the game drew it, not when it was picked up.
        let pts_ms = clock::ms_from_100ns(drawn_at).unwrap_or(pts_ms);
        super::phase::set("encode window frame");
        match self.encode_gpu(&texture, width, height, crop, out_w, out_h, options, pts_ms) {
            Ok(frame) => Ok(frame),
            Err(err) => {
                self.encoder = None;
                if !self.encoder_failed {
                    eprintln!("hardware encoder stalled ({err:#}); retrying");
                    self.encoder_failed = true;
                }
                Ok(None)
            }
        }
    }

    #[cfg(test)]
    fn bench_encoder(&mut self, frames: u32) -> Result<(u32, std::time::Duration)> {
        let duplication = self.duplication.as_ref().context("duplication")?.clone();
        let mut info = DXGI_OUTDUPL_FRAME_INFO::default();
        let mut resource: Option<IDXGIResource> = None;
        unsafe { duplication.AcquireNextFrame(1000, &mut info, &mut resource) }
            .context("bench acquire")?;
        let Some(resource) = resource else {
            let _ = unsafe { duplication.ReleaseFrame() };
            anyhow::bail!("no desktop frame");
        };
        let texture: ID3D11Texture2D = resource.cast()?;
        let mut desc = D3D11_TEXTURE2D_DESC::default();
        unsafe { texture.GetDesc(&mut desc) };
        let crop = crop_rect(desc.Width, desc.Height, self.output_rect, None);
        let crop_w = (crop.right - crop.left).max(2) as u32;
        let crop_h = (crop.bottom - crop.top).max(2) as u32;
        let (out_w, out_h) = fit_size(crop_w, crop_h, 1920, 1080);
        let started = std::time::Instant::now();
        let mut produced = 0u32;
        for i in 0..frames {
            match self.encode_gpu(
                &texture,
                desc.Width,
                desc.Height,
                crop,
                out_w,
                out_h,
                &tests::test_options(),
                i as u64 * 16,
            ) {
                Ok(Some(frame)) if !frame.h264.is_empty() => produced += 1,
                Ok(_) => {}
                Err(err) => {
                    let _ = unsafe { duplication.ReleaseFrame() };
                    return Err(err);
                }
            }
        }
        let elapsed = started.elapsed();
        let _ = unsafe { duplication.ReleaseFrame() };
        Ok((produced, elapsed))
    }
}

impl FrameSource for DxgiSource {
    fn backend_name(&self) -> &'static str {
        "dxgi"
    }

    fn notice(&self) -> Option<String> {
        let black_for = self.window.as_ref()?.black_for();
        super::wgc::should_warn_black(black_for).then(|| {
            format!(
                "The game's picture has been black for {} seconds. If this isn't a loading screen, the game may be blocking screen capture.",
                black_for.unwrap_or_default().as_secs()
            )
        })
    }

    fn idle(&mut self) {
        // Monitor capture always hands out the current screen, so only the
        // game window has frames to collect between encodes.
        if let Some(window) = self.window.as_mut() {
            super::phase::set("collect window frames");
            if window.poll().is_err() {
                self.window = None;
                self.encoder = None;
            }
        }
    }

    fn grab(&mut self, target: Option<&GameInfo>) -> Result<Option<Frame>> {
        let key = binding_key(target);
        if self.duplication.is_none() || self.bound_key != key {
            self.recreate(target)?;
        }
        let duplication = match self.duplication.as_ref() {
            Some(d) => d.clone(),
            None => bail!("no duplication"),
        };
        let mut info = DXGI_OUTDUPL_FRAME_INFO::default();
        let mut resource: Option<IDXGIResource> = None;
        let acquired = unsafe { duplication.AcquireNextFrame(80, &mut info, &mut resource) };
        match acquired {
            Ok(()) => {}
            Err(err) if err.code() == DXGI_ERROR_WAIT_TIMEOUT => return Ok(None),
            Err(err) if err.code() == DXGI_ERROR_ACCESS_LOST => {
                let _ = unsafe { duplication.ReleaseFrame() };
                self.recreate(target)?;
                return Ok(None);
            }
            Err(err) => {
                let _ = unsafe { duplication.ReleaseFrame() };
                return Err(err.into());
            }
        }
        let resource = match resource {
            Some(r) => r,
            None => {
                let _ = unsafe { duplication.ReleaseFrame() };
                return Ok(None);
            }
        };
        let result = copy_texture(self, &resource, target);
        let _ = unsafe { duplication.ReleaseFrame() };
        result
    }

    fn grab_compressed(
        &mut self,
        target: Option<&GameInfo>,
        options: &VideoOptions,
        pts_ms: u64,
    ) -> Result<Option<EncodedFrame>> {
        // A game window is captured on its own, through Windows.Graphics.Capture.
        // Monitor capture (below) is for the desktop when no game is running.
        let game_window = target.is_some_and(|g| g.hwnd != 0 && desktop_origin(target).is_none());
        if game_window && self.wgc_supported {
            // Locked to the game: only its window is recorded. While it gives
            // nothing (minimized, or capture is reconnecting) the buffer gets
            // nothing either, never the desktop or another app.
            if self.duplication.take().is_some() {
                self.bound_key.clear();
                self.encoder = None;
            }
            let Some(hwnd) = self.window_target(target) else {
                return Ok(None);
            };
            return match self.grab_window(hwnd, options, pts_ms) {
                Ok(frame) => {
                    self.window_error.clear();
                    Ok(frame)
                }
                Err(err) => {
                    let message = format!("{err:#}");
                    if message != self.window_error {
                        eprintln!("game window capture failed for {hwnd:#x} ({message}); retrying");
                        self.window_error = message;
                    }
                    super::phase::set("close window capture");
                    self.window = None;
                    self.encoder = None;
                    self.window_failed = Some((hwnd, std::time::Instant::now()));
                    Ok(None)
                }
            };
        }
        if self.window.take().is_some() {
            self.encoder = None;
        }
        let key = binding_key(target);
        if self.duplication.is_none() || self.bound_key != key {
            // Monitor capture is refused while a game holds exclusive
            // fullscreen. For a game, wait for window capture to come back
            // rather than tearing the whole source down and starting over.
            if self.monitor_retry.is_some_and(|at| at.elapsed() < MONITOR_RETRY) {
                return Ok(None);
            }
            super::phase::set("bind monitor capture");
            if let Err(err) = self.recreate(target) {
                if game_window {
                    self.monitor_retry = Some(std::time::Instant::now());
                    return Ok(None);
                }
                return Err(err);
            }
            self.monitor_retry = None;
            self.encoder = None;
        }
        super::phase::set("acquire monitor frame");
        let duplication = match self.duplication.as_ref() {
            Some(d) => d.clone(),
            None => bail!("no duplication"),
        };
        let mut info = DXGI_OUTDUPL_FRAME_INFO::default();
        let mut resource: Option<IDXGIResource> = None;
        let acquired = unsafe { duplication.AcquireNextFrame(8, &mut info, &mut resource) };
        match acquired {
            Ok(()) => {}
            Err(err) if err.code() == DXGI_ERROR_WAIT_TIMEOUT => return Ok(None),
            Err(err) if err.code() == DXGI_ERROR_ACCESS_LOST => {
                let _ = unsafe { duplication.ReleaseFrame() };
                self.recreate(target)?;
                self.encoder = None;
                return Ok(None);
            }
            Err(err) => {
                let _ = unsafe { duplication.ReleaseFrame() };
                return Err(err.into());
            }
        }
        let Some(resource) = resource else {
            let _ = unsafe { duplication.ReleaseFrame() };
            return Ok(None);
        };
        let texture: ID3D11Texture2D = match resource.cast() {
            Ok(texture) => texture,
            Err(err) => {
                let _ = unsafe { duplication.ReleaseFrame() };
                return Err(err.into());
            }
        };
        let mut desc = D3D11_TEXTURE2D_DESC::default();
        unsafe { texture.GetDesc(&mut desc) };
        let crop = crop_rect(desc.Width, desc.Height, self.output_rect, target);
        let crop_w = (crop.right - crop.left).max(2) as u32;
        let crop_h = (crop.bottom - crop.top).max(2) as u32;
        let (out_w, out_h) = fit_size(crop_w, crop_h, options.max_w, options.max_h);
        // LastPresentTime is when the screen last changed; zero when only the
        // mouse moved.
        let pts_ms = clock::ms_from_100ns(clock::ticks_to_100ns(info.LastPresentTime)).unwrap_or(pts_ms);
        let texture = if desc.Format == DXGI_FORMAT_R16G16B16A16_FLOAT {
            match self.map_monitor_hdr(&texture, desc.Width, desc.Height) {
                Ok(sdr) => sdr,
                Err(err) => {
                    let _ = unsafe { duplication.ReleaseFrame() };
                    return Err(err);
                }
            }
        } else {
            texture
        };
        let encoded = self.encode_gpu(&texture, desc.Width, desc.Height, crop, out_w, out_h, options, pts_ms);
        let frame = match encoded {
            Ok(frame) => frame,
            Err(err) => {
                self.encoder = None;
                if !self.encoder_failed {
                    eprintln!("hardware encoder stalled ({err:#}); retrying");
                    self.encoder_failed = true;
                }
                let _ = unsafe { duplication.ReleaseFrame() };
                return Ok(None);
            }
        };
        let _ = unsafe { duplication.ReleaseFrame() };
        Ok(frame)
    }
}

fn fit_size(crop_w: u32, crop_h: u32, max_w: u32, max_h: u32) -> (u32, u32) {
    let max_w = if max_w >= 16 { max_w } else { crop_w };
    let max_h = if max_h >= 16 { max_h } else { crop_h };
    let (w, h) = if crop_w <= max_w && crop_h <= max_h {
        (crop_w, crop_h)
    } else {
        let scale = (max_w as f64 / crop_w as f64).min(max_h as f64 / crop_h as f64);
        (((crop_w as f64 * scale) as u32).max(4), ((crop_h as f64 * scale) as u32).max(2))
    };
    // The hardware encoder writes the picture in 16-pixel-wide blocks and reads
    // each row at that wider stride. A width such as 1572 is a multiple of 4,
    // but the encoder still reads 1584 pixels, so every row starts in the wrong
    // place and the picture turns into bands. Round the width up to a multiple
    // of 16. Height only needs to be even.
    let h = h.max(2) & !1;
    let w = w.max(16);
    let wider = (w + 15) & !15;
    let w = if wider <= max_w.max(w) { wider } else { (w & !15).max(16) };
    (w, h)
}

fn crop_rect(width: u32, height: u32, output: RECT, target: Option<&GameInfo>) -> RECT {
    let full = RECT {
        left: 0,
        top: 0,
        right: width as i32,
        bottom: height as i32,
    };
    if desktop_origin(target).is_some() {
        return full;
    }
    let Some(game) = target else {
        return full;
    };
    let hwnd = HWND(game.hwnd as *mut _);
    if hwnd.0.is_null() || unsafe { IsIconic(hwnd).as_bool() } {
        return full;
    }
    let mut rect = RECT::default();
    let ok = unsafe {
        DwmGetWindowAttribute(
            hwnd,
            DWMWA_EXTENDED_FRAME_BOUNDS,
            &mut rect as *mut RECT as *mut _,
            std::mem::size_of::<RECT>() as u32,
        )
    };
    if ok.is_err() {
        return full;
    }
    let left = (rect.left - output.left).max(0).min(width as i32);
    let top = (rect.top - output.top).max(0).min(height as i32);
    let right = (rect.right - output.left).max(left + 2).min(width as i32);
    let bottom = (rect.bottom - output.top).max(top + 2).min(height as i32);
    RECT {
        left,
        top,
        right,
        bottom,
    }
}

fn copy_texture(
    src: &mut DxgiSource,
    resource: &IDXGIResource,
    target: Option<&GameInfo>,
) -> Result<Option<Frame>> {
    let texture: ID3D11Texture2D = resource.cast()?;
    let mut desc = D3D11_TEXTURE2D_DESC::default();
    unsafe { texture.GetDesc(&mut desc) };
    src.ensure_staging(desc.Width, desc.Height)?;
    let staging = src.staging.as_ref().context("staging")?;
    unsafe {
        src.context.CopyResource(staging, &texture);
    }
    let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
    unsafe {
        src.context
            .Map(
                staging,
                0,
                D3D11_MAP_READ,
                D3D11_MAP_FLAG_DO_NOT_WAIT.0 as u32,
                Some(&mut mapped),
            )
            .context("Map staging")?;
    }
    let pitch = mapped.RowPitch as usize;
    let width = desc.Width;
    let height = desc.Height;
    let mut bgra = vec![0u8; width as usize * height as usize * 4];
    unsafe {
        let slice = std::slice::from_raw_parts(mapped.pData as *const u8, pitch * height as usize);
        for y in 0..height as usize {
            let src_row = &slice[y * pitch..y * pitch + width as usize * 4];
            let dst = y * width as usize * 4;
            bgra[dst..dst + width as usize * 4].copy_from_slice(src_row);
        }
        src.context.Unmap(staging, 0);
    }
    let frame = crop_to_window(
        Frame { width, height, bgra },
        src.output_rect,
        target,
    );
    Ok(Some(frame))
}

fn binding_key(target: Option<&GameInfo>) -> String {
    match target {
        Some(game) if game.source.starts_with("desktop:") => game.source.clone(),
        Some(game) if game.hwnd != 0 => format!("window:{}", game.hwnd),
        _ => "auto".into(),
    }
}

fn desktop_origin(target: Option<&GameInfo>) -> Option<(i32, i32)> {
    let rest = target?.source.strip_prefix("desktop:")?;
    let (x, y) = rest.split_once(',')?;
    Some((x.parse().ok()?, y.parse().ok()?))
}

fn crop_to_window(frame: Frame, output: RECT, target: Option<&GameInfo>) -> Frame {
    if desktop_origin(target).is_some() {
        return frame;
    }
    let Some(game) = target else {
        return frame;
    };
    let hwnd = HWND(game.hwnd as *mut _);
    if hwnd.0.is_null() {
        return frame;
    }
    if unsafe { IsIconic(hwnd).as_bool() } {
        return frame;
    }
    let mut rect = RECT::default();
    let ok = unsafe {
        DwmGetWindowAttribute(
            hwnd,
            DWMWA_EXTENDED_FRAME_BOUNDS,
            &mut rect as *mut RECT as *mut _,
            std::mem::size_of::<RECT>() as u32,
        )
    };
    if ok.is_err() {
        return frame;
    }
    let x0 = (rect.left - output.left).max(0) as u32;
    let y0 = (rect.top - output.top).max(0) as u32;
    let x1 = ((rect.right - output.left).max(0) as u32).min(frame.width);
    let y1 = ((rect.bottom - output.top).max(0) as u32).min(frame.height);
    if x1 <= x0 + 16 || y1 <= y0 + 16 {
        return frame;
    }
    let w = x1 - x0;
    let h = y1 - y0;
    let mut cropped = vec![0u8; w as usize * h as usize * 4];
    for y in 0..h as usize {
        let src = ((y0 as usize + y) * frame.width as usize + x0 as usize) * 4;
        let dst = y * w as usize * 4;
        cropped[dst..dst + w as usize * 4]
            .copy_from_slice(&frame.bgra[src..src + w as usize * 4]);
    }
    Frame {
        width: w,
        height: h,
        bgra: cropped,
    }
}

/// A D3D11 device on `adapter`, or on the default GPU without one.
fn create_device(
    adapter: Option<&windows::Win32::Graphics::Dxgi::IDXGIAdapter1>,
) -> Result<(ID3D11Device, ID3D11DeviceContext)> {
    let mut device = None;
    let mut context = None;
    let levels = [D3D_FEATURE_LEVEL_11_0, D3D_FEATURE_LEVEL_10_1, D3D_FEATURE_LEVEL_10_0];
    let adapter: Option<windows::Win32::Graphics::Dxgi::IDXGIAdapter> = adapter.and_then(|a| a.cast().ok());
    unsafe {
        D3D11CreateDevice(
            adapter.as_ref(),
            if adapter.is_some() {
                windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_UNKNOWN
            } else {
                D3D_DRIVER_TYPE_HARDWARE
            },
            HMODULE::default(),
            D3D11_CREATE_DEVICE_BGRA_SUPPORT,
            Some(&levels),
            D3D11_SDK_VERSION,
            Some(&mut device),
            None,
            Some(&mut context),
        )
        .context("D3D11CreateDevice")?;
    }
    let device = device.context("no D3D11 device")?;
    let context: ID3D11DeviceContext = context.context("no D3D11 context")?;
    // The hardware video encoder and window capture both use this device
    // from their own worker threads. Without this lock, two threads can be
    // inside the device at once, which corrupts or deadlocks it.
    let guard: windows::Win32::Graphics::Direct3D11::ID3D11Multithread =
        context.cast().context("D3D11 multithread")?;
    unsafe {
        let _ = guard.SetMultithreadProtected(true);
    }
    Ok((device, context))
}

/// The GPU that drives a monitor.
fn adapter_for_monitor(
    monitor: windows::Win32::Graphics::Gdi::HMONITOR,
) -> Option<windows::Win32::Graphics::Dxgi::IDXGIAdapter1> {
    let factory: windows::Win32::Graphics::Dxgi::IDXGIFactory1 =
        unsafe { windows::Win32::Graphics::Dxgi::CreateDXGIFactory1() }.ok()?;
    let mut adapter_index = 0;
    while let Ok(adapter) = unsafe { factory.EnumAdapters1(adapter_index) } {
        adapter_index += 1;
        let mut output_index = 0;
        while let Ok(output) = unsafe { adapter.EnumOutputs(output_index) } {
            output_index += 1;
            if unsafe { output.GetDesc() }.is_ok_and(|desc| desc.Monitor == monitor) {
                return Some(adapter);
            }
        }
    }
    None
}

fn output_for_origin(
    device: &ID3D11Device,
    x: i32,
    y: i32,
) -> Result<windows::Win32::Graphics::Dxgi::IDXGIOutput> {
    let dxgi_device: IDXGIDevice = device.cast()?;
    let adapter = unsafe { dxgi_device.GetAdapter()? };
    let mut index = 0u32;
    let mut first = None;
    loop {
        let output = match unsafe { adapter.EnumOutputs(index) } {
            Ok(output) => output,
            Err(_) => break,
        };
        if first.is_none() {
            first = Some(output.clone());
        }
        let desc = unsafe { output.GetDesc()? };
        if desc.DesktopCoordinates.left == x && desc.DesktopCoordinates.top == y {
            return Ok(output);
        }
        index += 1;
        if index > 16 {
            break;
        }
    }
    first.context("no display output")
}

fn output_for_window(
    device: &ID3D11Device,
    hwnd: HWND,
) -> Result<windows::Win32::Graphics::Dxgi::IDXGIOutput> {
    use windows::Win32::Graphics::Gdi::MonitorFromWindow;
    use windows::Win32::Graphics::Gdi::MONITOR_DEFAULTTONEAREST;
    let monitor = unsafe { MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST) };
    let dxgi_device: IDXGIDevice = device.cast()?;
    let adapter = unsafe { dxgi_device.GetAdapter()? };
    let mut index = 0u32;
    loop {
        let output = unsafe { adapter.EnumOutputs(index) }?;
        let desc = unsafe { output.GetDesc()? };
        if desc.Monitor == monitor {
            return Ok(output);
        }
        index += 1;
        if index > 16 {
            break;
        }
    }
    unsafe { adapter.EnumOutputs(0).map_err(|e| e.into()) }
}

/// Windows.Graphics.Capture is the preferred game-capture API for exclusive
/// fullscreen titles. DXGI Desktop Duplication is implemented in this slice
/// because it is a complete GPU readback path. Game windows go through
/// Windows.Graphics.Capture instead (see `wgc.rs`).
#[cfg(test)]
mod tests {
    use super::*;

    /// 1080p60 H.264 at medium quality, as most tests record.
    pub(super) fn test_options() -> VideoOptions {
        let codec = match std::env::var("AFTERPIECE_TEST_CODEC").as_deref() {
            Ok("hevc") => Codec::Hevc,
            _ => Codec::H264,
        };
        let fps = std::env::var("AFTERPIECE_TEST_FPS").ok().and_then(|v| v.parse().ok()).unwrap_or(60);
        VideoOptions {
            fps,
            quality: 1,
            codec,
            max_w: 1920,
            max_h: 1080,
            jpeg_quality: 75,
        }
    }

    #[test]
    fn encoder_size_is_a_multiple_of_16() {
        assert_eq!(fit_size(1574, 922, 1920, 1080), (1584, 922));
        assert_eq!(fit_size(1920, 1080, 1920, 1080), (1920, 1080));
    }

    #[test]
    fn hardware_encoder_produces_a_keyframe() {
        let mut src = DxgiSource::open().expect("dxgi");
        let mut encoded = None;
        for i in 0..30 {
            match src
                .grab_compressed(None, &test_options(), i * 16)
                .expect("grab")
            {
                Some(frame) if !frame.h264.is_empty() => {
                    encoded = Some(frame);
                    break;
                }
                _ => std::thread::sleep(std::time::Duration::from_millis(20)),
            }
        }
        let frame = encoded.expect("no hardware frame");
        assert!(frame.keyframe, "first picture should be a keyframe");
        assert!(frame.width >= 2 && frame.height >= 2);
        assert!(frame.h264.len() > 32);
        let (produced, elapsed) = src.bench_encoder(60).expect("bench");
        eprintln!("encoded {produced} frames in {elapsed:?}");
        assert!(produced >= 45, "only {produced} frames in {elapsed:?}");
        assert!(
            elapsed.as_millis() < 1500,
            "encoder too slow: {produced} frames in {elapsed:?}"
        );
    }

    /// Times each step of a 60 fps capture loop at 1080p:
    /// How fast a game window delivers frames, and how many of them the
    /// engine's 60 fps schedule turns into video:
    /// `AFTERPIECE_TEST_HWND=1234 cargo test window_rate -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn window_rate() {
        use std::time::{Duration, Instant};
        let hwnd: u64 = std::env::var("AFTERPIECE_TEST_HWND").expect("AFTERPIECE_TEST_HWND").parse().unwrap();
        let mut src = DxgiSource::open().expect("dxgi");
        // What the game draws: poll the window on its own for three seconds.
        let mut window = WindowCapture::open(&src.device, &src.context, hwnd).expect("window capture");
        let started = Instant::now();
        let mut drawn = Vec::new();
        while started.elapsed() < Duration::from_secs(3) {
            if let Some((_, _, _, at)) = window.next_frame().expect("frame") {
                drawn.push(at);
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        drop(window);
        let gaps: Vec<f64> = drawn.windows(2).map(|w| (w[1] - w[0]) as f64 / 10_000.0).collect();
        let mut sorted = gaps.clone();
        sorted.sort_by(|a, b| a.partial_cmp(b).unwrap());
        eprintln!(
            "game draws {:.1} fps (median gap {:.2} ms)",
            drawn.len() as f64 / 3.0,
            sorted.get(sorted.len() / 2).copied().unwrap_or(0.0)
        );
        // What the engine records from it, with the engine's own pacing.
        let options = test_options();
        let frame_dt = Duration::from_nanos(1_000_000_000 / options.fps as u64);
        let mut clock = super::super::pace::FrameClock::new();
        let mut grab_ms = Vec::new();
        let mut produced_total = 0u32;
        let started = Instant::now();
        while started.elapsed() < Duration::from_secs(5) {
            let wait = clock.until_due();
            if !wait.is_zero() {
                src.idle();
                std::thread::sleep(wait.min(super::super::pace::IDLE_STEP));
                continue;
            }
            let t = Instant::now();
            let produced = src
                .grab_window(hwnd, &options, super::super::video::clock::now_ms())
                .expect("grab")
                .is_some();
            if produced {
                grab_ms.push(t.elapsed().as_secs_f64() * 1000.0);
                produced_total += 1;
            }
            clock.settle(produced, frame_dt);
            if !produced {
                std::thread::sleep(super::super::pace::RETRY_STEP);
            }
        }
        grab_ms.sort_by(|a, b| a.partial_cmp(b).unwrap());
        let at = |p: f64| grab_ms.get(((grab_ms.len().max(1) - 1) as f64 * p) as usize).copied().unwrap_or(0.0);
        eprintln!(
            "recorded {:.1} fps; a grab takes median {:.2} ms, p90 {:.2} ms, max {:.2} ms",
            produced_total as f64 / 5.0,
            at(0.5),
            at(0.9),
            at(1.0)
        );
    }

    /// `cargo test capture_timing -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn capture_timing() {
        let mut src = DxgiSource::open().expect("dxgi");
        let duplication = src.duplication.as_ref().expect("duplication").clone();
        let mut info = DXGI_OUTDUPL_FRAME_INFO::default();
        let mut resource: Option<IDXGIResource> = None;
        unsafe { duplication.AcquireNextFrame(1000, &mut info, &mut resource) }.expect("acquire");
        let texture: ID3D11Texture2D = resource.expect("frame").cast().expect("texture");
        let mut desc = D3D11_TEXTURE2D_DESC::default();
        unsafe { texture.GetDesc(&mut desc) };
        let crop = crop_rect(desc.Width, desc.Height, src.output_rect, None);
        let stats = |name: &str, mut ms: Vec<f64>| {
            ms.sort_by(|a, b| a.partial_cmp(b).unwrap());
            let at = |p: f64| ms[((ms.len() - 1) as f64 * p) as usize];
            eprintln!(
                "{name}: median {:.2} ms, p90 {:.2} ms, max {:.2} ms",
                at(0.5),
                at(0.9),
                at(1.0)
            );
        };
        // Encode alone, back to back.
        let mut encode_ms = Vec::new();
        let mut produced = 0;
        for i in 0..180u64 {
            let t = std::time::Instant::now();
            let out = src
                .encode_gpu(&texture, desc.Width, desc.Height, crop, 1920, 1080, &test_options(), i * 16)
                .expect("encode");
            encode_ms.push(t.elapsed().as_secs_f64() * 1000.0);
            produced += out.is_some() as u32;
        }
        stats("encode 1080p", encode_ms[10..].to_vec());
        eprintln!("encoder returned {produced} pictures for 180 frames");
        // The engine's pacing: work, then sleep the rest of a 1/60 s slot.
        let frame_dt = std::time::Duration::from_nanos(1_000_000_000 / 60);
        let started = std::time::Instant::now();
        let mut slots = 0u32;
        while started.elapsed() < std::time::Duration::from_secs(3) {
            let tick = std::time::Instant::now();
            let _ = src.encode_gpu(&texture, desc.Width, desc.Height, crop, 1920, 1080, &test_options(), 0);
            let spent = tick.elapsed();
            if spent < frame_dt {
                std::thread::sleep(frame_dt - spent);
            }
            slots += 1;
        }
        eprintln!(
            "paced loop: {slots} passes in {:.2}s = {:.1} per second",
            started.elapsed().as_secs_f64(),
            slots as f64 / started.elapsed().as_secs_f64()
        );
        let _ = unsafe { duplication.ReleaseFrame() };
    }

    /// Records a real window. Run with the window's handle, for example
    /// `AFTERPIECE_TEST_HWND=919418 cargo test window_capture -- --ignored`.
    #[test]
    #[ignore]
    fn window_capture_records_the_window() {
        let hwnd: u64 = std::env::var("AFTERPIECE_TEST_HWND")
            .expect("AFTERPIECE_TEST_HWND")
            .parse()
            .expect("hwnd");
        let game = GameInfo {
            name: "Test".into(),
            process: "test.exe".into(),
            exe_path: String::new(),
            pid: 0,
            hwnd,
            source: "steam".into(),
            color: String::new(),
            icon_png_base64: None,
            is_game: true,
            steam_app_id: None,
        };
        let mut src = DxgiSource::open().expect("dxgi");
        let mut frames = Vec::new();
        let started = std::time::Instant::now();
        while started.elapsed() < std::time::Duration::from_secs(3) {
            let pts = started.elapsed().as_millis() as u64;
            if let Some(frame) = src
                .grab_compressed(Some(&game), &test_options(), pts)
                .expect("grab")
            {
                if !frame.h264.is_empty() {
                    frames.push(std::sync::Arc::new(frame));
                }
            }
            std::thread::sleep(std::time::Duration::from_millis(16));
        }
        assert!(src.window.is_some(), "window capture was not used");
        eprintln!(
            "{} frames from the window, {}x{}",
            frames.len(),
            frames.first().map_or(0, |f| f.width),
            frames.first().map_or(0, |f| f.height)
        );
        assert!(frames.len() >= 2, "not enough frames");
        let path = std::env::temp_dir().join("afterpiece-window.mp4");
        crate::capture::mp4::write_h264_mp4(&path, &frames, &[]).expect("mp4");
        let (width, height, bgra) =
            crate::capture::mp4::read_first_frame_bgra(&path).expect("decode");
        let mut rgb = image::RgbImage::new(width, height);
        for (i, px) in bgra.chunks_exact(4).enumerate().take((width * height) as usize) {
            rgb.put_pixel(i as u32 % width, i as u32 / width, image::Rgb([px[2], px[1], px[0]]));
        }
        let jpg = std::env::temp_dir().join("afterpiece-window.jpg");
        rgb.save(&jpg).expect("jpeg");
        eprintln!("wrote {path:?} and {jpg:?}");
    }

    #[test]
    fn recording_carries_the_watermark() {
        let mut src = DxgiSource::open().expect("dxgi");
        let mut frames = Vec::new();
        for i in 0..40u64 {
            if let Some(frame) = src
                .grab_compressed(None, &test_options(), i * 16)
                .expect("grab")
            {
                if !frame.h264.is_empty() {
                    frames.push(std::sync::Arc::new(frame));
                }
            }
            if frames.len() >= 8 {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(16));
        }
        assert!(frames.len() >= 4, "not enough frames");
        let path = std::env::temp_dir().join("afterpiece-watermark.mp4");
        crate::capture::mp4::write_h264_mp4(&path, &frames, &[]).expect("mp4");
        let (width, height, bgra) =
            crate::capture::mp4::read_first_frame_bgra(&path).expect("decode");
        let mut lime = 0u32;
        let x_start = width as usize * 3 / 4;
        let y_end = (height as usize / 5).max(1);
        for y in 0..y_end {
            for x in x_start..width as usize {
                let at = (y * width as usize + x) * 4;
                if at + 2 >= bgra.len() {
                    continue;
                }
                let b = bgra[at] as u32;
                let g = bgra[at + 1] as u32;
                let r = bgra[at + 2] as u32;
                if g > 90 && r > 70 && g > b + 25 && g > r {
                    lime += 1;
                }
            }
        }
        let corner_w = 260.min(width);
        let corner_h = 100.min(height);
        let mut rgb = image::RgbImage::new(corner_w, corner_h);
        let x0 = width.saturating_sub(corner_w);
        for y in 0..corner_h {
            for x in 0..corner_w {
                let at = ((y as usize) * width as usize + (x0 + x) as usize) * 4;
                if at + 2 < bgra.len() {
                    rgb.put_pixel(x, y, image::Rgb([bgra[at + 2], bgra[at + 1], bgra[at]]));
                }
            }
        }
        let jpg = std::env::temp_dir().join("afterpiece-watermark.jpg");
        rgb.save(&jpg).expect("corner jpeg");
        assert!(
            lime > 20,
            "watermark missing ({lime} lime pixels, {width}x{height}, wrote {jpg:?})"
        );
    }
}

pub fn wgc_available() -> bool {
    windows::Graphics::Capture::GraphicsCaptureSession::IsSupported().unwrap_or(false)
}
