use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};

use crate::models::Settings;

fn videos_dir() -> PathBuf {
    dirs::video_dir()
        .or_else(dirs::home_dir)
        .unwrap_or_else(|| PathBuf::from("."))
}

fn config_root() -> PathBuf {
    dirs::config_dir().unwrap_or_else(|| PathBuf::from("."))
}

pub fn default_save_folder() -> PathBuf {
    videos_dir().join("Afterpiece")
}

fn legacy_save_folder() -> PathBuf {
    videos_dir().join("Game Capture")
}

pub fn settings_path() -> PathBuf {
    config_root().join("afterpiece").join("settings.json")
}

fn legacy_settings_path() -> PathBuf {
    config_root().join("game-capture").join("settings.json")
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            resolution: "1920x1080".into(),
            fps: 60,
            quality: "medium".into(),
            save_folder: default_save_folder().to_string_lossy().into_owned(),
            microphone: false,
            hotkeys: crate::models::Hotkeys::default(),
            start_with_windows: true,
            close_to_tray: true,
            codec: "h264".into(),
            audio_source: "game".into(),
            separate_audio_tracks: false,
        }
    }
}

pub fn load() -> Settings {
    if let Ok(raw) = fs::read_to_string(settings_path()) {
        return serde_json::from_str(&raw).unwrap_or_default();
    }
    let mut settings: Settings = fs::read_to_string(legacy_settings_path())
        .ok()
        .and_then(|raw| serde_json::from_str(&raw).ok())
        .unwrap_or_default();
    let legacy = legacy_save_folder();
    let next = default_save_folder();
    if Path::new(&settings.save_folder) == next.as_path() && legacy.exists() && !next.exists() {
        settings.save_folder = legacy.to_string_lossy().into_owned();
    }
    if adopt_save_folder(&mut settings) {
        let _ = save(&settings);
    }
    settings
}

/// Move a default `Videos/Game Capture` folder to `Videos/Afterpiece` once.
fn adopt_save_folder(settings: &mut Settings) -> bool {
    let legacy = legacy_save_folder();
    let next = default_save_folder();
    if Path::new(&settings.save_folder) != legacy {
        return false;
    }
    if legacy.exists() && next.exists() {
        return false;
    }
    if legacy.exists() && fs::rename(&legacy, &next).is_err() {
        return false;
    }
    settings.save_folder = next.to_string_lossy().into_owned();
    true
}

pub fn save(settings: &Settings) -> Result<()> {
    let path = settings_path();
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).context("create settings dir")?;
    }
    let json = serde_json::to_string_pretty(settings)?;
    fs::write(&path, json).context("write settings")?;
    ensure_save_folder(Path::new(&settings.save_folder))?;
    Ok(())
}

pub fn ensure_save_folder(folder: &Path) -> Result<()> {
    fs::create_dir_all(folder).context("create save folder")?;
    Ok(())
}

pub fn sanitize_filename(name: &str) -> String {
    let mut out = String::new();
    for ch in name.chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch);
        } else if ch == ' ' || ch == '-' || ch == '_' {
            if !out.ends_with('_') {
                out.push('_');
            }
        }
    }
    let trimmed = out.trim_matches('_');
    if trimmed.is_empty() {
        "clip".into()
    } else {
        trimmed.to_string()
    }
}
