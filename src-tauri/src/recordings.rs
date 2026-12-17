use std::fs;
use std::path::Path;

use anyhow::Result;

use crate::models::Recording;
use crate::settings;

pub fn write_sidecar(recording: &Recording) -> Result<()> {
    let path = sidecar_path(Path::new(&recording.path));
    let mut stored = recording.clone();
    stored.thumbnail_jpeg_base64 = None;
    let json = serde_json::to_string_pretty(&stored)?;
    fs::write(path, json)?;
    Ok(())
}

pub fn list(save_folder: &str) -> Result<Vec<Recording>> {
    let folder = Path::new(save_folder);
    if !folder.exists() {
        settings::ensure_save_folder(folder)?;
        return Ok(Vec::new());
    }
    let mut out = Vec::new();
    for entry in fs::read_dir(folder)? {
        let entry = entry?;
        let path = entry.path();
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        if ext != "avi" && ext != "mp4" {
            continue;
        }
        if let Some(rec) = load_one(&path) {
            out.push(rec);
        }
    }
    out.sort_by(|a, b| b.created_at.cmp(&a.created_at));
    Ok(out)
}

fn load_one(path: &Path) -> Option<Recording> {
    let sidecar = sidecar_path(path);
    if sidecar.exists() {
        if let Ok(raw) = fs::read_to_string(&sidecar) {
            if let Ok(mut rec) = serde_json::from_str::<Recording>(&raw) {
                rec.path = path.to_string_lossy().into_owned();
                rec.bytes = fs::metadata(path).map(|m| m.len()).unwrap_or(rec.bytes);
                hydrate_thumbnail(&mut rec, path);
                return Some(rec);
            }
        }
    }
    let meta = fs::metadata(path).ok()?;
    let created = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| {
            chrono::DateTime::<chrono::Utc>::from_timestamp(d.as_secs() as i64, 0)
                .map(|dt| dt.to_rfc3339())
                .unwrap_or_default()
        })
        .unwrap_or_else(|| chrono::Local::now().to_rfc3339());
    let stem = path.file_stem()?.to_string_lossy().into_owned();
    let mut rec = Recording {
        id: stem.clone(),
        path: path.to_string_lossy().into_owned(),
        game: stem.clone(),
        process: String::new(),
        duration_secs: 0,
        created_at: created,
        resolution: String::new(),
        fps: 0,
        quality: String::new(),
        microphone: false,
        color: crate::icon::color_hex(path.to_string_lossy().as_ref()),
        icon_png_base64: crate::icon::official_icon_png(stem.as_str(), "")
            .or_else(|| Some(crate::icon::identicon_png(stem.as_str())))
            .map(|p| crate::icon::png_to_base64(&p)),
        bytes: meta.len(),
        thumbnail_path: None,
        thumbnail_jpeg_base64: None,
        steam_app_id: None,
    };
    hydrate_thumbnail(&mut rec, path);
    Some(rec)
}

fn hydrate_thumbnail(rec: &mut Recording, media: &Path) {
    let jpg = media.with_extension("jpg");
    if rec.thumbnail_path.is_none() && jpg.exists() {
        rec.thumbnail_path = Some(jpg.to_string_lossy().into_owned());
    }
    if rec.thumbnail_jpeg_base64.is_none() {
        if let Some(path) = rec.thumbnail_path.as_deref() {
            if let Ok(bytes) = fs::read(path) {
                rec.thumbnail_jpeg_base64 = Some(crate::icon::jpeg_to_base64(&bytes));
            }
        } else if jpg.exists() {
            if let Ok(bytes) = fs::read(&jpg) {
                rec.thumbnail_jpeg_base64 = Some(crate::icon::jpeg_to_base64(&bytes));
            }
        }
    }
    if let Some(png) = crate::icon::official_icon_png(&rec.game, &rec.process) {
        rec.icon_png_base64 = Some(crate::icon::png_to_base64(&png));
    }
}

fn sidecar_path(media: &Path) -> std::path::PathBuf {
    media.with_extension("json")
}
