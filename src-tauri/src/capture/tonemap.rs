#![cfg(windows)]

//! HDR to SDR for clips.
//!
//! With HDR on in Windows, a game's picture comes in as 16-bit floating
//! point light levels (scRGB), not the 8-bit colours a clip holds. Taking the
//! 8-bit version Windows offers instead gives a washed-out or blown-out
//! picture. This module asks for the HDR picture and maps it down itself:
//! SDR white (the brightness set in Windows' HDR settings) becomes white,
//! everything up to just below it stays as it is, and brighter highlights
//! roll off smoothly instead of clipping.

use anyhow::{Context, Result};
use windows::core::{Interface, PCSTR};
use windows::Win32::Devices::Display::{
    DisplayConfigGetDeviceInfo, GetDisplayConfigBufferSizes, QueryDisplayConfig,
    DISPLAYCONFIG_DEVICE_INFO_GET_SDR_WHITE_LEVEL, DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME,
    DISPLAYCONFIG_DEVICE_INFO_HEADER, DISPLAYCONFIG_MODE_INFO, DISPLAYCONFIG_PATH_INFO,
    DISPLAYCONFIG_SDR_WHITE_LEVEL, DISPLAYCONFIG_SOURCE_DEVICE_NAME, QDC_ONLY_ACTIVE_PATHS,
};
use windows::Win32::Foundation::{ERROR_SUCCESS, HWND};
use windows::Win32::Graphics::Direct3D::Fxc::D3DCompile;
use windows::Win32::Graphics::Direct3D::{ID3DBlob, D3D11_PRIMITIVE_TOPOLOGY_TRIANGLELIST};
use windows::Win32::Graphics::Direct3D11::{
    ID3D11Buffer, ID3D11Device, ID3D11DeviceContext, ID3D11PixelShader, ID3D11RenderTargetView,
    ID3D11ShaderResourceView, ID3D11Texture2D, ID3D11VertexShader, D3D11_BIND_CONSTANT_BUFFER,
    D3D11_BIND_SHADER_RESOURCE, D3D11_BUFFER_DESC, D3D11_SUBRESOURCE_DATA, D3D11_TEXTURE2D_DESC,
    D3D11_USAGE_DEFAULT, D3D11_USAGE_IMMUTABLE, D3D11_VIEWPORT,
};
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_COLOR_SPACE_RGB_FULL_G2084_NONE_P2020, DXGI_FORMAT_R16G16B16A16_FLOAT, DXGI_SAMPLE_DESC,
};
use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory1, IDXGIFactory1, IDXGIOutput6};
use windows::Win32::Graphics::Gdi::{MonitorFromWindow, HMONITOR, MONITOR_DEFAULTTONEAREST};

const SHADER: &str = r#"
Texture2D<float4> src : register(t0);
cbuffer Params : register(b0) { float sdr_scale; float3 pad; };

float4 vs(uint id : SV_VertexID) : SV_Position {
    float2 uv = float2((id << 1) & 2, id & 2);
    return float4(uv * float2(2, -2) + float2(-1, 1), 0, 1);
}

float3 to_srgb(float3 c) {
    float3 low = c * 12.92;
    float3 high = 1.055 * pow(c, 1.0 / 2.4) - 0.055;
    return float3(c.r <= 0.0031308 ? low.r : high.r,
                  c.g <= 0.0031308 ? low.g : high.g,
                  c.b <= 0.0031308 ? low.b : high.b);
}

float4 ps(float4 pos : SV_Position) : SV_Target {
    // scRGB: 1.0 is 80 nits. Scale so SDR white is 1.0.
    float3 c = max(src.Load(int3(pos.xy, 0)).rgb, 0) * sdr_scale;
    float l = dot(c, float3(0.2126, 0.7152, 0.0722));
    // Up to the knee nothing changes. Above it, light up to `peak` times
    // SDR white rolls off into the little room left below white, starting
    // with the same slope, so there is no visible edge where it begins.
    const float knee = 0.9;
    const float peak = 4.0;
    if (l > knee) {
        float room = 1.0 - knee;
        float t = (l - knee) / room;
        float w = (peak - knee) / room;
        float mapped = knee + room * t * (1 + t / (w * w)) / (1 + t);
        c *= min(mapped, 1.0) / l;
    }
    return float4(to_srgb(saturate(c)), 1);
}
"#;

