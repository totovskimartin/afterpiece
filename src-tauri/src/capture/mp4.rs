use std::fs::File;
use std::io::{Seek, SeekFrom, Write};
use std::path::Path;

use anyhow::{Context, Result};

use super::frame::EncodedFrame;

const TIMESCALE: u32 = 90_000;

pub struct AacTrack {
    pub sample_rate: u32,
    pub channels: u16,
    pub packets: Vec<Vec<u8>>,
    /// Shown in editors that list tracks by name.
    pub label: String,
}

/// The codec's parameter sets, taken from the stream: SPS and PPS for H.264,
/// and also VPS for HEVC.
#[derive(Default)]
struct ParamSets {
    hevc: bool,
    vps: Vec<u8>,
    sps: Vec<u8>,
    pps: Vec<u8>,
}

/// Writes the clip. The first audio track plays by default; any further ones
/// (the game and the microphone on their own) are alternatives a player
/// leaves off but an editor can pick up.
pub fn write_h264_mp4(
    path: &Path,
    frames: &[std::sync::Arc<EncodedFrame>],
    audio: &[AacTrack],
) -> Result<u64> {
    if frames.is_empty() || frames.iter().all(|frame| frame.h264.is_empty()) {
        anyhow::bail!("no encoded frames");
    }
    let width = frames[0].width.max(2) & !1;
    let height = frames[0].height.max(2) & !1;
    let mut samples = Vec::with_capacity(frames.len());
    let mut params = ParamSets {
        hevc: frames.iter().any(|frame| frame.hevc),
        ..Default::default()
    };
    for frame in frames {
        if frame.h264.is_empty() || frame.hevc != params.hevc {
            continue;
        }
        let avcc = to_length_prefixed(&frame.h264, &mut params);
        if avcc.is_empty() {
            continue;
        }
        samples.push(AvccSample {
            data: avcc,
            pts_ms: frame.pts_ms,
            keyframe: frame.keyframe || nal_key(&frame.h264, params.hevc),
        });
    }
    if samples.is_empty() {
        anyhow::bail!("no video samples");
    }
    if params.sps.is_empty() || params.pps.is_empty() || (params.hevc && params.vps.is_empty()) {
        anyhow::bail!("encoder did not provide sequence headers");
    }
    if !samples[0].keyframe {
        if let Some(index) = samples.iter().position(|sample| sample.keyframe) {
            samples.drain(0..index);
        }
    }
    if samples.is_empty() {
        anyhow::bail!("clip has no keyframe");
    }

    let mut file = File::create(path).context("create mp4")?;
    let ftyp = ftyp();
    file.write_all(&ftyp)?;
    let mdat_size_pos = file.stream_position()?;
    file.write_all(&[0, 0, 0, 0, b'm', b'd', b'a', b't'])?;
    let data_start = file.stream_position()?;
    let mut offsets = Vec::with_capacity(samples.len());
    let mut sizes = Vec::with_capacity(samples.len());
    for sample in &samples {
        offsets.push(file.stream_position()? as u32);
        file.write_all(&sample.data)?;
        sizes.push(sample.data.len() as u32);
    }
    let mut audio_offsets = vec![Vec::new(); audio.len()];
    let mut audio_sizes = vec![Vec::new(); audio.len()];
    for (index, track) in audio.iter().enumerate() {
        for packet in &track.packets {
            audio_offsets[index].push(file.stream_position()? as u32);
            file.write_all(packet)?;
            audio_sizes[index].push(packet.len() as u32);
        }
    }
    let data_end = file.stream_position()?;
    let mdat_size = (data_end - mdat_size_pos) as u32;
    file.seek(SeekFrom::Start(mdat_size_pos))?;
    file.write_all(&mdat_size.to_be_bytes())?;
    file.seek(SeekFrom::Start(data_end))?;

    let durations = sample_durations(&samples);
    let audio_writes: Vec<AudioWrite<'_>> = audio
        .iter()
        .enumerate()
        .map(|(index, track)| AudioWrite {
            track,
            offsets: &audio_offsets[index],
            sizes: &audio_sizes[index],
        })
        .collect();
    let moov = moov(width, height, &params, &durations, &sizes, &offsets, &samples, &audio_writes);
    file.write_all(&moov)?;
    file.flush()?;
    let _ = data_start;
    Ok(file.stream_position()?)
}

struct AvccSample {
    data: Vec<u8>,
    pts_ms: u64,
    keyframe: bool,
}

pub(crate) fn split_nals(bytes: &[u8]) -> Vec<&[u8]> {
    let mut markers = Vec::new();
    let mut i = 0;
    while i + 3 < bytes.len() {
        if bytes[i] == 0 && bytes[i + 1] == 0 && bytes[i + 2] == 1 {
            markers.push((i, i + 3));
            i += 3;
            continue;
        }
        if i + 4 <= bytes.len()
            && bytes[i] == 0
            && bytes[i + 1] == 0
            && bytes[i + 2] == 0
            && bytes[i + 3] == 1
        {
            markers.push((i, i + 4));
            i += 4;
            continue;
        }
        i += 1;
    }
    let mut nals = Vec::new();
    for (index, (_marker, start)) in markers.iter().copied().enumerate() {
        let end = markers
            .get(index + 1)
            .map(|(next, _)| *next)
            .unwrap_or(bytes.len());
        if end > start {
            nals.push(&bytes[start..end]);
        }
    }
    nals
}

