//! Recording what the PC plays: either everything (loopback of the speakers),
//! or only the game, through Windows' per-process loopback (Windows 10 2004
//! and later), which leaves out Discord, music and the browser.
//!
//! The buffer is kept in step with the wall clock: loopback sends nothing
//! while nothing plays, so those stretches are filled with silence. Without
//! that, the audio of a clip would slide against its picture after every
//! quiet moment.

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use windows::core::{implement, Interface, GUID};
use windows::Win32::Foundation::{CloseHandle, WAIT_OBJECT_0};
use windows::Win32::Media::Audio::{
    eConsole, eRender, ActivateAudioInterfaceAsync, IActivateAudioInterfaceAsyncOperation,
    IActivateAudioInterfaceCompletionHandler, IActivateAudioInterfaceCompletionHandler_Impl, IAudioCaptureClient,
    IAudioClient, IMMDeviceEnumerator, MMDeviceEnumerator, AUDCLNT_SHAREMODE_SHARED,
    AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM, AUDCLNT_STREAMFLAGS_EVENTCALLBACK, AUDCLNT_STREAMFLAGS_LOOPBACK,
    AUDIOCLIENT_ACTIVATION_PARAMS, AUDIOCLIENT_ACTIVATION_PARAMS_0, AUDIOCLIENT_ACTIVATION_TYPE_PROCESS_LOOPBACK,
    AUDIOCLIENT_PROCESS_LOOPBACK_PARAMS, PROCESS_LOOPBACK_MODE_INCLUDE_TARGET_PROCESS_TREE,
    VIRTUAL_AUDIO_DEVICE_PROCESS_LOOPBACK, WAVEFORMATEX, WAVEFORMATEXTENSIBLE,
};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoTaskMemFree, IAgileObject, IAgileObject_Impl, CLSCTX_ALL,
    COINIT_MULTITHREADED,
};
use windows::Win32::System::Threading::{CreateEventW, WaitForSingleObject};

use super::audio::AudioBuffer;

const WAVE_FORMAT_PCM: u16 = 1;
const WAVE_FORMAT_IEEE_FLOAT: u16 = 3;
const WAVE_FORMAT_EXTENSIBLE: u16 = 0xFFFE;
const IEEE_FLOAT: GUID = GUID::from_u128(0x00000003_0000_0010_8000_00aa00389b71);
const SILENT: u32 = 0x2;
const RATE: u32 = 48_000;
/// A gap in the data longer than this is filled with silence.
const GAP_FILL: u64 = RATE as u64 / 20;

/// Who to record: `0` for everything the PC plays, or a game's process id.
pub type AudioTarget = Arc<AtomicU32>;

/// Records into `buffer` until `stop`, following `target` as it changes.
pub fn capture_loop(buffer: Arc<Mutex<AudioBuffer>>, stop: Arc<AtomicBool>, target: AudioTarget) -> Result<(), String> {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
    }
    {
        let mut buf = buffer.lock().map_err(|err| err.to_string())?;
        *buf = AudioBuffer::new(RATE, 2);
    }
    let mut timeline = Timeline::new();
    let mut process_failed: Option<u32> = None;
    while !stop.load(Ordering::Relaxed) {
        let wanted = target.load(Ordering::Relaxed);
        let pid = if Some(wanted) == process_failed { 0 } else { wanted };
        let opened = if pid == 0 { open_system() } else { open_process(pid) };
        let stream = match opened {
            Ok(stream) => {
                if pid != 0 {
                    eprintln!("audio: recording only the game (pid {pid})");
                } else if wanted == 0 {
                    eprintln!("audio: recording everything the PC plays");
                }
                stream
            }
            Err(err) if pid != 0 => {
                eprintln!("audio: game-only capture unavailable ({err}); recording everything");
                process_failed = Some(pid);
                continue;
            }
            Err(err) => {
                // No playback device (headset unplugged, say). Keep the
                // timeline going with silence and look again shortly.
                fill_silence(&buffer, &mut timeline);
                std::thread::sleep(Duration::from_secs(1));
                if timeline.reported_error != err {
                    eprintln!("system audio unavailable: {err}");
                    timeline.reported_error = err;
                }
                continue;
            }
        };
        if wanted != 0 && process_failed.is_some_and(|failed| failed != wanted) {
            process_failed = None;
        }
        let keep = || !stop.load(Ordering::Relaxed) && target.load(Ordering::Relaxed) == wanted;
        if let Err(err) = stream.run(&buffer, &mut timeline, &keep) {
            eprintln!("audio capture stopped ({err}); starting again");
            std::thread::sleep(Duration::from_millis(200));
        }
    }
    Ok(())
}

