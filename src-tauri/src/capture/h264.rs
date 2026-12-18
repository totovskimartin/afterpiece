#![cfg(windows)]

use std::sync::Once;

use anyhow::{Context, Result};
use windows::core::{Interface, GUID};
use windows::Win32::Graphics::Direct3D11::{
    ID3D11Device, ID3D11DeviceContext, ID3D11Texture2D, ID3D11VideoContext, ID3D11VideoDevice,
    ID3D11VideoProcessor, ID3D11VideoProcessorEnumerator, ID3D11VideoProcessorInputView,
    ID3D11VideoProcessorOutputView, D3D11_BIND_RENDER_TARGET, D3D11_BIND_SHADER_RESOURCE,
    D3D11_BIND_VIDEO_ENCODER, D3D11_VIDEO_PROCESSOR_FORMAT_SUPPORT_INPUT,
    D3D11_VIDEO_PROCESSOR_FORMAT_SUPPORT_OUTPUT,
    D3D11_TEX2D_VPIV, D3D11_TEX2D_VPOV, D3D11_TEXTURE2D_DESC, D3D11_USAGE_DEFAULT,
    D3D11_VIDEO_FRAME_FORMAT_PROGRESSIVE, D3D11_VIDEO_PROCESSOR_CONTENT_DESC,
    D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC, D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC,
    D3D11_VIDEO_PROCESSOR_STREAM, D3D11_VIDEO_USAGE_PLAYBACK_NORMAL, D3D11_VPIV_DIMENSION_TEXTURE2D,
    D3D11_VPOV_DIMENSION_TEXTURE2D,
};
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_FORMAT_NV12, DXGI_SAMPLE_DESC,
};
use windows::Win32::Media::MediaFoundation::{
    IMFActivate, IMFMediaEventGenerator, IMFMediaType, IMFSample,
    IMFTransform, METransformHaveOutput, METransformNeedInput, MFCreateDXGIDeviceManager,
    MFCreateDXGISurfaceBuffer,
    MFCreateMediaType, MFCreateSample, MFStartup, MFTEnumEx, MFT_CATEGORY_VIDEO_ENCODER,
    MFT_ENUM_FLAG, MFT_ENUM_FLAG_HARDWARE, MFT_ENUM_FLAG_SORTANDFILTER,
    MFT_MESSAGE_NOTIFY_BEGIN_STREAMING, MFT_MESSAGE_NOTIFY_START_OF_STREAM,
    MFT_MESSAGE_SET_D3D_MANAGER, MFT_OUTPUT_DATA_BUFFER, MFT_OUTPUT_STREAM_PROVIDES_SAMPLES,
    MFT_REGISTER_TYPE_INFO, MFMediaType_Video, MFVideoFormat_H264, MFVideoFormat_NV12,
    MFVideoInterlace_Progressive,     MF_E_NO_EVENTS_AVAILABLE, MF_E_NOTACCEPTING,
    MF_E_TRANSFORM_NEED_MORE_INPUT, MF_E_TRANSFORM_STREAM_CHANGE, MF_EVENT_FLAG_NO_WAIT, MF_LOW_LATENCY, MF_MT_AVG_BITRATE,
    MF_MT_FRAME_RATE, MF_MT_FRAME_SIZE, MF_MT_INTERLACE_MODE, MF_MT_MAJOR_TYPE,
    MF_MT_PIXEL_ASPECT_RATIO, MF_MT_SUBTYPE, MF_TRANSFORM_ASYNC, MF_TRANSFORM_ASYNC_UNLOCK,
    MF_VERSION, CODECAPI_AVEncCommonMaxBitRate, CODECAPI_AVEncCommonMeanBitRate, CODECAPI_AVEncCommonRateControlMode,
    CODECAPI_AVEncMPVGOPSize, CODECAPI_AVEncVideoForceKeyFrame, CODECAPI_AVLowLatencyMode,
    ICodecAPI, MFSTARTUP_NOSOCKET, MFVideoFormat_HEVC, MF_MT_MPEG2_PROFILE, eAVEncCommonRateControlMode_CBR,
    eAVEncCommonRateControlMode_PeakConstrainedVBR, eAVEncH264VProfile_High, eAVEncH265VProfile_Main_420_8,
};
use windows::Win32::System::Com::{CoInitializeEx, CoTaskMemFree, COINIT_MULTITHREADED};
use windows::Win32::Foundation::{BOOL, RECT};