/// Annex-B (start codes) to the length-prefixed form MP4 stores, taking the
/// parameter sets out into `params` (they go in the sample description).
fn to_length_prefixed(packet: &[u8], params: &mut ParamSets) -> Vec<u8> {
    let nals = split_nals(packet);
    if nals.is_empty() {
        return Vec::new();
    }
    let mut out = Vec::new();
    for nal in nals {
        if nal.is_empty() || (params.hevc && nal.len() < 2) {
            continue;
        }
        let keep = if params.hevc {
            match (nal[0] >> 1) & 0x3f {
                32 => set_once(&mut params.vps, nal),
                33 => set_once(&mut params.sps, nal),
                34 => set_once(&mut params.pps, nal),
                // Access unit delimiters and SEI carry nothing a player needs.
                35 | 39 | 40 => false,
                _ => true,
            }
        } else {
            match nal[0] & 0x1f {
                7 => set_once(&mut params.sps, nal),
                8 => set_once(&mut params.pps, nal),
                6 => false,
                _ => true,
            }
        };
        if !keep {
            continue;
        }
        out.extend_from_slice(&(nal.len() as u32).to_be_bytes());
        out.extend_from_slice(nal);
    }
    out
}

/// Stores the first copy of a parameter set; never keeps it in the sample.
fn set_once(slot: &mut Vec<u8>, nal: &[u8]) -> bool {
    if slot.is_empty() {
        *slot = nal.to_vec();
    }
    false
}

fn nal_key(packet: &[u8], hevc: bool) -> bool {
    split_nals(packet).iter().any(|nal| {
        let head = nal.first().copied().unwrap_or(0);
        if hevc {
            (16..=21).contains(&((head >> 1) & 0x3f))
        } else {
            head & 0x1f == 5
        }
    })
}

/// A NAL unit's payload without the emulation-prevention bytes (the 03 in
/// 00 00 03), so its bit fields can be read.
fn unescape(nal: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(nal.len());
    let mut zeros = 0;
    for &byte in nal {
        if zeros >= 2 && byte == 3 {
            zeros = 0;
            continue;
        }
        zeros = if byte == 0 { zeros + 1 } else { 0 };
        out.push(byte);
    }
    out
}

/// The HEVC decoder configuration record (`hvcC`), built from the stream's
/// VPS, SPS and PPS. Profile, tier and level are copied from the SPS.
fn hvcc(vps: &[u8], sps: &[u8], pps: &[u8]) -> Vec<u8> {
    let rbsp = unescape(sps);
    // Byte 2: VPS id, max sub-layers - 1, temporal id nesting. Bytes 3-14:
    // the general profile, tier and level, laid out as hvcC wants them.
    let mut ptl = [0u8; 12];
    if rbsp.len() >= 15 {
        ptl.copy_from_slice(&rbsp[3..15]);
    } else {
        ptl[0] = 0x01; // Main profile
        ptl[1] = 0x60; // compatible with Main and Main 10
        ptl[11] = 120; // level 4
    }
    let sub_layers = rbsp.get(2).map(|b| ((b >> 1) & 0x07) + 1).unwrap_or(1);
    let nesting = rbsp.get(2).map(|b| b & 1).unwrap_or(1);
    let mut body = vec![1];
    body.extend_from_slice(&ptl);
    body.extend_from_slice(&0xF000u16.to_be_bytes()); // min spatial segmentation: unknown
    body.push(0xFC); // parallelism: unknown
    body.push(0xFC | 1); // 4:2:0
    body.push(0xF8); // 8-bit luma
    body.push(0xF8); // 8-bit chroma
    body.extend_from_slice(&0u16.to_be_bytes()); // average frame rate: unknown
    // Variable frame rate, temporal layers, nesting, 4-byte NAL lengths.
    body.push((sub_layers.min(7) << 3) | (nesting << 2) | 3);
    body.push(3);
    for (kind, nal) in [(32u8, vps), (33, sps), (34, pps)] {
        body.push(0x80 | kind);
        body.extend_from_slice(&1u16.to_be_bytes());
        body.extend_from_slice(&(nal.len() as u16).to_be_bytes());
        body.extend_from_slice(nal);
    }
    body
}

fn sample_durations(samples: &[AvccSample]) -> Vec<u32> {
    let mut durations = Vec::with_capacity(samples.len());
    for index in 0..samples.len() {
        let delta_ms = if index + 1 < samples.len() {
            samples[index + 1]
                .pts_ms
                .saturating_sub(samples[index].pts_ms)
                .max(1)
        } else if index > 0 {
            samples[index]
                .pts_ms
                .saturating_sub(samples[index - 1].pts_ms)
                .max(1)
        } else {
            16
        };
        let ticks = ((delta_ms * TIMESCALE as u64) / 1000).max(1) as u32;
        durations.push(ticks);
    }
    durations
}

fn ftyp() -> Vec<u8> {
    let mut body = Vec::new();
    body.extend_from_slice(b"isom");
    body.extend_from_slice(&0u32.to_be_bytes());
    body.extend_from_slice(b"isom");
    body.extend_from_slice(b"iso2");
    body.extend_from_slice(b"avc1");
    body.extend_from_slice(b"mp41");
    box_wrap(b"ftyp", &body)
}