/// How much audio the buffer should hold by now, to fill gaps against.
struct Timeline {
    started: Instant,
    written: u64,
    reported_error: String,
}

impl Timeline {
    fn new() -> Self {
        Self {
            started: Instant::now(),
            written: 0,
            reported_error: String::new(),
        }
    }

    fn expected(&self) -> u64 {
        (self.started.elapsed().as_micros() as u64 * RATE as u64) / 1_000_000
    }

    /// Frames of silence needed before new data, so it lands at the right time.
    fn gap(&self, incoming: u64) -> u64 {
        let due = self.expected();
        let after = self.written + incoming;
        if after + GAP_FILL < due {
            due - after
        } else {
            0
        }
    }
}

fn fill_silence(buffer: &Arc<Mutex<AudioBuffer>>, timeline: &mut Timeline) {
    let gap = timeline.gap(0);
    if gap == 0 {
        return;
    }
    if let Ok(mut buf) = buffer.lock() {
        buf.push_i16(&vec![0i16; gap as usize * 2]);
    }
    timeline.written += gap;
}

struct Stream {
    client: IAudioClient,
    capture: IAudioCaptureClient,
    spec: Spec,
    event: Option<windows::Win32::Foundation::HANDLE>,
}

impl Drop for Stream {
    fn drop(&mut self) {
        unsafe {
            let _ = self.client.Stop();
            if let Some(event) = self.event.take() {
                let _ = CloseHandle(event);
            }
        }
    }
}

impl Stream {
    fn run(&self, buffer: &Arc<Mutex<AudioBuffer>>, timeline: &mut Timeline, keep: &dyn Fn() -> bool) -> Result<(), String> {
        unsafe { self.client.Start() }.map_err(|err| err.to_string())?;
        while keep() {
            match self.event {
                Some(event) => {
                    let _ = unsafe { WaitForSingleObject(event, 50) } == WAIT_OBJECT_0;
                }
                None => std::thread::sleep(Duration::from_millis(8)),
            }
            loop {
                let mut data = std::ptr::null_mut();
                let mut frames = 0u32;
                let mut flags = 0u32;
                let got = unsafe { self.capture.GetBuffer(&mut data, &mut frames, &mut flags, None, None) };
                if let Err(err) = got {
                    // AUDCLNT_S_BUFFER_EMPTY arrives as success with no frames;
                    // a real error (device gone) ends this stream.
                    return Err(err.to_string());
                }
                if frames == 0 {
                    break;
                }
                let silent = flags & SILENT != 0;
                let pcm = if silent || data.is_null() {
                    vec![0i16; frames as usize * 2]
                } else {
                    let bytes = frames as usize * self.spec.block_align;
                    let slice = unsafe { std::slice::from_raw_parts(data, bytes) };
                    to_stereo_48k(slice, frames, &self.spec)
                };
                let _ = unsafe { self.capture.ReleaseBuffer(frames) };
                let incoming = (pcm.len() / 2) as u64;
                let gap = timeline.gap(incoming);
                if let Ok(mut buf) = buffer.lock() {
                    if gap > 0 {
                        buf.push_i16(&vec![0i16; gap as usize * 2]);
                    }
                    buf.push_i16(&pcm);
                }
                timeline.written += gap + incoming;
            }
            fill_silence(buffer, timeline);
        }
        Ok(())
    }
}

