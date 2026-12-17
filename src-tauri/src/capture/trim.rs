use std::os::windows::ffi::OsStrExt;
use std::path::Path;

use anyhow::{Context, Result};
use windows::core::{GUID, PCWSTR, PROPVARIANT};
use windows::Win32::Media::MediaFoundation::{
    MFCreateAttributes, MFCreateMediaType, MFCreateMemoryBuffer, MFCreateSample, MFCreateSinkWriterFromURL,
    MFCreateSourceReaderFromURL, MFStartup,
    MFAudioFormat_AAC, MFAudioFormat_PCM, MFMediaType_Audio, MFMediaType_Video, MFVideoFormat_H264,
    MFVideoFormat_NV12,     MF_MT_AAC_PAYLOAD_TYPE, MF_MT_AUDIO_AVG_BYTES_PER_SECOND, MF_MT_AUDIO_BITS_PER_SAMPLE,
    MF_MT_AUDIO_BLOCK_ALIGNMENT, MF_MT_AUDIO_NUM_CHANNELS, MF_MT_AUDIO_SAMPLES_PER_SECOND, MF_MT_AVG_BITRATE,
    MF_MT_FRAME_RATE, MF_MT_FRAME_SIZE, MF_MT_INTERLACE_MODE, MF_MT_MAJOR_TYPE, MF_MT_SUBTYPE,
    MF_SINK_WRITER_DISABLE_THROTTLING, MF_SOURCE_READERF_ENDOFSTREAM,
    MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING, MF_SOURCE_READER_FIRST_AUDIO_STREAM,
    MF_SOURCE_READER_FIRST_VIDEO_STREAM, MF_VERSION, MFSTARTUP_NOSOCKET,
};
use windows::Win32::System::Com::{CoInitializeEx, COINIT_MULTITHREADED};

/// Rewrite `source` from `start_ms` to `end_ms` into a new MP4. The cut is frame accurate.
pub fn export_range(source: &Path, dest: &Path, start_ms: u64, end_ms: u64, bitrate: u32) -> Result<()> {
    if end_ms <= start_ms {
        anyhow::bail!("The selection is empty");
    }
    if export_once(source, dest, start_ms, end_ms, bitrate, true).is_ok() {
        return Ok(());
    }
    let _ = std::fs::remove_file(dest);
    export_once(source, dest, start_ms, end_ms, bitrate, false)
}

fn export_once(
    source: &Path,
    dest: &Path,
    start_ms: u64,
    end_ms: u64,
    bitrate: u32,
    with_audio: bool,
) -> Result<()> {
    let start = (start_ms as i64) * 10_000;
    let end = (end_ms as i64) * 10_000;
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        MFStartup(MF_VERSION, MFSTARTUP_NOSOCKET).context("Couldn't start the editor")?;
        let source_wide = wide_vec(source);
        let dest_wide = wide_vec(dest);
        let reader = open_reader(PCWSTR(source_wide.as_ptr()))?;
        let video = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;
        let audio = MF_SOURCE_READER_FIRST_AUDIO_STREAM.0 as u32;
        let (width, height, declared) = prepare_video(&reader, video)?;
        let fps = probe_frame_rate(&reader, video, start).unwrap_or(declared);
        let audio_ready = with_audio && prepare_audio(&reader, audio).is_ok();
        let mut attrs = None;
        MFCreateAttributes(&mut attrs, 1).context("Couldn't start the new clip")?;
        if let Some(attrs) = attrs.as_ref() {
            attrs.SetUINT32(&MF_SINK_WRITER_DISABLE_THROTTLING, 1)?;
        }
        let writer = MFCreateSinkWriterFromURL(PCWSTR(dest_wide.as_ptr()), None, attrs.as_ref())
            .context("Couldn't create the new clip")?;
        let video_index = add_video(&writer, &reader, video, width, height, fps, bitrate)?;
        let audio_index = if audio_ready {
            add_audio(&writer, &reader, audio).ok()
        } else {
            None
        };
        writer.BeginWriting().context("Couldn't start the new clip")?;
        let _ = reader.SetCurrentPosition(&GUID::from_u128(0), &PROPVARIANT::from(start));
        copy_range(&reader, &writer, video, video_index, audio, audio_index, start, end, fps)?;
        writer.Finalize().context("Couldn't finish the new clip")?;
    }
    Ok(())
}