use super::frame::EncodedFrame;
use super::video::Codec;
use super::mp4::split_nals;
use super::watermark::Stamp;

static MF_READY: Once = Once::new();

fn startup_media_foundation() {
    MF_READY.call_once(|| unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let _ = MFStartup(MF_VERSION, MFSTARTUP_NOSOCKET);
    });
}

fn pack(high: u32, low: u32) -> u64 {
    ((high as u64) << 32) | low as u64
}

// The encoder is created and used only on the capture thread.
unsafe impl Send for HwEncoder {}

struct Marked {
    color: ID3D11Texture2D,
    color_view: ID3D11VideoProcessorOutputView,
    convert: ID3D11VideoProcessor,
    convert_enum: ID3D11VideoProcessorEnumerator,
    convert_views: Vec<ID3D11VideoProcessorOutputView>,
    stamp: Stamp,
}

pub struct HwEncoder {
    video_context: ID3D11VideoContext,
    processor: ID3D11VideoProcessor,
    enumerator: ID3D11VideoProcessorEnumerator,
    nv12: Vec<ID3D11Texture2D>,
    output_views: Vec<ID3D11VideoProcessorOutputView>,
    marked: Option<Marked>,
    slot: usize,
    encoder: IMFTransform,
    events: Option<IMFMediaEventGenerator>,
    async_encoder: bool,
    provides_samples: bool,
    width: u32,
    height: u32,
    fps: u32,
    bitrate: u32,
    gop: u32,
    frame_index: u64,
    empty_streak: u32,
    needs_input: bool,
    /// Encoded pictures waiting to be handed out, with the time each was
    /// submitted at (100 ns units). The encoder can hand a picture back a
    /// frame or two after it was submitted, so the time travels with it.
    pending: std::collections::VecDeque<(Vec<u8>, i64)>,
    codec: Codec,
    input_w: u32,
    input_h: u32,
}

impl HwEncoder {
    pub fn open(
        device: &ID3D11Device,
        context: &ID3D11DeviceContext,
        input_w: u32,
        input_h: u32,
        width: u32,
        height: u32,
        fps: u32,
        bitrate: u32,
        codec: Codec,
    ) -> Result<Self> {
        startup_media_foundation();
        let width = width.max(2) & !1;
        let height = height.max(2) & !1;
        let fps = fps.clamp(1, 240);
        let gop = fps.max(1);

        let video_device: ID3D11VideoDevice = device.cast().context("video device")?;
        let video_context: ID3D11VideoContext = context.cast().context("video context")?;
        let (processor, enumerator) =
            create_processor(&video_device, input_w, input_h, width, height, fps)?;
        let mut nv12 = Vec::with_capacity(4);
        let mut output_views = Vec::with_capacity(4);
        for _ in 0..4 {
            let texture = create_nv12(device, width, height)?;
            output_views.push(output_view(&video_device, &enumerator, &texture)?);
            nv12.push(texture);
        }
        let (encoder, events, async_encoder) = create_encoder(device, width, height, fps, bitrate, gop, codec)?;
        let info = unsafe { encoder.GetOutputStreamInfo(0).context("output stream info")? };
        let provides_samples = info.dwFlags & MFT_OUTPUT_STREAM_PROVIDES_SAMPLES.0 as u32 != 0;
        let marked = match prepare_mark(device, &video_device, &enumerator, &nv12, width, height, fps) {
            Ok(marked) => Some(marked),
            Err(err) => {
                eprintln!("watermark unavailable: {err:#}");
                None
            }
        };

        Ok(Self {
            video_context,
            processor,
            enumerator,
            nv12,
            output_views,
            marked,
            slot: 0,
            encoder,
            events,
            async_encoder,
            provides_samples,
            width,
            height,
            fps,
            bitrate,
            gop,
            frame_index: 0,
            empty_streak: 0,
            needs_input: !async_encoder,
            pending: std::collections::VecDeque::new(),
            codec,
            input_w,
            input_h,
        })
    }

