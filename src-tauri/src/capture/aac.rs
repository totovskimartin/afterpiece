//! Encode 48 kHz PCM into raw AAC frames for the MP4 audio track.
use std::mem::ManuallyDrop;
use std::ops::Deref;

use anyhow::{Context, Result};
use windows::Win32::Media::MediaFoundation::{
    IMFActivate, IMFTransform, MFAudioFormat_AAC, MFAudioFormat_PCM, MFCreateMediaType, MFCreateMemoryBuffer,
    MFCreateSample, MFMediaType_Audio, MFSTARTUP_NOSOCKET, MFStartup, MFTEnumEx, MFT_CATEGORY_AUDIO_ENCODER,
    MFT_ENUM_FLAG, MFT_ENUM_FLAG_SORTANDFILTER, MFT_ENUM_FLAG_SYNCMFT, MFT_MESSAGE_COMMAND_DRAIN,
    MFT_MESSAGE_NOTIFY_BEGIN_STREAMING, MFT_MESSAGE_NOTIFY_END_OF_STREAM, MFT_MESSAGE_NOTIFY_START_OF_STREAM,
    MFT_OUTPUT_DATA_BUFFER, MFT_REGISTER_TYPE_INFO, MF_E_TRANSFORM_NEED_MORE_INPUT, MF_MT_AAC_PAYLOAD_TYPE,
    MF_MT_AUDIO_AVG_BYTES_PER_SECOND, MF_MT_AUDIO_BITS_PER_SAMPLE, MF_MT_AUDIO_BLOCK_ALIGNMENT,
    MF_MT_AUDIO_NUM_CHANNELS, MF_MT_AUDIO_SAMPLES_PER_SECOND, MF_MT_MAJOR_TYPE, MF_MT_SUBTYPE, MF_VERSION,
};
use windows::Win32::System::Com::{CoInitializeEx, CoTaskMemFree, COINIT_MULTITHREADED};

const FRAME: usize = 1024;

pub fn encode(pcm: &[i16], sample_rate: u32, channels: u16) -> Result<Vec<Vec<u8>>> {
    if pcm.is_empty() || sample_rate == 0 || channels == 0 {
        anyhow::bail!("empty audio");
    }
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        MFStartup(MF_VERSION, MFSTARTUP_NOSOCKET).context("media foundation")?;
        let encoder = open_encoder()?;
        bind_types(&encoder, sample_rate, channels)?;
        encoder
            .ProcessMessage(MFT_MESSAGE_NOTIFY_BEGIN_STREAMING, 0)
            .ok();
        encoder.ProcessMessage(MFT_MESSAGE_NOTIFY_START_OF_STREAM, 0).ok();

        let channels = channels as usize;
        let frame_samples = FRAME * channels;
        let mut packets = Vec::new();
        let mut offset = 0usize;
        while offset < pcm.len() {
            let end = (offset + frame_samples).min(pcm.len());
            let mut frame = vec![0i16; frame_samples];
            frame[..end - offset].copy_from_slice(&pcm[offset..end]);
            let sample = pcm_sample(&frame, sample_rate, offset / channels)?;
            encoder.ProcessInput(0, &sample, 0).context("aac input sample")?;
            drain(&encoder, &mut packets, false)?;
            offset = end;
        }
        encoder.ProcessMessage(MFT_MESSAGE_NOTIFY_END_OF_STREAM, 0).ok();
        encoder.ProcessMessage(MFT_MESSAGE_COMMAND_DRAIN, 0).ok();
        drain(&encoder, &mut packets, true)?;
        if packets.is_empty() {
            anyhow::bail!("aac encoder produced no frames");
        }
        Ok(packets)
    }
}

struct AacEncoder {
    transform: ManuallyDrop<IMFTransform>,
    activate: IMFActivate,
}

impl Drop for AacEncoder {
    fn drop(&mut self) {
        unsafe {
            ManuallyDrop::drop(&mut self.transform);
            let _ = self.activate.ShutdownObject();
        }
    }
}

impl Deref for AacEncoder {
    type Target = IMFTransform;

    fn deref(&self) -> &IMFTransform {
        &self.transform
    }
}

unsafe fn open_encoder() -> Result<AacEncoder> {
    let info = MFT_REGISTER_TYPE_INFO {
        guidMajorType: MFMediaType_Audio,
        guidSubtype: MFAudioFormat_AAC,
    };
    let mut activates = std::ptr::null_mut();
    let mut count = 0u32;
    MFTEnumEx(
        MFT_CATEGORY_AUDIO_ENCODER,
        MFT_ENUM_FLAG(MFT_ENUM_FLAG_SYNCMFT.0 | MFT_ENUM_FLAG_SORTANDFILTER.0),
        None,
        Some(&info),
        &mut activates,
        &mut count,
    )
    .context("find aac encoder")?;
    if count == 0 || activates.is_null() {
        anyhow::bail!("no aac encoder");
    }
    let list = std::slice::from_raw_parts_mut(activates, count as usize);
    let activate = list[0].take().context("aac activate")?;
    let transform = activate
        .ActivateObject::<IMFTransform>()
        .context("start aac encoder")?;
    for slot in list.iter_mut().skip(1) {
        drop(slot.take());
    }
    CoTaskMemFree(Some(activates as *const _));
    Ok(AacEncoder {
        transform: ManuallyDrop::new(transform),
        activate,
    })
}