/// Loopback of the default speakers: everything the PC plays.
fn open_system() -> Result<Stream, String> {
    unsafe {
        let enumerator: IMMDeviceEnumerator =
            CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).map_err(|err| err.to_string())?;
        let device = enumerator
            .GetDefaultAudioEndpoint(eRender, eConsole)
            .map_err(|err| format!("No playback device: {err}"))?;
        let client: IAudioClient = device.Activate(CLSCTX_ALL, None).map_err(|err| err.to_string())?;
        let format = client.GetMixFormat().map_err(|err| err.to_string())?;
        let spec = describe(&*format);
        let init = client.Initialize(AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_LOOPBACK, 0, 0, format, None);
        CoTaskMemFree(Some(format as *const _ as *const _));
        init.map_err(|err| format!("Loopback: {err}"))?;
        let capture: IAudioCaptureClient = client.GetService().map_err(|err| err.to_string())?;
        Ok(Stream {
            client,
            capture,
            spec,
            event: None,
        })
    }
}

#[implement(IActivateAudioInterfaceCompletionHandler, IAgileObject)]
struct Activated(std::sync::mpsc::Sender<()>);

impl IActivateAudioInterfaceCompletionHandler_Impl for Activated_Impl {
    fn ActivateCompleted(&self, _operation: Option<&IActivateAudioInterfaceAsyncOperation>) -> windows::core::Result<()> {
        let _ = self.0.send(());
        Ok(())
    }
}

impl IAgileObject_Impl for Activated_Impl {}

/// A PROPVARIANT holding a blob (VT_BLOB), laid out as Windows expects.
#[repr(C)]
struct BlobVariant {
    vt: u16,
    reserved: [u16; 3],
    size: u32,
    data: *const u8,
}

/// Loopback of one process and the processes it started: only the game.
fn open_process(pid: u32) -> Result<Stream, String> {
    let params = AUDIOCLIENT_ACTIVATION_PARAMS {
        ActivationType: AUDIOCLIENT_ACTIVATION_TYPE_PROCESS_LOOPBACK,
        Anonymous: AUDIOCLIENT_ACTIVATION_PARAMS_0 {
            ProcessLoopbackParams: AUDIOCLIENT_PROCESS_LOOPBACK_PARAMS {
                TargetProcessId: pid,
                ProcessLoopbackMode: PROCESS_LOOPBACK_MODE_INCLUDE_TARGET_PROCESS_TREE,
            },
        },
    };
    let blob = BlobVariant {
        vt: 65, // VT_BLOB
        reserved: [0; 3],
        size: std::mem::size_of::<AUDIOCLIENT_ACTIVATION_PARAMS>() as u32,
        data: &params as *const _ as *const u8,
    };
    let (sender, done) = std::sync::mpsc::channel();
    let handler: IActivateAudioInterfaceCompletionHandler = Activated(sender).into();
    unsafe {
        let operation = ActivateAudioInterfaceAsync(
            VIRTUAL_AUDIO_DEVICE_PROCESS_LOOPBACK,
            &IAudioClient::IID,
            Some(&blob as *const BlobVariant as *const windows::core::PROPVARIANT),
            &handler,
        )
        .map_err(|err| format!("activate: {err}"))?;
        done.recv_timeout(Duration::from_secs(5))
            .map_err(|_| "activation timed out".to_string())?;
        let mut result = windows::core::HRESULT(0);
        let mut unknown = None;
        operation
            .GetActivateResult(&mut result, &mut unknown)
            .map_err(|err| err.to_string())?;
        result.ok().map_err(|err| format!("activate: {err}"))?;
        let client: IAudioClient = unknown.ok_or("no audio client")?.cast().map_err(|err| err.to_string())?;
        // Process loopback has no mix format of its own; ask for 48 kHz
        // 16-bit stereo and let Windows convert.
        let format = WAVEFORMATEX {
            wFormatTag: WAVE_FORMAT_PCM,
            nChannels: 2,
            nSamplesPerSec: RATE,
            nAvgBytesPerSec: RATE * 4,
            nBlockAlign: 4,
            wBitsPerSample: 16,
            cbSize: 0,
        };
        client
            .Initialize(
                AUDCLNT_SHAREMODE_SHARED,
                AUDCLNT_STREAMFLAGS_LOOPBACK | AUDCLNT_STREAMFLAGS_EVENTCALLBACK | AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM,
                200_000,
                0,
                &format,
                None,
            )
            .map_err(|err| format!("initialize: {err}"))?;
        let event = CreateEventW(None, false, false, None).map_err(|err| err.to_string())?;
        if let Err(err) = client.SetEventHandle(event) {
            let _ = CloseHandle(event);
            return Err(err.to_string());
        }
        let capture: IAudioCaptureClient = client.GetService().map_err(|err| err.to_string())?;
        Ok(Stream {
            client,
            capture,
            spec: Spec {
                rate: RATE,
                channels: 2,
                bits: 16,
                float: false,
                block_align: 4,
            },
            event: Some(event),
        })
    }
}