    pub fn matches(&self, input_w: u32, input_h: u32, width: u32, height: u32, fps: u32, bitrate: u32, codec: Codec) -> bool {
        self.input_w == input_w
            && self.input_h == input_h
            && self.width == (width.max(2) & !1)
            && self.height == (height.max(2) & !1)
            && self.fps == fps.clamp(1, 240)
            && self.bitrate == bitrate
            && self.codec == codec
    }

    pub fn encode(
        &mut self,
        source: &ID3D11Texture2D,
        crop: RECT,
        pts_ms: u64,
    ) -> Result<Option<EncodedFrame>> {
        let dest = RECT {
            left: 0,
            top: 0,
            right: self.width as i32,
            bottom: self.height as i32,
        };
        super::phase::set("convert frame");
        if self.marked.is_some() {
            let (color_view, convert, convert_enum, color, nv12_view) = {
                let marked = self.marked.as_ref().unwrap();
                (
                    marked.color_view.clone(),
                    marked.convert.clone(),
                    marked.convert_enum.clone(),
                    marked.color.clone(),
                    marked.convert_views[self.slot].clone(),
                )
            };
            let input_view = input_view_for(&self.enumerator, source)?;
            blit(
                &self.video_context,
                &self.processor,
                &color_view,
                input_view,
                crop,
                dest,
            )?;
            flush_context(&self.video_context);
            super::phase::set("draw watermark");
            self.marked.as_ref().unwrap().stamp.paint()?;
            let color_in = input_view_for(&convert_enum, &color)?;
            blit(
                &self.video_context,
                &convert,
                &nv12_view,
                color_in,
                dest,
                dest,
            )?;
        } else {
            let input_view = input_view_for(&self.enumerator, source)?;
            let output = self.output_views[self.slot].clone();
            blit(
                &self.video_context,
                &self.processor,
                &output,
                input_view,
                crop,
                dest,
            )?;
        }
        flush_context(&self.video_context);

        super::phase::set("submit to encoder");
        let force_key = self.frame_index % self.gop as u64 == 0;
        if let Ok(codec) = self.encoder.cast::<ICodecAPI>() {
            let value = windows::core::VARIANT::from(if force_key { 1u32 } else { 0u32 });
            unsafe {
                let _ = codec.SetValue(&CODECAPI_AVEncVideoForceKeyFrame, &value);
            }
        }

        if self.async_encoder && !self.needs_input {
            self.pump_events(12)?;
        }
        let sample = dxgi_sample(&self.nv12[self.slot], pts_ms, self.fps)?;
        self.slot = (self.slot + 1) % self.nv12.len();
        let submitted = unsafe { self.encoder.ProcessInput(0, &sample, 0) };
        if let Err(err) = submitted {
            if self.async_encoder && err.code() == MF_E_NOTACCEPTING {
                self.pump_events(12)?;
                unsafe { self.encoder.ProcessInput(0, &sample, 0) }
                    .map_err(|err| anyhow::anyhow!("encode input {:#x}: {err}", err.code().0))?;
            } else {
                anyhow::bail!("encode input {:#x}: {err}", err.code().0);
            }
        }
        self.needs_input = false;
        super::phase::set("read encoder output");
        self.drain_output()?;
        self.frame_index += 1;
        let Some((bytes, time)) = self.pending.pop_front().filter(|(bytes, _)| !bytes.is_empty()) else {
            self.empty_streak += 1;
            if self.empty_streak > 90 {
                anyhow::bail!("encoder stalled");
            }
            return Ok(None);
        };
        self.empty_streak = 0;
        // The picture handed back may be an earlier one than the frame just
        // submitted, so its keyframe flag and time come from the picture.
        let keyframe = nal_is_key(&bytes, self.codec);
        let pts_ms = if time > 0 { (time / 10_000) as u64 } else { pts_ms };
        Ok(Some(EncodedFrame {
            jpeg: Vec::new(),
            h264: bytes,
            hevc: self.codec == Codec::Hevc,
            keyframe,
            pts_ms,
            width: self.width,
            height: self.height,
        }))
    }

