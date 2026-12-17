use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use anyhow::{bail, Result};
use serde::Serialize;

use crate::capture::avi::{self, ParsedAvi};
use crate::capture::encoder;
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
        .map(|p| {
            p.ends_with("Afterpiece")
                || p.ends_with("Game Capture")
                || p.ends_with("GameCapture")
        })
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

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PreviewBatch {
    pub duration_secs: f64,
    pub frame_count: u32,
    pub start: u32,
    pub frames: Vec<String>,
}

struct PreviewCache {
    path: PathBuf,
    duration_secs: f64,
    spans: Vec<(u64, u32)>,
    thumbs: Vec<Option<Vec<u8>>>,
}

static PREVIEW: Mutex<Option<PreviewCache>> = Mutex::new(None);

const PREVIEW_W: u32 = 480;
const PREVIEW_H: u32 = 270;

pub fn preview(save_folder: &str, path: &str, start: u32, count: u32) -> Result<PreviewBatch> {
    let path = allowed_path(save_folder, Path::new(path))?;
    let count = count.clamp(1, 6);
    ensure_preview(&path)?;

    let (duration_secs, frame_count, missing) = {
        let guard = PREVIEW.lock().map_err(|_| anyhow::anyhow!("preview lock"))?;
        let Some(cache) = guard.as_ref().filter(|cache| cache.path == path) else {
            bail!("preview was replaced");
        };
        let frame_count = cache.spans.len() as u32;
        let start = start.min(frame_count);
        let end = (start + count).min(frame_count);
        let missing = (start..end)
            .filter(|index| cache.thumbs.get(*index as usize).and_then(|t| t.as_ref()).is_none())
            .filter_map(|index| {
                cache
                    .spans
                    .get(index as usize)
                    .map(|&(offset, len)| (index, offset, len))
            })
            .collect::<Vec<_>>();
        (cache.duration_secs, frame_count, missing)
    };

    if !missing.is_empty() {
        let mut file = File::open(&path)?;
        let mut decoded = Vec::with_capacity(missing.len());
        for (index, offset, len) in missing {
            if len == 0 || len > 20_000_000 {
                decoded.push((index, Vec::new()));
                continue;
            }
            file.seek(SeekFrom::Start(offset))?;
            let mut jpeg = vec![0u8; len as usize];
            file.read_exact(&mut jpeg)?;
            let thumb = encoder::thumbnail_jpeg(&jpeg, PREVIEW_W, PREVIEW_H).unwrap_or_default();
            decoded.push((index, thumb));
        }
        if let Ok(mut guard) = PREVIEW.lock() {
            if let Some(cache) = guard.as_mut().filter(|cache| cache.path == path) {
                for (index, thumb) in decoded {
                    if let Some(slot) = cache.thumbs.get_mut(index as usize) {
                        if slot.is_none() {
                            *slot = Some(thumb);
                        }
                    }
                }
            }
        }
    }

    let guard = PREVIEW.lock().map_err(|_| anyhow::anyhow!("preview lock"))?;
    let Some(cache) = guard.as_ref().filter(|cache| cache.path == path) else {
        bail!("preview was replaced");
    };
    let start = start.min(frame_count);
    let end = (start + count).min(frame_count);
    let frames = (start..end)
        .map(|index| match cache.thumbs.get(index as usize).and_then(|t| t.as_ref()) {
            Some(jpeg) if !jpeg.is_empty() => jpeg_to_base64(jpeg),
            _ => String::new(),
        })
        .collect();
    Ok(PreviewBatch {
        duration_secs,
        frame_count,
        start,
        frames,
    })
}

fn ensure_preview(path: &Path) -> Result<()> {
    if let Ok(guard) = PREVIEW.lock() {
        if guard.as_ref().is_some_and(|cache| cache.path == path) {
            return Ok(());
        }
    }
    let data = std::fs::read(path)?;
    let index = avi::index_mjpeg_avi(&data)?;
    let frame_count = index.spans.len();
    let duration_secs = frame_count as f64 * index.us_per_frame.max(1) as f64 / 1_000_000.0;
    let mut guard = PREVIEW.lock().map_err(|_| anyhow::anyhow!("preview lock"))?;
    if guard.as_ref().is_some_and(|cache| cache.path == path) {
        return Ok(());
    }
    *guard = Some(PreviewCache {
        path: path.to_path_buf(),
        duration_secs,
        spans: index
            .spans
            .into_iter()
            .map(|(offset, len)| (offset as u64, len as u32))
            .collect(),
        thumbs: vec![None; frame_count],
    });
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use crate::capture::avi::write_mjpeg_avi;
    use crate::capture::encoder::encode_frame;
    use crate::capture::frame::Frame;

    use super::*;

    #[test]
    fn preview_returns_scaled_frames_in_order() {
        let mut bgra = vec![0u8; 32 * 32 * 4];
        for (i, px) in bgra.chunks_mut(4).enumerate() {
            px[2] = (i % 200) as u8;
            px[3] = 255;
        }
        let frame = Frame {
            width: 32,
            height: 32,
            bgra,
        };
        let encoded = encode_frame(&frame, 32, 32, 70, 0).unwrap();
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("Afterpiece");
        std::fs::create_dir(&folder).unwrap();
        let path = folder.join("clip.avi");
        let frames = vec![
            Arc::new(encoded.clone()),
            Arc::new(encoded.clone()),
            Arc::new(encoded),
        ];
        write_mjpeg_avi(&path, &frames, 30, None).unwrap();
        let first = preview(folder.to_str().unwrap(), path.to_str().unwrap(), 0, 2).unwrap();
        assert_eq!(first.frame_count, 3);
        assert_eq!(first.start, 0);
        assert_eq!(first.frames.len(), 2);
        assert!(first.frames.iter().all(|frame| !frame.is_empty()));
        let rest = preview(folder.to_str().unwrap(), path.to_str().unwrap(), 2, 6).unwrap();
        assert_eq!(rest.start, 2);
        assert_eq!(rest.frames.len(), 1);
        assert!((first.duration_secs - 0.1).abs() < 0.02);
    }
}

fn info_from(path: &Path, clip: &ParsedAvi) -> PlaybackInfo {
    let frame_count = clip.frames.len() as u32;
    let duration_secs = frame_count as f64 * clip.us_per_frame.max(1) as f64 / 1_000_000.0;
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