unsafe fn bind_types(encoder: &IMFTransform, sample_rate: u32, channels: u16) -> Result<()> {
    // Microsoft's AAC encoder wants its output type before its input type, and
    // offers no output types until then, so the output type is built here.
    let output = MFCreateMediaType().context("aac output type")?;
    output.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio)?;
    output.SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_AAC)?;
    output.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 16)?;
    output.SetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND, sample_rate)?;
    output.SetUINT32(&MF_MT_AUDIO_NUM_CHANNELS, channels as u32)?;
    // 20,000 bytes a second is 160 kbit/s, one of the rates the encoder accepts.
    output.SetUINT32(&MF_MT_AUDIO_AVG_BYTES_PER_SECOND, 20_000)?;
    // Raw AAC frames; the MP4 writer adds the framing.
    output.SetUINT32(&MF_MT_AAC_PAYLOAD_TYPE, 0)?;
    encoder.SetOutputType(0, &output, 0).context("aac output")?;
    let input = pcm_type(sample_rate, channels)?;
    encoder.SetInputType(0, &input, 0).context("aac input")?;
    Ok(())
}

unsafe fn pcm_type(sample_rate: u32, channels: u16) -> Result<windows::Win32::Media::MediaFoundation::IMFMediaType> {
    let kind = MFCreateMediaType()?;
    kind.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio)?;
    kind.SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_PCM)?;
    kind.SetUINT32(&MF_MT_AUDIO_NUM_CHANNELS, channels as u32)?;
    kind.SetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND, sample_rate)?;
    kind.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 16)?;
    kind.SetUINT32(&MF_MT_AUDIO_BLOCK_ALIGNMENT, channels as u32 * 2)?;
    kind.SetUINT32(&MF_MT_AUDIO_AVG_BYTES_PER_SECOND, sample_rate * channels as u32 * 2)?;
    Ok(kind)
}

unsafe fn pcm_sample(frame: &[i16], sample_rate: u32, frame_index: usize) -> Result<windows::Win32::Media::MediaFoundation::IMFSample> {
    let bytes = std::slice::from_raw_parts(frame.as_ptr() as *const u8, frame.len() * 2);
    let buffer = MFCreateMemoryBuffer(bytes.len() as u32)?;
    let mut data = std::ptr::null_mut();
    let mut max = 0u32;
    let mut current = 0u32;
    buffer.Lock(&mut data, Some(&mut max), Some(&mut current))?;
    std::ptr::copy_nonoverlapping(bytes.as_ptr(), data, bytes.len());
    buffer.Unlock()?;
    buffer.SetCurrentLength(bytes.len() as u32)?;
    let sample = MFCreateSample()?;
    sample.AddBuffer(&buffer)?;
    let start = (frame_index as i64) * 10_000_000 / sample_rate as i64;
    let duration = (FRAME as i64) * 10_000_000 / sample_rate as i64;
    sample.SetSampleTime(start)?;
    sample.SetSampleDuration(duration)?;
    Ok(sample)
}

unsafe fn drain(encoder: &IMFTransform, packets: &mut Vec<Vec<u8>>, finish: bool) -> Result<()> {
    for _ in 0..8 {
        let buffer = MFCreateMemoryBuffer(16_384)?;
        let sample = MFCreateSample()?;
        sample.AddBuffer(&buffer)?;
        let mut outputs = [MFT_OUTPUT_DATA_BUFFER {
            dwStreamID: 0,
            pSample: std::mem::ManuallyDrop::new(Some(sample)),
            dwStatus: 0,
            pEvents: std::mem::ManuallyDrop::new(None),
        }];
        let mut status = 0u32;
        let result = encoder.ProcessOutput(0, &mut outputs, &mut status);
        let taken = std::mem::ManuallyDrop::take(&mut outputs[0].pSample);
        let _ = std::mem::ManuallyDrop::take(&mut outputs[0].pEvents);
        match result {
            Ok(()) => {
                if let Some(sample) = taken {
                    if let Some(packet) = sample_bytes(&sample)? {
                        if !packet.is_empty() {
                            packets.push(packet);
                        }
                    }
                }
            }
            Err(err) if err.code() == MF_E_TRANSFORM_NEED_MORE_INPUT => break,
            Err(_) if !finish => break,
            Err(err) => return Err(err).context("aac output"),
        }
    }
    Ok(())
}

unsafe fn sample_bytes(sample: &windows::Win32::Media::MediaFoundation::IMFSample) -> Result<Option<Vec<u8>>> {
    let buffer = sample.ConvertToContiguousBuffer()?;
    let mut data = std::ptr::null_mut();
    let mut max = 0u32;
    let mut current = 0u32;
    buffer.Lock(&mut data, Some(&mut max), Some(&mut current))?;
    let bytes = if data.is_null() || current == 0 {
        None
    } else {
        Some(std::slice::from_raw_parts(data, current as usize).to_vec())
    };
    buffer.Unlock()?;
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    #[test]
    fn encodes_clip_audio() {
        // One second of a 440 Hz tone, 48 kHz stereo, as the clip mixer produces.
        let mut pcm = Vec::new();
        for i in 0..48_000 {
            let v = ((i as f32 * 440.0 * std::f32::consts::TAU / 48_000.0).sin() * 8000.0) as i16;
            pcm.push(v);
            pcm.push(v);
        }
        let packets = super::encode(&pcm, 48_000, 2).expect("aac");
        assert!(packets.len() > 30, "only {} packets", packets.len());
    }
}