/// What Windows says about a monitor's HDR state.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HdrInfo {
    /// How bright SDR white is set to, in nits.
    pub sdr_white_nits: f32,
}

/// The HDR state of the monitor a window is on, or `None` when it shows SDR.
pub fn hdr_for_window(hwnd: u64) -> Option<HdrInfo> {
    let monitor = unsafe { MonitorFromWindow(HWND(hwnd as *mut _), MONITOR_DEFAULTTONEAREST) };
    hdr_for_monitor(monitor)
}

pub fn hdr_for_monitor(monitor: HMONITOR) -> Option<HdrInfo> {
    let factory: IDXGIFactory1 = unsafe { CreateDXGIFactory1() }.ok()?;
    let mut adapter_index = 0;
    while let Ok(adapter) = unsafe { factory.EnumAdapters1(adapter_index) } {
        adapter_index += 1;
        let mut output_index = 0;
        while let Ok(output) = unsafe { adapter.EnumOutputs(output_index) } {
            output_index += 1;
            let Ok(output6) = output.cast::<IDXGIOutput6>() else { continue };
            let Ok(desc) = (unsafe { output6.GetDesc1() }) else { continue };
            if desc.Monitor != monitor {
                continue;
            }
            if desc.ColorSpace != DXGI_COLOR_SPACE_RGB_FULL_G2084_NONE_P2020 {
                return None;
            }
            let name = String::from_utf16_lossy(&desc.DeviceName);
            let name = name.trim_end_matches('\0');
            return Some(HdrInfo {
                sdr_white_nits: sdr_white_nits(name).unwrap_or(200.0),
            });
        }
    }
    None
}

/// The "SDR content brightness" Windows applies on a display, by its GDI
/// name such as `\\.\DISPLAY1`.
fn sdr_white_nits(gdi_name: &str) -> Option<f32> {
    unsafe {
        let mut path_count = 0u32;
        let mut mode_count = 0u32;
        if GetDisplayConfigBufferSizes(QDC_ONLY_ACTIVE_PATHS, &mut path_count, &mut mode_count) != ERROR_SUCCESS {
            return None;
        }
        let mut paths = vec![DISPLAYCONFIG_PATH_INFO::default(); path_count as usize];
        let mut modes = vec![DISPLAYCONFIG_MODE_INFO::default(); mode_count as usize];
        if QueryDisplayConfig(
            QDC_ONLY_ACTIVE_PATHS,
            &mut path_count,
            paths.as_mut_ptr(),
            &mut mode_count,
            modes.as_mut_ptr(),
            None,
        ) != ERROR_SUCCESS
        {
            return None;
        }
        for path in paths.iter().take(path_count as usize) {
            let mut source = DISPLAYCONFIG_SOURCE_DEVICE_NAME {
                header: DISPLAYCONFIG_DEVICE_INFO_HEADER {
                    r#type: DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME,
                    size: std::mem::size_of::<DISPLAYCONFIG_SOURCE_DEVICE_NAME>() as u32,
                    adapterId: path.sourceInfo.adapterId,
                    id: path.sourceInfo.id,
                },
                ..Default::default()
            };
            if DisplayConfigGetDeviceInfo(&mut source.header) != 0 {
                continue;
            }
            let source_name = String::from_utf16_lossy(&source.viewGdiDeviceName);
            if source_name.trim_end_matches('\0') != gdi_name {
                continue;
            }
            let mut white = DISPLAYCONFIG_SDR_WHITE_LEVEL {
                header: DISPLAYCONFIG_DEVICE_INFO_HEADER {
                    r#type: DISPLAYCONFIG_DEVICE_INFO_GET_SDR_WHITE_LEVEL,
                    size: std::mem::size_of::<DISPLAYCONFIG_SDR_WHITE_LEVEL>() as u32,
                    adapterId: path.targetInfo.adapterId,
                    id: path.targetInfo.id,
                },
                ..Default::default()
            };
            if DisplayConfigGetDeviceInfo(&mut white.header) != 0 {
                return None;
            }
            // In thousandths of 80 nits.
            let nits = white.SDRWhiteLevel as f32 / 1000.0 * 80.0;
            return (nits >= 40.0).then_some(nits);
        }
    }
    None
}

