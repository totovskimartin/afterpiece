use std::fs;
use std::path::{Path, PathBuf};

use anyhow::Result;

use crate::models::Recording;
use crate::settings;

fn library_dir() -> PathBuf {
    dirs::config_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join("afterpiece")
        .join("clips")
}

pub fn write_sidecar(recording: &Recording) -> Result<()> {
    let path = sidecar_path(Path::new(&recording.path));
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let mut stored = recording.clone();
    stored.thumbnail_jpeg_base64 = None;
    let json = serde_json::to_string_pretty(&stored)?;
    fs::write(path, json)?;
    Ok(())
}

pub fn store_thumbnail(media: &Path, jpeg: &[u8]) -> Result<PathBuf> {
    let dest = thumb_path(media);
    if let Some(parent) = dest.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(&dest, jpeg)?;
    Ok(dest)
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
        detach_notes(&path);
        if let Some(rec) = load_one(&path) {
            out.push(rec);
        }
    }
    let _ = remove_notes(folder);
    out.sort_by(|a, b| b.created_at.cmp(&a.created_at));
    Ok(out)
}

fn load_one(path: &Path) -> Option<Recording> {
    detach_notes(path);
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
        thumbnail_frame: None,
        steam_app_id: None,
    };
    hydrate_thumbnail(&mut rec, path);
    Some(rec)
}

fn hydrate_thumbnail(rec: &mut Recording, media: &Path) {
    detach_notes(media);
    let jpg = thumb_path(media);
    let existing = if jpg.is_file() { fs::read(&jpg).ok() } else { None };
    let trusted = rec.thumbnail_frame == Some(u32::MAX)
        || (rec.thumbnail_frame == Some(0)
            && existing
                .as_deref()
                .is_some_and(|bytes| !crate::capture::thumb::jpeg_is_blank(bytes)));
    if !trusted {
        if let Ok(jpeg) = crate::capture::thumb::first_frame_thumbnail(media) {
            if let Some(parent) = jpg.parent() {
                let _ = fs::create_dir_all(parent);
            }
            let _ = fs::write(&jpg, &jpeg);
            rec.thumbnail_frame = Some(if crate::capture::thumb::jpeg_is_blank(&jpeg) {
                u32::MAX
            } else {
                0
            });
            rec.thumbnail_path = Some(jpg.to_string_lossy().into_owned());
            rec.thumbnail_jpeg_base64 = Some(crate::icon::jpeg_to_base64(&jpeg));
            let _ = write_sidecar(rec);
        }
    }
    if rec.thumbnail_path.is_none() && jpg.exists() {
        rec.thumbnail_path = Some(jpg.to_string_lossy().into_owned());
    }
    if rec.thumbnail_jpeg_base64.is_none() {
        if let Ok(bytes) = fs::read(&jpg) {
            rec.thumbnail_path = Some(jpg.to_string_lossy().into_owned());
            rec.thumbnail_jpeg_base64 = Some(crate::icon::jpeg_to_base64(&bytes));
        }
    }
    if let Some(png) = crate::icon::official_icon_png(&rec.game, &rec.process) {
        rec.icon_png_base64 = Some(crate::icon::png_to_base64(&png));
    }
}

fn sidecar_path(media: &Path) -> PathBuf {
    note_path(media, "json")
}

fn thumb_path(media: &Path) -> PathBuf {
    note_path(media, "jpg")
}

fn note_path(media: &Path, ext: &str) -> PathBuf {
    let name = media
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| "clip".into());
    library_dir().join(format!("{name}.{ext}"))
}

fn detach_notes(media: &Path) {
    relocate_note(media, "json", &sidecar_path(media));
    relocate_note(media, "jpg", &thumb_path(media));
}

fn relocate_note(media: &Path, ext: &str, dest: &Path) {
    let old = media.with_extension(ext);
    if !old.is_file() || old == dest {
        return;
    }
    if let Some(parent) = dest.parent() {
        let _ = fs::create_dir_all(parent);
    }
    if dest.is_file() {
        let _ = fs::remove_file(&old);
        return;
    }
    if fs::rename(&old, dest).is_ok() {
        return;
    }
    if fs::copy(&old, dest).is_ok() {
        let _ = fs::remove_file(&old);
    }
}

fn remove_notes(folder: &Path) -> Result<()> {
    for entry in fs::read_dir(folder)? {
        let path = entry?.path();
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        if ext == "json" || ext == "jpg" {
            let _ = fs::remove_file(path);
        }
    }
    Ok(())
}

pub fn delete_many(save_folder: &str, paths: &[String]) -> Result<u32> {
    if paths.is_empty() {
        anyhow::bail!("Choose a clip to delete");
    }
    let root = fs::canonicalize(save_folder).unwrap_or_else(|_| Path::new(save_folder).to_path_buf());
    let mut removed = 0u32;
    let mut first_err: Option<anyhow::Error> = None;
    for path in paths {
        match delete_one(&root, Path::new(path)) {
            Ok(()) => removed += 1,
            Err(err) => {
                if first_err.is_none() {
                    first_err = Some(err);
                }
            }
        }
    }
    if removed == 0 {
        return Err(first_err.unwrap_or_else(|| anyhow::anyhow!("Nothing was deleted")));
    }
    Ok(removed)
}

fn delete_one(root: &Path, requested: &Path) -> Result<()> {
    let media = fs::canonicalize(requested).unwrap_or_else(|_| requested.to_path_buf());
    let ext = media
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    if (ext != "avi" && ext != "mp4") || !media.is_file() || !media.starts_with(root) {
        anyhow::bail!("clip is outside the save folder");
    }
    recycle(&media)?;
    for extra in [
        sidecar_path(&media),
        thumb_path(&media),
        media.with_extension("json"),
        media.with_extension("jpg"),
    ] {
        if extra.is_file() && recycle(&extra).is_err() {
            let _ = fs::remove_file(&extra);
        }
    }
    Ok(())
}

fn recycle(path: &Path) -> Result<()> {
    trash::delete(path).map_err(|err| anyhow::anyhow!(err.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn delete_refuses_files_outside_the_library() {
        let dir = std::env::temp_dir().join(format!("afterpiece-keep-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let outside = std::env::temp_dir().join(format!("afterpiece-outside-{}.txt", std::process::id()));
        fs::write(&outside, b"keep").unwrap();
        let err = delete_many(
            &dir.to_string_lossy(),
            &[outside.to_string_lossy().into_owned()],
        );
        assert!(err.is_err());
        assert!(outside.exists());
        let _ = fs::remove_file(&outside);
        let _ = fs::remove_dir_all(&dir);
    }
}
