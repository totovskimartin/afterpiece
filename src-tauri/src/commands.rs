use std::sync::Arc;

use tauri::{AppHandle, State};
use tauri_plugin_opener::OpenerExt;

use crate::capture::engine::{self, Engine};
use crate::detect;
use crate::models::{AppStatus, CaptureSource, Recording, Settings};
use crate::playback::{self, PlaybackAudio, PlaybackInfo, PreviewBatch};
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
pub async fn save_settings(
    app: AppHandle,
    engine: State<'_, Arc<Engine>>,
    mut settings: Settings,
) -> Result<Settings, String> {
    settings.hotkeys = crate::hotkeys::canonicalize(&settings.hotkeys).map_err(|e| e.to_string())?;
    let engine = Arc::clone(&engine);
    let hotkeys = settings.hotkeys.clone();
    tauri::async_runtime::spawn_blocking(move || {
        #[cfg(desktop)]
        crate::hotkeys::apply(&app, &hotkeys).map_err(|e| e.to_string())?;
        #[cfg(desktop)]
        crate::session::apply_autostart(&app, settings.start_with_windows)?;
        crate::allow_clip_folder(&app, &settings.save_folder);
        engine.update_settings(settings).map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub fn list_recordings(engine: State<Arc<Engine>>) -> Result<Vec<Recording>, String> {
    let folder = engine.snapshot_settings().save_folder;
    recordings::list(&folder).map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn delete_recordings(
    engine: State<'_, Arc<Engine>>,
    paths: Vec<String>,
) -> Result<u32, String> {
    let folder = engine.snapshot_settings().save_folder;
    tauri::async_runtime::spawn_blocking(move || {
        playback::close();
        recordings::delete_many(&folder, &paths).map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())?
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
pub async fn open_playback(
    engine: State<'_, Arc<Engine>>,
    path: String,
) -> Result<PlaybackInfo, String> {
    let folder = engine.snapshot_settings().save_folder;
    tauri::async_runtime::spawn_blocking(move || {
        playback::open(&folder, &path).map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn playback_frames(start: u32, count: u32) -> Result<Vec<String>, String> {
    let count = count.min(8);
    tauri::async_runtime::spawn_blocking(move || {
        playback::frames(start, count).map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn playback_audio() -> Result<Option<PlaybackAudio>, String> {
    tauri::async_runtime::spawn_blocking(|| playback::audio().map_err(|e| e.to_string()))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
pub fn close_playback() {
    playback::close();
}

#[tauri::command]
pub async fn preview_frames(
    engine: State<'_, Arc<Engine>>,
    path: String,
    start: u32,
    count: u32,
) -> Result<PreviewBatch, String> {
    let folder = engine.snapshot_settings().save_folder;
    let count = count.min(6);
    tauri::async_runtime::spawn_blocking(move || {
        playback::preview(&folder, &path, start, count).map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn desktop_preview(origin_x: i32, origin_y: i32) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let jpeg = detect::desktop_preview_jpeg(origin_x, origin_y)?;
        use base64::Engine;
        Ok(base64::engine::general_purpose::STANDARD.encode(jpeg))
    })
    .await
    .map_err(|err| err.to_string())?
}

#[tauri::command]
pub async fn list_capture_sources() -> Result<Vec<CaptureSource>, String> {
    tauri::async_runtime::spawn_blocking(detect::list_capture_sources)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn select_capture_source(
    engine: State<Arc<Engine>>,
    source: CaptureSource,
) -> Result<(), String> {
    engine.set_capture_target(source).map_err(|e| e.to_string())
}

#[tauri::command]
pub fn start_recording(engine: State<Arc<Engine>>) -> Result<(), String> {
    engine.start_recording().map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn stop_recording(
    app: AppHandle,
    engine: State<'_, Arc<Engine>>,
) -> Result<Recording, String> {
    let engine = Arc::clone(&engine);
    tauri::async_runtime::spawn_blocking(move || {
        engine::finish_recording(&app, &engine).map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn clip_frames(
    engine: State<'_, Arc<Engine>>,
    path: String,
    count: u32,
    duration_ms: u64,
) -> Result<Vec<String>, String> {
    let settings = engine.snapshot_settings();
    tauri::async_runtime::spawn_blocking(move || {
        clip_frames_blocking(&settings, &path, count, duration_ms)
    })
    .await
    .map_err(|err| err.to_string())?
}

fn clip_frames_blocking(
    settings: &crate::models::Settings,
    path: &str,
    count: u32,
    duration_ms: u64,
) -> Result<Vec<String>, String> {
    use std::path::Path;

    let source = std::fs::canonicalize(path).unwrap_or_else(|_| Path::new(path).to_path_buf());
    let root = std::fs::canonicalize(&settings.save_folder)
        .unwrap_or_else(|_| Path::new(&settings.save_folder).to_path_buf());
    let ext = source.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
    if ext != "mp4" || !source.is_file() || !source.starts_with(&root) {
        return Err("Only a saved MP4 in the library can be previewed".into());
    }
    #[cfg(not(windows))]
    {
        let _ = (count, duration_ms);
        return Err("Filmstrip preview is only available on Windows".into());
    }
    #[cfg(windows)]
    {
        let jpegs = crate::capture::mp4::filmstrip_jpegs(&source, count, duration_ms)
            .map_err(|err| format!("{err:#}"))?;
        Ok(jpegs.iter().map(|jpeg| crate::icon::jpeg_to_base64(jpeg)).collect())
    }
}

#[tauri::command]
pub async fn trim_clip(
    engine: State<'_, Arc<Engine>>,
    path: String,
    start_ms: u64,
    end_ms: u64,
) -> Result<Recording, String> {
    let settings = engine.snapshot_settings();
    tauri::async_runtime::spawn_blocking(move || {
        export_trim(&settings, &path, start_ms, end_ms).map_err(|err| format!("{err:#}"))
    })
    .await
    .map_err(|err| err.to_string())?
}

fn export_trim(
    settings: &crate::models::Settings,
    path: &str,
    start_ms: u64,
    end_ms: u64,
) -> anyhow::Result<Recording> {
    use std::path::Path;

    if end_ms.saturating_sub(start_ms) < 400 {
        anyhow::bail!("Keep at least half a second");
    }
    let source = std::fs::canonicalize(path).unwrap_or_else(|_| Path::new(path).to_path_buf());
    let root = std::fs::canonicalize(&settings.save_folder).unwrap_or_else(|_| Path::new(&settings.save_folder).to_path_buf());
    let ext = source.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
    if ext != "mp4" || !source.is_file() || !source.starts_with(&root) {
        anyhow::bail!("Only a saved MP4 in the library can be trimmed");
    }
    let original = recordings::list(&settings.save_folder)
        .ok()
        .and_then(|all| all.into_iter().find(|clip| same_path(&clip.path, &source)))
        .unwrap_or_else(|| Recording {
            id: String::new(),
            path: source.to_string_lossy().into_owned(),
            game: "Desktop".into(),
            process: String::new(),
            duration_secs: 0,
            created_at: String::new(),
            resolution: String::new(),
            fps: settings.fps_clamped(),
            quality: settings.quality.clone(),
            microphone: false,
            color: "#7d8b9c".into(),
            icon_png_base64: None,
            bytes: 0,
            thumbnail_path: None,
            thumbnail_jpeg_base64: None,
            thumbnail_frame: None,
            steam_app_id: None,
        });
    let duration = ((end_ms - start_ms + 500) / 1000).max(1) as u32;
    let stamp = chrono::Local::now();
    let stem = format!(
        "{}_{}_{}s",
        stamp.format("%Y-%m-%d_%H-%M-%S"),
        crate::settings::sanitize_filename(&original.game),
        duration
    );
    let dest = root.join(format!("{stem}.mp4"));
    if let Err(err) = crate::capture::trim::export_range(&source, &dest, start_ms, end_ms, settings.video_bitrate()) {
        let _ = std::fs::remove_file(&dest);
        return Err(err);
    }
    let bytes = std::fs::metadata(&dest).map(|meta| meta.len()).unwrap_or(0);
    let mut recording = original;
    recording.id = stem;
    recording.path = crate::capture::mp4::plain_path(&dest).to_string_lossy().into_owned();
    recording.duration_secs = duration;
    recording.created_at = stamp.to_rfc3339();
    recording.bytes = bytes;
    recording.thumbnail_path = None;
    recording.thumbnail_jpeg_base64 = None;
    recording.thumbnail_frame = None;
    if let Ok(jpeg) = crate::capture::thumb::first_frame_thumbnail(&dest) {
        if let Ok(jpg) = recordings::store_thumbnail(&dest, &jpeg) {
            recording.thumbnail_path = Some(jpg.to_string_lossy().into_owned());
            recording.thumbnail_jpeg_base64 = Some(crate::icon::jpeg_to_base64(&jpeg));
            recording.thumbnail_frame = Some(0);
        }
    }
    recordings::write_sidecar(&recording)?;
    Ok(recording)
}

fn same_path(left: &str, right: &std::path::Path) -> bool {
    std::fs::canonicalize(left)
        .map(|path| path == right)
        .unwrap_or_else(|_| std::path::Path::new(left) == right)
}

#[tauri::command]
pub fn open_path(app: AppHandle, path: String) -> Result<(), String> {
    app.opener()
        .open_path(path, None::<String>)
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn show_in_folder(engine: State<Arc<Engine>>, path: String) -> Result<(), String> {
    let settings = engine.snapshot_settings();
    let source = std::fs::canonicalize(&path).map_err(|_| "That clip is no longer in the folder".to_string())?;
    let root = std::fs::canonicalize(&settings.save_folder)
        .unwrap_or_else(|_| std::path::PathBuf::from(&settings.save_folder));
    if !source.is_file() || !source.starts_with(&root) {
        return Err("That clip is no longer in the folder".into());
    }
    let plain = crate::capture::mp4::plain_path(&source);
    #[cfg(windows)]
    {
        return reveal_file(&plain);
    }
    #[cfg(not(windows))]
    {
        let _ = plain;
        Err("Open in folder is only available on Windows".into())
    }
}

#[cfg(windows)]
fn reveal_file(path: &std::path::Path) -> Result<(), String> {
    use std::os::windows::ffi::OsStrExt;
    use windows::core::PCWSTR;
    use windows::Win32::System::Com::{CoInitializeEx, COINIT_APARTMENTTHREADED};
    use windows::Win32::UI::Shell::{ILCreateFromPathW, ILFree, SHOpenFolderAndSelectItems};

    let wide: Vec<u16> = path.as_os_str().encode_wide().chain(std::iter::once(0)).collect();
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let pidl = ILCreateFromPathW(PCWSTR(wide.as_ptr()));
        if pidl.is_null() {
            return Err("That clip is no longer in the folder".into());
        }
        let result = SHOpenFolderAndSelectItems(pidl, None, 0);
        ILFree(Some(pidl));
        result.map_err(|err| err.to_string())
    }
}

#[tauri::command]
pub fn open_save_folder(app: AppHandle, engine: State<Arc<Engine>>) -> Result<(), String> {
    let folder = engine.snapshot_settings().save_folder;
    crate::settings::ensure_save_folder(std::path::Path::new(&folder)).map_err(|e| e.to_string())?;
    app.opener()
        .open_path(folder, None::<String>)
        .map_err(|e| e.to_string())
}
