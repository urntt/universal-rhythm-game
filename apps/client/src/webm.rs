//! Bounded timestamps for local WebM previews. Read only block headers, never compressed samples.
//! The desktop needs the first visible block. Browsers also need the whole index to seek across gaps.

use std::collections::BTreeSet;

const MAX_ELEMENTS: usize = 524_288;
// Keep nanosecond timestamps exactly representable in the browser's numeric clock.
const MAX_SAFE: u64 = (1 << 53) - 1;

fn uint(bytes: &[u8]) -> Option<u64> {
    let mut value = 0u64;
    if bytes.is_empty() || bytes.len() > 8 {
        return None;
    }
    for &byte in bytes {
        value = value << 8 | u64::from(byte);
    }
    (value <= MAX_SAFE).then_some(value)
}

// EBML element IDs retain the width bit. Sizes and track numbers do not.
fn vint(data: &mut &[u8], id: bool) -> Option<u64> {
    let width = data.first()?.leading_zeros() as usize + 1;
    let max_width = if id { 4 } else { 8 };
    if width > max_width {
        return None;
    }
    let (head, rest) = data.split_at_checked(width)?;
    let mut value = u64::from(if id {
        head[0]
    } else {
        head[0] & (0xffu16 >> width) as u8
    });
    for &byte in &head[1..] {
        value = (value << 8) | u64::from(byte);
    }
    *data = rest;
    // Unknown sizes cannot delimit a complete local element. An all-ones track ID is
    // valid, so let the caller check the reserved size before it slices the data.
    (value <= MAX_SAFE).then_some(value)
}

fn elements(
    mut data: &[u8],
    budget: &mut usize,
    mut visit: impl FnMut(u32, &[u8], &mut usize) -> Option<()>,
) -> Option<()> {
    while !data.is_empty() {
        *budget = budget.checked_sub(1)?;
        let id = u32::try_from(vint(&mut data, true)?).ok()?;
        let before = data.len();
        let size = vint(&mut data, false)?;
        let width = before - data.len();
        if size == (1u64 << (7 * width)) - 1 {
            return None;
        }
        let (body, remaining) = data.split_at_checked(usize::try_from(size).ok()?)?;
        visit(id, body, budget)?;
        data = remaining;
    }
    Some(())
}

struct Index<F> {
    tracks: BTreeSet<u64>,
    video: Option<u64>,
    period: Option<u64>,
    scale: u64,
    previous: Option<u64>,
    available: usize,
    emit: F,
}

impl<F: FnMut(f64)> Index<F> {
    fn track(&mut self, data: &[u8], budget: &mut usize) -> Option<()> {
        let (mut number, mut kind, mut duration) = (None, None, None);
        let mut shifted = false;
        elements(data, budget, |id, bytes, _| {
            match id {
                0xd7 if number.is_none() => number = Some(uint(bytes)?),
                0x83 if kind.is_none() => kind = Some(uint(bytes)?),
                0x23e383 if duration.is_none() => duration = Some(uint(bytes)?),
                0xd7 | 0x83 | 0x23e383 => return None,
                // TrackTimestampScale, TrackOffset and CodecDelay need their own timeline.
                0x23314f | 0x537f | 0x56aa => shifted = true,
                _ => {}
            }
            Some(())
        })?;
        let number = number?;
        let kind = kind?;
        if number == 0 || kind == 0 || !self.tracks.insert(number) {
            return None;
        }
        if kind == 1 {
            if self.video.is_some() || shifted || duration == Some(0) {
                return None;
            }
            self.video = Some(number);
            self.period = duration;
        }
        Some(())
    }

    fn block(&mut self, mut bytes: &[u8], timestamp: Option<u64>) -> Option<()> {
        let track = vint(&mut bytes, false)?;
        if !self.tracks.contains(&track) || bytes.len() < 4 {
            return None;
        }
        if Some(track) != self.video {
            return Some(());
        }
        // Lacing, invisible pictures and reordered timestamps require a full demuxer.
        if bytes[2] & 0x0e != 0 {
            return None;
        }
        let offset = i16::from_be_bytes([bytes[0], bytes[1]]);
        let ticks = timestamp?.checked_add_signed(i64::from(offset))?;
        let ns = ticks.checked_mul(self.scale)?;
        if ns > MAX_SAFE || self.previous.is_some_and(|last| last >= ns) {
            return None;
        }
        self.available = self.available.checked_sub(1)?;
        self.previous = Some(ns);
        (self.emit)(ns as f64 / 1e9);
        Some(())
    }

