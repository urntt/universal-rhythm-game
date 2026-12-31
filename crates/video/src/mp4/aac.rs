//! Describe a replacement edit for AAC-LC decoders that skip a packet twice.
//!
//! This only changes the temporary preview if the browser has separately
//! reproduced the early marker. Other codecs and timebases keep the normal edit.

use super::{Edit, boxes, child, read};

const PACKET: u32 = 1024;

/// A replacement for the duration and start of an audio edit, written over the file's own bytes.
#[derive(Debug, serde::Serialize)]
pub struct Segment {
    /// Where in the file the edit's duration and start begin.
    pub offset: usize,
    /// The bytes to write there.
    pub segment: Vec<u8>,
    /// How long the edit presents, in seconds.
    pub duration: f64,
}

// ISO/IEC 14496-1 descriptor sizes use up to four big-endian groups of
// seven bits. Encoders can reserve all four bytes even for short payloads.
fn descriptor(bytes: &[u8], tag: u8) -> Option<&[u8]> {
    let mut value = 0;
    for (index, &part) in bytes.strip_prefix(&[tag])?.iter().take(4).enumerate() {
        value = (value << 7) | usize::from(part & 127);
        if part & 128 == 0 {
            return bytes.get(index + 2..)?.get(..value);
        }
    }
    None
}

fn lc_rate(esds: &[u8]) -> Option<u32> {
    let stream = descriptor(esds.strip_prefix(&[0; 4])?, 3)?;
    if stream.get(2)? & 0xe0 != 0 {
        return None;
    }
    let decoder = descriptor(stream.get(3..)?, 4)?;
    if decoder.get(..2)? != [0x40, 0x15] {
        return None;
    }
    let config = descriptor(decoder.get(13..)?, 5)?;
    // AudioSpecificConfig: LC, indexed frequency, mono or stereo, 1024
    // samples, no extension except an explicit "SBR absent" sync word.
    let fields = u16::from_be_bytes(read(config, 0)?);
    if fields >> 11 != 2 || !matches!(fields & 127, 8 | 16) || !matches!(config[2..], [] | [0x56, 0xe5, 0]) {
        return None;
    }
    let rates = [
        96_000, 88_200, 64_000, 48_000, 44_100, 32_000, 24_000, 22_050, 16_000, 12_000, 11_025, 8000, 7350,
    ];
    rates.get(usize::from((fields >> 7) & 15)).copied()
}

fn sample_rate(table: &[u8]) -> Option<u32> {
    let entries = child(table, b"stsd")?.strip_prefix(&[0, 0, 0, 0, 0, 0, 0, 1])?;
    let (name, audio) = boxes(entries).next()?;
    if &name != b"mp4a" || audio.get(8..10)? != [0, 0] {
        return None;
    }
    let rate = lc_rate(child(audio.get(28..)?, b"esds")?)?;
    (rate.checked_mul(65536)? == u32::from_be_bytes(read(audio, 24)?)).then_some(rate)
}

// Every packet must span 1024 media ticks except for an optional
// partial final packet. Reject inconsistent or changing timebases.
fn frames(table: &[u8]) -> Option<u64> {
    let stts = child(table, b"stts")?.strip_prefix(&[0; 4])?;
    let count = u32::from_be_bytes(read(stts, 4)?);
    if count == 0 || u32::from_be_bytes(read(stts, 8)?) != PACKET {
        return None;
    }
    let tail = match (u32::from_be_bytes(read(stts, 0)?), stts.len()) {
        (1, 12) => 0,
        (2, 20) if u32::from_be_bytes(read(stts, 12)?) == 1 => u32::from_be_bytes(read(stts, 16)?),
        _ => return None,
    };
    (tail <= PACKET).then(|| u64::from(count) * u64::from(PACKET) + u64::from(tail))
}

pub(super) fn segment(bytes: &[u8], edit: &Edit<'_>, start: usize, duration: f64) -> Option<Segment> {
    let table = child(child(edit.media, b"minf")?, b"stbl")?;
    let rate = edit.rate.get();
    if sample_rate(table)? != rate || frames(table)? != edit.frames {
        return None;
    }
    // Move the start back by one packet and retain the original endpoint,
    // rounding outwards in movie ticks. Otherwise the final packet can
    // disappear. The mixer caps all three decodes at the original duration.
    let begin = u64::try_from(start).ok()?.checked_sub(u64::from(PACKET))?;
    let extra = (u64::from(PACKET) * u64::from(edit.movie_rate.get())).div_ceil(u64::from(rate));
    let list = edit.list;
    let segment = if list[0] == 0 {
        let ticks = u32::from_be_bytes(read(list, 8)?).checked_add(u32::try_from(extra).ok()?)?;
        [ticks.to_be_bytes(), u32::try_from(begin).ok()?.to_be_bytes()].concat()
    } else {
        let ticks = u64::from_be_bytes(read(list, 8)?).checked_add(extra)?;
        [ticks.to_be_bytes(), begin.to_be_bytes()].concat()
    };
    let offset = list.as_ptr().addr().checked_sub(bytes.as_ptr().addr())? + 8;
    Some(Segment {
        offset,
        segment,
        duration,
    })
}
