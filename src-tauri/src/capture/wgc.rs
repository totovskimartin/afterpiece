#![cfg(windows)]

//! Window capture through Windows.Graphics.Capture.
//!
//! Desktop Duplication copies a whole monitor, and it stops receiving frames
//! while a game owns the display in exclusive fullscreen (for example CS2 at a
//! stretched 1280x960): the buffer is then left holding the desktop from before
//! the game took over. Capturing the game's window instead follows its own
//! frames whatever the display mode, and never blocks: when there is no new
//! frame, `next_frame` returns `None` right away.

use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use windows::core::Interface;
use windows::Graphics::Capture::{
    Direct3D11CaptureFrame, Direct3D11CaptureFramePool, GraphicsCaptureItem, GraphicsCaptureSession,
};
use windows::Graphics::DirectX::Direct3D11::IDirect3DDevice;
use windows::Graphics::DirectX::DirectXPixelFormat;
use windows::Graphics::SizeInt32;
use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Direct3D11::{
    ID3D11Device, ID3D11DeviceContext, ID3D11Texture2D, D3D11_BIND_RENDER_TARGET,
    D3D11_BIND_SHADER_RESOURCE, D3D11_BOX, D3D11_CPU_ACCESS_READ, D3D11_MAPPED_SUBRESOURCE,
    D3D11_MAP_FLAG_DO_NOT_WAIT, D3D11_MAP_READ, D3D11_TEXTURE2D_DESC, D3D11_USAGE_DEFAULT,
    D3D11_USAGE_STAGING,
};
use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SAMPLE_DESC};
use windows::Win32::Graphics::Dxgi::IDXGIDevice;
use windows::Win32::System::WinRT::Direct3D11::{
    CreateDirect3D11DeviceFromDXGIDevice, IDirect3DDxgiInterfaceAccess,
};
use windows::Win32::System::WinRT::Graphics::Capture::IGraphicsCaptureItemInterop;
use windows::Win32::System::WinRT::{RoInitialize, RO_INIT_MULTITHREADED};

use super::tonemap::{hdr_for_window, ToneMapper};

const BUFFERS: i32 = 3;
/// How often the picture is checked for being all black.
const PROBE_EVERY: Duration = Duration::from_secs(2);
/// Black this long, and the user is told the game may be blocking capture.
const BLACK_NOTICE: Duration = Duration::from_secs(10);
/// Side of each sampled patch, and how many patches across and down.
const PATCH: u32 = 16;
const PATCHES: u32 = 4;

pub struct WindowCapture {
    hwnd: u64,
    device: ID3D11Device,
    context: ID3D11DeviceContext,
    _item: GraphicsCaptureItem,
    pool: Direct3D11CaptureFramePool,
    session: GraphicsCaptureSession,
    pool_size: SizeInt32,
    format: DirectXPixelFormat,
    /// Set when the window's monitor is in HDR: frames come in as scRGB and
    /// are mapped down to 8-bit here.
    tone: Option<ToneMapper>,
    copy: Option<ID3D11Texture2D>,
    copy_w: u32,
    copy_h: u32,
    last_frame: Instant,
    /// The copy texture holds a frame that has not been handed out yet.
    fresh: bool,
    /// When the frame in the copy texture was drawn (100 ns performance counter).
    fresh_time: i64,
    probe: Option<ID3D11Texture2D>,
    probe_pending: bool,
    last_probe: Instant,
    black_since: Option<Instant>,
}

impl WindowCapture {
    pub fn open(device: &ID3D11Device, context: &ID3D11DeviceContext, hwnd: u64) -> Result<Self> {
        // The capture thread may not have joined an apartment yet. A thread
        // that already has one reports a mode mismatch, which is fine here.
        unsafe {
            let _ = RoInitialize(RO_INIT_MULTITHREADED);
        }
        let interop = windows::core::factory::<GraphicsCaptureItem, IGraphicsCaptureItemInterop>()
            .context("capture item factory")?;
        let item: GraphicsCaptureItem = unsafe { interop.CreateForWindow(HWND(hwnd as *mut _)) }
            .context("capture item for window")?;
        let tone = match hdr_for_window(hwnd) {
            Some(info) => match ToneMapper::new(device, context, info) {
                Ok(mapper) => {
                    eprintln!("game is on an HDR display (SDR white {:.0} nits); mapping to SDR", info.sdr_white_nits);
                    Some(mapper)
                }
                Err(err) => {
                    eprintln!("HDR tone mapping unavailable ({err:#}); using Windows' SDR picture");
                    None
                }
            },
            None => None,
        };
        let format = if tone.is_some() {
            DirectXPixelFormat::R16G16B16A16Float
        } else {
            DirectXPixelFormat::B8G8R8A8UIntNormalized
        };
        let winrt_device = winrt_device(device)?;
        let size = item.Size()?;
        let pool = Direct3D11CaptureFramePool::CreateFreeThreaded(&winrt_device, format, BUFFERS, size)
            .context("frame pool")?;
        let session = pool.CreateCaptureSession(&item).context("capture session")?;
        // Windows 11 can skip the yellow capture border; older builds refuse.
        let _ = session.SetIsBorderRequired(false);
        // The mouse pointer is not part of the game's picture.
        let _ = session.SetIsCursorCaptureEnabled(false);
        // Windows 11 24H2 and later hold frames back to a minimum interval
        // by default, which loses about a fifth of a 60 fps game. Ask for
        // every frame (older builds don't have the setting).
        let _ = session.SetMinUpdateInterval(windows::Foundation::TimeSpan { Duration: 10_000 });
        session.StartCapture().context("start capture")?;
        Ok(Self {
            hwnd,
            device: device.clone(),
            context: context.clone(),
            _item: item,
            pool,
            session,
            pool_size: size,
            format,
            tone,
            copy: None,
            copy_w: 0,
            copy_h: 0,
            last_frame: Instant::now(),
            fresh: false,
            fresh_time: 0,
            probe: None,
            probe_pending: false,
            last_probe: Instant::now(),
            black_since: None,
        })
    }

