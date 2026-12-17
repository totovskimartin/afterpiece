use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use windows::core::GUID;
use windows::Win32::Media::Audio::{
    eConsole, eRender, IAudioCaptureClient, IAudioClient, IMMDeviceEnumerator, MMDeviceEnumerator,
    AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_LOOPBACK, WAVEFORMATEX, WAVEFORMATEXTENSIBLE,
};
use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CoTaskMemFree, CLSCTX_ALL, COINIT_MULTITHREADED};

const WAVE_FORMAT_IEEE_FLOAT: u16 = 3;
const WAVE_FORMAT_EXTENSIBLE: u16 = 0xFFFE;
const IEEE_FLOAT: GUID = GUID::from_u128(0x00000003_0000_0010_8000_00aa00389b71);

use super::audio::AudioBuffer;

const SILENT: u32 = 0x2;

pub fn capture_loop(buffer: Arc<Mutex<AudioBuffer>>, stop: Arc<AtomicBool>) -> Result<(), String> {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let enumerator: IMMDeviceEnumerator =
            CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).map_err(|err| err.to_string())?;
        let device = enumerator
            .GetDefaultAudioEndpoint(eRender, eConsole)
            .map_err(|err| format!("No playback device: {err}"))?;
        let client: IAudioClient = device.Activate(CLSCTX_ALL, None).map_err(|err| err.to_string())?;
        let format = client.GetMixFormat().map_err(|err| err.to_string())?;
        let spec = describe(&*format);
        client
            .Initialize(AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_LOOPBACK, 0, 0, format, None)
            .map_err(|err| format!("Loopback: {err}"))?;
        CoTaskMemFree(Some(format as *const _ as *const _));
        let capture: IAudioCaptureClient = client.GetService().map_err(|err| err.to_string())?;
        client.Start().map_err(|err| err.to_string())?;
        {
            let mut buf = buffer.lock().map_err(|err| err.to_string())?;
            *buf = AudioBuffer::new(48_000, 2);
        }
        while !stop.load(Ordering::Relaxed) {
            let mut data = std::ptr::null_mut();
            let mut frames = 0u32;
            let mut flags = 0u32;
            if capture
                .GetBuffer(&mut data, &mut frames, &mut flags, None, None)
                .is_err()
                || frames == 0
            {
                thread::sleep(Duration::from_millis(8));
                continue;
            }
            let silent = flags & SILENT != 0;
            let pcm = if silent || data.is_null() {
                vec![0i16; frames as usize * 2]
            } else {
                let bytes = frames as usize * spec.block_align;
                let slice = std::slice::from_raw_parts(data, bytes);
                to_stereo_48k(slice, frames, &spec)
            };
            let _ = capture.ReleaseBuffer(frames);
            if let Ok(mut buf) = buffer.lock() {
                buf.push_i16(&pcm);
            }
        }
        let _ = client.Stop();
    }
    Ok(())
}

struct Spec {
    rate: u32,
    channels: u16,
    bits: u16,
    float: bool,
    block_align: usize,
}

unsafe fn describe(format: &WAVEFORMATEX) -> Spec {
    let mut float = format.wFormatTag == WAVE_FORMAT_IEEE_FLOAT as u16;
    if format.wFormatTag == WAVE_FORMAT_EXTENSIBLE as u16 {
        let extra = &*(format as *const WAVEFORMATEX as *const WAVEFORMATEXTENSIBLE);
        float = std::ptr::read_unaligned(std::ptr::addr_of!((*extra).SubFormat)) == IEEE_FLOAT;
    }
    Spec {
        rate: format.nSamplesPerSec.max(1),
        channels: format.nChannels.max(1),
        bits: format.wBitsPerSample,
        float,
        block_align: format.nBlockAlign.max(1) as usize,
    }
}

fn to_stereo_48k(bytes: &[u8], frames: u32, spec: &Spec) -> Vec<i16> {
    let channels = spec.channels as usize;
    let mut native = Vec::with_capacity(frames as usize * channels);
    for frame in 0..frames as usize {
        let at = frame * spec.block_align;
        for channel in 0..channels {
            let sample = if spec.float && spec.bits == 32 {
                let off = at + channel * 4;
                let Some(raw) = bytes.get(off..off + 4) else { break };
                let value = f32::from_le_bytes([raw[0], raw[1], raw[2], raw[3]]);
                (value.clamp(-1.0, 1.0) * i16::MAX as f32) as i16
            } else if spec.bits == 16 {
                let off = at + channel * 2;
                let Some(raw) = bytes.get(off..off + 2) else { break };
                i16::from_le_bytes([raw[0], raw[1]])
            } else {
                0
            };
            native.push(sample);
        }
    }
    super::audio::resample(&native, spec.rate, spec.channels, 48_000, 2)
}
