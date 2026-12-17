#![cfg(windows)]

use anyhow::{bail, Context, Result};
use windows::core::Interface;
use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::Graphics::Direct3D::{
    D3D_DRIVER_TYPE_HARDWARE, D3D_FEATURE_LEVEL_10_0, D3D_FEATURE_LEVEL_10_1, D3D_FEATURE_LEVEL_11_0,
};
use windows::Win32::Graphics::Direct3D11::{
    D3D11CreateDevice, ID3D11Device, ID3D11DeviceContext, ID3D11Texture2D, D3D11_CPU_ACCESS_READ,
    D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_MAPPED_SUBRESOURCE, D3D11_MAP_READ, D3D11_SDK_VERSION,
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

use super::frame::Frame;
use super::source::FrameSource;

pub struct DxgiSource {
    device: ID3D11Device,
    context: ID3D11DeviceContext,
    duplication: Option<IDXGIOutputDuplication>,
    staging: Option<ID3D11Texture2D>,
    staging_w: u32,
    staging_h: u32,
    output_rect: RECT,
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
                Default::default(),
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
        };
        src.recreate(None)?;
        Ok(src)
    }

    fn recreate(&mut self, target: Option<&GameInfo>) -> Result<()> {
        self.duplication = None;
        let hwnd = target
            .map(|g| HWND(g.hwnd as *mut _))
            .filter(|h| !h.0.is_null())
            .unwrap_or_else(|| unsafe { GetForegroundWindow() });
        let hwnd = if hwnd.0.is_null() {
            unsafe { GetDesktopWindow() }
        } else {
            hwnd
        };
        let output = output_for_window(&self.device, hwnd)?;
        let desc: DXGI_OUTPUT_DESC = unsafe { output.GetDesc()? };
        self.output_rect = desc.DesktopCoordinates;
        let output1: IDXGIOutput1 = output.cast()?;
        let duplication = unsafe { output1.DuplicateOutput(&self.device)? };
        self.duplication = Some(duplication);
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
}

impl FrameSource for DxgiSource {
    fn backend_name(&self) -> &'static str {
        "dxgi"
    }

    fn grab(&mut self, target: Option<&GameInfo>) -> Result<Option<Frame>> {
        if self.duplication.is_none() {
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
            .Map(staging, 0, D3D11_MAP_READ, 0, Some(&mut mapped))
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

fn crop_to_window(frame: Frame, output: RECT, target: Option<&GameInfo>) -> Frame {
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
pub fn wgc_available() -> bool {
    windows::Graphics::Capture::GraphicsCaptureSession::IsSupported().unwrap_or(false)
}
