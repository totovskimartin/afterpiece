use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::Path;
use std::sync::Arc;

use anyhow::{bail, Context, Result};

use super::frame::EncodedFrame;

pub struct AudioTrack {
    pub sample_rate: u32,
    pub channels: u16,
    pub pcm_i16: Vec<i16>,
}

pub fn write_mjpeg_avi(
    path: &Path,
    frames: &[Arc<EncodedFrame>],
    fps: u32,
    audio: Option<&AudioTrack>,
) -> Result<u64> {
    if frames.is_empty() {
        bail!("no frames to save");
    }
    let fps = fps.max(1);
    let width = frames[0].width;
    let height = frames[0].height;
    let mut file = BufWriter::new(File::create(path).context("create avi")?);

    let has_audio = audio
        .map(|a| !a.pcm_i16.is_empty() && a.sample_rate > 0 && a.channels > 0)
        .unwrap_or(false);
    let streams: u32 = if has_audio { 2 } else { 1 };

    let mut movi: Vec<u8> = Vec::new();
    let mut idx: Vec<u8> = Vec::new();
    let mut max_video = 0u32;
    let mut audio_cursor = 0usize;
    let samples_per_frame = if has_audio {
        let a = audio.unwrap();
        ((a.sample_rate as u64 * a.channels as u64) / fps as u64) as usize
    } else {
        0
    };

    for frame in frames {
        let jpeg = &frame.jpeg;
        let offset = movi.len() as u32;
        write_fourcc(&mut movi, *b"00dc");
        write_u32(&mut movi, jpeg.len() as u32);
        movi.extend_from_slice(jpeg);
        if jpeg.len() % 2 == 1 {
            movi.push(0);
        }
        write_index(&mut idx, *b"00dc", 0x10, offset, jpeg.len() as u32);
        max_video = max_video.max(jpeg.len() as u32);

        if has_audio {
            let a = audio.unwrap();
            let remaining = a.pcm_i16.len().saturating_sub(audio_cursor);
            let take = samples_per_frame.min(remaining);
            let slice = &a.pcm_i16[audio_cursor..audio_cursor + take];
            audio_cursor += take;
            let bytes = i16_to_le_bytes(slice);
            let a_off = movi.len() as u32;
            write_fourcc(&mut movi, *b"01wb");
            write_u32(&mut movi, bytes.len() as u32);
            movi.extend_from_slice(&bytes);
            if bytes.len() % 2 == 1 {
                movi.push(0);
            }
            write_index(&mut idx, *b"01wb", 0x10, a_off, bytes.len() as u32);
        }
    }

    if has_audio {
        let a = audio.unwrap();
        if audio_cursor < a.pcm_i16.len() {
            let bytes = i16_to_le_bytes(&a.pcm_i16[audio_cursor..]);
            let a_off = movi.len() as u32;
            write_fourcc(&mut movi, *b"01wb");
            write_u32(&mut movi, bytes.len() as u32);
            movi.extend_from_slice(&bytes);
            if bytes.len() % 2 == 1 {
                movi.push(0);
            }
            write_index(&mut idx, *b"01wb", 0x10, a_off, bytes.len() as u32);
        }
    }

    let micro_per_frame = 1_000_000u32 / fps;
    let mut hdrl = Vec::new();
    write_avih(
        &mut hdrl,
        micro_per_frame,
        max_video,
        frames.len() as u32,
        streams,
        width,
        height,
    );
    write_video_strl(&mut hdrl, fps, frames.len() as u32, width, height, max_video);
    if has_audio {
        let a = audio.unwrap();
        write_audio_strl(
            &mut hdrl,
            a.sample_rate,
            a.channels,
            a.pcm_i16.len() as u32 / a.channels.max(1) as u32,
        );
    }

    let hdrl_size = 4 + hdrl.len();
    let movi_size = 4 + movi.len();
    let idx_size = 8 + idx.len();
    let riff_size = 4 + (8 + hdrl_size) + (8 + movi_size) + idx_size;

    file.write_all(b"RIFF")?;
    write_u32_io(&mut file, riff_size as u32)?;
    file.write_all(b"AVI ")?;
    file.write_all(b"LIST")?;
    write_u32_io(&mut file, hdrl_size as u32)?;
    file.write_all(b"hdrl")?;
    file.write_all(&hdrl)?;
    file.write_all(b"LIST")?;
    write_u32_io(&mut file, movi_size as u32)?;
    file.write_all(b"movi")?;
    file.write_all(&movi)?;
    file.write_all(b"idx1")?;
    write_u32_io(&mut file, idx.len() as u32)?;
    file.write_all(&idx)?;
    file.flush()?;
    Ok(riff_size as u64 + 8)
}

#[derive(Debug, Clone)]
pub struct ParsedAvi {
    pub fps: u32,
    pub width: u32,
    pub height: u32,
    pub frames: Vec<Vec<u8>>,
    pub pcm_i16: Vec<i16>,
    pub sample_rate: u32,
    pub channels: u16,
}