/// Draws an HDR (scRGB) texture into an 8-bit BGRA texture of the same size.
pub struct ToneMapper {
    context: ID3D11DeviceContext,
    device: ID3D11Device,
    vertex: ID3D11VertexShader,
    pixel: ID3D11PixelShader,
    params: ID3D11Buffer,
    /// A copy of the HDR frame the shader can read (capture surfaces cannot
    /// always be read by shaders directly).
    staging: Option<(ID3D11Texture2D, ID3D11ShaderResourceView, u32, u32)>,
    target: Option<(ID3D11Texture2D, ID3D11RenderTargetView)>,
}

// Used only on the capture thread, like the rest of the capture source.
unsafe impl Send for ToneMapper {}

impl ToneMapper {
    pub fn new(device: &ID3D11Device, context: &ID3D11DeviceContext, info: HdrInfo) -> Result<Self> {
        let vs_code = compile("vs", "vs_4_0")?;
        let ps_code = compile("ps", "ps_4_0")?;
        let mut vertex = None;
        let mut pixel = None;
        unsafe {
            device
                .CreateVertexShader(blob_bytes(&vs_code), None, Some(&mut vertex))
                .context("tone map vertex shader")?;
            device
                .CreatePixelShader(blob_bytes(&ps_code), None, Some(&mut pixel))
                .context("tone map pixel shader")?;
        }
        let scale = 80.0 / info.sdr_white_nits.max(40.0);
        let values = [scale, 0.0f32, 0.0, 0.0];
        let desc = D3D11_BUFFER_DESC {
            ByteWidth: std::mem::size_of_val(&values) as u32,
            Usage: D3D11_USAGE_IMMUTABLE,
            BindFlags: D3D11_BIND_CONSTANT_BUFFER.0 as u32,
            ..Default::default()
        };
        let data = D3D11_SUBRESOURCE_DATA {
            pSysMem: values.as_ptr() as *const _,
            ..Default::default()
        };
        let mut params = None;
        unsafe {
            device
                .CreateBuffer(&desc, Some(&data), Some(&mut params))
                .context("tone map parameters")?;
        }
        Ok(Self {
            context: context.clone(),
            device: device.clone(),
            vertex: vertex.context("vertex shader")?,
            pixel: pixel.context("pixel shader")?,
            params: params.context("parameters")?,
            staging: None,
            target: None,
        })
    }

