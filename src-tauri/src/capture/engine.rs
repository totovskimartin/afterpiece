use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{bail, Context, Result};
use chrono::Local;
use tauri::{AppHandle, Emitter};

use crate::detect;
use crate::icon::{color_hex, identicon_png, jpeg_to_base64, official_icon_png, png_to_base64};
use crate::models::{AppStatus, CaptureSource, ClipSaved, GameInfo, Recording, Settings};
use crate::recordings;
use crate::settings::{self, sanitize_filename};

use super::audio::{self, AudioBuffer};
use super::avi::{self, AudioTrack};
use super::buffer::ReplayBuffer;
use super::encoder;
use super::frame::EncodedFrame;
use super::source::{self, FrameSource};

const MAX_RECORD_FRAMES: usize = 60 * 60 * 30;
const MAX_RECORD_BYTES: usize = 1_600_000_000;
const MAX_RECORD_SECS: u32 = 30 * 60;
/// The capture loop runs every frame; this long without a pass means it is stuck.
const LOOP_STALL: Duration = Duration::from_secs(3);
/// This long stuck, the capture loop is replaced by a new one.
const LOOP_RESTART: Duration = Duration::from_secs(6);
/// A game draws all the time; this long without a frame from it means the
/// buffer only holds old footage.
const GAME_FRAME_GAP: Duration = Duration::from_secs(3);

pub struct Engine {
    pub buffer: Mutex<ReplayBuffer>,
    pub audio: Arc<Mutex<AudioBuffer>>,
    pub system_audio: Arc<Mutex<AudioBuffer>>,
    pub settings: Mutex<Settings>,
    pub status: Mutex<AppStatus>,
    stop: Arc<AtomicBool>,
    mic_wanted: AtomicBool,
    mic_running: AtomicBool,
    saving: AtomicBool,
    recording: AtomicBool,
    target: Mutex<Option<CaptureSource>>,
    session: Mutex<Vec<Arc<EncodedFrame>>>,
    session_started: Mutex<Option<Instant>>,
    loop_tick: Mutex<Instant>,
    loop_generation: std::sync::atomic::AtomicU64,
    last_frame_at: Mutex<Option<Instant>>,
    /// The game whose sound is recorded (its process id), or 0 for
    /// everything the PC plays.
    #[cfg(windows)]
    audio_target: super::wasapi::AudioTarget,
}

struct SaveGuard<'a>(&'a AtomicBool);

impl Drop for SaveGuard<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::SeqCst);
    }
}

impl Engine {
    pub fn new(settings: Settings) -> Arc<Self> {
        let platform = if cfg!(windows) {
            "windows"
        } else if cfg!(target_os = "macos") {
            "macos"
        } else {
            "linux"
        };
        let status = AppStatus {
            platform: platform.into(),
            capture_backend: if cfg!(windows) {
                "dxgi".into()
            } else {
                "synthetic".into()
            },
            wgc_available: detect::wgc_available(),
            buffer_seconds: 0.0,
            buffer_max_seconds: 120.0,
            fps_actual: 0.0,
            capturing: false,
            microphone_active: false,
            last_error: None,
            game: None,
            hotkeys: settings.hotkeys.clone(),
            recording: false,
            recording_secs: 0,
            capture_target: None,
        };
        Arc::new(Self {
            buffer: Mutex::new(ReplayBuffer::default()),
            audio: Arc::new(Mutex::new(AudioBuffer::new(44100, 1))),
            system_audio: Arc::new(Mutex::new(AudioBuffer::new(48_000, 2))),
            settings: Mutex::new(settings),
            status: Mutex::new(status),
            stop: Arc::new(AtomicBool::new(false)),
            mic_wanted: AtomicBool::new(false),
            mic_running: AtomicBool::new(false),
            saving: AtomicBool::new(false),
            recording: AtomicBool::new(false),
            target: Mutex::new(None),
            session: Mutex::new(Vec::new()),
            session_started: Mutex::new(None),
            loop_tick: Mutex::new(Instant::now()),
            loop_generation: std::sync::atomic::AtomicU64::new(0),
            last_frame_at: Mutex::new(None),
            #[cfg(windows)]
            audio_target: Arc::new(std::sync::atomic::AtomicU32::new(0)),
        })
    }

