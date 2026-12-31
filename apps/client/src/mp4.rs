//! Read MP4 audio edits and video presentation timestamps.
//!
//! Symphonia 0.5 uses the media header as the track duration. It does not
//! expose the edit list that a muxer can use to skip encoder priming.
//! Browsers can apply the start but still decode past the end of an edit.

use std::num::NonZeroU32;
use std::ops::Range;

#[cfg(any(target_arch = "wasm32", test))]
mod aac;
mod video;
#[cfg(all(feature = "desktop", not(target_arch = "wasm32")))]
pub use video::mp4_video_delay;
#[cfg(target_arch = "wasm32")]
pub(super) use video::video_timing;

#[cfg(all(feature = "desktop", not(target_arch = "wasm32")))]
use symphonia::core::codecs::{CODEC_TYPE_AAC, CodecParameters};

fn read<const N: usize>(data: &[u8], offset: usize) -> Option<[u8; N]> {
    data.get(offset..)?.get(..N)?.try_into().ok()
}

// Traverse only direct children and only along the paths we need. Never
// search inside sample data or allocate based on an untrusted box length.
fn next_box<'a>(data: &mut &'a [u8]) -> Option<([u8; 4], &'a [u8])> {
    let kind = read(data, 4)?;
    let (header, size) = match u32::from_be_bytes(read(data, 0)?) {
        0 => (8, data.len()),
        1 => (16, usize::try_from(u64::from_be_bytes(read(data, 8)?)).ok()?),
        size => (8, size as usize),
    };
    let content = data.get(header..size)?;
    *data = &data[size..];
    Some((kind, content))
}

fn boxes(mut data: &[u8]) -> impl Iterator<Item = ([u8; 4], &[u8])> {
    std::iter::from_fn(move || next_box(&mut data))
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

fn media_ticks(header: &[u8]) -> Option<u64> {
    // An all-ones duration means that the actual duration is unknown.
    let (duration, unknown) = match header.first()? {
        0 => (u64::from(u32::from_be_bytes(read(header, 16)?)), u64::from(u32::MAX)),
        1 => (u64::from_be_bytes(read(header, 24)?), u64::MAX),
        _ => return None,
    };
    (duration != unknown).then_some(duration)
}

/// The duration of a movie from its header, in seconds (D810).
pub(crate) fn duration(bytes: &[u8]) -> Option<f64> {
    let header = child(child(bytes, b"moov")?, b"mvhd")?;
    let seconds = media_ticks(header)? as f64 / f64::from(scale(header)?.get());
    (seconds.is_finite() && seconds > 0.0).then_some(seconds)
}

struct Edit<'a> {
    frames: u64,
    list: &'a [u8],
    #[cfg(any(target_arch = "wasm32", test))]
    media: &'a [u8],
    movie_rate: NonZeroU32,
    rate: NonZeroU32,
}

fn audio(bytes: &[u8], track: Option<u32>) -> Option<Edit<'_>> {
    let movie = child(bytes, b"moov")?;
    if child(movie, b"mvex").is_some() {
        return None;
    }
    // Symphonia numbers tracks in trak order. The web player cannot tell
    // which track a browser chose, so require exactly one track there.
    let mut tracks = boxes(movie).filter(|(name, _)| name == b"trak");
    let (_, selected) = tracks.nth(track.unwrap_or(0) as usize)?;
    if track.is_none() && tracks.next().is_some() {
        return None;
    }
    let media = child(selected, b"mdia")?;
    if &read::<4>(child(media, b"hdlr")?, 8)? != b"soun" {
        return None;
    }
    let header = child(media, b"mdhd")?;
    Some(Edit {
        frames: media_ticks(header)?,
        list: child(child(selected, b"edts")?, b"elst")?,
        #[cfg(any(target_arch = "wasm32", test))]
        media,
        movie_rate: scale(child(movie, b"mvhd")?)?,
        rate: scale(header)?,
    })
}

#[cfg(any(target_arch = "wasm32", test))]
#[derive(Default)]
pub(super) struct WebTiming {
    pub(super) end: Option<f64>,
    pub(super) aac: Option<aac::Segment>,
}

#[cfg(any(target_arch = "wasm32", test))]
pub(super) fn web_timing(bytes: &[u8]) -> Option<WebTiming> {
    let edit = audio(bytes, None)?;
    let range = presentation(edit.list, edit.movie_rate, edit.rate.get(), edit.frames)?;
    let duration = range.len() as f64 / f64::from(edit.rate.get());
    // Bound only declared tail cuts by default. The optional AAC segment
    // requires a separate positive decoder test in the browser.
    Some(WebTiming {
        end: (u64::try_from(range.end).ok()? < edit.frames).then_some(duration),
        aac: aac::segment(bytes, &edit, range.start, duration),
    })
}

