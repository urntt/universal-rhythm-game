//! Inspect ordinary, non-fragmented MP4 picture tracks for local preview.

use super::{boxes, media_ticks, next_box, read, scale};

mod preview;

const MAX_SIBLINGS: usize = 4096;
const MAX_TRACKS: usize = 32;

// Read a whole level before trusting its contents. A malformed box after
// the first track could otherwise hide another, ambiguous timeline.
fn fields<'a, const N: usize>(mut data: &'a [u8], keys: [&[u8; 4]; N]) -> Option<[Option<&'a [u8]>; N]> {
    let mut found = [None; N];
    for _ in 0..MAX_SIBLINGS {
        if data.is_empty() {
            return Some(found);
        }
        let (kind, value) = next_box(&mut data)?;
        if let Some(index) = keys.iter().position(|key| **key == kind)
            && found[index].replace(value).is_some()
        {
            return None;
        }
    }
    None
}

fn word(data: &[u8], offset: usize) -> Option<u32> {
    Some(u32::from_be_bytes(read(data, offset)?))
}

fn sample_count(sizes: &[u8]) -> Option<usize> {
    let count = word(sizes, 8)? as usize;
    let entries = if word(sizes, 4)? == 0 { count } else { 0 };
    (count != 0 && word(sizes, 0)? == 0 && sizes.len() == entries.checked_mul(4)?.checked_add(12)?).then_some(count)
}

fn runs(table: &[u8]) -> Option<&[[u8; 8]]> {
    let (entries, extra) = table.get(8..)?.as_chunks::<8>();
    (word(table, 4)? as usize == entries.len() && extra.is_empty()).then_some(entries)
}

struct Samples<'a> {
    span: u64,
    avc: Option<preview::Tables<'a>>,
    points: Vec<i64>,
    shortest: u32,
    is_vp9: bool,
    open_end: bool,
}

// The decoding order is not necessarily the display order. Compose in
// integer media ticks, including signed offsets for version 1 of ctts.
fn timestamps<'a>(
    table: &'a [u8],
    duration: u64,
    limit: usize,
    edit: &Edit,
    rate: u128,
    movie_rate: u128,
) -> Option<Samples<'a>> {
    let [sizes, decoding, offsets, description] = fields(table, [b"stsz", b"stts", b"ctts", b"stsd"])?;
    let count = sample_count(sizes?)?;
    let decoding = decoding?;
    if count > limit || word(decoding, 0)? != 0 {
        return None;
    }

    let mut points = Vec::new();
    points.try_reserve_exact(count).ok()?;
    let mut current = 0_i64;
    let mut shortest = u32::MAX;
    for run in runs(decoding)? {
        let len = word(run, 0)? as usize;
        let delta = word(run, 4)?;
        if len == 0 || len > count - points.len() {
            return None;
        }
        // FFmpeg can leave the duration of the final sample at zero
        // when an edit delays the start. Never infer an interior gap.
        if delta != 0 {
            shortest = shortest.min(delta);
        } else if count == 1 || len != 1 || points.len() != count - 1 {
            return None;
        }
        for _ in 0..len {
            points.push(current);
            current = current.checked_add(i64::from(delta))?;
        }
    }
    if points.len() != count {
        return None;
    }
    let final_delta = current.checked_sub(*points.last()?)?;
    let codec = description.and_then(|data| {
        if data.get(..8)? != [0, 0, 0, 0, 0, 0, 0, 1] {
            return None;
        }
        let mut entries = &data[8..];
        let (kind, _) = next_box(&mut entries)?;
        entries.is_empty().then_some(kind)
    });
    let mut avc = None;
    let mut earliest = edit.start;
    if let Some(offsets) = offsets {
        let signed = match word(offsets, 0)? {
            0 => false,
            0x0100_0000 => true,
            _ => return None,
        };
        let mut first = 0;
        for run in runs(offsets)? {
            let len = word(run, 0)? as usize;
            if len == 0 || len > count - first {
                return None;
            }
            let offset = if signed {
                i64::from(i32::from_be_bytes(read(run, 4)?))
            } else {
                i64::from(word(run, 4)?)
            };
            if points[first] <= edit.start {
                earliest = earliest.min(offset);
            }
            for point in &mut points[first..first + len] {
                *point = point.checked_add(offset)?;
            }
            first += len;
        }
        if first != count {
            return None;
        }
        let last = *points.last()?;
        // Retain decode order only for variable-rate AVC with a composition table.
        if matches!(codec.as_ref(), Some(b"avc1" | b"avc3")) && runs(decoding)?.len() > 1 {
            avc = Some(preview::Tables {
                decoding,
                offsets,
                order: points.clone(),
            });
        }
        points.sort_unstable();
        if final_delta == 0 && last != *points.last()? {
            return None;
        }
    }
    // FFmpeg can store the presentation span in mdhd when composition
    // offsets change the final timestamp of a variable-rate stream.
    let span = points.last()?.checked_sub(*points.first()?)?.checked_add(final_delta)?;
    let span = u64::try_from(span).ok()?;
    if u64::try_from(current).ok()? != duration && span != duration {
        // FFmpeg 8 can include decode lead-in in mdhd. It takes the
        // smallest composition offset among samples decoded by time zero.
        // Require the full edit to independently confirm the visible span.
        let lead = u64::try_from(edit.start.checked_sub(earliest)?).ok()?;
        if edit.delay != 0
            || earliest < 0
            || avc.as_ref()?.order.first()? != &edit.start
            || points.first()? != &edit.start
            || duration != span.checked_add(lead)?
            || u128::from(edit.duration?) != (u128::from(span) * movie_rate).div_ceil(rate)
        {
            return None;
        }
    }
    Some(Samples {
        span,
        points,
        shortest,
        avc,
        is_vp9: codec.as_ref() == Some(b"vp09"),
        open_end: final_delta == 0,
    })
}