    pub fn report_error(&self, msg: String) {
        set_error(self, msg);
    }

    /// Refuse to save footage that is known to be old, instead of quietly
    /// writing the last frames from before capture stopped.
    fn check_fresh(&self) -> Result<()> {
        let stalled = self
            .loop_tick
            .lock()
            .map(|tick| tick.elapsed() > LOOP_STALL)
            .unwrap_or(false);
        if stalled {
            let step = super::phase::current().map(|(step, _)| step).unwrap_or("unknown");
            bail!("Capture stopped responding (in {step}), so nothing new was saved. Restart Afterpiece and try again.");
        }
        let idle = self
            .last_frame_at
            .lock()
            .ok()
            .and_then(|at| *at)
            .map(|at| at.elapsed());
        let game = self.snapshot_status().game;
        if let (Some(idle), Some(game)) = (idle, game.as_ref()) {
            if game.is_game && idle > GAME_FRAME_GAP {
                bail!(
                    "No new frames from {} in the last {} seconds, so nothing was saved. If the game is minimized, switch back to it and try again.",
                    game.name,
                    idle.as_secs()
                );
            }
        }
        Ok(())
    }

    pub fn snapshot_status(&self) -> AppStatus {
        let mut status = self
            .status
            .lock()
            .map(|s| s.clone())
            .unwrap_or_else(|e| e.into_inner().clone());
        if status.recording {
            status.recording_secs = self.recording_secs();
        }
        status
    }

    pub fn snapshot_settings(&self) -> Settings {
        self.settings
            .lock()
            .map(|s| s.clone())
            .unwrap_or_else(|e| e.into_inner().clone())
    }

    pub fn update_settings(self: &Arc<Self>, next: Settings) -> Result<Settings> {
        settings::save(&next)?;
        {
            let mut cur = self.settings.lock().expect("settings");
            *cur = next.clone();
        }
        if let Ok(mut st) = self.status.lock() {
            st.hotkeys = next.hotkeys.clone();
        }
        self.sync_microphone();
        Ok(next)
    }

    pub fn sync_microphone(self: &Arc<Self>) {
        let enabled = self.snapshot_settings().microphone;
        self.mic_wanted.store(enabled, Ordering::SeqCst);
        if !enabled {
            if let Ok(mut st) = self.status.lock() {
                st.microphone_active = false;
            }
            return;
        }
        if self.mic_running.swap(true, Ordering::SeqCst) {
            return;
        }
        let engine = Arc::clone(self);
        thread::Builder::new()
            .name("mic-capture".into())
            .spawn(move || {
                match audio::start_microphone(Arc::clone(&engine.audio)) {
                    Ok(stream) => {
                        if let Ok(mut st) = engine.status.lock() {
                            st.microphone_active = true;
                            if st.last_error.as_deref() == Some("No microphone found") {
                                st.last_error = None;
                            }
                        }
                        while engine.mic_wanted.load(Ordering::SeqCst)
                            && !engine.stop.load(Ordering::Relaxed)
                        {
                            thread::sleep(Duration::from_millis(80));
                        }
                        drop(stream);
                    }
                    Err(err) => {
                        if let Ok(mut st) = engine.status.lock() {
                            st.microphone_active = false;
                            st.last_error = Some(err);
                        }
                    }
                }
                if let Ok(mut st) = engine.status.lock() {
                    st.microphone_active = false;
                }
                engine.mic_running.store(false, Ordering::SeqCst);
            })
            .expect("spawn mic thread");
    }

