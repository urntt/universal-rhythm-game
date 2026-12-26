//! Map a single, normal-speed AAC edit onto the underlying MP4 track.
//!
//! Symphonia 0.5 uses the media header as the track duration. It does not
//! expose the edit list that a muxer can use to skip encoder priming.

use std::num::NonZeroU32;
use std::ops::Range;

use symphonia::core::codecs::{CODEC_TYPE_AAC, CodecParameters};

fn read<const N: usize>(data: &[u8], offset: usize) -> Option<[u8; N]> {
    data.get(offset..)?.get(..N)?.try_into().ok()
}

// Traverse only direct children and only along the paths we need. Never
// search inside sample data or allocate based on an untrusted box length.
fn boxes(mut data: &[u8]) -> impl Iterator<Item = ([u8; 4], &[u8])> {
    std::iter::from_fn(move || {
        let kind = read(data, 4)?;
        let (header, size) = match u32::from_be_bytes(read(data, 0)?) {
            0 => (8, data.len()),
            1 => (16, usize::try_from(u64::from_be_bytes(read(data, 8)?)).ok()?),
            size => (8, size as usize),
        };
        let content = data.get(header..size)?;
        data = &data[size..];
        Some((kind, content))
    })
}

fn child<'a>(data: &'a [u8], kind: &[u8; 4]) -> Option<&'a [u8]> {
    boxes(data).find(|(name, _)| name == kind).map(|(_, body)| body)
}

fn scale(header: &[u8]) -> Option<NonZeroU32> {
    let offset = match header.first()? {
        0 => 12,
        1 => 20,
        _ => return None,
    };
    NonZeroU32::new(u32::from_be_bytes(read(header, offset)?))
}

fn presentation(list: &[u8], movie_rate: NonZeroU32, rate: u32, frames: u64) -> Option<Range<usize>> {
    if list.get(1..4)? != [0, 0, 0] || u32::from_be_bytes(read(list, 4)?) != 1 {
        return None;
    }
    let (ticks, start, speed) = match list.first()? {
        0 => (
            u64::from(u32::from_be_bytes(read(list, 8)?)),
            i64::from(i32::from_be_bytes(read(list, 12)?)),
            16,
        ),
        1 => (
            u64::from_be_bytes(read(list, 8)?),
            i64::from_be_bytes(read(list, 16)?),
            24,
        ),
        _ => return None,
    };
    if list.len() != speed + 4 || u32::from_be_bytes(read(list, speed)?) != 1 << 16 {
        return None;
    }
    // The start is in media ticks, but the duration is in movie ticks.
    // Allow the movie timebase to round the final partial tick upwards.
    let start = u64::try_from(start).ok()?;
    let available = frames.checked_sub(start)?;
    let scaled = u128::from(ticks) * u128::from(rate);
    let timebase = u128::from(movie_rate.get());
    if scaled > u128::from(available) * timebase + u128::from(rate) {
        return None;
    }
    let count = u64::try_from((scaled + timebase / 2) / timebase).ok()?.min(available);
    (count > 0).then_some(usize::try_from(start).ok()?..usize::try_from(start + count).ok()?)
}

