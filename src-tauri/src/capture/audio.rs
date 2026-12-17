use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{SampleFormat, Stream};

const MAX_SECONDS: u32 = 120;

#[derive(Clone)]
pub struct AudioBuffer {
    pub sample_rate: u32,
    pub channels: u16,
    samples: VecDeque<i16>,
    max_samples: usize,
}

impl AudioBuffer {
    pub fn new(sample_rate: u32, channels: u16) -> Self {
        let channels = channels.max(1);
        let max_samples = sample_rate as usize * channels as usize * MAX_SECONDS as usize;
        Self {
            sample_rate,
            channels,
            samples: VecDeque::with_capacity(max_samples.min(1_000_000)),
            max_samples,
        }
    }

    pub fn push_i16(&mut self, data: &[i16]) {
        self.samples.extend(data.iter().copied());
        while self.samples.len() > self.max_samples {
            self.samples.pop_front();
        }
    }

    pub fn snapshot_last(&self, seconds: u32) -> Vec<i16> {
        let want = self.sample_rate as usize * self.channels as usize * seconds.max(1) as usize;
        let skip = self.samples.len().saturating_sub(want);
        self.samples.iter().skip(skip).copied().collect()
    }
}

/// Mix the tail of the system buffer with an optional microphone into 48 kHz stereo.
pub fn mix_clip(system: &AudioBuffer, mic: Option<&AudioBuffer>, seconds: u32) -> Vec<i16> {
    let system_pcm = resample(
        &system.snapshot_last(seconds),
        system.sample_rate,
        system.channels,
        48_000,
        2,
    );
    let Some(mic) = mic else {
        return system_pcm;
    };
    let mic_pcm = resample(
        &mic.snapshot_last(seconds),
        mic.sample_rate,
        mic.channels,
        48_000,
        2,
    );
    if system_pcm.is_empty() {
        return mic_pcm;
    }
    if mic_pcm.is_empty() {
        return system_pcm;
    }
    let mut mixed = system_pcm;
    let start = mixed.len().saturating_sub(mic_pcm.len());
    for (index, sample) in mic_pcm.iter().copied().enumerate() {
        let at = start + index;
        if at >= mixed.len() {
            mixed.push(sample);
            continue;
        }
        let sum = mixed[at] as i32 + sample as i32;
        mixed[at] = sum.clamp(i16::MIN as i32, i16::MAX as i32) as i16;
    }
    mixed
}

pub fn resample(pcm: &[i16], from_rate: u32, from_channels: u16, to_rate: u32, to_channels: u16) -> Vec<i16> {
    let from_channels = from_channels.max(1) as usize;
    let to_channels = to_channels.max(1) as usize;
    if pcm.is_empty() || from_rate == 0 || to_rate == 0 {
        return Vec::new();
    }
    let frames_in = pcm.len() / from_channels;
    if frames_in == 0 {
        return Vec::new();
    }
    let frames_out = ((frames_in as u64 * to_rate as u64) / from_rate as u64).max(1) as usize;
    let mut out = Vec::with_capacity(frames_out * to_channels);
    for frame in 0..frames_out {
        let src = ((frame as u64 * from_rate as u64) / to_rate as u64) as usize;
        let src = src.min(frames_in - 1);
        let base = src * from_channels;
        for channel in 0..to_channels {
            let from = if from_channels == 1 { base } else { base + channel.min(from_channels - 1) };
            out.push(pcm.get(from).copied().unwrap_or(0));
        }
    }
    out
}

pub fn start_microphone(buffer: Arc<Mutex<AudioBuffer>>) -> Result<Stream, String> {
    let host = cpal::default_host();
    let device = host
        .default_input_device()
        .ok_or_else(|| "No microphone found".to_string())?;
    let config = device
        .default_input_config()
        .map_err(|e| format!("Mic config: {e}"))?;
    let sample_rate = config.sample_rate().0;
    let channels = config.channels();
    {
        let mut buf = buffer.lock().map_err(|e| e.to_string())?;
        *buf = AudioBuffer::new(sample_rate, channels);
    }
    let err_fn = |err| eprintln!("mic stream error: {err}");
    let stream = match config.sample_format() {
        SampleFormat::F32 => device
            .build_input_stream(
                &config.into(),
                move |data: &[f32], _| {
                    let pcm: Vec<i16> = data
                        .iter()
                        .map(|s| (s.clamp(-1.0, 1.0) * i16::MAX as f32) as i16)
                        .collect();
                    if let Ok(mut buf) = buffer.lock() {
                        buf.push_i16(&pcm);
                    }
                },
                err_fn,
                None,
            )
            .map_err(|e| format!("Mic stream: {e}"))?,
        SampleFormat::I16 => device
            .build_input_stream(
                &config.into(),
                move |data: &[i16], _| {
                    if let Ok(mut buf) = buffer.lock() {
                        buf.push_i16(data);
                    }
                },
                err_fn,
                None,
            )
            .map_err(|e| format!("Mic stream: {e}"))?,
        SampleFormat::U16 => device
            .build_input_stream(
                &config.into(),
                move |data: &[u16], _| {
                    let pcm: Vec<i16> = data
                        .iter()
                        .map(|s| (*s as i32 - 32768) as i16)
                        .collect();
                    if let Ok(mut buf) = buffer.lock() {
                        buf.push_i16(&pcm);
                    }
                },
                err_fn,
                None,
            )
            .map_err(|e| format!("Mic stream: {e}"))?,
        other => return Err(format!("Unsupported mic format {other}")),
    };
    stream.play().map_err(|e| format!("Mic start: {e}"))?;
    Ok(stream)
}