    pub fn save_clip(&self, seconds: u32, via: &str) -> Result<Recording> {
        if self.saving.swap(true, Ordering::SeqCst) {
            bail!("Already saving a clip");
        }
        let _guard = SaveGuard(&self.saving);
        let seconds = match seconds {
            30 => 30,
            60 => 60,
            120 => 120,
            _ => 15,
        };
        self.check_fresh()?;
        let frames = {
            let buf = self.buffer.lock().expect("buffer");
            buf.snapshot_last(seconds)
        };
        if frames.is_empty() {
            bail!("Replay buffer is empty");
        }
        let _ = via;
        self.persist(&frames, self.recording.load(Ordering::SeqCst))
    }

    pub fn snapshot_target(&self) -> Option<CaptureSource> {
        self.target
            .lock()
            .map(|t| t.clone())
            .unwrap_or_else(|e| e.into_inner().clone())
    }

    pub fn set_capture_target(&self, source: CaptureSource) -> Result<()> {
        if source.kind != "desktop" && source.kind != "window" {
            bail!("Choose a desktop or a window");
        }
        if source.kind == "window" && source.hwnd == 0 {
            bail!("That window is no longer available");
        }
        if self.recording.load(Ordering::SeqCst) {
            bail!("Stop the recording before switching sources");
        }
        if let Ok(mut target) = self.target.lock() {
            *target = Some(source.clone());
        }
        if let Ok(mut status) = self.status.lock() {
            status.capture_target = Some(source);
        }
        Ok(())
    }

    pub fn start_recording(&self) -> Result<()> {
        if self.snapshot_target().is_none() {
            bail!("Choose a desktop or a window");
        }
        if self.recording.load(Ordering::SeqCst) {
            return Ok(());
        }
        {
            let mut session = self.session.lock().expect("session");
            session.clear();
            self.recording.store(true, Ordering::SeqCst);
        }
        if let Ok(mut started) = self.session_started.lock() {
            *started = Some(Instant::now());
        }
        self.publish_recording();
        Ok(())
    }

    pub fn stop_recording(&self) -> Result<Recording> {
        if self.saving.swap(true, Ordering::SeqCst) {
            bail!("Already saving a clip");
        }
        let _guard = SaveGuard(&self.saving);
        let frames = {
            let mut session = self.session.lock().expect("session");
            self.recording.store(false, Ordering::SeqCst);
            std::mem::take(&mut *session)
        };
        if let Ok(mut started) = self.session_started.lock() {
            *started = None;
        }
        if frames.is_empty() {
            self.publish_recording();
            bail!("Nothing was captured yet");
        }
        match self.persist(&frames, true) {
            Ok(recording) => {
                self.publish_recording();
                Ok(recording)
            }
            Err(err) => {
                if let Ok(mut session) = self.session.lock() {
                    if session.is_empty() {
                        *session = frames;
                        self.recording.store(true, Ordering::SeqCst);
                    }
                }
                if self.recording.load(Ordering::SeqCst) {
                    if let Ok(mut started) = self.session_started.lock() {
                        if started.is_none() {
                            *started = Some(Instant::now());
                        }
                    }
                }
                self.publish_recording();
                Err(err)
            }
        }
    }

    fn recording_secs(&self) -> u32 {
        self.session_started
            .lock()
            .ok()
            .and_then(|started| *started)
            .map(|start| start.elapsed().as_secs() as u32)
            .unwrap_or(0)
    }

    fn publish_recording(&self) {
        let recording = self.recording.load(Ordering::SeqCst);
        let secs = if recording { self.recording_secs() } else { 0 };
        let target = self.snapshot_target();
        if let Ok(mut status) = self.status.lock() {
            status.recording = recording;
            status.recording_secs = secs;
            status.capture_target = target;
        }
    }