struct AudioWrite<'a> {
    track: &'a AacTrack,
    offsets: &'a [u32],
    sizes: &'a [u32],
}

fn moov(
    width: u32,
    height: u32,
    params: &ParamSets,
    durations: &[u32],
    sizes: &[u32],
    offsets: &[u32],
    samples: &[AvccSample],
    audio: &[AudioWrite<'_>],
) -> Vec<u8> {
    let duration = durations.iter().map(|d| *d as u64).sum::<u64>();
    let video_ms = duration * 1000 / TIMESCALE as u64;
    let audio_ms = audio
        .iter()
        .map(|audio| audio.track.packets.len() as u64 * 1024 * 1000 / audio.track.sample_rate.max(1) as u64)
        .max()
        .unwrap_or(0);
    let movie_ms = video_ms.max(audio_ms);
    let mut mvhd = Vec::new();
    mvhd.extend_from_slice(&[0, 0, 0, 0]);
    mvhd.extend_from_slice(&0u32.to_be_bytes());
    mvhd.extend_from_slice(&0u32.to_be_bytes());
    mvhd.extend_from_slice(&1000u32.to_be_bytes());
    mvhd.extend_from_slice(&(movie_ms as u32).to_be_bytes());
    mvhd.extend_from_slice(&0x00010000u32.to_be_bytes());
    mvhd.extend_from_slice(&0x0100u16.to_be_bytes());
    mvhd.extend_from_slice(&0u16.to_be_bytes());
    mvhd.extend_from_slice(&0u32.to_be_bytes());
    mvhd.extend_from_slice(&0u32.to_be_bytes());
    mvhd.extend_from_slice(&[
        0x00, 0x01, 0x00, 0x00, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0x00, 0x01, 0x00, 0x00, 0, 0, 0, 0,
        0, 0, 0, 0, 0, 0, 0, 0, 0x40, 0, 0, 0,
    ]);
    mvhd.extend_from_slice(&[0u8; 24]);
    mvhd.extend_from_slice(&(2 + audio.len() as u32).to_be_bytes());

    let trak = trak(width, height, params, durations, sizes, offsets, samples, duration);
    let mut body = box_wrap(b"mvhd", &mvhd);
    body.extend_from_slice(&trak);
    let grouped = audio.len() > 1;
    for (index, audio) in audio.iter().enumerate() {
        body.extend_from_slice(&audio_trak(
            audio.track,
            2 + index as u32,
            index == 0,
            grouped,
            audio.offsets,
            audio.sizes,
        ));
    }
    box_wrap(b"moov", &body)
}

/// `enabled`: played by default. `grouped`: one of several alternative audio
/// tracks, of which players play only the enabled one.
fn audio_trak(track: &AacTrack, id: u32, enabled: bool, grouped: bool, offsets: &[u32], sizes: &[u32]) -> Vec<u8> {
    let rate = track.sample_rate.max(1);
    let duration = track.packets.len() as u64 * 1024;
    let mut tkhd = vec![0, 0, 0, if enabled { 3 } else { 2 }];
    tkhd.extend_from_slice(&0u32.to_be_bytes());
    tkhd.extend_from_slice(&0u32.to_be_bytes());
    tkhd.extend_from_slice(&id.to_be_bytes());
    tkhd.extend_from_slice(&0u32.to_be_bytes());
    tkhd.extend_from_slice(&((duration * 1000 / rate as u64) as u32).to_be_bytes());
    tkhd.extend_from_slice(&0u64.to_be_bytes());
    tkhd.extend_from_slice(&0u16.to_be_bytes());
    tkhd.extend_from_slice(&(if grouped { 1u16 } else { 0 }).to_be_bytes());
    tkhd.extend_from_slice(&0x0100u16.to_be_bytes());
    tkhd.extend_from_slice(&0u16.to_be_bytes());
    tkhd.extend_from_slice(&[
        0x00, 0x01, 0x00, 0x00, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0x00, 0x01, 0x00, 0x00, 0, 0, 0, 0,
        0, 0, 0, 0, 0, 0, 0, 0, 0x40, 0, 0, 0,
    ]);
    tkhd.extend_from_slice(&0u32.to_be_bytes());
    tkhd.extend_from_slice(&0u32.to_be_bytes());

    let mut mdhd = vec![0, 0, 0, 0];
    mdhd.extend_from_slice(&0u32.to_be_bytes());
    mdhd.extend_from_slice(&0u32.to_be_bytes());
    mdhd.extend_from_slice(&rate.to_be_bytes());
    mdhd.extend_from_slice(&(duration as u32).to_be_bytes());
    mdhd.extend_from_slice(&0x55c4u16.to_be_bytes());
    mdhd.extend_from_slice(&0u16.to_be_bytes());

    let mut hdlr = vec![0, 0, 0, 0];
    hdlr.extend_from_slice(&0u32.to_be_bytes());
    hdlr.extend_from_slice(b"soun");
    hdlr.extend_from_slice(&[0u8; 12]);
    let label = if track.label.is_empty() { "SoundHandler" } else { &track.label };
    hdlr.extend_from_slice(label.as_bytes());
    hdlr.push(0);

    let mut smhd = vec![0, 0, 0, 0];
    smhd.extend_from_slice(&0u16.to_be_bytes());
    smhd.extend_from_slice(&0u16.to_be_bytes());

    let mut dref = vec![0, 0, 0, 0];
    dref.extend_from_slice(&1u32.to_be_bytes());
    dref.extend_from_slice(&box_wrap(b"url ", &[0, 0, 0, 1]));
    let dinf = box_wrap(b"dinf", &box_wrap(b"dref", &dref));

    let stsd = box_wrap(b"stsd", &mp4a(track));
    let ticks = vec![1024u32; track.packets.len()];
    let stts = box_wrap(b"stts", &stts(&ticks));
    let stsc = box_wrap(b"stsc", &stsc(track.packets.len() as u32));
    let stsz = box_wrap(b"stsz", &stsz(sizes));
    let stco = box_wrap(b"stco", &stco(offsets));
    let mut stbl = stsd;
    stbl.extend_from_slice(&stts);
    stbl.extend_from_slice(&stsc);
    stbl.extend_from_slice(&stsz);
    stbl.extend_from_slice(&stco);

    let mut minf = box_wrap(b"smhd", &smhd);
    minf.extend_from_slice(&dinf);
    minf.extend_from_slice(&box_wrap(b"stbl", &stbl));
    let mut mdia = box_wrap(b"mdhd", &mdhd);
    mdia.extend_from_slice(&box_wrap(b"hdlr", &hdlr));
    mdia.extend_from_slice(&box_wrap(b"minf", &minf));
    let mut body = box_wrap(b"tkhd", &tkhd);
    body.extend_from_slice(&mdia);
    box_wrap(b"trak", &body)
}

fn mp4a(track: &AacTrack) -> Vec<u8> {
    let mut body = vec![0, 0, 0, 0, 0, 0, 0, 1];
    let mut sample = vec![0u8; 6];
    sample.extend_from_slice(&1u16.to_be_bytes());
    sample.extend_from_slice(&[0u8; 8]);
    sample.extend_from_slice(&track.channels.max(1).to_be_bytes());
    sample.extend_from_slice(&16u16.to_be_bytes());
    sample.extend_from_slice(&0u16.to_be_bytes());
    sample.extend_from_slice(&0u16.to_be_bytes());
    sample.extend_from_slice(&(track.sample_rate.max(1) << 16).to_be_bytes());
    sample.extend_from_slice(&box_wrap(b"esds", &esds(track)));
    body.extend_from_slice(&box_wrap(b"mp4a", &sample));
    body
}

fn esds(track: &AacTrack) -> Vec<u8> {
    let rate_index = match track.sample_rate {
        96_000 => 0,
        88_200 => 1,
        64_000 => 2,
        48_000 => 3,
        44_100 => 4,
        32_000 => 5,
        24_000 => 6,
        22_050 => 7,
        16_000 => 8,
        12_000 => 9,
        11_025 => 10,
        8_000 => 11,
        _ => 3,
    };
    let channels = (track.channels.max(1) as u16).min(7);
    let mut asc = 0u16;
    asc |= 2 << 11;
    asc |= (rate_index as u16) << 7;
    asc |= channels << 3;
    let specific = [((asc >> 8) as u8), (asc as u8)];
    let bitrate = 160_000u32;
    let mut dec = vec![0x40, 0x15, 0, 0, 0];
    dec.extend_from_slice(&bitrate.to_be_bytes());
    dec.extend_from_slice(&bitrate.to_be_bytes());
    dec.extend_from_slice(&descriptor(0x05, &specific));
    let mut es = vec![0, 0, 0];
    es.extend_from_slice(&descriptor(0x04, &dec));
    es.extend_from_slice(&descriptor(0x06, &[0x02]));
    let mut body = vec![0, 0, 0, 0];
    body.extend_from_slice(&descriptor(0x03, &es));
    body
}

fn descriptor(tag: u8, payload: &[u8]) -> Vec<u8> {
    let mut out = vec![tag];
    let len = payload.len();
    if len < 128 {
        out.push(len as u8);
    } else {
        out.push(0x80 | ((len >> 21) as u8));
        out.push(0x80 | ((len >> 14) as u8));
        out.push(0x80 | ((len >> 7) as u8));
        out.push((len & 0x7f) as u8);
    }
    out.extend_from_slice(payload);
    out
}

fn trak(
    width: u32,
    height: u32,
    params: &ParamSets,
    durations: &[u32],
    sizes: &[u32],
    offsets: &[u32],
    samples: &[AvccSample],
    duration: u64,
) -> Vec<u8> {
    let mut tkhd = vec![0, 0, 0, 3];
    tkhd.extend_from_slice(&0u32.to_be_bytes());
    tkhd.extend_from_slice(&0u32.to_be_bytes());
    tkhd.extend_from_slice(&1u32.to_be_bytes());
    tkhd.extend_from_slice(&0u32.to_be_bytes());
    tkhd.extend_from_slice(&((duration * 1000 / TIMESCALE as u64) as u32).to_be_bytes());
    tkhd.extend_from_slice(&0u64.to_be_bytes());
    tkhd.extend_from_slice(&0u16.to_be_bytes());
    tkhd.extend_from_slice(&0u16.to_be_bytes());
    tkhd.extend_from_slice(&0u16.to_be_bytes());
    tkhd.extend_from_slice(&0u16.to_be_bytes());
    tkhd.extend_from_slice(&[
        0x00, 0x01, 0x00, 0x00, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0x00, 0x01, 0x00, 0x00, 0, 0, 0, 0,
        0, 0, 0, 0, 0, 0, 0, 0, 0x40, 0, 0, 0,
    ]);
    tkhd.extend_from_slice(&(width << 16).to_be_bytes());
    tkhd.extend_from_slice(&(height << 16).to_be_bytes());

    let mdia = mdia(width, height, params, durations, sizes, offsets, samples, duration);
    let mut body = box_wrap(b"tkhd", &tkhd);
    body.extend_from_slice(&mdia);
    box_wrap(b"trak", &body)
}

fn mdia(
    width: u32,
    height: u32,
    params: &ParamSets,
    durations: &[u32],
    sizes: &[u32],
    offsets: &[u32],
    samples: &[AvccSample],
    duration: u64,
) -> Vec<u8> {
    let mut mdhd = vec![0, 0, 0, 0];
    mdhd.extend_from_slice(&0u32.to_be_bytes());
    mdhd.extend_from_slice(&0u32.to_be_bytes());
    mdhd.extend_from_slice(&TIMESCALE.to_be_bytes());
    mdhd.extend_from_slice(&(duration as u32).to_be_bytes());
    mdhd.extend_from_slice(&0x55c4u16.to_be_bytes());
    mdhd.extend_from_slice(&0u16.to_be_bytes());

    let mut hdlr = vec![0, 0, 0, 0];
    hdlr.extend_from_slice(&0u32.to_be_bytes());
    hdlr.extend_from_slice(b"vide");
    hdlr.extend_from_slice(&[0u8; 12]);
    hdlr.extend_from_slice(b"VideoHandler\0");

    let minf = minf(width, height, params, durations, sizes, offsets, samples);
    let mut body = box_wrap(b"mdhd", &mdhd);
    body.extend_from_slice(&box_wrap(b"hdlr", &hdlr));
    body.extend_from_slice(&minf);
    box_wrap(b"mdia", &body)
}

fn minf(
    width: u32,
    height: u32,
    params: &ParamSets,
    durations: &[u32],
    sizes: &[u32],
    offsets: &[u32],
    samples: &[AvccSample],
) -> Vec<u8> {
    let mut vmhd = vec![0, 0, 0, 1];
    vmhd.extend_from_slice(&0u16.to_be_bytes());
    vmhd.extend_from_slice(&0u16.to_be_bytes());
    vmhd.extend_from_slice(&0u16.to_be_bytes());
    vmhd.extend_from_slice(&0u16.to_be_bytes());

    let mut dref = vec![0, 0, 0, 0];
    dref.extend_from_slice(&1u32.to_be_bytes());
    let url = box_wrap(b"url ", &[0, 0, 0, 1]);
    dref.extend_from_slice(&url);
    let dinf = box_wrap(b"dinf", &box_wrap(b"dref", &dref));
    let stbl = stbl(width, height, params, durations, sizes, offsets, samples);
    let mut body = box_wrap(b"vmhd", &vmhd);
    body.extend_from_slice(&dinf);
    body.extend_from_slice(&stbl);
    box_wrap(b"minf", &body)
}

fn stbl(
    width: u32,
    height: u32,
    params: &ParamSets,
    durations: &[u32],
    sizes: &[u32],
    offsets: &[u32],
    samples: &[AvccSample],
) -> Vec<u8> {
    let stsd = box_wrap(b"stsd", &stsd(width, height, params));
    let stts = box_wrap(b"stts", &stts(durations));
    let stsc = box_wrap(b"stsc", &stsc(samples.len() as u32));
    let stsz = box_wrap(b"stsz", &stsz(sizes));
    let stco = box_wrap(b"stco", &stco(offsets));
    let stss = box_wrap(b"stss", &stss(samples));
    let mut body = stsd;
    body.extend_from_slice(&stts);
    body.extend_from_slice(&stss);
    body.extend_from_slice(&stsc);
    body.extend_from_slice(&stsz);
    body.extend_from_slice(&stco);
    box_wrap(b"stbl", &body)
}

fn stsd(width: u32, height: u32, params: &ParamSets) -> Vec<u8> {
    let mut body = vec![0, 0, 0, 0, 0, 0, 0, 1];
    let (entry, name, config_kind, config): (&[u8; 4], &[u8; 5], &[u8; 4], Vec<u8>) = if params.hevc {
        (b"hvc1", b"HEVC ", b"hvcC", hvcc(&params.vps, &params.sps, &params.pps))
    } else {
        (b"avc1", b"AVC1 ", b"avcC", avcc(&params.sps, &params.pps))
    };
    let mut avc1 = vec![0u8; 6];
    avc1.extend_from_slice(&1u16.to_be_bytes());
    avc1.extend_from_slice(&[0u8; 16]);
    avc1.extend_from_slice(&(width as u16).to_be_bytes());
    avc1.extend_from_slice(&(height as u16).to_be_bytes());
    avc1.extend_from_slice(&0x00480000u32.to_be_bytes());
    avc1.extend_from_slice(&0x00480000u32.to_be_bytes());
    avc1.extend_from_slice(&0u32.to_be_bytes());
    avc1.extend_from_slice(&1u16.to_be_bytes());
    let mut compressor = [0u8; 32];
    compressor[0] = 5;
    compressor[1..6].copy_from_slice(name);
    avc1.extend_from_slice(&compressor);
    avc1.extend_from_slice(&0x0018u16.to_be_bytes());
    avc1.extend_from_slice(&0xffffu16.to_be_bytes());
    avc1.extend_from_slice(&box_wrap(config_kind, &config));
    body.extend_from_slice(&box_wrap(entry, &avc1));
    body
}

fn avcc(sps: &[u8], pps: &[u8]) -> Vec<u8> {
    let profile = *sps.get(1).unwrap_or(&0x64);
    let compat = *sps.get(2).unwrap_or(&0);
    let level = *sps.get(3).unwrap_or(&0x1f);
    let mut body = vec![1, profile, compat, level, 0xff, 0xe1];
    body.extend_from_slice(&(sps.len() as u16).to_be_bytes());
    body.extend_from_slice(sps);
    body.push(1);
    body.extend_from_slice(&(pps.len() as u16).to_be_bytes());
    body.extend_from_slice(pps);
    body
}

fn stts(durations: &[u32]) -> Vec<u8> {
    let mut runs: Vec<(u32, u32)> = Vec::new();
    for duration in durations {
        if let Some(last) = runs.last_mut() {
            if last.1 == *duration {
                last.0 += 1;
                continue;
            }
        }
        runs.push((1, *duration));
    }
    let mut body = vec![0, 0, 0, 0];
    body.extend_from_slice(&(runs.len() as u32).to_be_bytes());
    for (count, duration) in runs {
        body.extend_from_slice(&count.to_be_bytes());
        body.extend_from_slice(&duration.to_be_bytes());
    }
    body
}

fn stsc(count: u32) -> Vec<u8> {
    let mut body = vec![0, 0, 0, 0];
    body.extend_from_slice(&1u32.to_be_bytes());
    body.extend_from_slice(&1u32.to_be_bytes());
    body.extend_from_slice(&count.to_be_bytes());
    body.extend_from_slice(&1u32.to_be_bytes());
    body
}

fn stsz(sizes: &[u32]) -> Vec<u8> {
    let mut body = vec![0, 0, 0, 0];
    body.extend_from_slice(&0u32.to_be_bytes());
    body.extend_from_slice(&(sizes.len() as u32).to_be_bytes());
    for size in sizes {
        body.extend_from_slice(&size.to_be_bytes());
    }
    body
}

fn stco(offsets: &[u32]) -> Vec<u8> {
    let mut body = vec![0, 0, 0, 0];
    body.extend_from_slice(&(offsets.len() as u32).to_be_bytes());
    for offset in offsets {
        body.extend_from_slice(&offset.to_be_bytes());
    }
    body
}

fn stss(samples: &[AvccSample]) -> Vec<u8> {
    let keys: Vec<u32> = samples
        .iter()
        .enumerate()
        .filter(|(_, sample)| sample.keyframe)
        .map(|(index, _)| index as u32 + 1)
        .collect();
    let keys = if keys.is_empty() { vec![1] } else { keys };
    let mut body = vec![0, 0, 0, 0];
    body.extend_from_slice(&(keys.len() as u32).to_be_bytes());
    for key in keys {
        body.extend_from_slice(&key.to_be_bytes());
    }
    body
}

fn box_wrap(kind: &[u8; 4], body: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(8 + body.len());
    out.extend_from_slice(&((8 + body.len()) as u32).to_be_bytes());
    out.extend_from_slice(kind);
    out.extend_from_slice(body);
    out
}

#[cfg(windows)]
pub fn read_first_frame_bgra(path: &Path) -> Result<(u32, u32, Vec<u8>)> {
    use std::os::windows::ffi::OsStrExt;
    use windows::core::PCWSTR;
    use windows::Win32::Media::MediaFoundation::{
        MFCreateAttributes, MFCreateMediaType, MFCreateSourceReaderFromURL, MFStartup,
        MFVideoFormat_RGB32, MF_MT_DEFAULT_STRIDE, MF_MT_FRAME_SIZE, MF_MT_MAJOR_TYPE, MF_MT_SUBTYPE,
        MF_SOURCE_READERF_ENDOFSTREAM, MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING,
        MF_SOURCE_READER_FIRST_VIDEO_STREAM, MF_VERSION, MFMediaType_Video, MFSTARTUP_NOSOCKET,
    };
    use windows::Win32::System::Com::{CoInitializeEx, COINIT_MULTITHREADED};

    let plain = plain_path(path);
    let wide: Vec<u16> = plain.as_os_str().encode_wide().chain(std::iter::once(0)).collect();
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        MFStartup(MF_VERSION, MFSTARTUP_NOSOCKET).context("media foundation")?;
        let mut attrs = None;
        MFCreateAttributes(&mut attrs, 2).context("reader attributes")?;
        let attrs = attrs.context("reader attributes")?;
        attrs
            .SetUINT32(&MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING, 1)
            .context("video processing")?;
        let reader = MFCreateSourceReaderFromURL(PCWSTR(wide.as_ptr()), &attrs).context("open clip")?;
        let stream = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;
        let output = MFCreateMediaType().context("output type")?;
        output.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
        output.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_RGB32)?;
        reader
            .SetCurrentMediaType(stream, None, &output)
            .context("rgb output")?;
        let current = reader.GetCurrentMediaType(stream).context("current type")?;
        let packed = current.GetUINT64(&MF_MT_FRAME_SIZE).unwrap_or(0);
        let width = (packed >> 32) as u32;
        let height = packed as u32;
        if width == 0 || height == 0 || width > 7680 || height > 4320 {
            anyhow::bail!("unexpected frame size");
        }
        let stride = current.GetUINT32(&MF_MT_DEFAULT_STRIDE).unwrap_or(width.saturating_mul(4)) as i32;
        let mut fallback = None;
        for _ in 0..30 {
            let mut flags = 0u32;
            let mut sample = None;
            reader
                .ReadSample(stream, 0, None, Some(&mut flags), None, Some(&mut sample))
                .context("read first frame")?;
            if let Some(sample) = sample {
                let buffer = sample.ConvertToContiguousBuffer().context("frame buffer")?;
                let bgra = copy_bgra(&buffer, width, height, stride)?;
                if !picture_is_blank(&bgra, 4) {
                    return Ok((width, height, bgra));
                }
                if fallback.is_none() {
                    fallback = Some((width, height, bgra));
                }
            }
            if flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 {
                break;
            }
        }
        if let Some(frame) = fallback {
            return Ok(frame);
        }
    }
    anyhow::bail!("clip has no picture")
}