unsafe fn open_reader(path: PCWSTR) -> Result<windows::Win32::Media::MediaFoundation::IMFSourceReader> {
    let mut attrs = None;
    MFCreateAttributes(&mut attrs, 2).context("reader attributes")?;
    let attrs = attrs.context("reader attributes")?;
    attrs.SetUINT32(&MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING, 1)?;
    MFCreateSourceReaderFromURL(path, &attrs).context("open clip")
}

unsafe fn prepare_video(
    reader: &windows::Win32::Media::MediaFoundation::IMFSourceReader,
    stream: u32,
) -> Result<(u32, u32, u32)> {
    let output = MFCreateMediaType()?;
    output.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
    output.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_NV12)?;
    reader.SetCurrentMediaType(stream, None, &output).context("decode video")?;
    let current = reader.GetCurrentMediaType(stream)?;
    let packed = current.GetUINT64(&MF_MT_FRAME_SIZE).unwrap_or(0);
    let width = (packed >> 32) as u32;
    let height = packed as u32;
    let rate = current.GetUINT64(&MF_MT_FRAME_RATE).unwrap_or((60u64 << 32) | 1);
    let fps = frames_per_second(rate);
    if width < 2 || height < 2 {
        anyhow::bail!("This clip has no picture to trim");
    }
    Ok((width, height, fps))
}

unsafe fn prepare_audio(reader: &windows::Win32::Media::MediaFoundation::IMFSourceReader, stream: u32) -> Result<()> {
    let native = reader.GetNativeMediaType(stream, 0)?;
    let rate = native.GetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND).unwrap_or(48_000);
    let channels = native.GetUINT32(&MF_MT_AUDIO_NUM_CHANNELS).unwrap_or(2).clamp(1, 2);
    let output = MFCreateMediaType()?;
    output.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio)?;
    output.SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_PCM)?;
    output.SetUINT32(&MF_MT_AUDIO_NUM_CHANNELS, channels)?;
    output.SetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND, rate)?;
    output.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 16)?;
    output.SetUINT32(&MF_MT_AUDIO_BLOCK_ALIGNMENT, channels * 2)?;
    output.SetUINT32(&MF_MT_AUDIO_AVG_BYTES_PER_SECOND, rate * channels * 2)?;
    reader.SetCurrentMediaType(stream, None, &output)?;
    Ok(())
}

unsafe fn add_video(
    writer: &windows::Win32::Media::MediaFoundation::IMFSinkWriter,
    reader: &windows::Win32::Media::MediaFoundation::IMFSourceReader,
    stream: u32,
    width: u32,
    height: u32,
    fps: u32,
    bitrate: u32,
) -> Result<u32> {
    let target = MFCreateMediaType()?;
    target.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
    target.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_H264)?;
    target.SetUINT64(&MF_MT_FRAME_SIZE, ((width as u64) << 32) | height as u64)?;
    target.SetUINT64(&MF_MT_FRAME_RATE, ((fps as u64) << 32) | 1)?;
    target.SetUINT32(&MF_MT_AVG_BITRATE, bitrate.max(1_000_000))?;
    target.SetUINT32(&MF_MT_INTERLACE_MODE, 2)?;
    let index = writer.AddStream(&target).context("video stream")?;
    let input = reader.GetCurrentMediaType(stream)?;
    writer.SetInputMediaType(index, &input, None).context("video input")?;
    Ok(index)
}