    fn persist(&self, frames: &[Arc<EncodedFrame>], prefer_target: bool) -> Result<Recording> {
        let settings = self.snapshot_settings();
        let actual_ms = frames
            .last()
            .unwrap()
            .pts_ms
            .saturating_sub(frames.first().unwrap().pts_ms);
        let actual_secs = ((actual_ms + 500) / 1000).max(1) as u32;
        let mic_on = settings.microphone;
        // The sound starts where the first picture was drawn, to the
        // millisecond, so both tracks begin together in the file.
        let start_ms = frames.first().unwrap().pts_ms;
        let (game_pcm, mic_pcm) = {
            let system = self.system_audio.lock().expect("system audio");
            let mic = self.audio.lock().expect("audio");
            let mic_pcm = if mic_on { audio::since_48k(&mic, start_ms) } else { Vec::new() };
            (audio::since_48k(&system, start_ms), mic_pcm)
        };
        // Game and microphone on tracks of their own as well, for editing.
        let separate = settings.separate_audio_tracks && mic_on && !mic_pcm.is_empty();
        let extra_tracks = if separate {
            vec![("Game audio", game_pcm.clone()), ("Microphone", mic_pcm.clone())]
        } else {
            Vec::new()
        };
        let mixed = audio::mix(game_pcm, mic_pcm);
        let audio_track = if mixed.is_empty() {
            None
        } else {
            Some(AudioTrack {
                sample_rate: 48_000,
                channels: 2,
                pcm_i16: mixed,
            })
        };

        let game = self.clip_subject(prefer_target);
        let game_name = game
            .as_ref()
            .map(|g| g.name.clone())
            .unwrap_or_else(|| "Desktop".into());
        let process = game
            .as_ref()
            .map(|g| g.process.clone())
            .unwrap_or_else(|| "unknown".into());
        let color = game
            .as_ref()
            .map(|g| g.color.clone())
            .unwrap_or_else(|| color_hex(&game_name));
        let icon = game
            .as_ref()
            .and_then(|g| g.icon_png_base64.clone())
            .or_else(|| official_icon_png(&game_name, &process).map(|p| png_to_base64(&p)))
            .or_else(|| Some(png_to_base64(&identicon_png(&game_name))));
        let steam_app_id = game.as_ref().and_then(|g| g.steam_app_id);

        let folder = PathBuf::from(&settings.save_folder);
        settings::ensure_save_folder(&folder)?;
        let stamp = Local::now();
        let created_at = stamp.to_rfc3339();
        let stem = format!(
            "{}_{}_{}s",
            stamp.format("%Y-%m-%d_%H-%M-%S"),
            sanitize_filename(&game_name),
            actual_secs
        );
        let h264 = frames.iter().any(|frame| !frame.h264.is_empty());
        let fps = if actual_ms > 0 {
            ((frames.len() as u64 * 1000) / actual_ms.max(1)).clamp(1, 240) as u32
        } else {
            settings.fps_clamped()
        };
        let path = folder.join(format!(
            "{stem}.{}",
            if h264 { "mp4" } else { "avi" }
        ));
        let aac: Vec<super::mp4::AacTrack> = if h264 {
            #[cfg(windows)]
            {
                let main_label = if mic_on { "Game and microphone" } else { "Game audio" };
                let encode = |label: &str, pcm: &[i16]| match super::aac::encode(pcm, 48_000, 2) {
                    Ok(packets) if !packets.is_empty() => Some(super::mp4::AacTrack {
                        sample_rate: 48_000,
                        channels: 2,
                        packets,
                        label: label.into(),
                    }),
                    Ok(_) => None,
                    Err(err) => {
                        eprintln!("aac unavailable: {err:#}");
                        None
                    }
                };
                let mut tracks = Vec::new();
                if let Some(main) = audio_track.as_ref().and_then(|track| encode(main_label, &track.pcm_i16)) {
                    tracks.push(main);
                    tracks.extend(extra_tracks.iter().filter_map(|(label, pcm)| encode(label, pcm)));
                }
                tracks
            }
            #[cfg(not(windows))]
            {
                let _ = &extra_tracks;
                Vec::new()
            }
        } else {
            Vec::new()
        };
        let bytes = if h264 {
            super::mp4::write_h264_mp4(&path, frames, &aac)?
        } else {
            avi::write_mjpeg_avi(&path, frames, settings.fps_clamped(), audio_track.as_ref())?
        };
        let width = frames[0].width;
        let height = frames[0].height;
        let still = super::thumb::first_frame_thumbnail(&path).ok().or_else(|| {
            frames.iter().find(|frame| !frame.jpeg.is_empty()).and_then(|frame| {
                encoder::thumbnail_jpeg(&frame.jpeg, super::thumb::THUMB_W, super::thumb::THUMB_H).ok()
            })
        });
        let (thumbnail_path, thumbnail_jpeg_base64) = match still {
                Some(jpeg) => {
                    let encoded = jpeg_to_base64(&jpeg);
                    match recordings::store_thumbnail(&path, &jpeg) {
                        Ok(thumb_path) => (Some(thumb_path.to_string_lossy().into_owned()), Some(encoded)),
                        Err(_) => (None, Some(encoded)),
                    }
                }
                None => (None, None),
            };
        let recording = Recording {
            id: stem.clone(),
            path: path.to_string_lossy().into_owned(),
            game: game_name,
            process,
            duration_secs: actual_secs,
            created_at: created_at.clone(),
            resolution: format!("{width}x{height}"),
            fps,
            quality: settings.quality.clone(),
            microphone: mic_on,
            color,
            icon_png_base64: icon,
            bytes,
            thumbnail_path,
            thumbnail_jpeg_base64: thumbnail_jpeg_base64.clone(),
            thumbnail_frame: thumbnail_jpeg_base64.as_ref().map(|_| 0),
            steam_app_id,
        };
        recordings::write_sidecar(&recording)?;
        Ok(recording)
    }

