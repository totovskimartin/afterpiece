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
use crate::models::{AppStatus, ClipSaved, GameInfo, Hotkeys, Recording, Settings};
use crate::recordings;
use crate::settings::{self, sanitize_filename};

use super::audio::{self, AudioBuffer};
use super::avi::{self, AudioTrack};
use super::buffer::ReplayBuffer;
use super::encoder;
use super::source::{self, FrameSource};

pub struct Engine {
    pub buffer: Mutex<ReplayBuffer>,
    pub audio: Arc<Mutex<AudioBuffer>>,
    pub settings: Mutex<Settings>,
    pub status: Mutex<AppStatus>,
    stop: AtomicBool,
    mic_wanted: AtomicBool,
    mic_running: AtomicBool,
    saving: AtomicBool,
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
            buffer_max_seconds: 60.0,
            fps_actual: 0.0,
            capturing: false,
            microphone_active: false,
            last_error: None,
            game: None,
            hotkeys: Hotkeys::default(),
        };
        Arc::new(Self {
            buffer: Mutex::new(ReplayBuffer::default()),
            audio: Arc::new(Mutex::new(AudioBuffer::new(44100, 1))),
            settings: Mutex::new(settings),
            status: Mutex::new(status),
            stop: AtomicBool::new(false),
            mic_wanted: AtomicBool::new(false),
            mic_running: AtomicBool::new(false),
            saving: AtomicBool::new(false),
        })
    }

    pub fn snapshot_status(&self) -> AppStatus {
        self.status.lock().map(|s| s.clone()).unwrap_or_else(|e| e.into_inner().clone())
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
            _ => 15,
        };
        let settings = self.snapshot_settings();
        let frames = {
            let buf = self.buffer.lock().expect("buffer");
            buf.snapshot_last(seconds)
        };
        if frames.is_empty() {
            bail!("Replay buffer is empty");
        }
        let actual_ms = frames.last().unwrap().pts_ms.saturating_sub(frames.first().unwrap().pts_ms);
        let actual_secs = ((actual_ms + 500) / 1000).max(1) as u32;
        let audio_track = if settings.microphone {
            let audio = self.audio.lock().expect("audio");
            let pcm = audio.snapshot_last(seconds);
            if pcm.is_empty() {
                None
            } else {
                Some(AudioTrack {
                    sample_rate: audio.sample_rate,
                    channels: audio.channels,
                    pcm_i16: pcm,
                })
            }
        } else {
            None
        };

        let game = self.snapshot_status().game;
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
        let path = folder.join(format!("{stem}.avi"));
        let fps = settings.fps_clamped();
        let bytes = avi::write_mjpeg_avi(&path, &frames, fps, audio_track.as_ref())?;
        let width = frames[0].width;
        let height = frames[0].height;
        let still = &frames[frames.len() / 2];
        let (thumbnail_path, thumbnail_jpeg_base64) =
            match encoder::thumbnail_jpeg(&still.jpeg, 480, 270) {
                Ok(jpeg) => {
                    let thumb_path = folder.join(format!("{stem}.jpg"));
                    let encoded = jpeg_to_base64(&jpeg);
                    match std::fs::write(&thumb_path, &jpeg) {
                        Ok(()) => (
                            Some(thumb_path.to_string_lossy().into_owned()),
                            Some(encoded),
                        ),
                        Err(_) => (None, Some(encoded)),
                    }
                }
                Err(_) => (None, None),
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
            microphone: audio_track.is_some(),
            color,
            icon_png_base64: icon,
            bytes,
            thumbnail_path,
            thumbnail_jpeg_base64,
            steam_app_id,
        };
        recordings::write_sidecar(&recording)?;
        let _ = via;
        Ok(recording)
    }
}

pub fn spawn(app: AppHandle, engine: Arc<Engine>) {
    engine.sync_microphone();
    thread::Builder::new()
        .name("replay-buffer".into())
        .spawn(move || run_loop(app, engine))
        .expect("spawn capture loop");
}

fn run_loop(app: AppHandle, engine: Arc<Engine>) {
    let mut source: Box<dyn FrameSource> = source::create_source();
    {
        if let Ok(mut st) = engine.status.lock() {
            st.capture_backend = source.backend_name().into();
            st.capturing = true;
        }
    }
    let mut sticky: Option<GameInfo> = None;
    let mut last_detect = Instant::now() - Duration::from_secs(1);
    let mut fps_window = Instant::now();
    let mut fps_count = 0u32;
    let start = Instant::now();

    while !engine.stop.load(Ordering::Relaxed) {
        let settings = engine.snapshot_settings();
        let fps = settings.fps_clamped();
        let frame_dt = Duration::from_nanos(1_000_000_000 / fps as u64);
        let tick = Instant::now();

        if last_detect.elapsed() >= Duration::from_millis(500) {
            last_detect = Instant::now();
            sticky = refresh_target(sticky, detect::detect_foreground_game());
            if let Ok(mut st) = engine.status.lock() {
                st.game = sticky.clone();
            }
        }

        match source.grab(sticky.as_ref()) {
            Ok(Some(frame)) => {
                let (tw, th) = settings.target_size(frame.width, frame.height);
                let pts = start.elapsed().as_millis() as u64;
                match encoder::encode_frame(&frame, tw, th, settings.jpeg_quality(), pts) {
                    Ok(encoded) => {
                        if let Ok(mut buf) = engine.buffer.lock() {
                            buf.push(encoded);
                            if let Ok(mut st) = engine.status.lock() {
                                st.buffer_seconds = buf.duration_secs();
                                st.last_error = None;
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
                source = source::create_source();
                if let Ok(mut st) = engine.status.lock() {
                    st.capture_backend = source.backend_name().into();
                }
            }
        }

        if fps_window.elapsed() >= Duration::from_secs(1) {
            if let Ok(mut st) = engine.status.lock() {
                st.fps_actual = fps_count as f64 / fps_window.elapsed().as_secs_f64();
                st.capturing = true;
                st.wgc_available = detect::wgc_available();
            }
            fps_count = 0;
            fps_window = Instant::now();
            let _ = app.emit("status", engine.snapshot_status());
        }

        let spent = tick.elapsed();
        if spent < frame_dt {
            thread::sleep(frame_dt - spent);
        }
    }
}

fn refresh_target(sticky: Option<GameInfo>, detected: Option<GameInfo>) -> Option<GameInfo> {
    if let Some(current) = sticky.as_ref() {
        if current.pid != 0 && detect::still_alive(current) {
            if let Some(new) = detected.as_ref() {
                if new.is_game && new.pid != current.pid {
                    return detected;
                }
            }
            return sticky;
        }
    }
    detected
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

pub fn save_and_emit(app: &AppHandle, engine: &Engine, seconds: u32, via: &str) -> Result<Recording> {
    let rec = engine.save_clip(seconds, via).context("save clip")?;
    emit_clip(app, rec.clone(), seconds, via);
    Ok(rec)
}
