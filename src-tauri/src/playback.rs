use std::path::{Path, PathBuf};
use std::sync::Mutex;

use anyhow::{bail, Result};
use serde::Serialize;

use crate::capture::avi::{self, ParsedAvi};
use crate::icon::jpeg_to_base64;

pub struct OpenPlayback {
    pub path: PathBuf,
    pub clip: ParsedAvi,
}

static OPEN: Mutex<Option<OpenPlayback>> = Mutex::new(None);

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PlaybackInfo {
    pub path: String,
    pub fps: u32,
    pub width: u32,
    pub height: u32,
    pub frame_count: u32,
    pub duration_secs: f64,
    pub has_audio: bool,
    pub sample_rate: u32,
    pub channels: u16,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PlaybackAudio {
    pub pcm_base64: String,
    pub sample_rate: u32,
    pub channels: u16,
}

fn allowed_path(save_folder: &str, path: &Path) -> Result<PathBuf> {
    let requested = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let ext = requested
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    if ext != "avi" || !requested.is_file() {
        bail!("only saved AVI clips can be played in-app");
    }
    let root = std::fs::canonicalize(save_folder).unwrap_or_else(|_| PathBuf::from(save_folder));
    if requested.starts_with(&root) {
        return Ok(requested);
    }
    if requested
        .parent()
        .map(|p| p.ends_with("Game Capture") || p.ends_with("GameCapture"))
        .unwrap_or(false)
    {
        return Ok(requested);
    }
    bail!("clip is outside the save folder");
}

pub fn open(save_folder: &str, path: &str) -> Result<PlaybackInfo> {
    let path = allowed_path(save_folder, Path::new(path))?;
    if let Ok(guard) = OPEN.lock() {
        if let Some(open) = guard.as_ref() {
            if open.path == path {
                return Ok(info_from(&path, &open.clip));
            }
        }
    }
    let data = std::fs::read(&path)?;
    let clip = avi::parse_mjpeg_avi(&data)?;
    let info = info_from(&path, &clip);
    if let Ok(mut guard) = OPEN.lock() {
        *guard = Some(OpenPlayback { path, clip });
    }
    Ok(info)
}

pub fn frames(start: u32, count: u32) -> Result<Vec<String>> {
    let guard = OPEN.lock().map_err(|_| anyhow::anyhow!("playback lock"))?;
    let Some(open) = guard.as_ref() else {
        bail!("no clip is open");
    };
    let start = start as usize;
    let end = (start + count.max(1) as usize).min(open.clip.frames.len());
    if start >= open.clip.frames.len() {
        return Ok(Vec::new());
    }
    Ok(open.clip.frames[start..end]
        .iter()
        .map(|jpeg| jpeg_to_base64(jpeg))
        .collect())
}

pub fn audio() -> Result<Option<PlaybackAudio>> {
    let guard = OPEN.lock().map_err(|_| anyhow::anyhow!("playback lock"))?;
    let Some(open) = guard.as_ref() else {
        bail!("no clip is open");
    };
    if open.clip.pcm_i16.is_empty() || open.clip.sample_rate == 0 {
        return Ok(None);
    }
    let mut bytes = Vec::with_capacity(open.clip.pcm_i16.len() * 2);
    for s in &open.clip.pcm_i16 {
        bytes.extend_from_slice(&s.to_le_bytes());
    }
    Ok(Some(PlaybackAudio {
        pcm_base64: jpeg_to_base64(&bytes),
        sample_rate: open.clip.sample_rate,
        channels: open.clip.channels.max(1),
    }))
}

pub fn close() {
    if let Ok(mut guard) = OPEN.lock() {
        *guard = None;
    }
}

fn info_from(path: &Path, clip: &ParsedAvi) -> PlaybackInfo {
    let frame_count = clip.frames.len() as u32;
    let duration_secs = frame_count as f64 / clip.fps.max(1) as f64;
    PlaybackInfo {
        path: path.to_string_lossy().into_owned(),
        fps: clip.fps,
        width: clip.width,
        height: clip.height,
        frame_count,
        duration_secs,
        has_audio: !clip.pcm_i16.is_empty(),
        sample_rate: clip.sample_rate,
        channels: clip.channels,
    }
}