    fn clip_subject(&self, prefer_target: bool) -> Option<GameInfo> {
        if prefer_target {
            if let Some(source) = self.snapshot_target() {
                return Some(target_to_game(&source));
            }
        }
        self.snapshot_status().game
    }
}

pub fn spawn(app: AppHandle, engine: Arc<Engine>) {
    engine.sync_microphone();
    #[cfg(windows)]
    {
        let buffer = Arc::clone(&engine.system_audio);
        let stop = Arc::clone(&engine.stop);
        let target = Arc::clone(&engine.audio_target);
        thread::Builder::new()
            .name("system-audio".into())
            .spawn(move || {
                if let Err(err) = super::wasapi::capture_loop(buffer, stop, target) {
                    eprintln!("system audio unavailable: {err}");
                }
            })
            .expect("spawn system audio");
    }
    let watched = Arc::clone(&engine);
    let watch_app = app.clone();
    start_loop(app, engine);
    // Reports a stalled capture loop, and replaces it when it stays stuck.
    let _ = thread::Builder::new()
        .name("capture-watchdog".into())
        .spawn(move || {
            let mut reported = false;
            while !watched.stop.load(Ordering::Relaxed) {
                thread::sleep(Duration::from_secs(1));
                let stuck_for = watched
                    .loop_tick
                    .lock()
                    .map(|tick| tick.elapsed())
                    .unwrap_or(Duration::ZERO);
                let stalled = stuck_for > LOOP_STALL;
                if stalled && !reported {
                    let (step, held) = super::phase::current().unwrap_or(("unknown", Duration::ZERO));
                    eprintln!("capture stalled in \"{step}\" for {:.1}s", held.as_secs_f32());
                    reported = true;
                } else if !stalled && reported {
                    eprintln!("capture running again");
                    reported = false;
                }
                // A call into the graphics driver that never returns cannot be
                // interrupted. Leave that thread behind and capture on a new
                // one with a fresh device; the old one exits if it ever wakes.
                if stuck_for > LOOP_RESTART {
                    eprintln!("capture stuck for {}s; starting it again", stuck_for.as_secs());
                    if let Ok(mut tick) = watched.loop_tick.lock() {
                        *tick = Instant::now();
                    }
                    start_loop(watch_app.clone(), Arc::clone(&watched));
                }
            }
        });
}

/// Starts a capture loop that replaces any loop started before it.
fn start_loop(app: AppHandle, engine: Arc<Engine>) {
    let generation = engine.loop_generation.fetch_add(1, Ordering::SeqCst) + 1;
    thread::Builder::new()
        .name("replay-buffer".into())
        .spawn(move || run_loop(app, engine, generation))
        .expect("spawn capture loop");
}