unsafe fn add_audio(
    writer: &windows::Win32::Media::MediaFoundation::IMFSinkWriter,
    reader: &windows::Win32::Media::MediaFoundation::IMFSourceReader,
    stream: u32,
) -> Result<u32> {
    let input = reader.GetCurrentMediaType(stream)?;
    let rate = input.GetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND).unwrap_or(48_000);
    let channels = input.GetUINT32(&MF_MT_AUDIO_NUM_CHANNELS).unwrap_or(2);
    let target = MFCreateMediaType()?;
    target.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio)?;
    target.SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_AAC)?;
    target.SetUINT32(&MF_MT_AUDIO_NUM_CHANNELS, channels)?;
    target.SetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND, rate)?;
    target.SetUINT32(&MF_MT_AUDIO_AVG_BYTES_PER_SECOND, 20_000)?;
    target.SetUINT32(&MF_MT_AAC_PAYLOAD_TYPE, 0)?;
    let index = writer.AddStream(&target).context("audio stream")?;
    writer.SetInputMediaType(index, &input, None).context("audio input")?;
    Ok(index)
}

struct Pending {
    sample: windows::Win32::Media::MediaFoundation::IMFSample,
    time: i64,
}

unsafe fn copy_range(
    reader: &windows::Win32::Media::MediaFoundation::IMFSourceReader,
    writer: &windows::Win32::Media::MediaFoundation::IMFSinkWriter,
    video_source: u32,
    video_sink: u32,
    audio_source: u32,
    audio_sink: Option<u32>,
    start: i64,
    end: i64,
    fps: u32,
) -> Result<()> {
    let mut video_next = pull(reader, video_source, start, end)?;
    let mut audio_next = match audio_sink {
        Some(_) => pull(reader, audio_source, start, end)?,
        None => None,
    };
    let mut last_video = -1i64;
    let mut last_audio = -1i64;
    let mut wrote_video = false;
    let mut wrote_audio = false;
    loop {
        let video_time = video_next.as_ref().map(|pending| pending.time);
        let audio_time = audio_next.as_ref().map(|pending| pending.time);
        let write_video = match (video_time, audio_time) {
            (Some(video_at), Some(audio_at)) => video_at <= audio_at,
            (Some(_), None) => true,
            _ => false,
        };
        if write_video {
            let Some(pending) = video_next.take() else { break };
            write_at(
                writer,
                video_sink,
                &pending.sample,
                pending.time,
                start,
                Some(10_000_000 / fps.max(1) as i64),
                &mut last_video,
            )?;
            wrote_video = true;
            video_next = pull(reader, video_source, start, end)?;
        } else if let Some(pending) = audio_next.take() {
            let sink = audio_sink.context("Couldn't keep the audio")?;
            write_at(writer, sink, &pending.sample, pending.time, start, None, &mut last_audio)
                .context("Couldn't keep the audio")?;
            wrote_audio = true;
            audio_next = pull(reader, audio_source, start, end)?;
        } else {
            break;
        }
    }
    if !wrote_video {
        anyhow::bail!("Nothing in that selection could be saved");
    }
    if audio_sink.is_some() && !wrote_audio {
        anyhow::bail!("Couldn't keep the audio");
    }
    Ok(())
}

unsafe fn pull(
    reader: &windows::Win32::Media::MediaFoundation::IMFSourceReader,
    stream: u32,
    start: i64,
    end: i64,
) -> Result<Option<Pending>> {
    let eos = MF_SOURCE_READERF_ENDOFSTREAM.0 as u32;
    for _ in 0..100_000 {
        let mut flags = 0u32;
        let mut sample = None;
        reader
            .ReadSample(stream, 0, None, Some(&mut flags), None, Some(&mut sample))
            .context("Couldn't read this clip")?;
        if let Some(sample) = sample {
            let time = sample.GetSampleTime().unwrap_or(start);
            if time >= end {
                return Ok(None);
            }
            if time >= start {
                let sample = owned_sample(&sample).context("Couldn't copy a frame")?;
                return Ok(Some(Pending { sample, time }));
            }
        }
        if flags & eos != 0 {
            return Ok(None);
        }
    }
    Ok(None)
}