    fn pump_events(&mut self, wait_ms: u128) -> Result<()> {
        let Some(events) = self.events.clone() else {
            return Ok(());
        };
        let started = std::time::Instant::now();
        for _ in 0..16 {
            let event = unsafe { events.GetEvent(MF_EVENT_FLAG_NO_WAIT) };
            let event = match event {
                Ok(event) => event,
                Err(err) if err.code() == MF_E_NO_EVENTS_AVAILABLE => {
                    if self.needs_input || started.elapsed().as_millis() >= wait_ms {
                        break;
                    }
                    std::thread::sleep(std::time::Duration::from_millis(1));
                    continue;
                }
                Err(err) => return Err(err.into()),
            };
            let kind = unsafe { event.GetType().unwrap_or(0) };
            if kind == METransformNeedInput.0 as u32 {
                self.needs_input = true;
            } else if kind == METransformHaveOutput.0 as u32 {
                if let Some(packet) = pull_output(&self.encoder, self.provides_samples)? {
                    self.pending.push_back(packet);
                }
            }
        }
        Ok(())
    }

    fn drain_output(&mut self) -> Result<()> {
        if self.async_encoder {
            self.pump_events(10)?;
            return Ok(());
        }
        for _ in 0..4 {
            match pull_output(&self.encoder, self.provides_samples) {
                Ok(Some(packet)) => self.pending.push_back(packet),
                Ok(None) => break,
                Err(err) => {
                    let message = err.to_string();
                    if message.contains("NEED_MORE_INPUT") || message.contains("0xC00D6D72") {
                        break;
                    }
                    return Err(err);
                }
            }
        }
        Ok(())
    }
}

fn pull_output(encoder: &IMFTransform, provides_samples: bool) -> Result<Option<(Vec<u8>, i64)>> {
    let mut buffer = MFT_OUTPUT_DATA_BUFFER::default();
    if !provides_samples {
        let info = unsafe { encoder.GetOutputStreamInfo(0)? };
        let sample = unsafe { MFCreateSample()? };
        let media = unsafe {
            windows::Win32::Media::MediaFoundation::MFCreateMemoryBuffer(info.cbSize.max(1))?
        };
        unsafe { sample.AddBuffer(&media)? };
        buffer.pSample = std::mem::ManuallyDrop::new(Some(sample));
    }
    let mut status = 0u32;
    let mut buffers = [buffer];
    let result = unsafe { encoder.ProcessOutput(0, &mut buffers, &mut status) };
    let sample = unsafe { std::mem::ManuallyDrop::take(&mut buffers[0].pSample) };
    match result {
        Ok(()) => {}
        Err(err) if err.code() == MF_E_TRANSFORM_NEED_MORE_INPUT => return Ok(None),
        Err(err) if err.code() == MF_E_TRANSFORM_STREAM_CHANGE => {
            let media = unsafe { encoder.GetOutputAvailableType(0, 0)? };
            unsafe { encoder.SetOutputType(0, &media, 0)? };
            return pull_output(encoder, provides_samples);
        }
        Err(err) => return Err(err.into()),
    }
    let Some(sample) = sample else {
        return Ok(None);
    };
    let time = unsafe { sample.GetSampleTime() }.unwrap_or(0);
    let contiguous = unsafe { sample.ConvertToContiguousBuffer()? };
    let mut ptr = std::ptr::null_mut();
    let mut len = 0u32;
    unsafe {
        contiguous
            .Lock(&mut ptr, None, Some(&mut len))
            .context("lock encoded sample")?;
    }
    let bytes = if ptr.is_null() || len == 0 {
        Vec::new()
    } else {
        unsafe { std::slice::from_raw_parts(ptr, len as usize).to_vec() }
    };
    unsafe { contiguous.Unlock()? };
    Ok(Some((bytes, time)))
}