fn run_loop(app: AppHandle, engine: Arc<Engine>, generation: u64) {
    let current = |engine: &Engine| engine.loop_generation.load(Ordering::SeqCst) == generation;
    let mut source: Box<dyn FrameSource> = source::create_source();
    {
        if let Ok(mut st) = engine.status.lock() {
            st.capture_backend = source.backend_name().into();
            st.capturing = true;
        }
    }
    let mut sticky: Option<GameInfo> = None;
    let mut last_detect = Instant::now() - Duration::from_secs(1);
    let mut last_source_retry = Instant::now();
    let mut fps_window = Instant::now();
    let mut fps_count = 0u32;
    let mut clock = super::pace::FrameClock::new();

    while !engine.stop.load(Ordering::Relaxed) && current(&engine) {
        let settings = engine.snapshot_settings();
        let fps = settings.fps_clamped();
        let frame_dt = Duration::from_nanos(1_000_000_000 / fps as u64);
        let tick = Instant::now();
        if let Ok(mut at) = engine.loop_tick.lock() {
            *at = tick;
        }

        // Synthetic frames are a stand-in for when the GPU could not be
        // reached. On Windows keep trying for real capture rather than
        // filling clips with the test pattern.
        if cfg!(windows)
            && source.backend_name() == "synthetic"
            && last_source_retry.elapsed() >= Duration::from_secs(5)
        {
            last_source_retry = Instant::now();
            let fresh = source::create_source();
            if fresh.backend_name() != "synthetic" {
                source = fresh;
                if let Ok(mut buf) = engine.buffer.lock() {
                    *buf = ReplayBuffer::default();
                }
                if let Ok(mut st) = engine.status.lock() {
                    st.capture_backend = source.backend_name().into();
                }
            }
        }

        if last_detect.elapsed() >= Duration::from_millis(500) {
            last_detect = Instant::now();
            super::phase::set("game detection");
            sticky = refresh_target(sticky, detect::detect_foreground_game());
            // Game sound only: follow the locked game. No game, or the
            // setting off: everything the PC plays.
            #[cfg(windows)]
            {
                let pid = sticky
                    .as_ref()
                    .filter(|game| game.is_game && settings.game_audio_only())
                    .map(|game| game.pid)
                    .unwrap_or(0);
                engine.audio_target.store(pid, Ordering::Relaxed);
            }
            let recording = engine.recording.load(Ordering::Relaxed);
            let secs = if recording { engine.recording_secs() } else { 0 };
            let target = engine.snapshot_target();
            if let Ok(mut st) = engine.status.lock() {
                st.game = sticky.clone();
                st.recording = recording;
                st.recording_secs = secs;
                st.capture_target = target;
            }
        }

        let recording_now = engine.recording.load(Ordering::Relaxed);
        let manual = if recording_now {
            engine.snapshot_target().map(|source| target_to_game(&source))
        } else {
            None
        };
        let grab_target = manual.as_ref().or(sticky.as_ref());

        let pts = super::video::clock::now_ms();
        let options = settings.video_options();
        // Frames are due on a fixed 1/fps schedule. Until the next one is
        // due, keep collecting what the game draws, so its newest picture is
        // ready the moment the slot opens.
        let wait = clock.until_due();
        if !wait.is_zero() {
            source.idle();
            thread::sleep(wait.min(super::pace::IDLE_STEP));
            continue;
        }

        let mut produced = false;
        super::phase::set("grab");
        match source.grab_compressed(grab_target, &options, pts) {
            // A loop that was replaced while stuck must not add old frames.
            Ok(Some(_)) if !current(&engine) => break,
            Ok(Some(encoded)) => {
                produced = true;
                super::phase::set("store frame");
                if let Ok(mut at) = engine.last_frame_at.lock() {
                    *at = Some(Instant::now());
                }
                match Ok::<_, anyhow::Error>(encoded) {
                    Ok(encoded) => {
                        if recording_now {
                            if let Ok(mut session) = engine.session.lock() {
                                let used: usize = session.iter().map(|frame| frame.h264.len().max(frame.jpeg.len())).sum();
                                if engine.recording.load(Ordering::SeqCst)
                                    && session.len() < MAX_RECORD_FRAMES
                                    && used < MAX_RECORD_BYTES
                                {
                                    session.push(Arc::new(encoded));
                                }
                            }
                            if let Ok(mut st) = engine.status.lock() {
                                st.last_error = None;
                                st.recording = engine.recording.load(Ordering::Relaxed);
                                st.recording_secs = if st.recording {
                                    engine.recording_secs()
                                } else {
                                    0
                                };
                            }
                        } else if let Ok(mut buf) = engine.buffer.lock() {
                            buf.push(encoded);
                            if let Ok(mut st) = engine.status.lock() {
                                st.buffer_seconds = buf.duration_secs();
                                st.last_error = None;
                                st.recording = false;
                                st.recording_secs = 0;
                            }
                        }
                        fps_count += 1;
                    }
                    Err(err) => set_error(&engine, format!("Encode: {err}")),
                }
            }
            Ok(None) => {}
            Err(err) => {
                set_error(&engine, format!("Capture: {err}"));
                thread::sleep(Duration::from_millis(250));
                super::phase::set("new capture source");
                source = source::create_source();
                if let Ok(mut st) = engine.status.lock() {
                    st.capture_backend = source.backend_name().into();
                }
            }
        }

        if fps_window.elapsed() >= Duration::from_secs(1) {
            super::phase::set("status update");
            let recording = engine.recording.load(Ordering::Relaxed);
            let (session_len, session_bytes) = engine
                .session
                .lock()
                .map(|s| {
                    let bytes = s.iter().map(|frame| frame.h264.len().max(frame.jpeg.len())).sum::<usize>();
                    (s.len(), bytes)
                })
                .unwrap_or((0, 0));
            let timed_out = recording
                && (engine.recording_secs() >= MAX_RECORD_SECS
                    || session_len >= MAX_RECORD_FRAMES
                    || session_bytes >= MAX_RECORD_BYTES);
            let notice = source.notice();
            if let Ok(mut st) = engine.status.lock() {
                if notice.is_some() {
                    st.last_error = notice;
                }
                st.fps_actual = fps_count as f64 / fps_window.elapsed().as_secs_f64();
                st.capturing = true;
                st.wgc_available = detect::wgc_available();
                st.recording = recording;
                st.recording_secs = if recording { engine.recording_secs() } else { 0 };
            }
            fps_count = 0;
            fps_window = Instant::now();
            if timed_out {
                if let Err(err) = finish_recording(&app, &engine) {
                    set_error(&engine, err.to_string());
                }
            }
            let _ = app.emit("status", engine.snapshot_status());
        }

        clock.settle(produced, frame_dt);
        if !produced {
            thread::sleep(super::pace::RETRY_STEP);
        }
    }
}