pub fn parse_mjpeg_avi(data: &[u8]) -> Result<ParsedAvi> {
    if data.len() < 12 || &data[0..4] != b"RIFF" || &data[8..12] != b"AVI " {
        bail!("not an AVI file");
    }
    let mut fps = 30u32;
    let mut width = 0u32;
    let mut height = 0u32;
    let mut sample_rate = 0u32;
    let mut channels = 0u16;
    let mut frames = Vec::new();
    let mut pcm_i16 = Vec::new();
    let mut i = 12usize;
    while i + 8 <= data.len() {
        let cc = [data[i], data[i + 1], data[i + 2], data[i + 3]];
        let size = u32::from_le_bytes(data[i + 4..i + 8].try_into().unwrap()) as usize;
        let body = i + 8;
        let end = (body + size).min(data.len());
        if &cc == b"LIST" && end.saturating_sub(body) >= 4 {
            let list = &data[body..body + 4];
            if list == b"movi" {
                parse_movi(&data[body + 4..end], &mut frames, &mut pcm_i16);
            } else if list == b"hdrl" {
                parse_hdrl(&data[body + 4..end], &mut fps, &mut width, &mut height, &mut sample_rate, &mut channels);
            }
        } else if &cc == b"idx1" {
            break;
        }
        i = body + size + (size % 2);
    }
    if frames.is_empty() {
        bail!("no video frames in AVI");
    }
    if width == 0 || height == 0 {
        width = width.max(1);
        height = height.max(1);
    }
    Ok(ParsedAvi {
        fps: fps.max(1),
        width,
        height,
        frames,
        pcm_i16,
        sample_rate,
        channels,
    })
}

fn parse_hdrl(
    data: &[u8],
    fps: &mut u32,
    width: &mut u32,
    height: &mut u32,
    sample_rate: &mut u32,
    channels: &mut u16,
) {
    let mut i = 0usize;
    while i + 8 <= data.len() {
        let cc = &data[i..i + 4];
        let size = u32::from_le_bytes(data[i + 4..i + 8].try_into().unwrap()) as usize;
        let body = i + 8;
        let end = (body + size).min(data.len());
        if cc == b"avih" && end.saturating_sub(body) >= 40 {
            let micro = u32::from_le_bytes(data[body..body + 4].try_into().unwrap()).max(1);
            *fps = (1_000_000 / micro).max(1);
            *width = u32::from_le_bytes(data[body + 32..body + 36].try_into().unwrap());
            *height = u32::from_le_bytes(data[body + 36..body + 40].try_into().unwrap());
        } else if cc == b"strf" && end.saturating_sub(body) >= 16 && data[body] == 1 && data[body + 1] == 0 {
            *channels = u16::from_le_bytes(data[body + 2..body + 4].try_into().unwrap());
            *sample_rate = u32::from_le_bytes(data[body + 4..body + 8].try_into().unwrap());
        } else if cc == b"LIST" && end.saturating_sub(body) >= 4 {
            parse_hdrl(&data[body + 4..end], fps, width, height, sample_rate, channels);
        }
        i = body + size + (size % 2);
    }
}

fn parse_movi(data: &[u8], frames: &mut Vec<Vec<u8>>, pcm: &mut Vec<i16>) {
    let mut i = 0usize;
    while i + 8 <= data.len() {
        let cc = &data[i..i + 4];
        let size = u32::from_le_bytes(data[i + 4..i + 8].try_into().unwrap()) as usize;
        let body = i + 8;
        let end = (body + size).min(data.len());
        if cc == b"00dc" {
            frames.push(data[body..end].to_vec());
        } else if cc == b"01wb" {
            let bytes = &data[body..end];
            for chunk in bytes.chunks_exact(2) {
                pcm.push(i16::from_le_bytes([chunk[0], chunk[1]]));
            }
        }
        i = body + size + (size % 2);
    }
}

fn write_fourcc(buf: &mut Vec<u8>, cc: [u8; 4]) {
    buf.extend_from_slice(&cc);
}

fn write_u32(buf: &mut Vec<u8>, v: u32) {
    buf.extend_from_slice(&v.to_le_bytes());
}

fn write_u16(buf: &mut Vec<u8>, v: u16) {
    buf.extend_from_slice(&v.to_le_bytes());
}

fn write_u32_io(w: &mut impl Write, v: u32) -> Result<()> {
    w.write_all(&v.to_le_bytes())?;
    Ok(())
}

fn write_index(buf: &mut Vec<u8>, cc: [u8; 4], flags: u32, offset: u32, size: u32) {
    write_fourcc(buf, cc);
    write_u32(buf, flags);
    write_u32(buf, offset);
    write_u32(buf, size);
}

fn write_avih(
    buf: &mut Vec<u8>,
    micro: u32,
    max_video: u32,
    frames: u32,
    streams: u32,
    width: u32,
    height: u32,
) {
    write_fourcc(buf, *b"avih");
    write_u32(buf, 56);
    write_u32(buf, micro);
    write_u32(buf, max_video.saturating_mul(1_000_000 / micro.max(1)));
    write_u32(buf, 0);
    write_u32(buf, 0x10 | 0x20);
    write_u32(buf, frames);
    write_u32(buf, 0);
    write_u32(buf, streams);
    write_u32(buf, max_video);
    write_u32(buf, width);
    write_u32(buf, height);
    write_u32(buf, 0);
    write_u32(buf, 0);
    write_u32(buf, 0);
    write_u32(buf, 0);
}