pub(super) fn edit(bytes: &[u8], track: u32, params: &CodecParameters, rate: NonZeroU32) -> Option<Range<usize>> {
    let base = params.time_base?;
    if params.codec != CODEC_TYPE_AAC
        || params.start_ts != 0
        || params.delay.unwrap_or(0) != 0
        || params.padding.unwrap_or(0) != 0
        || base.numer != 1
        || base.denom != rate.get()
    {
        return None;
    }
    let movie = child(bytes, b"moov")?;
    if child(movie, b"mvex").is_some() {
        return None;
    }
    // Symphonia numbers tracks in trak order, independently of the tkhd identifier.
    let (_, selected) = boxes(movie).filter(|(name, _)| name == b"trak").nth(track as usize)?;
    let media = child(selected, b"mdia")?;
    if &read::<4>(child(media, b"hdlr")?, 8)? != b"soun" || scale(child(media, b"mdhd")?)? != rate {
        return None;
    }
    let list = child(child(selected, b"edts")?, b"elst")?;
    presentation(list, scale(child(movie, b"mvhd")?)?, rate.get(), params.n_frames?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use symphonia::core::units::TimeBase;

    fn atom(kind: &[u8; 4], body: &[u8]) -> Vec<u8> {
        let size = (body.len() as u32 + 8).to_be_bytes();
        [size.as_slice(), kind, body].concat()
    }

    fn list(duration: u32, start: i32) -> Vec<u8> {
        let mut bytes = vec![0, 0, 0, 0, 0, 0, 0, 1];
        bytes.extend(duration.to_be_bytes());
        bytes.extend(start.to_be_bytes());
        bytes.extend((1_u32 << 16).to_be_bytes());
        bytes
    }

    fn movie(edit_list: &[u8]) -> Vec<u8> {
        let mut header = vec![0; 12];
        header.extend(1000_u32.to_be_bytes());
        let movie = atom(b"mvhd", &header);
        let video = atom(b"trak", &[]);
        let mut header = vec![0; 20];
        header[0] = 1;
        header.extend(44_100_u32.to_be_bytes());
        let handler = atom(b"hdlr", b"\0\0\0\0\0\0\0\0soun");
        let media = atom(b"mdia", &[atom(b"mdhd", &header), handler].concat());
        let edits = atom(b"edts", &atom(b"elst", edit_list));
        let audio = atom(b"trak", &[media, edits].concat());
        atom(b"moov", &[movie, video, audio].concat())
    }

    #[test]
    fn select_the_audio_track_and_keep_existing_gapless_compensation() {
        let bytes = movie(&list(2000, 512));
        let rate = NonZeroU32::new(44_100).unwrap();
        let mut params = CodecParameters::new();
        params.codec = CODEC_TYPE_AAC;
        params
            .with_time_base(TimeBase::new(1, rate.get()))
            .with_n_frames(200_000);
        assert_eq!(edit(&bytes, 0, &params, rate), None);
        assert_eq!(edit(&bytes, 1, &params, rate), Some(512..88_712));
        assert_eq!(edit(&bytes, 2, &params, rate), None);
        for len in 0..bytes.len() {
            assert_eq!(edit(&bytes[..len], 1, &params, rate), None);
        }
        let mut body = bytes[8..].to_vec();
        body.extend(atom(b"mvex", &[]));
        assert_eq!(edit(&atom(b"moov", &body), 1, &params, rate), None);
        params.delay = Some(512);
        assert_eq!(edit(&bytes, 1, &params, rate), None);
        params.delay = None;
        params.padding = Some(100);
        assert_eq!(edit(&bytes, 1, &params, rate), None);
    }

    #[test]
    fn use_integer_movie_ticks_and_reject_unsupported_edits() {
        let rate = NonZeroU32::new(1000).unwrap();
        let range = |value: &[u8]| presentation(value, rate, 44_100, 45_112);
        assert_eq!(range(&list(1000, 1024)), Some(1024..45_112));
        assert_eq!(range(&list(1001, 1024)), None);
        assert_eq!(range(&list(0, 0)), None);
        assert_eq!(range(&list(500, -1)), None);
        assert_eq!(range(&list(1, i32::MAX)), None);
        for (offset, value) in [(0, 2), (1, 1), (7, 2), (17, 0), (18, 128)] {
            let mut unsupported = list(500, 10);
            unsupported[offset] = value;
            assert_eq!(range(&unsupported), None);
        }
        let mut extended = vec![1, 0, 0, 0, 0, 0, 0, 1];
        extended.extend(500_u64.to_be_bytes());
        extended.extend(1234_i64.to_be_bytes());
        extended.extend((1_u32 << 16).to_be_bytes());
        assert_eq!(range(&extended), Some(1234..23_284));
        assert_eq!(range(&[extended.as_slice(), &[0]].concat()), None);
        for len in 0..extended.len() {
            assert_eq!(range(&extended[..len]), None);
        }
        extended[8..16].copy_from_slice(&u64::MAX.to_be_bytes());
        assert_eq!(range(&extended), None);
    }

    #[test]
    fn handle_large_box_headers_and_do_not_scan_inside_payloads() {
        let mut extended = b"\0\0\0\x01moov".to_vec();
        extended.extend(20_u64.to_be_bytes());
        extended.extend(*b"data");
        assert_eq!(child(&extended, b"moov"), Some(&b"data"[..]));
        assert_eq!(child(&atom(b"mdat", &extended), b"moov"), None);
        assert_eq!(child(b"\0\0\0\0moovdata", b"moov"), Some(&b"data"[..]));
        assert_eq!(child(b"\0\0\0\x03moov", b"moov"), None);
        extended[8..16].copy_from_slice(&u64::MAX.to_be_bytes());
        assert_eq!(child(&extended, b"moov"), None);
    }
}