/// The game capture is locked to. A detected game stays the target until its
/// process exits; only another game brought to the front takes over. Other
/// apps never become the target, so with no game running, the desktop is.
fn refresh_target(sticky: Option<GameInfo>, detected: Option<GameInfo>) -> Option<GameInfo> {
    let detected = detected.filter(|game| game.is_game);
    let next = match sticky.as_ref() {
        Some(current) if current.pid != 0 && detect::still_alive(current) => match detected {
            // The same game: take its details again in case its window changed.
            Some(new) if new.pid == current.pid => Some(new),
            Some(new) if detect::is_foreground(new.hwnd) => Some(new),
            _ => sticky.clone(),
        },
        _ => detected,
    };
    let before = sticky.as_ref().map(|game| (game.pid, game.name.clone()));
    let after = next.as_ref().map(|game| (game.pid, game.name.clone()));
    if before.as_ref().map(|b| b.0) != after.as_ref().map(|a| a.0) {
        match &after {
            Some((pid, name)) => eprintln!("capture locked to {name} (pid {pid})"),
            None => eprintln!("no game running; capturing the desktop"),
        }
    }
    next
}

fn set_error(engine: &Engine, msg: String) {
    if let Ok(mut st) = engine.status.lock() {
        st.last_error = Some(msg);
    }
}

