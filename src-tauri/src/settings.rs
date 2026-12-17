use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};

use crate::models::Settings;

pub fn default_save_folder() -> PathBuf {
    dirs::video_dir()
        .or_else(dirs::home_dir)
        .unwrap_or_else(|| PathBuf::from("."))
        .join("Game Capture")
}

pub fn settings_path() -> PathBuf {
    dirs::config_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join("game-capture")
        .join("settings.json")
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            resolution: "1920x1080".into(),
            fps: 30,
            quality: "medium".into(),
            save_folder: default_save_folder().to_string_lossy().into_owned(),
            microphone: false,
        }
    }
}

pub fn load() -> Settings {
    let path = settings_path();
    match fs::read_to_string(&path) {
        Ok(raw) => serde_json::from_str(&raw).unwrap_or_default(),
        Err(_) => Settings::default(),
    }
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