#[derive(Default)]
struct Edit {
    delay: u64,
    start: i64,
    duration: Option<u64>,
    replacement: Option<(usize, Vec<u8>)>,
}

// Accept one normal-speed presentation optionally preceded by an empty
// edit. Durations are in movie units, media start is in track units.
fn read_edit(list: &[u8]) -> Option<Edit> {
    let width = match word(list, 0)? {
        0 => 12,
        0x0100_0000 => 20,
        _ => return None,
    };
    let count = word(list, 4)?;
    if !(1..=2).contains(&count) || list.len() != 8 + count as usize * width {
        return None;
    }
    let mut result = Edit::default();
    for row in list[8..].chunks_exact(width) {
        let (duration, start) = if width == 12 {
            (u64::from(word(row, 0)?), i64::from(i32::from_be_bytes(read(row, 4)?)))
        } else {
            (u64::from_be_bytes(read(row, 0)?), i64::from_be_bytes(read(row, 8)?))
        };
        if word(row, width - 4)? != 1 << 16 || duration == 0 || result.duration.is_some() {
            return None;
        }
        if start == -1 {
            result.delay = duration;
        } else if start >= 0 {
            result.start = start;
            result.duration = Some(duration);
        } else {
            return None;
        }
    }
    result.duration?;
    Some(result)
}

fn edit(bytes: &[u8], data: &[u8]) -> Option<Edit> {
    let [list] = fields(data, [b"elst"])?;
    let list = list?;
    let mut result = read_edit(list)?;
    if result.delay > 0 {
        // Browsers disagree on empty edits. Give the decoder just the
        // normal-speed edit and wait on the song clock instead. Require
        // exactly one standard elst so no other child can be overwritten.
        if data.len() != list.len() + 8 {
            return None;
        }
        let width = (list.len() - 8) / 2;
        let offset = data.as_ptr().addr().checked_sub(bytes.as_ptr().addr())?;
        let mut patch = data.to_vec();
        let end = 16 + width;
        patch[..4].copy_from_slice(&(end as u32).to_be_bytes());
        patch[12..16].copy_from_slice(&1_u32.to_be_bytes());
        patch[16..end].copy_from_slice(&list[8 + width..]);
        // Keep mdat offsets and every ancestor's length unchanged.
        patch[end..end + 4].copy_from_slice(&(width as u32).to_be_bytes());
        patch[end + 4..end + 8].copy_from_slice(b"free");
        patch[end + 8..].fill(0);
        result.replacement = Some((offset, patch));
    }
    Some(result)
}