pub fn emit_clip(app: &AppHandle, recording: Recording, requested: u32, via: &str) {
    let _ = app.emit(
        "clip-saved",
        ClipSaved {
            recording,
            requested_secs: requested,
            via: via.into(),
        },
    );
}

fn target_to_game(source: &CaptureSource) -> GameInfo {
    let desktop = source.kind == "desktop";
    GameInfo {
        name: source.name.clone(),
        process: if desktop {
            "Desktop".into()
        } else {
            source.detail.clone()
        },
        exe_path: String::new(),
        pid: 0,
        hwnd: if desktop { 0 } else { source.hwnd },
        source: if desktop {
            format!("desktop:{},{}", source.origin_x, source.origin_y)
        } else {
            "window".into()
        },
        color: color_hex(&source.name),
        icon_png_base64: source.icon_png_base64.clone(),
        is_game: false,
        steam_app_id: None,
    }
}

pub fn finish_recording(app: &AppHandle, engine: &Engine) -> Result<Recording> {
    let rec = engine.stop_recording()?;
    let secs = rec.duration_secs;
    emit_clip(app, rec.clone(), secs, "record");
    #[cfg(windows)]
    {
        let source = engine.snapshot_target();
        let hwnd = source.as_ref().map(|item| item.hwnd).unwrap_or(0);
        let x = source.as_ref().map(|item| item.origin_x).unwrap_or(0);
        let y = source.as_ref().map(|item| item.origin_y).unwrap_or(0);
        crate::overlay::present(hwnd, x, y, rec.duration_secs, &rec.game);
    }
    Ok(rec)
}

pub fn save_and_emit(app: &AppHandle, engine: &Engine, seconds: u32, via: &str) -> Result<Recording> {
    let rec = engine.save_clip(seconds, via).context("save clip")?;
    emit_clip(app, rec.clone(), seconds, via);
    #[cfg(windows)]
    {
        let hwnd = engine
            .snapshot_status()
            .game
            .as_ref()
            .map(|game| game.hwnd)
            .unwrap_or(0);
        crate::overlay::present(hwnd, 0, 0, rec.duration_secs, &rec.game);
    }
    Ok(rec)
}

#[cfg(test)]
mod lock_tests {
    use super::refresh_target;
    use crate::models::GameInfo;

    fn app(name: &str, pid: u32, is_game: bool) -> GameInfo {
        GameInfo {
            name: name.into(),
            process: format!("{name}.exe"),
            exe_path: String::new(),
            pid,
            hwnd: 0,
            source: "test".into(),
            color: String::new(),
            icon_png_base64: None,
            is_game,
            steam_app_id: None,
        }
    }

    #[test]
    fn capture_stays_locked_to_a_running_game() {
        // This test process stands in for a running game.
        let game = app("cs2", std::process::id(), true);
        let locked = refresh_target(Some(game.clone()), Some(app("discord", 1, false)));
        assert_eq!(locked.map(|g| g.name), Some("cs2".into()), "a non-game took over");
        let locked = refresh_target(Some(game.clone()), None);
        assert_eq!(locked.map(|g| g.name), Some("cs2".into()), "lost the game with nothing in front");
        // Another game that is not in front does not take over either.
        let locked = refresh_target(Some(game), Some(app("other", 2, true)));
        assert_eq!(locked.map(|g| g.name), Some("cs2".into()), "a background game took over");
    }

    #[test]
    fn non_games_are_never_the_target() {
        assert!(refresh_target(None, Some(app("discord", 1, false))).is_none());
        let found = refresh_target(None, Some(app("cs2", 3, true)));
        assert_eq!(found.map(|g| g.name), Some("cs2".into()));
    }

    #[test]
    fn an_exited_game_releases_the_lock() {
        // Process ids are multiples of 4 on Windows, so this one never exists.
        let gone = app("cs2", 0xFFFF_FFF1, true);
        assert!(refresh_target(Some(gone), None).is_none());
    }
}
