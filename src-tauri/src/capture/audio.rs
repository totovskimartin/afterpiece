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
    /// When the newest sample arrived, on the app clock (ms), so a clip can
    /// take exactly the sound that belongs under its pictures.
    end_ms: Option<u64>,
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
            end_ms: None,
        }
    }

    pub fn push_i16(&mut self, data: &[i16]) {
        self.push_i16_at(data, super::video::clock::now_ms());
    }

    /// Adds samples whose last one was heard at `end_ms` on the app clock.
    pub fn push_i16_at(&mut self, data: &[i16], end_ms: u64) {
        self.end_ms = Some(end_ms);
        self.samples.extend(data.iter().copied());
        while self.samples.len() > self.max_samples {
            self.samples.pop_front();
        }
    }

    #[cfg(test)]
    pub fn snapshot_last(&self, seconds: u32) -> Vec<i16> {
        let want = self.sample_rate as usize * self.channels as usize * seconds.max(1) as usize;
        let skip = self.samples.len().saturating_sub(want);
        self.samples.iter().skip(skip).copied().collect()
    }

    /// The sound from `start_ms` (app clock) to the newest sample. When the
    /// buffer doesn't reach back that far, the missing start is silence, so
    /// the sound still begins at `start_ms`.
    pub fn since(&self, start_ms: u64) -> Vec<i16> {
        let Some(end_ms) = self.end_ms else {
            return Vec::new();
        };
        let channels = self.channels as usize;
        let frames = (end_ms.saturating_sub(start_ms) * self.sample_rate as u64 / 1000) as usize;
        let want = frames * channels;
        let have = self.samples.len() - self.samples.len() % channels;
        let mut out = vec![0i16; want.saturating_sub(have)];
        let skip = self.samples.len().saturating_sub(want);
        out.extend(self.samples.iter().skip(skip).copied());
        out
    }
}

/// A buffer's sound from `start_ms` (app clock) on, as 48 kHz stereo.
pub fn since_48k(buffer: &AudioBuffer, start_ms: u64) -> Vec<i16> {
    resample(
        &buffer.since(start_ms),
        buffer.sample_rate,
        buffer.channels,
        48_000,
        2,
    )
}

/// Mix two 48 kHz stereo tracks that start at the same moment.
pub fn mix(system_pcm: Vec<i16>, mic_pcm: Vec<i16>) -> Vec<i16> {
    if system_pcm.is_empty() {
        return mic_pcm;
    }
    if mic_pcm.is_empty() {
        return system_pcm;
    }
    let mut mixed = system_pcm;
    for (at, sample) in mic_pcm.iter().copied().enumerate() {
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

#[cfg(test)]
mod tests {
    use super::*;

    /// One second of 48 kHz stereo where every sample holds its own
    /// millisecond, heard from 10 000 ms to 11 000 ms on the app clock.
    fn marked_second() -> AudioBuffer {
        let mut buffer = AudioBuffer::new(48_000, 2);
        let pcm: Vec<i16> = (0..48_000).flat_map(|frame| {
            let ms = (frame / 48) as i16;
            [ms, ms]
        })
        .collect();
        buffer.push_i16_at(&pcm, 11_000);
        buffer
    }

    #[test]
    fn sound_starts_at_the_first_picture() {
        let buffer = marked_second();
        // A clip whose first picture was drawn at 10 460 ms gets sound from
        // 10 460 ms on, whatever its length in whole seconds.
        let pcm = buffer.since(10_460);
        assert_eq!(pcm.len(), 540 * 48 * 2);
        assert_eq!(pcm[0], 460);
        assert_eq!(*pcm.last().unwrap(), 999);
    }

    #[test]
    fn missing_sound_is_silence_before_it() {
        let buffer = marked_second();
        // The buffer starts at 10 000 ms; a clip from 9 750 ms gets a quarter
        // second of silence first, so later sound still lines up.
        let pcm = buffer.since(9_750);
        assert_eq!(pcm.len(), 1_250 * 48 * 2);
        assert!(pcm[..250 * 48 * 2].iter().all(|&s| s == 0));
        assert_eq!(pcm[250 * 48 * 2 + 2 * 48 * 100], 100);
    }

    #[test]
    fn microphone_mixes_from_the_start() {
        let mixed = mix(vec![100; 8], vec![1; 4]);
        assert_eq!(mixed, vec![101, 101, 101, 101, 100, 100, 100, 100]);
    }
}