struct Track<'a> {
    movie_rate: u128,
    header: &'a [u8],
    table: &'a [u8],
    edits: Option<&'a [u8]>,
}

fn track(bytes: &[u8]) -> Option<Track<'_>> {
    let [movie, fragments] = fields(bytes, [b"moov", b"moof"])?;
    let movie = movie?;
    let [header, extends] = fields(movie, [b"mvhd", b"mvex"])?;
    if fragments.is_some() || extends.is_some() {
        return None;
    }
    let movie_rate = u128::from(scale(header?)?.get());
    let mut selected = None;
    for (index, (_, track)) in boxes(movie).filter(|(kind, _)| kind == b"trak").enumerate() {
        if index >= MAX_TRACKS {
            return None;
        }
        let [media, edits] = fields(track, [b"mdia", b"edts"])?;
        let [kind, header, info] = fields(media?, [b"hdlr", b"mdhd", b"minf"])?;
        if read::<4>(kind?, 8)? != *b"vide" {
            continue;
        }
        if selected.replace((header?, info?, edits)).is_some() {
            return None;
        }
    }
    let (header, info, edits) = selected?;
    let [table] = fields(info, [b"stbl"])?;
    Some(Track {
        movie_rate,
        header,
        table: table?,
        edits,
    })
}

/// Returns the leading empty edit of a single MP4 picture track in movie seconds.
///
/// Only inspects the track headers and edit list. The desktop decoder still interprets
/// sample timestamps and trims. Missing, fragmented or ambiguous edits return `None`.
pub fn video_delay(bytes: &[u8]) -> Option<f64> {
    let track = track(bytes)?;
    let [sizes] = fields(track.table, [b"stsz"])?;
    scale(track.header)?;
    sample_count(sizes?)?;
    if media_ticks(track.header)? == 0 {
        return None;
    }
    let [list] = fields(track.edits?, [b"elst"])?;
    let edit = read_edit(list?)?;
    (edit.delay > 0).then_some(edit.delay as f64 / track.movie_rate as f64)
}

/// When each picture of a single MP4 picture track is shown, for a browser that seeks by time.
#[derive(Debug)]
pub struct VideoTiming {
    /// The presentation time of each picture, in seconds, in increasing order.
    pub frames: Vec<f64>,
    /// The typical time between pictures, in seconds.
    pub period: f64,
    /// Where the first presented picture sits on the media clock, in seconds, which a decoder callback may use.
    pub offset: f64,
    /// The leading empty edit, in seconds, as [`video_delay`] reads it.
    pub delay: f64,
    /// Bytes to write at an offset so that a browser shows the same pictures at the same times.
    pub replacement: Option<(usize, Vec<u8>)>,
    /// Where the edit list ends the pictures, in seconds, or infinity when it sets no end.
    pub end: f64,
    /// Whether the track holds VP9 pictures.
    pub is_vp9: bool,
}

