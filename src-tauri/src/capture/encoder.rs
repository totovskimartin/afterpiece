use anyhow::{Context, Result};
use image::codecs::jpeg::JpegEncoder;
use image::{imageops, RgbImage};

use super::frame::{EncodedFrame, Frame};

pub fn encode_frame(
    frame: &Frame,
    target_w: u32,
    target_h: u32,
    quality: u8,
    pts_ms: u64,
) -> Result<EncodedFrame> {
    let src_w = frame.width.max(1);
    let src_h = frame.height.max(1);
    let mut rgb = vec![0u8; src_w as usize * src_h as usize * 3];
    let pixels = (src_w as usize * src_h as usize).min(frame.bgra.len() / 4);
    for i in 0..pixels {
        let src = i * 4;
        let dst = i * 3;
        rgb[dst] = frame.bgra[src + 2];
        rgb[dst + 1] = frame.bgra[src + 1];
        rgb[dst + 2] = frame.bgra[src];
    }
    let img = RgbImage::from_raw(src_w, src_h, rgb).context("rgb buffer")?;
    let (tw, th) = (target_w.max(2) & !1, target_h.max(2) & !1);
    let resized = if tw == src_w && th == src_h {
        img
    } else {
        imageops::resize(&img, tw, th, imageops::FilterType::Triangle)
    };
    let mut jpeg = Vec::with_capacity((tw * th / 4) as usize);
    let mut encoder = JpegEncoder::new_with_quality(&mut jpeg, quality.clamp(40, 95));
    encoder
        .encode(resized.as_raw(), tw, th, image::ExtendedColorType::Rgb8)
        .context("jpeg encode")?;
    Ok(EncodedFrame {
        jpeg,
        h264: Vec::new(),
        hevc: false,
        keyframe: false,
        pts_ms,
        width: tw,
        height: th,
    })
}

pub fn thumbnail_bgra(bgra: &[u8], width: u32, height: u32, out_w: u32, out_h: u32) -> Result<Vec<u8>> {
    let pixels = (width as usize).saturating_mul(height as usize);
    if width == 0 || height == 0 || bgra.len() < pixels.saturating_mul(4) {
        anyhow::bail!("frame is empty");
    }
    let mut rgb = Vec::with_capacity(pixels * 3);
    for px in bgra[..pixels * 4].chunks_exact(4) {
        rgb.push(px[2]);
        rgb.push(px[1]);
        rgb.push(px[0]);
    }
    let img = RgbImage::from_raw(width, height, rgb).context("rgb frame")?;
    encode_thumbnail(&image::DynamicImage::ImageRgb8(img), out_w, out_h)
}

pub fn thumbnail_jpeg(source_jpeg: &[u8], width: u32, height: u32) -> Result<Vec<u8>> {
    let img = image::load_from_memory(source_jpeg).context("decode jpeg for thumbnail")?;
    encode_thumbnail(&img, width, height)
}

fn encode_thumbnail(img: &image::DynamicImage, width: u32, height: u32) -> Result<Vec<u8>> {
    let thumb = img.resize_to_fill(width.max(2), height.max(2), imageops::FilterType::Triangle);
    let rgb = thumb.to_rgb8();
    let mut out = Vec::new();
    let mut encoder = JpegEncoder::new_with_quality(&mut out, 72);
    encoder
        .encode(
            rgb.as_raw(),
            rgb.width(),
            rgb.height(),
            image::ExtendedColorType::Rgb8,
        )
        .context("thumbnail jpeg")?;
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodes_jpeg() {
        let mut bgra = vec![0u8; 64 * 64 * 4];
        for (i, chunk) in bgra.chunks_mut(4).enumerate() {
            chunk[0] = 40;
            chunk[1] = 80;
            chunk[2] = (i % 255) as u8;
            chunk[3] = 255;
        }
        let frame = Frame {
            width: 64,
            height: 64,
            bgra,
        };
        let encoded = encode_frame(&frame, 32, 32, 75, 0).unwrap();
        assert!(encoded.jpeg.starts_with(&[0xFF, 0xD8]));
        assert_eq!(encoded.width, 32);
        assert_eq!(encoded.height, 32);
        let thumb = thumbnail_jpeg(&encoded.jpeg, 48, 27).unwrap();
        assert!(thumb.starts_with(&[0xFF, 0xD8]));
        assert!(thumb.len() > 32);
    }
}