    /// Maps the top-left `width` x `height` of `hdr` into `out`, an 8-bit
    /// texture made with the render target flag.
    pub fn run(&mut self, hdr: &ID3D11Texture2D, out: &ID3D11Texture2D, width: u32, height: u32) -> Result<()> {
        let (input, view) = self.staging_for(width, height)?;
        let region = windows::Win32::Graphics::Direct3D11::D3D11_BOX {
            left: 0,
            top: 0,
            front: 0,
            right: width,
            bottom: height,
            back: 1,
        };
        let target = self.target_for(out)?;
        unsafe {
            self.context
                .CopySubresourceRegion(&input, 0, 0, 0, 0, hdr, 0, Some(&region));
            self.context.OMSetRenderTargets(Some(&[Some(target)]), None);
            self.context.RSSetViewports(Some(&[D3D11_VIEWPORT {
                TopLeftX: 0.0,
                TopLeftY: 0.0,
                Width: width as f32,
                Height: height as f32,
                MinDepth: 0.0,
                MaxDepth: 1.0,
            }]));
            self.context.IASetInputLayout(None);
            self.context.IASetPrimitiveTopology(D3D11_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
            self.context.VSSetShader(&self.vertex, None);
            self.context.PSSetShader(&self.pixel, None);
            self.context.PSSetShaderResources(0, Some(&[Some(view)]));
            self.context.PSSetConstantBuffers(0, Some(&[Some(self.params.clone())]));
            self.context.Draw(3, 0);
            // Leave nothing bound: the video encoder uses this device too.
            self.context.PSSetShaderResources(0, Some(&[None]));
            self.context.OMSetRenderTargets(None, None);
        }
        Ok(())
    }

    fn staging_for(&mut self, width: u32, height: u32) -> Result<(ID3D11Texture2D, ID3D11ShaderResourceView)> {
        if let Some((texture, view, w, h)) = &self.staging {
            if *w == width && *h == height {
                return Ok((texture.clone(), view.clone()));
            }
        }
        let desc = D3D11_TEXTURE2D_DESC {
            Width: width,
            Height: height,
            MipLevels: 1,
            ArraySize: 1,
            Format: DXGI_FORMAT_R16G16B16A16_FLOAT,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Usage: D3D11_USAGE_DEFAULT,
            BindFlags: D3D11_BIND_SHADER_RESOURCE.0 as u32,
            CPUAccessFlags: 0,
            MiscFlags: 0,
        };
        let mut texture = None;
        let mut view = None;
        unsafe {
            self.device
                .CreateTexture2D(&desc, None, Some(&mut texture))
                .context("HDR frame copy")?;
            let texture = texture.as_ref().context("HDR frame copy")?;
            self.device
                .CreateShaderResourceView(texture, None, Some(&mut view))
                .context("HDR frame view")?;
        }
        let texture = texture.context("HDR frame copy")?;
        let view = view.context("HDR frame view")?;
        self.staging = Some((texture.clone(), view.clone(), width, height));
        Ok((texture, view))
    }

    fn target_for(&mut self, out: &ID3D11Texture2D) -> Result<ID3D11RenderTargetView> {
        if let Some((texture, view)) = &self.target {
            if texture == out {
                return Ok(view.clone());
            }
        }
        let mut view = None;
        unsafe {
            self.device
                .CreateRenderTargetView(out, None, Some(&mut view))
                .context("tone map target")?;
        }
        let view = view.context("tone map target")?;
        self.target = Some((out.clone(), view.clone()));
        Ok(view)
    }
}

fn compile(entry: &str, profile: &str) -> Result<ID3DBlob> {
    let entry = std::ffi::CString::new(entry)?;
    let profile = std::ffi::CString::new(profile)?;
    let mut code = None;
    let mut errors = None;
    let result = unsafe {
        D3DCompile(
            SHADER.as_ptr() as *const _,
            SHADER.len(),
            PCSTR::null(),
            None,
            None,
            PCSTR(entry.as_ptr() as *const u8),
            PCSTR(profile.as_ptr() as *const u8),
            0,
            0,
            &mut code,
            Some(&mut errors),
        )
    };
    if let Err(err) = result {
        let detail = errors
            .map(|blob| String::from_utf8_lossy(blob_bytes(&blob)).into_owned())
            .unwrap_or_default();
        anyhow::bail!("tone map shader: {err} {detail}");
    }
    code.context("tone map shader")
}

fn blob_bytes(blob: &ID3DBlob) -> &[u8] {
    unsafe { std::slice::from_raw_parts(blob.GetBufferPointer() as *const u8, blob.GetBufferSize()) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::Foundation::HMODULE;
    use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_HARDWARE;
    use windows::Win32::Graphics::Direct3D11::{
        D3D11CreateDevice, D3D11_BIND_RENDER_TARGET, D3D11_CPU_ACCESS_READ, D3D11_CREATE_DEVICE_BGRA_SUPPORT,
        D3D11_MAPPED_SUBRESOURCE, D3D11_MAP_READ, D3D11_SDK_VERSION, D3D11_USAGE_STAGING,
    };
    use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;

    fn half(value: f32) -> u16 {
        // Enough of IEEE half precision for the plain values used here.
        if value == 0.0 {
            return 0;
        }
        let bits = value.to_bits();
        let exponent = ((bits >> 23) & 0xff) as i32 - 127 + 15;
        let mantissa = (bits >> 13) & 0x3ff;
        ((exponent as u32) << 10 | mantissa) as u16
    }

    /// Black stays black, SDR white becomes white, mid grey stays as bright
    /// as in SDR, and a highlight five times brighter than SDR white turns
    /// white instead of wrapping or clipping to a colour.
    #[test]
    fn hdr_maps_to_sdr() {
        let (mut device, mut context) = (None, None);
        unsafe {
            D3D11CreateDevice(
                None,
                D3D_DRIVER_TYPE_HARDWARE,
                HMODULE::default(),
                D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                None,
                D3D11_SDK_VERSION,
                Some(&mut device),
                None,
                Some(&mut context),
            )
            .unwrap();
        }
        let (device, context): (ID3D11Device, ID3D11DeviceContext) = (device.unwrap(), context.unwrap());
        // SDR white at 160 nits = 2.0 in scRGB.
        let info = HdrInfo { sdr_white_nits: 160.0 };
        let mut mapper = ToneMapper::new(&device, &context, info).unwrap();
        let scrgb = [0.0f32, 2.0, 2.0 * 0.214, 10.0];
        let mut pixels = Vec::new();
        for value in scrgb {
            for channel in [value, value, value, 1.0] {
                pixels.extend_from_slice(&half(channel).to_le_bytes());
            }
        }
        let make = |format, bind: u32, usage, cpu: u32, data: Option<&[u8]>| {
            let desc = D3D11_TEXTURE2D_DESC {
                Width: 4,
                Height: 1,
                MipLevels: 1,
                ArraySize: 1,
                Format: format,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                Usage: usage,
                BindFlags: bind,
                CPUAccessFlags: cpu,
                MiscFlags: 0,
            };
            let init = data.map(|bytes| D3D11_SUBRESOURCE_DATA {
                pSysMem: bytes.as_ptr() as *const _,
                SysMemPitch: bytes.len() as u32,
                SysMemSlicePitch: 0,
            });
            let mut texture = None;
            unsafe { device.CreateTexture2D(&desc, init.as_ref().map(|d| d as *const _), Some(&mut texture)) }.unwrap();
            texture.unwrap()
        };
        let hdr = make(DXGI_FORMAT_R16G16B16A16_FLOAT, D3D11_BIND_SHADER_RESOURCE.0 as u32, D3D11_USAGE_DEFAULT, 0, Some(&pixels));
        let out = make(DXGI_FORMAT_B8G8R8A8_UNORM, D3D11_BIND_RENDER_TARGET.0 as u32, D3D11_USAGE_DEFAULT, 0, None);
        let read = make(DXGI_FORMAT_B8G8R8A8_UNORM, 0, D3D11_USAGE_STAGING, D3D11_CPU_ACCESS_READ.0 as u32, None);
        mapper.run(&hdr, &out, 4, 1).unwrap();
        let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
        let values: Vec<u8> = unsafe {
            context.CopyResource(&read, &out);
            context.Map(&read, 0, D3D11_MAP_READ, 0, Some(&mut mapped)).unwrap();
            let bytes = std::slice::from_raw_parts(mapped.pData as *const u8, 16);
            let values = bytes.chunks(4).map(|px| px[1]).collect();
            context.Unmap(&read, 0);
            values
        };
        assert_eq!(values[0], 0, "black");
        assert!(values[1] >= 240, "SDR white came out as {}", values[1]);
        // 21.4% linear is sRGB ~128.
        assert!((120..=136).contains(&values[2]), "mid grey came out as {}", values[2]);
        assert!(values[3] >= 245, "highlight came out as {}", values[3]);
    }
}

#[cfg(test)]
mod probe {
    /// Prints whether the primary monitor is in HDR:
    /// `cargo test hdr_state -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn hdr_state() {
        use windows::Win32::Foundation::POINT;
        use windows::Win32::Graphics::Gdi::{MonitorFromPoint, MONITOR_DEFAULTTOPRIMARY};
        let monitor = unsafe { MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY) };
        eprintln!("primary monitor HDR: {:?}", super::hdr_for_monitor(monitor));
    }
}
