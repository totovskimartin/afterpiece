#![cfg(windows)]

//! Window capture through Windows.Graphics.Capture.
//!
//! Desktop Duplication copies a whole monitor, and it stops receiving frames
//! while a game owns the display in exclusive fullscreen (for example CS2 at a
//! stretched 1280x960): the buffer is then left holding the desktop from before
//! the game took over. Capturing the game's window instead follows its own
//! frames whatever the display mode, and never blocks: when there is no new
//! frame, `next_frame` returns `None` right away.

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
    D3D11_BIND_SHADER_RESOURCE, D3D11_BOX, D3D11_TEXTURE2D_DESC, D3D11_USAGE_DEFAULT,
};
use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SAMPLE_DESC};
use windows::Win32::Graphics::Dxgi::IDXGIDevice;
use windows::Win32::System::WinRT::Direct3D11::{
    CreateDirect3D11DeviceFromDXGIDevice, IDirect3DDxgiInterfaceAccess,
};
use windows::Win32::System::WinRT::Graphics::Capture::IGraphicsCaptureItemInterop;
use windows::Win32::System::WinRT::{RoInitialize, RO_INIT_MULTITHREADED};

const FORMAT: DirectXPixelFormat = DirectXPixelFormat::B8G8R8A8UIntNormalized;
const BUFFERS: i32 = 2;

pub struct WindowCapture {
    hwnd: u64,
    device: ID3D11Device,
    context: ID3D11DeviceContext,
    _item: GraphicsCaptureItem,
    pool: Direct3D11CaptureFramePool,
    session: GraphicsCaptureSession,
    pool_size: SizeInt32,
    copy: Option<ID3D11Texture2D>,
    copy_w: u32,
    copy_h: u32,
    last_frame: std::time::Instant,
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
        let winrt_device = winrt_device(device)?;
        let size = item.Size()?;
        let pool = Direct3D11CaptureFramePool::CreateFreeThreaded(&winrt_device, FORMAT, BUFFERS, size)
            .context("frame pool")?;
        let session = pool.CreateCaptureSession(&item).context("capture session")?;
        // Windows 11 can skip the yellow capture border; older builds refuse.
        let _ = session.SetIsBorderRequired(false);
        session.StartCapture().context("start capture")?;
        Ok(Self {
            hwnd,
            device: device.clone(),
            context: context.clone(),
            _item: item,
            pool,
            session,
            pool_size: size,
            copy: None,
            copy_w: 0,
            copy_h: 0,
            last_frame: std::time::Instant::now(),
        })
    }

    pub fn hwnd(&self) -> u64 {
        self.hwnd
    }

    /// How long since the window last sent a frame (or since capture opened).
    pub fn silent_for(&self) -> std::time::Duration {
        self.last_frame.elapsed()
    }

    /// The newest frame of the window, copied into a texture of its own size,
    /// or `None` when the window has not drawn anything since the last call.
    pub fn next_frame(&mut self) -> Result<Option<(ID3D11Texture2D, u32, u32)>> {
        // Keep only the newest frame; anything older is already out of date.
        let mut latest: Option<Direct3D11CaptureFrame> = None;
        while let Ok(frame) = self.pool.TryGetNextFrame() {
            if let Some(old) = latest.replace(frame) {
                let _ = old.Close();
            }
        }
        let Some(frame) = latest else {
            return Ok(None);
        };
        self.last_frame = std::time::Instant::now();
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
                    .Recreate(&winrt_device(&self.device)?, FORMAT, BUFFERS, size)
                    .context("resize frame pool")?;
                self.pool_size = size;
            }
        }
        result
    }

    fn copy_out(&mut self, frame: &Direct3D11CaptureFrame) -> Result<Option<(ID3D11Texture2D, u32, u32)>> {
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
        Ok(Some((copy, width, height)))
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