fn write_video_strl(buf: &mut Vec<u8>, fps: u32, frames: u32, width: u32, height: u32, max_video: u32) {
    let mut strl = Vec::new();
    write_fourcc(&mut strl, *b"strh");
    write_u32(&mut strl, 56);
    write_fourcc(&mut strl, *b"vids");
    write_fourcc(&mut strl, *b"MJPG");
    write_u32(&mut strl, 0);
    write_u16(&mut strl, 0);
    write_u16(&mut strl, 0);
    write_u32(&mut strl, 0);
    write_u32(&mut strl, 1);
    write_u32(&mut strl, fps);
    write_u32(&mut strl, 0);
    write_u32(&mut strl, frames);
    write_u32(&mut strl, max_video);
    write_u32(&mut strl, u32::MAX);
    write_u32(&mut strl, 0);
    write_u16(&mut strl, 0);
    write_u16(&mut strl, 0);
    write_u16(&mut strl, width as u16);
    write_u16(&mut strl, height as u16);

    write_fourcc(&mut strl, *b"strf");
    write_u32(&mut strl, 40);
    write_u32(&mut strl, 40);
    write_u32(&mut strl, width);
    write_u32(&mut strl, height);
    write_u16(&mut strl, 1);
    write_u16(&mut strl, 24);
    write_fourcc(&mut strl, *b"MJPG");
    write_u32(&mut strl, width.saturating_mul(height).saturating_mul(3));
    write_u32(&mut strl, 0);
    write_u32(&mut strl, 0);
    write_u32(&mut strl, 0);
    write_u32(&mut strl, 0);

    write_fourcc(buf, *b"LIST");
    write_u32(buf, (4 + strl.len()) as u32);
    write_fourcc(buf, *b"strl");
    buf.extend_from_slice(&strl);
}

fn write_audio_strl(buf: &mut Vec<u8>, sample_rate: u32, channels: u16, samples: u32) {
    let block = channels * 2;
    let mut strl = Vec::new();
    write_fourcc(&mut strl, *b"strh");
    write_u32(&mut strl, 56);
    write_fourcc(&mut strl, *b"auds");
    write_u32(&mut strl, 1);
    write_u32(&mut strl, 0);
    write_u16(&mut strl, 0);
    write_u16(&mut strl, 0);
    write_u32(&mut strl, 0);
    write_u32(&mut strl, 1);
    write_u32(&mut strl, sample_rate);
    write_u32(&mut strl, 0);
    write_u32(&mut strl, samples);
    write_u32(&mut strl, 4096);
    write_u32(&mut strl, u32::MAX);
    write_u32(&mut strl, block as u32);
    write_u16(&mut strl, 0);
    write_u16(&mut strl, 0);
    write_u16(&mut strl, 0);
    write_u16(&mut strl, 0);

    write_fourcc(&mut strl, *b"strf");
    write_u32(&mut strl, 16);
    write_u16(&mut strl, 1);
    write_u16(&mut strl, channels);
    write_u32(&mut strl, sample_rate);
    write_u32(&mut strl, sample_rate * block as u32);
    write_u16(&mut strl, block);
    write_u16(&mut strl, 16);

    write_fourcc(buf, *b"LIST");
    write_u32(buf, (4 + strl.len()) as u32);
    write_fourcc(buf, *b"strl");
    buf.extend_from_slice(&strl);
}

fn i16_to_le_bytes(samples: &[i16]) -> Vec<u8> {
    let mut out = Vec::with_capacity(samples.len() * 2);
    for s in samples {
        out.extend_from_slice(&s.to_le_bytes());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::capture::encoder::encode_frame;
    use crate::capture::frame::Frame;
    use std::sync::Arc;

    #[test]
    fn writes_riff_avi() {
        let mut bgra = vec![20u8; 48 * 32 * 4];
        for px in bgra.chunks_mut(4) {
            px[3] = 255;
        }
        let frame = Frame {
            width: 48,
            height: 32,
            bgra,
        };
        let encoded = encode_frame(&frame, 48, 32, 70, 0).unwrap();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("clip.avi");
        let frames = vec![Arc::new(encoded.clone()), Arc::new(encoded)];
        let bytes = write_mjpeg_avi(&path, &frames, 30, None).unwrap();
        let data = std::fs::read(&path).unwrap();
        assert!(bytes > 64);
        assert_eq!(&data[0..4], b"RIFF");
        assert_eq!(&data[8..12], b"AVI ");
        let parsed = parse_mjpeg_avi(&data).unwrap();
        assert_eq!(parsed.frames.len(), 2);
        assert_eq!(parsed.fps, 30);
        assert_eq!(parsed.width, 48);
        assert_eq!(parsed.height, 32);
        assert!(parsed.frames[0].starts_with(&[0xFF, 0xD8]));
    }
}