pub(crate) fn picture_is_blank(pixels: &[u8], channels: usize) -> bool {
    if channels == 0 || pixels.len() < channels.saturating_mul(8) {
        return true;
    }
    let count = pixels.len() / channels;
    let step = (count / 80).max(1);
    let mut seen = 0u32;
    let mut dark = 0u32;
    let mut index = 0;
    while index < count {
        let at = index * channels;
        let sum = pixels[at..at + channels.min(3)].iter().map(|channel| *channel as u32).sum::<u32>();
        seen += 1;
        if sum < 36 {
            dark += 1;
        }
        index += step;
    }
    seen > 0 && dark * 100 >= seen * 96
}

#[cfg(windows)]
fn copy_bgra(
    buffer: &windows::Win32::Media::MediaFoundation::IMFMediaBuffer,
    width: u32,
    height: u32,
    stride: i32,
) -> Result<Vec<u8>> {
    unsafe {
        let mut data = std::ptr::null_mut();
        let mut current = 0u32;
        buffer.Lock(&mut data, None, Some(&mut current)).context("lock frame")?;
        let copied = (|| {
            if data.is_null() || current == 0 {
                anyhow::bail!("empty frame");
            }
            let src = std::slice::from_raw_parts(data, current as usize);
            let row_bytes = (width as usize).saturating_mul(4);
            let stride = if stride == 0 { row_bytes as i32 } else { stride };
            let pitch = stride.unsigned_abs() as usize;
            if pitch < row_bytes {
                anyhow::bail!("frame stride is too small");
            }
            let mut packed = vec![0u8; row_bytes * height as usize];
            for y in 0..height as usize {
                let src_y = if stride > 0 { y } else { height as usize - 1 - y };
                let from = src_y.saturating_mul(pitch);
                let to = y * row_bytes;
                let Some(row) = src.get(from..from + row_bytes) else {
                    anyhow::bail!("frame is truncated");
                };
                packed[to..to + row_bytes].copy_from_slice(row);
            }
            Ok(packed)
        })();
        let _ = buffer.Unlock();
        copied
    }
}