fn dxgi_sample(texture: &ID3D11Texture2D, pts_ms: u64, fps: u32) -> Result<IMFSample> {
    let buffer = unsafe {
        MFCreateDXGISurfaceBuffer(&ID3D11Texture2D::IID, texture, 0, false)
            .context("DXGI surface buffer")?
    };
    let sample = unsafe { MFCreateSample().context("sample")? };
    unsafe {
        sample.AddBuffer(&buffer)?;
        sample.SetSampleTime((pts_ms as i64) * 10_000)?;
        sample.SetSampleDuration(10_000_000 / fps.max(1) as i64)?;
    }
    Ok(sample)
}

fn flush_context(video_context: &ID3D11VideoContext) {
    if let Ok(ctx) = video_context.cast::<ID3D11DeviceContext>() {
        unsafe { ctx.Flush() };
    }
}

fn blit(
    video_context: &ID3D11VideoContext,
    processor: &ID3D11VideoProcessor,
    output: &ID3D11VideoProcessorOutputView,
    input: ID3D11VideoProcessorInputView,
    source: RECT,
    dest: RECT,
) -> Result<()> {
    unsafe {
        video_context.VideoProcessorSetStreamSourceRect(processor, 0, true, Some(&source));
        video_context.VideoProcessorSetStreamDestRect(processor, 0, true, Some(&dest));
        let mut stream = D3D11_VIDEO_PROCESSOR_STREAM {
            Enable: BOOL(1),
            pInputSurface: std::mem::ManuallyDrop::new(Some(input)),
            ..Default::default()
        };
        let blt = video_context.VideoProcessorBlt(processor, output, 0, std::slice::from_ref(&stream));
        std::mem::ManuallyDrop::drop(&mut stream.pInputSurface);
        blt.context("video processor")?;
    }
    Ok(())
}

fn prepare_mark(
    device: &ID3D11Device,
    video_device: &ID3D11VideoDevice,
    scale_enum: &ID3D11VideoProcessorEnumerator,
    nv12: &[ID3D11Texture2D],
    width: u32,
    height: u32,
    fps: u32,
) -> Result<Marked> {
    let flags = unsafe {
        scale_enum
            .CheckVideoProcessorFormat(DXGI_FORMAT_B8G8R8A8_UNORM)
            .context("bgra output support")?
    };
    if flags & D3D11_VIDEO_PROCESSOR_FORMAT_SUPPORT_OUTPUT.0 as u32 == 0 {
        anyhow::bail!("video processor cannot write BGRA");
    }
    let color = create_bgra(device, width, height)?;
    let color_view = output_view(video_device, scale_enum, &color)?;
    let (convert, convert_enum) = create_processor(video_device, width, height, width, height, fps)?;
    let in_flags = unsafe {
        convert_enum
            .CheckVideoProcessorFormat(DXGI_FORMAT_B8G8R8A8_UNORM)
            .context("bgra input support")?
    };
    if in_flags & D3D11_VIDEO_PROCESSOR_FORMAT_SUPPORT_INPUT.0 as u32 == 0 {
        anyhow::bail!("video processor cannot read BGRA");
    }
    let mut convert_views = Vec::with_capacity(nv12.len());
    for texture in nv12 {
        convert_views.push(output_view(video_device, &convert_enum, texture)?);
    }
    let stamp = Stamp::on_texture(&color, width, height)?;
    Ok(Marked {
        color,
        color_view,
        convert,
        convert_enum,
        convert_views,
        stamp,
    })
}

fn create_bgra(device: &ID3D11Device, width: u32, height: u32) -> Result<ID3D11Texture2D> {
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
    let mut tex = None;
    unsafe {
        device
            .CreateTexture2D(&desc, None, Some(&mut tex))
            .context("watermark texture")?;
    }
    tex.context("watermark texture")
}

