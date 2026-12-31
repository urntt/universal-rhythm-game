//! Adjust overlapping sample durations in a disposable AVC preview.
//!
//! With B pictures, a decode interval can extend past the *next presentation*
//! time. GStreamer 1.28 can then seek to the previous picture and stamp it with
//! the requested time. Neither seeked nor a frame callback reveals the error.

use super::{Edit, Samples, read, runs, word};

/// Includes intervening metadata. Never duplicate an arbitrarily large track.
const MAX_PATCH: usize = 4 * 1024 * 1024;

pub(super) struct Tables<'a> {
    pub decoding: &'a [u8],
    pub offsets: &'a [u8],
    pub order: Vec<i64>,
}

pub(super) struct Patch {
    pub start: i64,
    pub at: usize,
    pub bytes: Vec<u8>,
}

fn position(bytes: &[u8], part: &[u8]) -> Option<usize> {
    part.as_ptr().addr().checked_sub(bytes.as_ptr().addr())
}

// Only rewrite ordinary boxes. Keep every chunk offset and parent size intact.
fn box_start(bytes: &[u8], body: &[u8], kind: &[u8; 4]) -> Option<usize> {
    let at = position(bytes, body)?.checked_sub(8)?;
    (word(bytes, at)? as usize == body.len() + 8 && &read::<4>(bytes, at + 4)? == kind).then_some(at)
}

fn encode(kind: &[u8; 4], values: impl Iterator<Item = u32>) -> Option<Vec<u8>> {
    let mut data = vec![0; 16];
    data[4..8].copy_from_slice(kind);
    let mut last = None;
    let mut count = 0_u32;
    for value in values {
        if last == Some(value) {
            count = count.checked_add(1)?;
            let at = data.len() - 8;
            data[at..at + 4].copy_from_slice(&count.to_be_bytes());
        } else {
            count = 1;
            data.extend_from_slice(&count.to_be_bytes());
            data.extend_from_slice(&value.to_be_bytes());
            last = Some(value);
        }
    }
    let size = u32::try_from(data.len()).ok()?;
    data[..4].copy_from_slice(&size.to_be_bytes());
    data[12..16].copy_from_slice(&((size - 16) / 8).to_be_bytes());
    Some(data)
}

struct Clock {
    durations: Vec<u32>,
    offsets: Vec<u32>,
    start: i64,
    length: u64,
}

fn clock(samples: &Samples<'_>) -> Option<Clock> {
    let Tables { decoding, order, .. } = samples.avc.as_ref()?;
    let points = &samples.points;
    let first = *points.first()?;
    let last = *points.last()?;
    let span = u64::try_from(last.checked_sub(first)?).ok()?;
    let tail = if samples.open_end {
        // FFmpeg may write a final delta of zero. Supply one nominal interval
        // to the decoder, retaining the edit's original exclusive end.
        samples.shortest
    } else {
        u32::try_from(samples.span.checked_sub(span)?).ok()?
    };
    if tail == 0 {
        return None;
    }
    let mut durations = Vec::with_capacity(points.len());
    let mut offsets = Vec::with_capacity(points.len());
    let mut dts = 0_i64;
    let mut shift = 0_i64;
    let mut overlap = samples.open_end;
    for run in runs(decoding)? {
        let old = word(run, 4)?;
        for _ in 0..word(run, 0)? {
            let pts = *order.get(durations.len())?;
            let i = points.binary_search(&pts).ok()?;
            let duration = match points.get(i + 1) {
                Some(&next) => u32::try_from(next.checked_sub(pts)?).ok()?,
                None => tail,
            };
            overlap |= old > duration;
            durations.push(duration);
            // Keep the decode sequence and rebuild both tables together.
            // A common shift lets all offsets remain unsigned. Compensate
            // for that exact shift in the edit so no song timestamp moves.
            let offset = pts.checked_sub(dts)?;
            shift = shift.max(offset.checked_neg()?);
            offsets.push(offset);
            dts = dts.checked_add(i64::from(duration))?;
        }
    }
    if !overlap {
        return None;
    }
    let offsets = offsets
        .into_iter()
        .map(|offset| u32::try_from(offset.checked_add(shift)?).ok())
        .collect::<Option<Vec<_>>>()?;
    Some(Clock {
        durations,
        offsets,
        start: first.checked_add(shift)?,
        length: u64::try_from(dts).ok()?,
    })
}

pub(super) fn normalize(
    bytes: &[u8],
    header: &[u8],
    edits: &[u8],
    edit: &Edit,
    samples: &Samples<'_>,
) -> Option<Patch> {
    let tables = samples.avc.as_ref()?;
    let start = box_start(bytes, tables.decoding, b"stts")?;
    let after = start + 8 + tables.decoding.len();
    let second = box_start(bytes, tables.offsets, b"ctts")?;
    let end = second + 8 + tables.offsets.len();
    let between = bytes.get(after..second)?;
    let list = position(bytes, edits)?;
    let media = position(bytes, header)?;
    let at = list.min(media).min(start);
    let limit = end.max(list + edits.len()).max(media + header.len());
    if limit - at > MAX_PATCH || word(edits, 0)? as usize != edits.len() || read::<4>(edits, 4)? != *b"elst" {
        return None;
    }
    let clock = clock(samples)?;
    let mut block = encode(b"stts", clock.durations.into_iter())?;
    block.extend_from_slice(between);
    block.extend(encode(b"ctts", clock.offsets.into_iter())?);
    let spare = (end - start).checked_sub(block.len())?;
    if spare != 0 {
        if spare < 8 {
            return None;
        }
        block.extend_from_slice(&(spare as u32).to_be_bytes());
        block.extend_from_slice(b"free");
        block.resize(end - start, 0);
    }
    let mut data = bytes.get(at..limit)?.to_vec();
    data[start - at..end - at].copy_from_slice(&block);
    let edit_data = data.get_mut(list - at..list - at + edits.len())?;
    if let Some((_, replacement)) = &edit.replacement {
        edit_data.copy_from_slice(replacement);
    }
    match edit_data[8] {
        0 => edit_data[20..24].copy_from_slice(&i32::try_from(clock.start).ok()?.to_be_bytes()),
        1 => edit_data[24..32].copy_from_slice(&clock.start.to_be_bytes()),
        _ => return None,
    }
    let mdhd = data.get_mut(media - at..media - at + header.len())?;
    match mdhd[0] {
        0 => mdhd[16..20].copy_from_slice(&u32::try_from(clock.length).ok()?.to_be_bytes()),
        1 => mdhd[24..32].copy_from_slice(&clock.length.to_be_bytes()),
        _ => return None,
    }
    Some(Patch {
        start: clock.start,
        at,
        bytes: data,
    })
}
