use std::sync::Arc;

use tauri::{AppHandle, State};
use tauri_plugin_opener::OpenerExt;

use crate::capture::engine::{self, Engine};
use crate::models::{AppStatus, Recording, Settings};
use crate::playback::{self, PlaybackAudio, PlaybackInfo};
use crate::recordings;

#[tauri::command]
pub fn get_status(engine: State<Arc<Engine>>) -> AppStatus {
    engine.snapshot_status()
}

#[tauri::command]
pub fn get_settings(engine: State<Arc<Engine>>) -> Settings {
    engine.snapshot_settings()
}

#[tauri::command]
pub fn save_settings(engine: State<Arc<Engine>>, settings: Settings) -> Result<Settings, String> {
    engine.update_settings(settings).map_err(|e| e.to_string())
}

#[tauri::command]
pub fn list_recordings(engine: State<Arc<Engine>>) -> Result<Vec<Recording>, String> {
    let folder = engine.snapshot_settings().save_folder;
    recordings::list(&folder).map_err(|e| e.to_string())
}

#[tauri::command]
pub fn save_clip(
    app: AppHandle,
    engine: State<Arc<Engine>>,
    seconds: u32,
) -> Result<Recording, String> {
    engine::save_and_emit(&app, &engine, seconds, "ui").map_err(|e| e.to_string())
}

#[tauri::command]
pub fn open_playback(engine: State<Arc<Engine>>, path: String) -> Result<PlaybackInfo, String> {
    let folder = engine.snapshot_settings().save_folder;
    playback::open(&folder, &path).map_err(|e| e.to_string())
}

#[tauri::command]
pub fn playback_frames(start: u32, count: u32) -> Result<Vec<String>, String> {
    playback::frames(start, count.min(48)).map_err(|e| e.to_string())
}

#[tauri::command]
pub fn playback_audio() -> Result<Option<PlaybackAudio>, String> {
    playback::audio().map_err(|e| e.to_string())
}

#[tauri::command]
pub fn close_playback() {
    playback::close();
}

#[tauri::command]
pub fn open_path(app: AppHandle, path: String) -> Result<(), String> {
    app.opener()
        .open_path(path, None::<String>)
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn open_save_folder(app: AppHandle, engine: State<Arc<Engine>>) -> Result<(), String> {
    let folder = engine.snapshot_settings().save_folder;
    crate::settings::ensure_save_folder(std::path::Path::new(&folder)).map_err(|e| e.to_string())?;
    app.opener()
        .open_path(folder, None::<String>)
        .map_err(|e| e.to_string())
}