fn create_processor(
    video_device: &ID3D11VideoDevice,
    input_w: u32,
    input_h: u32,
    width: u32,
    height: u32,
    fps: u32,
) -> Result<(ID3D11VideoProcessor, ID3D11VideoProcessorEnumerator)> {
    let desc = D3D11_VIDEO_PROCESSOR_CONTENT_DESC {
        InputFrameFormat: D3D11_VIDEO_FRAME_FORMAT_PROGRESSIVE,
        InputFrameRate: windows::Win32::Graphics::Dxgi::Common::DXGI_RATIONAL {
            Numerator: fps,
            Denominator: 1,
        },
        InputWidth: input_w.max(2),
        InputHeight: input_h.max(2),
        OutputFrameRate: windows::Win32::Graphics::Dxgi::Common::DXGI_RATIONAL {
            Numerator: fps,
            Denominator: 1,
        },
        OutputWidth: width,
        OutputHeight: height,
        Usage: D3D11_VIDEO_USAGE_PLAYBACK_NORMAL,
    };
    let enumerator = unsafe {
        video_device
            .CreateVideoProcessorEnumerator(&desc)
            .context("video processor enumerator")?
    };
    let processor = unsafe {
        video_device
            .CreateVideoProcessor(&enumerator, 0)
            .context("video processor")?
    };
    Ok((processor, enumerator))
}

fn create_nv12(device: &ID3D11Device, width: u32, height: u32) -> Result<ID3D11Texture2D> {
    let desc = D3D11_TEXTURE2D_DESC {
        Width: width,
        Height: height,
        MipLevels: 1,
        ArraySize: 1,
        Format: DXGI_FORMAT_NV12,
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        Usage: D3D11_USAGE_DEFAULT,
        BindFlags: (D3D11_BIND_RENDER_TARGET.0 | D3D11_BIND_VIDEO_ENCODER.0) as u32,
        CPUAccessFlags: 0,
        MiscFlags: 0,
    };
    let mut tex = None;
    unsafe {
        device
            .CreateTexture2D(&desc, None, Some(&mut tex))
            .context("NV12 texture")?;
    }
    tex.context("NV12 texture")
}

fn output_view(
    video_device: &ID3D11VideoDevice,
    enumerator: &ID3D11VideoProcessorEnumerator,
    texture: &ID3D11Texture2D,
) -> Result<ID3D11VideoProcessorOutputView> {
    let desc = D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC {
        ViewDimension: D3D11_VPOV_DIMENSION_TEXTURE2D,
        Anonymous: windows::Win32::Graphics::Direct3D11::D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC_0 {
            Texture2D: D3D11_TEX2D_VPOV { MipSlice: 0 },
        },
    };
    let mut view = None;
    unsafe {
        video_device
            .CreateVideoProcessorOutputView(texture, enumerator, &desc, Some(&mut view))
            .context("output view")?;
    }
    view.context("output view")
}

fn input_view_for(
    enumerator: &ID3D11VideoProcessorEnumerator,
    texture: &ID3D11Texture2D,
) -> Result<ID3D11VideoProcessorInputView> {
    let device = unsafe { texture.GetDevice().context("texture device")? };
    let video_device: ID3D11VideoDevice = device.cast()?;
    let desc = D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC {
        FourCC: 0,
        ViewDimension: D3D11_VPIV_DIMENSION_TEXTURE2D,
        Anonymous: windows::Win32::Graphics::Direct3D11::D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC_0 {
            Texture2D: D3D11_TEX2D_VPIV {
                MipSlice: 0,
                ArraySlice: 0,
            },
        },
    };
    let mut view = None;
    unsafe {
        video_device
            .CreateVideoProcessorInputView(texture, enumerator, &desc, Some(&mut view))
            .context("input view")?;
    }
    view.context("input view")
}