/// Reads the picture times of a single MP4 picture track, refusing a file with more than `limit` pictures.
pub fn video_timing(bytes: &[u8], limit: usize) -> Option<VideoTiming> {
    let Track {
        movie_rate,
        header,
        table,
        edits,
    } = track(bytes)?;
    let rate = u128::from(scale(header)?.get());
    let mut edit = match edits {
        Some(edits) => edit(bytes, edits)?,
        None => Edit::default(),
    };
    let samples = timestamps(
        table,
        media_ticks(header)?,
        limit.min(bytes.len()),
        &edit,
        rate,
        movie_rate,
    )?;
    let points = &samples.points;
    if points.windows(2).any(|pair| pair[0] >= pair[1]) {
        return None;
    }
    // Only index edits aligned to a picture. Do not guess which frame
    // should be visible at an ambiguous cut or an unmarked leading gap.
    let first = points.binary_search(&edit.start).ok()?;
    let end = match edit.duration {
        Some(duration) => duration as f64 / movie_rate as f64,
        None if samples.open_end => return None,
        None => f64::INFINITY,
    };
    let mut times = Vec::with_capacity(points.len() - first);
    let mut period = f64::from(samples.shortest) / rate as f64;
    for point in &points[first..] {
        let elapsed = u128::try_from(point - edit.start).ok()?;
        if edit
            .duration
            .is_some_and(|end| elapsed * movie_rate >= u128::from(end) * rate)
        {
            break;
        }
        let seconds = elapsed as f64 / rate as f64;
        if let Some(&previous) = times.last() {
            if seconds <= previous {
                return None;
            }
            period = period.min(seconds - previous);
        }
        times.push(seconds);
    }
    if *times.last()? >= end || (samples.open_end && first + times.len() != points.len()) {
        return None;
    }
    // Leave cuts and unsupported tables on the original clock. A failed
    // normalization must not lose the index or a leading empty edit.
    if first == 0
        && times.len() == points.len()
        && let Some(data) = edits
        && let Some(patch) = preview::normalize(bytes, header, data, &edit, &samples)
    {
        edit.start = patch.start;
        edit.replacement = Some((patch.at, patch.bytes));
    }
    // A decoder's frame callback may use the preview's media clock.
    let offset = edit.start as f64 / rate as f64;
    Some(VideoTiming {
        frames: times,
        delay: edit.delay as f64 / movie_rate as f64,
        replacement: edit.replacement,
        end,
        period,
        offset,
        is_vp9: samples.is_vp9,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mp4::tests::atom;

    fn video_frames(data: &[u8], limit: usize) -> Option<Vec<f64>> {
        Some(video_timing(data, limit)?.frames)
    }

    fn words(values: &[u32]) -> Vec<u8> {
        values.iter().flat_map(|n| n.to_be_bytes()).collect()
    }

    fn clip(table: &[u8], duration: u32, edits: &[u8], tracks: usize) -> Vec<u8> {
        clip_with_header(table, &words(&[0, 0, 0, 600, duration]), edits, tracks)
    }

    fn clip_with_header(table: &[u8], header: &[u8], edits: &[u8], tracks: usize) -> Vec<u8> {
        let media = atom(
            b"mdia",
            &[
                atom(b"hdlr", b"\0\0\0\0\0\0\0\0vide"),
                atom(b"mdhd", header),
                atom(b"minf", &atom(b"stbl", table)),
            ]
            .concat(),
        );
        let movie = atom(b"mvhd", &words(&[0, 0, 0, 1000]));
        let other = atom(b"trak", &atom(b"mdia", &atom(b"hdlr", b"\0\0\0\0\0\0\0\0soun")));
        let track = atom(b"trak", &[&media[..], edits].concat());
        atom(b"moov", &[movie, other, track.repeat(tracks)].concat())
    }

    fn table() -> Vec<u8> {
        [
            atom(b"stsz", &words(&[0, 0, 4, 9, 2, 3, 3])),
            atom(b"stts", &words(&[0, 3, 1, 10, 1, 50, 2, 10])),
        ]
        .concat()
    }

    #[test]
    fn uses_movie_ticks_for_the_leading_delay_and_excludes_the_last_edit_boundary() {
        let list = [0, 2, 7, u32::MAX, 1 << 16, 100, 10, 1 << 16];
        let edits = atom(b"edts", &atom(b"elst", &words(&list)));
        let file = clip(&table(), 80, &edits, 1);
        let timing = video_timing(&file, 4).unwrap();
        assert_eq!(timing.delay, 0.007);
        assert_eq!(timing.frames, [0.0, 1.0 / 12.0]);
        let file = clip(&table(), 80, &[], 1);
        assert_eq!(video_frames(&file, 4).unwrap(), [0.0, 1.0 / 60.0, 0.1, 7.0 / 60.0]);
        assert!(video_frames(&file, 3).is_none());
    }

    #[test]
    fn only_a_single_unambiguous_picture_track_can_hold_back_desktop_video() {
        let narrow = [0, 2, 250, u32::MAX, 1 << 16, 100, 10, 1 << 16];
        let wide = [1 << 24, 2, 0, 250, u32::MAX, u32::MAX, 1 << 16, 0, 100, 0, 10, 1 << 16];
        for list in [narrow.as_slice(), wide.as_slice()] {
            let edits = atom(b"edts", &atom(b"elst", &words(list)));
            let input = clip(&table(), 80, &edits, 1);
            assert_eq!(video_delay(&input), Some(0.25));
            assert_eq!(video_delay(&input), video_timing(&input, 4).map(|t| t.delay));
            for length in 0..input.len() {
                assert_eq!(video_delay(&input[..length]), None);
            }
            assert_eq!(video_delay(&clip(&table(), 80, &edits, 2)), None);
            assert_eq!(video_delay(&clip(&table(), 0, &edits, 1)), None);
            assert_eq!(video_delay(&clip(&[], 80, &edits, 1)), None);
            assert_eq!(video_delay(&[input, atom(b"moof", &[])].concat()), None);
        }
        for list in [
            vec![0, 1, 100, 10, 1 << 16],
            vec![0, 2, 250, 0, 1 << 16, 100, 10, 1 << 16],
            vec![0, 2, 250, u32::MAX, 1 << 16, 100, 10, 2 << 16],
        ] {
            let edits = atom(b"edts", &atom(b"elst", &words(&list)));
            assert_eq!(video_delay(&clip(&table(), 80, &edits, 1)), None);
        }
    }

    #[test]
    fn preserves_the_decoder_clock_and_detects_a_single_vp9_description() {
        let list = [0, 2, 7, u32::MAX, 1 << 16, 100, 10, 1 << 16];
        let edits = atom(b"edts", &atom(b"elst", &words(&list)));
        let file = clip(&table(), 80, &edits, 1);
        let timing = video_timing(&file, 4).unwrap();
        assert!(!timing.is_vp9);
        assert_eq!(timing.offset, 1.0 / 60.0);
        assert_eq!(timing.period, 1.0 / 60.0);
        let description = atom(b"stsd", &[words(&[0, 1]), atom(b"vp09", &[])].concat());
        let file = clip(&[table(), description].concat(), 80, &edits, 1);
        assert!(video_timing(&file, 4).unwrap().is_vp9);
    }

    #[test]
    fn a_trailing_zero_delta_requires_an_edit_that_includes_the_last_picture() {
        let table = [
            atom(b"stsz", &words(&[0, 10, 3])),
            atom(b"stts", &words(&[0, 2, 2, 60, 1, 0])),
        ]
        .concat();
        let file = |length| {
            let list = [0, 2, 250, u32::MAX, 1 << 16, length, 0, 1 << 16];
            clip(&table, 120, &atom(b"edts", &atom(b"elst", &words(&list))), 1)
        };
        let timing = video_timing(&file(201), 3).unwrap();
        assert_eq!(timing.delay, 0.25);
        assert_eq!(timing.frames, [0.0, 0.1, 0.2]);
        assert_eq!(timing.end, 0.201);
        assert!(video_timing(&file(200), 3).is_none());
        assert!(video_timing(&clip(&table, 120, &[], 1), 3).is_none());
    }

    #[test]
    fn only_the_preview_loses_the_empty_edit_without_moving_following_boxes() {
        for list in [
            vec![0, 2, 7, u32::MAX, 1 << 16, 100, 10, 1 << 16],
            vec![1 << 24, 2, 0, 7, u32::MAX, u32::MAX, 1 << 16, 0, 100, 0, 10, 1 << 16],
        ] {
            let box_data = atom(b"elst", &words(&list));
            let file = clip(&table(), 80, &atom(b"edts", &box_data), 1);
            let original = [file, atom(b"mdat", b"video samples")].concat();
            let timing = video_timing(&original, 4).unwrap();
            let (at, replacement) = timing.replacement.unwrap();
            let mut preview = original.clone();
            let range = at..at + replacement.len();
            assert_eq!(original[range.clone()], box_data);
            preview[range].copy_from_slice(&replacement);
            let modified = video_timing(&preview, 4).unwrap();
            assert_eq!(modified.delay, 0.0);
            assert_eq!(modified.offset, timing.offset);
            assert_eq!(modified.frames, timing.frames);
            assert_eq!(modified.end, timing.end);
            assert!(modified.replacement.is_none());
            assert_eq!(super::super::child(&preview, b"mdat").unwrap(), b"video samples");
            assert_eq!(video_timing(&original, 4).unwrap().delay, 0.007);
            let mixed = atom(b"edts", &[box_data, atom(b"free", &[])].concat());
            assert!(video_timing(&clip(&table(), 80, &mixed, 1), 4).is_none());
        }
    }

    #[test]
    fn composes_reordered_samples_before_checking_the_variable_rate_duration() {
        // Decode times [0, 10, 60, 70] become [60, 180, 70, 120].
        let offsets = atom(b"ctts", &words(&[0, 4, 1, 60, 1, 170, 1, 10, 1, 50]));
        let table = [table(), offsets].concat();
        let list = [1 << 24, 1, 0, 217, 0, 60, 1 << 16];
        let edits = atom(b"edts", &atom(b"elst", &words(&list)));
        for duration in [80, 130] {
            let file = clip(&table, duration, &edits, 1);
            assert_eq!(video_frames(&file, 4).unwrap(), [0.0, 1.0 / 60.0, 0.1, 0.2]);
        }
        assert!(video_frames(&clip(&table, 129, &edits, 1), 4).is_none());
        assert!(video_frames(&clip(&table, 130, &[], 1), 4).is_none());
    }

    #[test]
    fn version_one_offsets_can_move_a_decoded_picture_before_its_reference() {
        let table = [
            atom(b"stsz", &words(&[0, 7, 3])),
            atom(b"stts", &words(&[0, 1, 3, 60])),
            atom(b"ctts", &words(&[1 << 24, 3, 1, 0, 1, 60, 1, (-60_i32) as u32])),
        ]
        .concat();
        assert_eq!(video_frames(&clip(&table, 180, &[], 1), 3).unwrap(), [0.0, 0.1, 0.2]);
    }

    fn reordered_table(last: u32, codec: &[u8; 4]) -> Vec<u8> {
        // Presentation ticks in decode order are [11, 61, 21, 51, 121].
        // The fourth sample's duration of 25 would cover the second picture at 61.
        [
            atom(b"stsd", &[words(&[0, 1]), atom(codec, &[])].concat()),
            atom(b"stsz", &words(&[0, 9, 5])),
            atom(b"stts", &words(&[0, 4, 2, 10, 1, 28, 1, 25, 1, last])),
            atom(b"stss", &words(&[0, 1, 1])),
            atom(b"ctts", &words(&[0, 5, 1, 11, 1, 51, 1, 1, 1, 3, 1, 48])),
        ]
        .concat()
    }

    fn reordered_track(last: u32, delay: bool, codec: &[u8; 4]) -> Vec<u8> {
        let table = reordered_table(last, codec);
        let mut list = vec![0, if delay { 2 } else { 1 }];
        if delay {
            list.extend([250, u32::MAX, 1 << 16]);
        }
        list.extend([if last == 0 { 184 } else { 200 }, 11, 1 << 16]);
        let edits = atom(b"edts", &atom(b"elst", &words(&list)));
        let file = clip(&table, 110 + last, &edits, 1);
        [file, atom(b"mdat", &[9; 45])].concat()
    }

    #[test]
    fn preview_holds_reordered_avc_pictures_until_the_next_presentation_time() {
        for (last, delay) in [(10, false), (10, true), (0, true)] {
            let original = reordered_track(last, delay, b"avc1");
            let timing = video_timing(&original, 5).unwrap();
            assert_eq!(
                timing.frames,
                [0.0, 10.0 / 600.0, 40.0 / 600.0, 50.0 / 600.0, 110.0 / 600.0]
            );
            assert_eq!(timing.delay, if delay { 0.25 } else { 0.0 });
            let (at, patch) = timing.replacement.unwrap();
            let mut preview = original.clone();
            preview[at..at + patch.len()].copy_from_slice(&patch);
            let modified = video_timing(&preview, 5).unwrap();
            assert_eq!(modified.delay, 0.0);
            assert_eq!(modified.end, timing.end);
            assert_eq!(modified.frames, timing.frames);
            assert_eq!(modified.offset, 0.1);
            assert_eq!(modified.offset, timing.offset);
            assert!(modified.replacement.is_none());
            // New DTS [0, 10, 70, 100, 110]. All offsets are nonnegative.
            let tables = [
                atom(b"stts", &words(&[0, 4, 1, 10, 1, 60, 1, 30, 2, 10])),
                atom(b"stss", &words(&[0, 1, 1])),
                atom(b"ctts", &words(&[0, 4, 1, 60, 1, 100, 2, 0, 1, 60])),
                atom(b"free", &[]),
            ]
            .concat();
            assert!(preview.windows(tables.len()).any(|bytes| bytes == tables));
            assert_eq!(preview.len(), original.len());
            assert_eq!(&preview[preview.len() - 53..], &original[original.len() - 53..]);
            assert_eq!(original, reordered_track(last, delay, b"avc1"));
        }
    }

    #[test]
    fn a_wide_edit_and_media_header_preserve_the_original_presentation_clock() {
        let table = reordered_table(0, b"avc3");
        let list = [1 << 24, 2, 0, 250, u32::MAX, u32::MAX, 1 << 16, 0, 184, 0, 11, 1 << 16];
        let edits = atom(b"edts", &atom(b"elst", &words(&list)));
        let header = words(&[1 << 24, 0, 0, 0, 0, 600, 0, 110]);
        let mut file = clip_with_header(&table, &header, &edits, 1);
        let timing = video_timing(&file, 5).unwrap();
        let (at, patch) = timing.replacement.unwrap();
        file[at..at + patch.len()].copy_from_slice(&patch);
        let restored = video_timing(&file, 5).unwrap();
        assert_eq!(restored.offset, 0.1);
        assert_eq!(restored.delay, 0.0);
        assert_eq!(restored.end, 0.184);
        assert_eq!(restored.frames, timing.frames);
        assert!(restored.replacement.is_none());
    }

    #[test]
    fn unsupported_timing_repairs_keep_the_index_and_only_remove_a_leading_wait() {
        // The corrected tables need eight runs but only six fit in the source.
        let small = [
            atom(b"stsd", &[words(&[0, 1]), atom(b"avc1", &[])].concat()),
            atom(b"stsz", &words(&[0, 9, 5])),
            atom(b"stts", &words(&[0, 2, 4, 10, 1, 20])),
            atom(b"ctts", &words(&[0, 4, 1, 10, 1, 5, 1, 25, 2, 10])),
        ]
        .concat();
        let edits = |start| {
            atom(
                b"edts",
                &atom(b"elst", &words(&[0, 2, 250, u32::MAX, 1 << 16, 200, start, 1 << 16])),
            )
        };
        for file in [
            clip(&small, 60, &edits(10), 1),
            reordered_track(10, true, b"av01"),
            clip(&reordered_table(10, b"avc1"), 120, &edits(21), 1),
        ] {
            let timing = video_timing(&file, 5).unwrap();
            assert!(timing.frames.len() >= 3);
            let (at, patch) = timing.replacement.unwrap();
            assert_eq!(patch.len(), 40);
            assert_eq!(&file[at + 4..at + 8], b"elst");
            let mut preview = file;
            preview[at..at + patch.len()].copy_from_slice(&patch);
            let restored = video_timing(&preview, 5).unwrap();
            assert_eq!(restored.frames, timing.frames);
            assert_eq!(restored.offset, timing.offset);
            assert!(restored.replacement.is_none());
        }
        assert!(
            video_timing(&reordered_track(10, false, b"av01"), 5)
                .unwrap()
                .replacement
                .is_none()
        );
    }

    #[test]
    fn a_smaller_composition_offset_during_decode_lead_in_can_extend_only_the_media_header() {
        // DTS [0, 10, 20, 48, 73]. The first three samples decode by
        // the edit start at 21, with offsets [21, 61, 11]. Some muxers
        // count ten ticks of this lead-in in mdhd but not in elst.
        let table = [
            atom(b"stsd", &[words(&[0, 1]), atom(b"avc1", &[])].concat()),
            atom(b"stsz", &words(&[0, 9, 5])),
            atom(b"stts", &words(&[0, 4, 2, 10, 1, 28, 1, 25, 1, 10])),
            atom(b"ctts", &words(&[0, 5, 1, 21, 1, 61, 1, 11, 1, 13, 1, 58])),
        ]
        .concat();
        let build = |header, length| {
            let list = [0, 1, length, 21, 1 << 16];
            clip(&table, header, &atom(b"edts", &atom(b"elst", &words(&list))), 1)
        };
        let expected = video_timing(&build(120, 200), 5).unwrap();
        let mut file = build(130, 200);
        let timing = video_timing(&file, 5).unwrap();
        assert_eq!(timing.frames, expected.frames);
        assert_eq!(timing.offset, expected.offset);
        let (at, patch) = timing.replacement.unwrap();
        file[at..at + patch.len()].copy_from_slice(&patch);
        assert_eq!(video_frames(&file, 5).unwrap(), expected.frames);
        for (duration, edit) in [(129, 200), (131, 200), (130, 199), (130, 201)] {
            assert!(video_timing(&build(duration, edit), 5).is_none());
        }
    }

    #[test]
    fn ambiguous_tracks_edits_or_incomplete_tables_use_the_browser_clock() {
        let good = clip(&table(), 80, &[], 1);
        for length in 0..good.len() {
            assert!(video_frames(&good[..length], 4).is_none());
        }
        for count in [0, 2, MAX_TRACKS + 1] {
            assert!(video_frames(&clip(&table(), 80, &[], count), 4).is_none());
        }
        for last in [atom(b"moof", &[]), good.clone(), vec![0; 6]] {
            assert!(video_frames(&[good.clone(), last].concat(), 4).is_none());
        }
        for list in [
            vec![0, 1, 100, 3, 1 << 16],
            vec![0, 1, 100, u32::MAX, 1 << 16],
            vec![0, 1, 100, 0, 2 << 16],
            vec![0, 2, 100, 0, 1 << 16, 100, 10, 1 << 16],
        ] {
            let edits = atom(b"edts", &atom(b"elst", &words(&list)));
            assert!(video_frames(&clip(&table(), 80, &edits, 1), 4).is_none());
        }
        for bad in [
            vec![0, 1, 3, 0],
            vec![0, 1, 5, 0],
            vec![0, 1, 4],
            vec![2 << 24, 1, 4, 0],
            vec![0, 2, 1, 10, 3, 0],
        ] {
            let table = [table(), atom(b"ctts", &words(&bad))].concat();
            assert!(video_frames(&clip(&table, 80, &[], 1), 4).is_none());
        }
        for bad in [vec![0, 1, 3, 10], vec![0, 1, 4, 0], vec![0, 1, u32::MAX, 10]] {
            let table = [atom(b"stsz", &words(&[0, 1, 4])), atom(b"stts", &words(&bad))].concat();
            assert!(video_frames(&clip(&table, 80, &[], 1), 4).is_none());
        }
    }

    #[test]
    fn damaged_video_clips_are_refused_without_panicking() {
        let reordered = [
            atom(b"stsz", &words(&[0, 7, 3])),
            atom(b"stts", &words(&[0, 1, 3, 60])),
            atom(b"ctts", &words(&[1 << 24, 3, 1, 0, 1, 60, 1, (-60_i32) as u32])),
        ]
        .concat();
        let list = [0, 2, 7, u32::MAX, 1 << 16, 100, 10, 1 << 16];
        let delayed = clip(&table(), 80, &atom(b"edts", &atom(b"elst", &words(&list))), 1);
        for (original, limit) in [(clip(&reordered, 180, &[], 1), 3), (delayed, 4)] {
            assert!(video_timing(&original, limit).is_some());
            damage(&original, limit);
        }
    }

    fn damage(original: &[u8], limit: usize) {
        crate::mp4::tests::damage(original, |bytes| {
            if let Some(timing) = video_timing(bytes, limit) {
                assert!(timing.frames.iter().all(|frame| frame.is_finite()));
                // Without an edit list the clip has no end of its own, which reads as infinity.
                let values = [timing.period, timing.offset, timing.delay];
                assert!(
                    values.iter().all(|n| n.is_finite()) && !timing.end.is_nan(),
                    "{values:?} {}",
                    timing.end
                );
                assert!(timing.frames.windows(2).all(|pair| pair[0] < pair[1]));
            }
            assert!(video_delay(bytes).is_none_or(f64::is_finite));
        });
    }
}