    pub fn hwnd(&self) -> u64 {
        self.hwnd
    }

    /// How long since the window last sent a frame (or since capture opened).
    pub fn silent_for(&self) -> Duration {
        self.last_frame.elapsed()
    }

    /// How long the game's picture has been entirely black, if it is.
    pub fn black_for(&self) -> Option<Duration> {
        self.black_since.map(|since| since.elapsed())
    }

    /// The newest frame of the window, its size, and when the game drew it
    /// (100 ns units of the performance counter), or `None` when it has not
    /// drawn anything new since the last frame was handed out.
    pub fn next_frame(&mut self) -> Result<Option<(ID3D11Texture2D, u32, u32, i64)>> {
        self.poll()?;
        if !self.fresh {
            return Ok(None);
        }
        self.fresh = false;
        let copy = self.copy.clone().context("copy texture")?;
        Ok(Some((copy, self.copy_w, self.copy_h, self.fresh_time)))
    }

    /// Takes in whatever the window has drawn, keeping only the newest frame.
    /// Called often between encodes, so the small frame pool never fills
    /// with old frames and the newest one is ready the moment it is due.
    pub fn poll(&mut self) -> Result<()> {
        let mut latest: Option<Direct3D11CaptureFrame> = None;
        while let Ok(frame) = self.pool.TryGetNextFrame() {
            if let Some(old) = latest.replace(frame) {
                let _ = old.Close();
            }
        }
        let Some(frame) = latest else {
            return Ok(());
        };
        self.last_frame = Instant::now();
        let drawn_at = frame.SystemRelativeTime().map(|time| time.Duration).unwrap_or(0);
        let result = self.copy_out(&frame);
        let size = frame.ContentSize();
        let _ = frame.Close();
        // The window changed size (a resolution switch, say): resize the pool
        // so the next frames carry the whole picture.
        if let Ok(size) = size {
            if size.Width > 0
                && size.Height > 0
                && (size.Width != self.pool_size.Width || size.Height != self.pool_size.Height)
            {
                self.pool
                    .Recreate(&winrt_device(&self.device)?, self.format, BUFFERS, size)
                    .context("resize frame pool")?;
                self.pool_size = size;
            }
        }
        if result?.is_some() {
            self.fresh = true;
            self.fresh_time = drawn_at;
            self.check_black();
        }
        Ok(())
    }

    fn copy_out(&mut self, frame: &Direct3D11CaptureFrame) -> Result<Option<()>> {
        let size = frame.ContentSize()?;
        let access: IDirect3DDxgiInterfaceAccess = frame.Surface()?.cast()?;
        let texture: ID3D11Texture2D = unsafe { access.GetInterface() }?;
        let mut desc = D3D11_TEXTURE2D_DESC::default();
        unsafe { texture.GetDesc(&mut desc) };
        // Content can be smaller than the pool texture right after a resize.
        let width = (size.Width.max(0) as u32).min(desc.Width) & !1;
        let height = (size.Height.max(0) as u32).min(desc.Height) & !1;
        if width < 16 || height < 16 {
            return Ok(None);
        }
        self.ensure_copy(width, height)?;
        let copy = self.copy.clone().context("copy texture")?;
        if let Some(tone) = self.tone.as_mut() {
            tone.run(&texture, &copy, width, height)?;
            return Ok(Some(()));
        }
        let region = D3D11_BOX {
            left: 0,
            top: 0,
            front: 0,
            right: width,
            bottom: height,
            back: 1,
        };
        unsafe {
            self.context
                .CopySubresourceRegion(&copy, 0, 0, 0, 0, &texture, 0, Some(&region));
        }
        Ok(Some(()))
    }