    fn cluster(&mut self, bytes: &[u8], budget: &mut usize) -> Option<()> {
        self.video?;
        let mut timestamp = None;
        elements(bytes, budget, |id, body, budget| {
            match id {
                0xe7 if timestamp.is_none() => timestamp = Some(uint(body)?),
                0xe7 => return None,
                0xa3 => self.block(body, timestamp)?,
                0xa0 => elements(body, budget, |kind, data, _| {
                    if kind == 0xa1 {
                        self.block(data, timestamp)?;
                    }
                    Some(())
                })?,
                _ => {}
            }
            Some(())
        })
    }

    fn segment(&mut self, bytes: &[u8], budget: &mut usize) -> Option<()> {
        let mut has_scale = false;
        elements(bytes, budget, |id, body, budget| {
            match id {
                0x1549a966 if self.previous.is_some() => return None,
                0x1549a966 => elements(body, budget, |kind, data, _| {
                    if kind == 0x2ad7b1 {
                        self.scale = uint(data)?;
                        if has_scale || self.scale == 0 {
                            return None;
                        }
                        has_scale = true;
                    }
                    Some(())
                })?,
                0x1654ae6b => elements(body, budget, |kind, data, budget| {
                    if kind == 0xae {
                        self.track(data, budget)?;
                    }
                    Some(())
                })?,
                0x1f43b675 => self.cluster(body, budget)?,
                _ => {}
            }
            Some(())
        })
    }
}

// Commit the provisional frame times only if the entire segment was valid.
fn scan<F: FnMut(f64)>(data: &[u8], limit: usize, emit: F) -> Option<Index<F>> {
    if !data.starts_with(&[0x1a, 0x45, 0xdf, 0xa3]) {
        return None;
    }
    let mut index = Index {
        tracks: BTreeSet::new(),
        video: None,
        period: None,
        scale: 1_000_000,
        previous: None,
        available: limit,
        emit,
    };
    let mut budget = MAX_ELEMENTS;
    let mut header = false;
    let mut segment = false;
    elements(data, &mut budget, |id, bytes, budget| {
        match id {
            0x1a45dfa3 if header => return None,
            0x1a45dfa3 => {
                elements(bytes, budget, |kind, value, _| {
                    if kind == 0x4282 {
                        if header || value != b"webm" {
                            return None;
                        }
                        header = true;
                    }
                    Some(())
                })?;
                header.then_some(())?;
            }
            0x18538067 if !header || segment => return None,
            0x18538067 => {
                segment = true;
                index.segment(bytes, budget)?;
            }
            _ => {}
        }
        Some(())
    })?;
    index.previous?;
    Some(index)
}

/// The browser needs the declared duration to choose a point within each picture.
/// A missing duration still allows the desktop to wait for the first block.
#[cfg(any(target_arch = "wasm32", test))]
pub(crate) fn presentation_times(data: &[u8], limit: usize) -> Option<(Vec<f64>, f64)> {
    let mut frames = Vec::new();
    let period = scan(data, limit, |at| frames.push(at))?.period?;
    Some((frames, period as f64 / 1e9))
}

/// How long a WebM file's video track lasts, in seconds (D810): to the end of its last picture, by the picture
/// period its track declares.
pub(crate) fn duration(data: &[u8]) -> Option<f64> {
    let mut last = f64::NEG_INFINITY;
    let period = scan(data, MAX_ELEMENTS, |at| last = last.max(at))?.period?;
    let seconds = last + period as f64 / 1e9;
    (seconds.is_finite() && seconds > 0.0).then_some(seconds)
}

/// Return the start of a single WebM video track on the segment clock, in seconds.
/// Incomplete or ambiguous indexes are left to the decoder. No frame table is retained.
#[cfg(all(feature = "desktop", not(target_arch = "wasm32")))]
pub fn webm_video_delay(data: &[u8]) -> Option<f64> {
    let mut first = None;
    scan(data, MAX_ELEMENTS, |at| {
        first.get_or_insert(at);
    })?;
    first
}

#[cfg(test)]
mod tests;