unsafe fn write_at(
    writer: &windows::Win32::Media::MediaFoundation::IMFSinkWriter,
    index: u32,
    sample: &windows::Win32::Media::MediaFoundation::IMFSample,
    time: i64,
    origin: i64,
    duration: Option<i64>,
    last: &mut i64,
) -> Result<()> {
    let mut stamp = time.saturating_sub(origin).max(0);
    if *last >= 0 && stamp <= *last {
        stamp = *last + 1;
    }
    sample.SetSampleTime(stamp).context("Couldn't time the new clip")?;
    if let Some(duration) = duration {
        sample.SetSampleDuration(duration).context("Couldn't time the new clip")?;
    } else if sample.GetSampleDuration().unwrap_or(0) <= 0 {
        let _ = sample.SetSampleDuration(213_333);
    }
    writer.WriteSample(index, sample).context("Couldn't write the new clip")?;
    *last = stamp;
    Ok(())
}

fn frames_per_second(packed: u64) -> u32 {
    let numer = (packed >> 32) as u32;
    let denom = (packed as u32).max(1);
    if numer == 0 {
        return 60;
    }
    let fps = ((numer as f64) / (denom as f64)).round() as u32;
    if (1..=120).contains(&fps) { fps } else { 60 }
}

unsafe fn probe_frame_rate(
    reader: &windows::Win32::Media::MediaFoundation::IMFSourceReader,
    stream: u32,
    start: i64,
) -> Option<u32> {
    reader.SetCurrentPosition(&GUID::from_u128(0), &PROPVARIANT::from(start)).ok()?;
    let mut previous: Option<i64> = None;
    let mut deltas = Vec::new();
    let eos = MF_SOURCE_READERF_ENDOFSTREAM.0 as u32;
    for _ in 0..24 {
        let mut flags = 0u32;
        let mut sample = None;
        if reader.ReadSample(stream, 0, None, Some(&mut flags), None, Some(&mut sample)).is_err() {
            break;
        }
        if let Some(sample) = sample {
            let time = sample.GetSampleTime().unwrap_or(start);
            if let Some(prev) = previous {
                let delta = time.saturating_sub(prev);
                if (4_000..800_000).contains(&delta) {
                    deltas.push(delta);
                }
            }
            previous = Some(time);
        }
        if flags & eos != 0 {
            break;
        }
    }
    if deltas.is_empty() {
        return None;
    }
    deltas.sort_unstable();
    let median = deltas[deltas.len() / 2];
    Some(((10_000_000f64 / median as f64).round() as u32).clamp(1, 120))
}

unsafe fn owned_sample(
    sample: &windows::Win32::Media::MediaFoundation::IMFSample,
) -> Result<windows::Win32::Media::MediaFoundation::IMFSample> {
    let copy = MFCreateSample().context("sample")?;
    if let Ok(time) = sample.GetSampleTime() {
        copy.SetSampleTime(time)?;
    }
    if let Ok(duration) = sample.GetSampleDuration() {
        if duration > 0 {
            copy.SetSampleDuration(duration)?;
        }
    }
    let source = sample.ConvertToContiguousBuffer().context("contiguous")?;
    let mut data = std::ptr::null_mut();
    let mut length = 0u32;
    source.Lock(&mut data, None, Some(&mut length)).context("lock")?;
    let copied = (|| {
        let buffer = MFCreateMemoryBuffer(length.max(1)).context("buffer")?;
        let mut dest = std::ptr::null_mut();
        buffer.Lock(&mut dest, None, None).context("lock copy")?;
        if !data.is_null() && length > 0 {
            std::ptr::copy_nonoverlapping(data, dest, length as usize);
        }
        buffer.Unlock()?;
        buffer.SetCurrentLength(length)?;
        copy.AddBuffer(&buffer)?;
        Ok(copy)
    })();
    let _ = source.Unlock();
    copied
}

fn wide_vec(path: &Path) -> Vec<u16> {
    let plain = crate::capture::mp4::plain_path(path);
    plain.as_os_str().encode_wide().chain(std::iter::once(0)).collect()
}