fn create_encoder(
    device: &ID3D11Device,
    width: u32,
    height: u32,
    fps: u32,
    bitrate: u32,
    gop: u32,
    codec: Codec,
) -> Result<(IMFTransform, Option<IMFMediaEventGenerator>, bool)> {
    let subtype = match codec {
        Codec::H264 => MFVideoFormat_H264,
        Codec::Hevc => MFVideoFormat_HEVC,
    };
    let mut activates_ptr: *mut Option<IMFActivate> = std::ptr::null_mut();
    let mut count = 0u32;
    let input = MFT_REGISTER_TYPE_INFO {
        guidMajorType: MFMediaType_Video,
        guidSubtype: MFVideoFormat_NV12,
    };
    let output = MFT_REGISTER_TYPE_INFO {
        guidMajorType: MFMediaType_Video,
        guidSubtype: subtype,
    };
    let flags = MFT_ENUM_FLAG(MFT_ENUM_FLAG_HARDWARE.0 | MFT_ENUM_FLAG_SORTANDFILTER.0);
    unsafe {
        MFTEnumEx(
            MFT_CATEGORY_VIDEO_ENCODER,
            flags,
            Some(&input),
            Some(&output),
            &mut activates_ptr,
            &mut count,
        )
        .context("enumerate encoders")?;
    }
    let mut activates = Vec::new();
    if !activates_ptr.is_null() && count > 0 {
        let slice = unsafe { std::slice::from_raw_parts_mut(activates_ptr, count as usize) };
        activates.extend(slice.iter_mut().filter_map(|slot| slot.take()));
        unsafe { CoTaskMemFree(Some(activates_ptr as *const _)) };
    }
    if activates.is_empty() {
        anyhow::bail!("no hardware {} encoder", if codec == Codec::Hevc { "HEVC" } else { "H.264" });
    }

    let mut last_err = String::from("encoder did not start");
    for activate in activates {
        match activate_encoder(&activate, device, width, height, fps, bitrate, gop, codec) {
            Ok(encoder) => return Ok(encoder),
            Err(err) => last_err = err.to_string(),
        }
    }
    anyhow::bail!(last_err)
}

