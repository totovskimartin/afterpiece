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
use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SAMPLE_DESC};
use windows::Win32::Graphics::Dxgi::{
    IDXGIDevice, IDXGIOutput1, IDXGIOutputDuplication, IDXGIResource, DXGI_ERROR_ACCESS_LOST,
    DXGI_ERROR_WAIT_TIMEOUT, DXGI_OUTDUPL_FRAME_INFO, DXGI_OUTPUT_DESC,
};
use windows::Win32::UI::WindowsAndMessaging::{GetDesktopWindow, GetForegroundWindow, IsIconic};

use crate::models::GameInfo;

use super::frame::{EncodedFrame, Frame};
use super::h264::HwEncoder;
use super::source::FrameSource;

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
}

impl DxgiSource {
    pub fn open() -> Result<Self> {
        let mut device = None;
        let mut context = None;
        let levels = [
            D3D_FEATURE_LEVEL_11_0,
            D3D_FEATURE_LEVEL_10_1,
            D3D_FEATURE_LEVEL_10_0,
        ];
        unsafe {
            D3D11CreateDevice(
                None,
                D3D_DRIVER_TYPE_HARDWARE,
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
        let context = context.context("no D3D11 context")?;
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
        };
        src.recreate(None)?;
        Ok(src)
    }

    fn recreate(&mut self, target: Option<&GameInfo>) -> Result<()> {
        self.duplication = None;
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
        let output1: IDXGIOutput1 = output.cast()?;
        let duplication = unsafe { output1.DuplicateOutput(&self.device)? };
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
        fps: u32,
        bitrate: u32,
        pts_ms: u64,
    ) -> Result<Option<EncodedFrame>> {
        let ready = self.encoder.as_ref().is_some_and(|encoder| {
            encoder.matches(input_w, input_h, out_w, out_h, fps, bitrate)
        });
        if !ready {
            self.encoder = Some(HwEncoder::open(
                &self.device,
                &self.context,
                input_w,
                input_h,
                out_w,
                out_h,
                fps,
                bitrate,
            )?);
        }
        self.encoder
            .as_mut()
            .context("encoder")?
            .encode(texture, crop, pts_ms)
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
                60,
                12_000_000,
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
        fps: u32,
        jpeg_quality: u8,
        bitrate: u32,
        max_w: u32,
        max_h: u32,
        pts_ms: u64,
    ) -> Result<Option<EncodedFrame>> {
        let key = binding_key(target);
        if self.duplication.is_none() || self.bound_key != key {
            self.recreate(target)?;
            self.encoder = None;
        }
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
        let (out_w, out_h) = fit_size(crop_w, crop_h, max_w, max_h);
        let _ = jpeg_quality;
        let encoded = self.encode_gpu(
            &texture,
            desc.Width,
            desc.Height,
            crop,
            out_w,
            out_h,
            fps,
            bitrate,
            pts_ms,
        );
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
/// because it is a complete GPU readback path; WGC (WinRT
/// `GraphicsCaptureItem` + `Direct3D11CaptureFramePool` +
/// `IDirect3DDevice` interop via `CreateDirect3D11DeviceFromDXGIDevice`)
/// is the next backend to swap in behind `FrameSource`.
#[cfg(test)]
mod tests {
    use super::*;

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
                .grab_compressed(None, 60, 75, 12_000_000, 1920, 1080, i * 16)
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

    #[test]
    fn recording_carries_the_watermark() {
        let mut src = DxgiSource::open().expect("dxgi");
        let mut frames = Vec::new();
        for i in 0..40u64 {
            if let Some(frame) = src
                .grab_compressed(None, 60, 75, 12_000_000, 1920, 1080, i * 16)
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
        crate::capture::mp4::write_h264_mp4(&path, &frames, None).expect("mp4");
        let (width, height, bgra) =
            crate::capture::mp4::read_first_frame_bgra(&path).expect("decode");
        let mut lime = 0u32;
        let x_end = (width as usize / 4).max(1);
        let y_start = height as usize * 4 / 5;
        for y in y_start..height as usize {
            for x in 0..x_end {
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
        let corner_w = 220.min(width);
        let corner_h = 80.min(height);
        let mut rgb = image::RgbImage::new(corner_w, corner_h);
        let y0 = height.saturating_sub(corner_h);
        for y in 0..corner_h {
            for x in 0..corner_w {
                let at = (((y0 + y) as usize) * width as usize + x as usize) * 4;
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