    fn ensure_copy(&mut self, width: u32, height: u32) -> Result<()> {
        if self.copy.is_some() && self.copy_w == width && self.copy_h == height {
            return Ok(());
        }
        // Same kind of texture Desktop Duplication hands out, so the encoder's
        // video processor takes it as input the same way.
        let desc = D3D11_TEXTURE2D_DESC {
            Width: width,
            Height: height,
            MipLevels: 1,
            ArraySize: 1,
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Usage: D3D11_USAGE_DEFAULT,
            BindFlags: (D3D11_BIND_RENDER_TARGET.0 | D3D11_BIND_SHADER_RESOURCE.0) as u32,
            CPUAccessFlags: 0,
            MiscFlags: 0,
        };
        let mut texture = None;
        unsafe {
            self.device
                .CreateTexture2D(&desc, None, Some(&mut texture))
                .context("window copy texture")?;
        }
        self.copy = texture;
        self.copy_w = width;
        self.copy_h = height;
        Ok(())
    }

    /// Every couple of seconds, look at a grid of small patches of the
    /// picture. Reading them back happens on the following check, so the
    /// capture never waits on the GPU for it.
    fn check_black(&mut self) {
        if self.last_probe.elapsed() < PROBE_EVERY {
            return;
        }
        self.last_probe = Instant::now();
        if self.probe_pending {
            if let Some(black) = self.read_probe() {
                match (black, self.black_since) {
                    (true, None) => self.black_since = Some(Instant::now()),
                    (false, _) => self.black_since = None,
                    _ => {}
                }
            }
        }
        self.probe_pending = self.sample_patches().is_ok();
    }

    fn sample_patches(&mut self) -> Result<()> {
        let Some(copy) = self.copy.clone() else {
            anyhow::bail!("no frame");
        };
        if self.copy_w < PATCH * PATCHES || self.copy_h < PATCH * PATCHES {
            anyhow::bail!("frame too small");
        }
        if self.probe.is_none() {
            let desc = D3D11_TEXTURE2D_DESC {
                Width: PATCH * PATCHES,
                Height: PATCH * PATCHES,
                MipLevels: 1,
                ArraySize: 1,
                Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                Usage: D3D11_USAGE_STAGING,
                BindFlags: 0,
                CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
                MiscFlags: 0,
            };
            let mut texture = None;
            unsafe { self.device.CreateTexture2D(&desc, None, Some(&mut texture)) }.context("probe texture")?;
            self.probe = texture;
        }
        let probe = self.probe.clone().context("probe texture")?;
        for row in 0..PATCHES {
            for col in 0..PATCHES {
                // Patch centres spread evenly over the picture.
                let x = (self.copy_w * (2 * col + 1) / (2 * PATCHES)).saturating_sub(PATCH / 2);
                let y = (self.copy_h * (2 * row + 1) / (2 * PATCHES)).saturating_sub(PATCH / 2);
                let region = D3D11_BOX {
                    left: x,
                    top: y,
                    front: 0,
                    right: x + PATCH,
                    bottom: y + PATCH,
                    back: 1,
                };
                unsafe {
                    self.context
                        .CopySubresourceRegion(&probe, 0, col * PATCH, row * PATCH, 0, &copy, 0, Some(&region));
                }
            }
        }
        Ok(())
    }

    /// Whether the sampled patches are all black; `None` if not ready yet.
    fn read_probe(&mut self) -> Option<bool> {
        let probe = self.probe.clone()?;
        let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
        unsafe {
            self.context
                .Map(&probe, 0, D3D11_MAP_READ, D3D11_MAP_FLAG_DO_NOT_WAIT.0 as u32, Some(&mut mapped))
                .ok()?;
        }
        let side = (PATCH * PATCHES) as usize;
        let mut black = true;
        unsafe {
            let bytes = std::slice::from_raw_parts(mapped.pData as *const u8, mapped.RowPitch as usize * side);
            'rows: for y in 0..side {
                let row = &bytes[y * mapped.RowPitch as usize..][..side * 4];
                for px in row.chunks_exact(4) {
                    if px[0] as u32 + px[1] as u32 + px[2] as u32 > 24 {
                        black = false;
                        break 'rows;
                    }
                }
            }
            self.context.Unmap(&probe, 0);
        }
        Some(black)
    }
}

/// The black-picture rule, apart from the GPU work, for testing.
pub fn should_warn_black(black_for: Option<Duration>) -> bool {
    black_for.is_some_and(|time| time >= BLACK_NOTICE)
}

/// The WinRT view of our D3D11 device, which the frame pool draws into. It is
/// made when needed rather than kept, because the capture source must be `Send`
/// and this wrapper is not marked so.
fn winrt_device(device: &ID3D11Device) -> Result<IDirect3DDevice> {
    let dxgi: IDXGIDevice = device.cast()?;
    let inspectable = unsafe { CreateDirect3D11DeviceFromDXGIDevice(&dxgi) }.context("WinRT D3D device")?;
    Ok(inspectable.cast()?)
}

impl Drop for WindowCapture {
    fn drop(&mut self) {
        let _ = self.session.Close();
        let _ = self.pool.Close();
    }
}