fn activate_encoder(
    activate: &IMFActivate,
    device: &ID3D11Device,
    width: u32,
    height: u32,
    fps: u32,
    bitrate: u32,
    gop: u32,
    codec: Codec,
) -> Result<(IMFTransform, Option<IMFMediaEventGenerator>, bool)> {
    let encoder: IMFTransform = unsafe { activate.ActivateObject().context("activate encoder")? };
    let attrs = unsafe { encoder.GetAttributes().context("encoder attributes")? };
    let async_encoder = unsafe { attrs.GetUINT32(&MF_TRANSFORM_ASYNC).unwrap_or(0) } == 1;
    if async_encoder {
        unsafe {
            attrs
                .SetUINT32(&MF_TRANSFORM_ASYNC_UNLOCK, 1)
                .context("unlock async encoder")?;
        }
    }
    unsafe {
        let _ = attrs.SetUINT32(&MF_LOW_LATENCY, 1);
    }

    let mut token = 0u32;
    let mut manager = None;
    unsafe {
        MFCreateDXGIDeviceManager(&mut token, &mut manager).context("DXGI device manager")?;
    }
    let manager = manager.context("DXGI device manager")?;
    unsafe {
        manager.ResetDevice(device, token).context("reset device manager")?;
        encoder
            .ProcessMessage(
                MFT_MESSAGE_SET_D3D_MANAGER,
                windows::core::Interface::as_raw(&manager) as usize,
            )
            .context("set d3d manager")?;
    }

    // High profile (H.264) and Main (HEVC) give the best picture per bit
    // that every decoder handles. An encoder that refuses the profile gets
    // its default instead.
    let (subtype, profile) = match codec {
        Codec::H264 => (MFVideoFormat_H264, eAVEncH264VProfile_High.0 as u32),
        Codec::Hevc => (MFVideoFormat_HEVC, eAVEncH265VProfile_Main_420_8.0 as u32),
    };
    let out_type = video_type(subtype, width, height, fps)?;
    unsafe {
        out_type.SetUINT32(&MF_MT_AVG_BITRATE, bitrate)?;
        out_type.SetUINT32(&MF_MT_MPEG2_PROFILE, profile)?;
        if encoder.SetOutputType(0, &out_type, 0).is_err() {
            let _ = out_type.DeleteItem(&MF_MT_MPEG2_PROFILE);
            encoder
                .SetOutputType(0, &out_type, 0)
                .context("encoder output type")?;
        }
    }
    let in_type = video_type(MFVideoFormat_NV12, width, height, fps)?;
    unsafe {
        encoder
            .SetInputType(0, &in_type, 0)
            .context("encoder input type")?;
    }
    if let Ok(api) = encoder.cast::<ICodecAPI>() {
        let rate = windows::core::VARIANT::from(bitrate);
        let peak = windows::core::VARIANT::from(bitrate.saturating_add(bitrate / 2));
        let group = windows::core::VARIANT::from(gop);
        let low = windows::core::VARIANT::from(1u32);
        unsafe {
            // Variable bitrate around the target, up to 1.5x for a busy scene
            // (smoke, grass, a fast turn), instead of a constant rate that
            // starves those moments. Encoders without it keep constant rate.
            let vbr = windows::core::VARIANT::from(eAVEncCommonRateControlMode_PeakConstrainedVBR.0 as u32);
            if api.SetValue(&CODECAPI_AVEncCommonRateControlMode, &vbr).is_ok() {
                let _ = api.SetValue(&CODECAPI_AVEncCommonMeanBitRate, &rate);
                if api.SetValue(&CODECAPI_AVEncCommonMaxBitRate, &peak).is_err() {
                    let cbr = windows::core::VARIANT::from(eAVEncCommonRateControlMode_CBR.0 as u32);
                    let _ = api.SetValue(&CODECAPI_AVEncCommonRateControlMode, &cbr);
                }
            } else {
                let cbr = windows::core::VARIANT::from(eAVEncCommonRateControlMode_CBR.0 as u32);
                let _ = api.SetValue(&CODECAPI_AVEncCommonRateControlMode, &cbr);
            }
            let _ = api.SetValue(&CODECAPI_AVEncCommonMeanBitRate, &rate);
            let _ = api.SetValue(&CODECAPI_AVEncMPVGOPSize, &group);
            let _ = api.SetValue(&CODECAPI_AVLowLatencyMode, &low);
        }
    }
    unsafe {
        encoder
            .ProcessMessage(MFT_MESSAGE_NOTIFY_BEGIN_STREAMING, 0)
            .context("begin streaming")?;
        encoder
            .ProcessMessage(MFT_MESSAGE_NOTIFY_START_OF_STREAM, 0)
            .context("start stream")?;
    }
    let events = encoder.cast::<IMFMediaEventGenerator>().ok();
    Ok((encoder, events, async_encoder))
}

fn video_type(subtype: GUID, width: u32, height: u32, fps: u32) -> Result<IMFMediaType> {
    let media = unsafe { MFCreateMediaType().context("media type")? };
    unsafe {
        media.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
        media.SetGUID(&MF_MT_SUBTYPE, &subtype)?;
        media.SetUINT64(&MF_MT_FRAME_SIZE, pack(width, height))?;
        media.SetUINT64(&MF_MT_FRAME_RATE, pack(fps, 1))?;
        media.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, pack(1, 1))?;
        media.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)?;
    }
    Ok(media)
}

fn nal_is_key(bytes: &[u8], codec: Codec) -> bool {
    split_nals(bytes).iter().any(|nal| {
        let head = nal.first().copied().unwrap_or(0);
        match codec {
            Codec::H264 => head & 0x1f == 5,
            // HEVC random access points: BLA, IDR and CRA pictures.
            Codec::Hevc => (16..=21).contains(&((head >> 1) & 0x3f)),
        }
    })
}