struct Spec {
    rate: u32,
    channels: u16,
    bits: u16,
    float: bool,
    block_align: usize,
}

unsafe fn describe(format: &WAVEFORMATEX) -> Spec {
    let mut float = format.wFormatTag == WAVE_FORMAT_IEEE_FLOAT;
    if format.wFormatTag == WAVE_FORMAT_EXTENSIBLE {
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
    if spec.rate == RATE && spec.channels == 2 {
        return native;
    }
    super::audio::resample(&native, spec.rate, spec.channels, RATE, 2)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quiet_stretches_become_silence() {
        let mut timeline = Timeline::new();
        timeline.started -= Duration::from_secs(1);
        // A second has passed and nothing arrived: almost all of it is a gap.
        let gap = timeline.gap(480);
        assert!(gap >= RATE as u64 - 480 - 100 && gap <= RATE as u64, "gap {gap}");
        // Data that keeps up with the clock needs no filling.
        timeline.written = timeline.expected();
        assert_eq!(timeline.gap(480), 0);
    }

    /// Records one process's sound for three seconds and prints how loud it
    /// was: `AFTERPIECE_TEST_PID=1234 cargo test game_audio_level -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn game_audio_level() {
        let pid: u32 = std::env::var("AFTERPIECE_TEST_PID").expect("AFTERPIECE_TEST_PID").parse().unwrap();
        let buffer = Arc::new(Mutex::new(AudioBuffer::new(RATE, 2)));
        let stop = Arc::new(AtomicBool::new(false));
        let target: AudioTarget = Arc::new(AtomicU32::new(pid));
        let (b, s, t) = (Arc::clone(&buffer), Arc::clone(&stop), Arc::clone(&target));
        let worker = std::thread::spawn(move || capture_loop(b, s, t));
        std::thread::sleep(Duration::from_secs(3));
        stop.store(true, Ordering::Relaxed);
        worker.join().unwrap().unwrap();
        let pcm = buffer.lock().unwrap().snapshot_last(3);
        let peak = pcm.iter().map(|s| s.unsigned_abs()).max().unwrap_or(0);
        eprintln!("{} samples ({:.2}s), peak {peak}", pcm.len(), pcm.len() as f64 / 2.0 / RATE as f64);
        assert!(pcm.len() as u32 >= RATE * 2 * 5 / 2, "timeline should hold about 3s");
    }

    /// Records this machine's speakers for a moment through each route.
    /// Game-only capture of this test process gets silence, which is right.
    #[test]
    fn both_routes_open() {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        }
        let process = open_process(std::process::id());
        assert!(process.is_ok(), "per-process loopback: {:?}", process.err());
        // The system route needs a playback device, which a CI machine may lack.
        if let Err(err) = open_system() {
            eprintln!("no playback device here: {err}");
        }
    }
}