#[cfg(all(feature = "desktop", not(target_arch = "wasm32")))]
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
    let edit = audio(bytes, Some(track))?;
    let frames = edit.frames;
    if edit.rate != rate || frames != params.n_frames? {
        return None;
    }
    presentation(edit.list, edit.movie_rate, rate.get(), frames)
}

#[cfg(test)]
mod tests {
    use super::*;

    pub(super) fn atom(kind: &[u8; 4], body: &[u8]) -> Vec<u8> {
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

    fn movie(edit_list: &[u8], video: bool) -> Vec<u8> {
        movie_with_table(edit_list, video, &[])
    }

    fn movie_with_table(edit_list: &[u8], video: bool, table: &[u8]) -> Vec<u8> {
        let mut header = vec![0; 12];
        header.extend(1000_u32.to_be_bytes());
        let movie = atom(b"mvhd", &header);
        let video = if video { atom(b"trak", &[]) } else { Vec::new() };
        let mut header = vec![0; 20];
        header[0] = 1;
        header.extend(44_100_u32.to_be_bytes());
        header.extend(200_000_u64.to_be_bytes());
        let handler = atom(b"hdlr", b"\0\0\0\0\0\0\0\0soun");
        let samples = atom(b"minf", &atom(b"stbl", table));
        let media = atom(b"mdia", &[atom(b"mdhd", &header), handler, samples].concat());
        let edits = atom(b"edts", &atom(b"elst", edit_list));
        let audio = atom(b"trak", &[media, edits].concat());
        atom(b"moov", &[movie, video, audio].concat())
    }

    #[test]
    fn a_movie_lasts_as_long_as_its_header_says_and_an_unknown_length_is_none() {
        let header = |version: u8, duration: u64| {
            let mut header = vec![version, 0, 0, 0];
            if version == 0 {
                header.extend([0; 8]);
                header.extend(600_u32.to_be_bytes());
                header.extend(u32::try_from(duration).unwrap_or(u32::MAX).to_be_bytes());
            } else {
                header.extend([0; 16]);
                header.extend(600_u32.to_be_bytes());
                header.extend(duration.to_be_bytes());
            }
            atom(b"moov", &atom(b"mvhd", &header))
        };
        assert_eq!(duration(&header(0, 1500)), Some(2.5));
        assert_eq!(duration(&header(1, 3000)), Some(5.0));
        assert_eq!(duration(&header(0, u64::from(u32::MAX))), None);
        assert_eq!(duration(&header(1, 0)), None);
        assert_eq!(duration(b"not a movie"), None);
    }

    #[test]
    fn web_audio_only_limits_unambiguous_edits_that_discard_a_tail() {
        let audio_end = |bytes: &[u8]| web_timing(bytes)?.end;
        assert_eq!(audio_end(&movie(&list(2600, 27_484), false)), Some(2.6));
        assert_eq!(audio_end(&movie(&list(2600, 27_484), true)), None);
        assert_eq!(audio_end(&movie(&list(4000, 23_600), false)), None);
        assert_eq!(audio_end(&movie(&list(5000, 0), false)), None);
        let mut header = vec![0; 16];
        header.extend(88_200_u32.to_be_bytes());
        assert_eq!(media_ticks(&header), Some(88_200));
        header[16..20].copy_from_slice(&u32::MAX.to_be_bytes());
        assert_eq!(media_ticks(&header), None);
        header[0] = 2;
        assert_eq!(media_ticks(&header), None);
        assert_eq!(scale(&header), None);
        let mut non_audio = movie(&list(2600, 27_484), false);
        let pos = non_audio.windows(4).position(|name| name == b"soun").unwrap();
        non_audio[pos..pos + 4].copy_from_slice(b"vide");
        assert!(web_timing(&non_audio).is_none());
    }

    fn table() -> Vec<u8> {
        let mut esds = vec![0, 0, 0, 0, 3, 0x80, 0x80, 0x80, 25, 0, 1, 0, 4, 17, 0x40, 0x15];
        esds.extend([0; 11]);
        esds.extend([5, 2, 0x12, 8, 6, 1, 2]);
        let mut sample = vec![0; 24];
        sample.extend((44_100_u32 << 16).to_be_bytes());
        sample.extend(atom(b"esds", &esds));
        let mut stsd = vec![0, 0, 0, 0, 0, 0, 0, 1];
        stsd.extend(atom(b"mp4a", &sample));
        let stts: Vec<_> = [0_u32, 2, 195, 1024, 1, 320]
            .into_iter()
            .flat_map(u32::to_be_bytes)
            .collect();
        [atom(b"stsd", &stsd), atom(b"stts", &stts)].concat()
    }

    #[test]
    fn web_aac_replacement_keeps_the_edit_end_in_both_timebases() {
        let table = table();
        let bytes = movie_with_table(&list(2600, 27_484), false, &table);
        let timing = web_timing(&bytes).unwrap();
        assert_eq!(timing.end, Some(2.6));
        let patch = timing.aac.unwrap();
        assert_eq!(patch.duration, 2.6);
        assert_eq!(bytes[patch.offset..patch.offset + 8], list(2600, 27_484)[8..16]);
        assert_eq!(patch.segment, list(2624, 26_460)[8..16]);
        let extended = |ticks: u64, start: i64| {
            let mut data = vec![1, 0, 0, 0, 0, 0, 0, 1];
            data.extend(ticks.to_be_bytes());
            data.extend(start.to_be_bytes());
            data.extend((1_u32 << 16).to_be_bytes());
            data
        };
        let bytes = movie_with_table(&extended(4512, 1024), false, &table);
        let timing = web_timing(&bytes).unwrap();
        assert!(timing.end.is_none());
        let patch = timing.aac.unwrap();
        assert_eq!(patch.duration, 198_976.0 / 44_100.0);
        assert_eq!(bytes[patch.offset..patch.offset + 16], extended(4512, 1024)[8..24]);
        assert_eq!(patch.segment, extended(4536, 0)[8..24]);
    }

    #[test]
    fn web_aac_requires_a_consistent_lc_track_and_at_least_one_packet_of_priming() {
        let source = table();
        let timing = |start, data: &[u8]| web_timing(&movie_with_table(&list(2600, start), false, data)).unwrap();
        assert!(timing(1023, &source).aac.is_none());
        for len in 0..source.len() {
            assert!(timing(1024, &source[..len]).aac.is_none());
        }
        for (marker, offset, value) in [
            (b"mp4a", 3, b'v'),
            (b"mp4a", 12, 1),
            (b"mp4a", 28, 0),
            (b"esds", 12, 0x80),
            (b"esds", 15, 0x20),
            (b"esds", 18, 0x66),
            (b"esds", 33, 0x2a),
            (b"esds", 34, 12),
            (b"stts", 18, 8),
            (b"stts", 23, 2),
            (b"stts", 27, 0),
        ] {
            let mut data = source.clone();
            let position = data.windows(4).position(|name| name == marker).unwrap();
            data[position + offset] = value;
            let edit = timing(1024, &data);
            assert!(edit.aac.is_none(), "unexpected correction at {marker:?} + {offset}");
            assert_eq!(edit.end, Some(2.6));
        }
    }

    #[cfg(all(feature = "desktop", not(target_arch = "wasm32")))]
    #[test]
    fn select_the_audio_track_and_keep_existing_gapless_compensation() {
        use symphonia::core::units::TimeBase;

        let bytes = movie(&list(2000, 512), true);
        let rate = NonZeroU32::new(44_100).unwrap();
        let mut params = CodecParameters::new();
        params.codec = CODEC_TYPE_AAC;
        params
            .with_time_base(TimeBase::new(1, rate.get()))
            .with_n_frames(200_000);
        assert_eq!(edit(&bytes, 0, &params, rate), None);
        assert_eq!(edit(&bytes, 1, &params, rate), Some(512..88_712));
        assert_eq!(edit(&bytes, 1, &params, NonZeroU32::new(48_000).unwrap()), None);
        params.n_frames = Some(199_999);
        assert_eq!(edit(&bytes, 1, &params, rate), None);
        params.n_frames = Some(200_000);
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

    /// Calls `check` on 4000 damaged copies of `original`, each with a few bytes changed, set to all ones or zeros,
    /// or cut off. A video file is untrusted, so reading one must give an answer or nothing, never panic (D805).
    pub(super) fn damage(original: &[u8], mut check: impl FnMut(&[u8])) {
        let mut state = 0x9e37_79b9_7f4a_7c15_u64;
        let mut random = move |bound: usize| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            (state % bound as u64) as usize
        };
        for _ in 0..4000 {
            let mut bytes = original.to_vec();
            for _ in 0..=random(4) {
                let at = random(bytes.len());
                match random(4) {
                    0 => bytes[at] = random(256) as u8,
                    1 => bytes[at..].iter_mut().take(4).for_each(|byte| *byte = 0xff),
                    2 => bytes.truncate(at.max(1)),
                    _ => bytes[at..].iter_mut().take(4).for_each(|byte| *byte = 0),
                }
            }
            check(&bytes);
        }
    }

    #[test]
    fn damaged_audio_clips_are_refused_without_panicking() {
        damage(&movie_with_table(&list(150_000, 0), true, &table()), |bytes| {
            if let Some(timing) = web_timing(bytes) {
                assert!(timing.end.is_none_or(f64::is_finite));
            }
        });
    }
}
