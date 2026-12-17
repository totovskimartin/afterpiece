use std::path::Path;

use anyhow::{Context, Result};

use super::encoder;

pub const THUMB_W: u32 = 480;
pub const THUMB_H: u32 = 270;

pub fn jpeg_is_blank(jpeg: &[u8]) -> bool {
    let Ok(image) = image::load_from_memory(jpeg) else {
        return false;
    };
    super::mp4::picture_is_blank(image.to_rgb8().as_raw(), 3)
}

pub fn first_frame_thumbnail(path: &Path) -> Result<Vec<u8>> {
    let ext = path
        .extension()
        .and_then(|ext| ext.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    if ext == "avi" {
        let jpeg = super::avi::read_first_jpeg(path).context("first avi frame")?;
        return encoder::thumbnail_jpeg(&jpeg, THUMB_W, THUMB_H);
    }
    if ext == "mp4" {
        #[cfg(windows)]
        {
            let (width, height, bgra) = super::mp4::read_first_frame_bgra(path).context("first mp4 frame")?;
            return encoder::thumbnail_bgra(&bgra, width, height, THUMB_W, THUMB_H);
        }
    }
    anyhow::bail!("no picture in this clip")
}