/// `canonicalize` returns `\\?\C:\...`. Media Foundation treats that prefix as a
/// network path and fails with 0x80070035.
pub(crate) fn plain_path(path: &Path) -> std::path::PathBuf {
    let text = path.to_string_lossy();
    let Some(rest) = text.strip_prefix(r"\\?\") else {
        return path.to_path_buf();
    };
    if let Some(unc) = rest.strip_prefix(r"UNC\") {
        return std::path::PathBuf::from(format!(r"\\{unc}"));
    }
    std::path::PathBuf::from(rest.to_string())
}

/// Small JPEGs sampled across the clip, for the trim filmstrip.
#[cfg(windows)]
pub fn filmstrip_jpegs(path: &Path, count: u32, duration_ms: u64) -> Result<Vec<Vec<u8>>> {
    use std::os::windows::ffi::OsStrExt;
    use windows::core::{GUID, PCWSTR, PROPVARIANT};
    use windows::Win32::Media::MediaFoundation::{
        MFCreateAttributes, MFCreateMediaType, MFCreateSourceReaderFromURL, MFStartup,
        MFVideoFormat_RGB32, MF_MT_DEFAULT_STRIDE, MF_MT_FRAME_SIZE, MF_MT_MAJOR_TYPE, MF_MT_SUBTYPE,
        MF_SOURCE_READERF_ENDOFSTREAM, MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING,
        MF_SOURCE_READER_FIRST_VIDEO_STREAM, MF_VERSION, MFMediaType_Video, MFSTARTUP_NOSOCKET,
    };
    use windows::Win32::System::Com::{CoInitializeEx, COINIT_MULTITHREADED};

    let count = count.clamp(1, 12);
    let plain = plain_path(path);
    let wide: Vec<u16> = plain.as_os_str().encode_wide().chain(std::iter::once(0)).collect();
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        MFStartup(MF_VERSION, MFSTARTUP_NOSOCKET).context("media foundation")?;
        let mut attrs = None;
        MFCreateAttributes(&mut attrs, 2).context("reader attributes")?;
        let attrs = attrs.context("reader attributes")?;
        attrs.SetUINT32(&MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING, 1)?;
        let reader = MFCreateSourceReaderFromURL(PCWSTR(wide.as_ptr()), &attrs).context("open clip")?;
        let stream = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;
        let output = MFCreateMediaType().context("output type")?;
        output.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
        output.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_RGB32)?;
        let _ = output.SetUINT64(&MF_MT_FRAME_SIZE, (320u64 << 32) | 180);
        if reader.SetCurrentMediaType(stream, None, &output).is_err() {
            let native = MFCreateMediaType().context("output type")?;
            native.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
            native.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_RGB32)?;
            reader.SetCurrentMediaType(stream, None, &native).context("rgb output")?;
        }
        let current = reader.GetCurrentMediaType(stream).context("current type")?;
        let packed = current.GetUINT64(&MF_MT_FRAME_SIZE).unwrap_or(0);
        let width = (packed >> 32) as u32;
        let height = packed as u32;
        if width < 2 || height < 2 || width > 7680 || height > 4320 {
            anyhow::bail!("unexpected frame size");
        }
        let stride = current.GetUINT32(&MF_MT_DEFAULT_STRIDE).unwrap_or(width.saturating_mul(4)) as i32;
        let duration = (duration_ms.max(1) as i64) * 10_000;
        let mut frames = Vec::with_capacity(count as usize);
        for index in 0..count {
            let mut target = duration * (index as i64 * 2 + 1) / (count as i64 * 2);
            target = target.min(duration.saturating_sub(20_000));
            let _ = reader.SetCurrentPosition(&GUID::from_u128(0), &PROPVARIANT::from(target));
            let mut found = None;
            for _ in 0..120 {
                let mut flags = 0u32;
                let mut sample = None;
                reader
                    .ReadSample(stream, 0, None, Some(&mut flags), None, Some(&mut sample))
                    .context("read filmstrip frame")?;
                if let Some(sample) = sample {
                    let time = sample.GetSampleTime().unwrap_or(target);
                    let buffer = sample.ConvertToContiguousBuffer().context("filmstrip buffer")?;
                    let bgra = copy_bgra(&buffer, width, height, stride)?;
                    found = Some(bgra);
                    if time + 40_000 >= target {
                        break;
                    }
                }
                if flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 {
                    break;
                }
            }
            let Some(bgra) = found else { continue };
            let jpeg = crate::capture::encoder::thumbnail_bgra(&bgra, width, height, 320, 180)
                .context("filmstrip jpeg")?;
            frames.push(jpeg);
        }
        if frames.is_empty() {
            anyhow::bail!("clip has no picture");
        }
        Ok(frames)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;

    #[test]
    fn writes_a_playable_header() {
        let idr = annex(&[
            &[0x67, 0x64, 0x00, 0x1f, 0xac],
            &[0x68, 0xee, 0x3c, 0x80],
            &[0x65, 0x88, 0x84, 0x00],
        ]);
        let pframe = annex(&[&[0x41, 0x9a, 0x22]]);
        let frames = vec![
            sample(&idr, 0, true),
            sample(&pframe, 16, false),
            sample(&pframe, 33, false),
        ];
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("clip.mp4");
        let bytes = write_h264_mp4(&path, &frames, &[]).unwrap();
        let data = std::fs::read(&path).unwrap();
        assert!(bytes > 32);
        assert_eq!(&data[4..8], b"ftyp");
        assert!(data.windows(4).any(|chunk| chunk == b"avcC"));
        assert!(data.windows(4).any(|chunk| chunk == b"mdat"));
    }

    fn annex(nals: &[&[u8]]) -> Vec<u8> {
        let mut out = Vec::new();
        for nal in nals {
            out.extend_from_slice(&[0, 0, 0, 1]);
            out.extend_from_slice(nal);
        }
        out
    }

    fn sample(h264: &[u8], pts_ms: u64, keyframe: bool) -> Arc<EncodedFrame> {
        Arc::new(EncodedFrame {
            jpeg: Vec::new(),
            h264: h264.to_vec(),
            hevc: false,
            keyframe,
            pts_ms,
            width: 1920,
            height: 1080,
        })
    }
}

#[cfg(all(test, windows))]
mod clip_probe {
    /// Writes a filmstrip of a saved clip, for checking what it shows:
    /// `AFTERPIECE_TEST_CLIP=path cargo test clip_filmstrip -- --ignored`.
    #[test]
    #[ignore]
    fn clip_filmstrip() {
        let path = std::path::PathBuf::from(std::env::var("AFTERPIECE_TEST_CLIP").expect("AFTERPIECE_TEST_CLIP"));
        let secs: u64 = std::env::var("AFTERPIECE_TEST_SECS").ok().and_then(|s| s.parse().ok()).unwrap_or(60);
        let shots = super::filmstrip_jpegs(&path, 6, secs * 1000).expect("filmstrip");
        for (i, jpg) in shots.iter().enumerate() {
            let out = std::env::temp_dir().join(format!("afterpiece-strip-{i}.jpg"));
            std::fs::write(&out, jpg).expect("write");
            eprintln!("wrote {out:?}");
        }
    }
}
