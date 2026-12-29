//! Index ordinary, non-fragmented MP4 videos for the web player.

use super::{boxes, media_ticks, next_box, read, scale};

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

fn runs(table: &[u8]) -> Option<&[[u8; 8]]> {
    let (entries, extra) = table.get(8..)?.as_chunks::<8>();
    (word(table, 4)? as usize == entries.len() && extra.is_empty()).then_some(entries)
}

struct Samples {
    points: Vec<i64>,
    shortest: u32,
    is_vp9: bool,
    open_end: bool,
}

// The decoding order is not necessarily the display order. Compose in
// integer media ticks, including signed offsets for version 1 of ctts.
fn timestamps(table: &[u8], duration: u64, limit: usize) -> Option<Samples> {
    let [sizes, decoding, offsets, description] = fields(table, [b"stsz", b"stts", b"ctts", b"stsd"])?;
    let sizes = sizes?;
    let count = word(sizes, 8)? as usize;
    let entries = if word(sizes, 4)? == 0 { count } else { 0 };
    let decoding = decoding?;
    if count == 0
        || count > limit
        || word(sizes, 0)? != 0
        || word(decoding, 0)? != 0
        || sizes.len() != entries.checked_mul(4)?.checked_add(12)?
    {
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
            for point in &mut points[first..first + len] {
                *point = point.checked_add(offset)?;
            }
            first += len;
        }
        if first != count {
            return None;
        }
        let last = *points.last()?;
        points.sort_unstable();
        if final_delta == 0 && last != *points.last()? {
            return None;
        }
    }
    // FFmpeg can store the presentation span in mdhd when composition
    // offsets change the final timestamp of a variable-rate stream.
    let span = points.last()?.checked_sub(*points.first()?)?.checked_add(final_delta)?;
    if u64::try_from(current).ok()? != duration && u64::try_from(span).ok()? != duration {
        return None;
    }
    let is_vp9 = description.is_some_and(|data| {
        if data.get(..8) != Some(&[0, 0, 0, 0, 0, 0, 0, 1]) {
            return false;
        }
        let mut entries = &data[8..];
        next_box(&mut entries).is_some_and(|(kind, _)| kind == *b"vp09" && entries.is_empty())
    });
    Some(Samples {
        points,
        shortest,
        is_vp9,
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
fn edit(bytes: &[u8], data: &[u8]) -> Option<Edit> {
    let [list] = fields(data, [b"elst"])?;
    let list = list?;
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
    if result.delay > 0 {
        // Browsers disagree on empty edits. Give the decoder just the
        // normal-speed edit and wait on the song clock instead. Require
        // exactly one standard elst so no other child can be overwritten.
        if data.len() != list.len() + 8 {
            return None;
        }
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

pub(crate) struct VideoTiming {
    pub(crate) frames: Vec<f64>,
    pub(crate) period: f64,
    pub(crate) offset: f64,
    pub(crate) delay: f64,
    pub(crate) replacement: Option<(usize, Vec<u8>)>,
    pub(crate) end: f64,
    pub(crate) is_vp9: bool,
}

pub(crate) fn video_timing(bytes: &[u8], limit: usize) -> Option<VideoTiming> {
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
    let rate = u128::from(scale(header)?.get());
    let [table] = fields(info, [b"stbl"])?;
    let Samples {
        points,
        shortest,
        is_vp9,
        open_end,
    } = timestamps(table?, media_ticks(header)?, limit.min(bytes.len()))?;
    let edit = match edits {
        Some(edits) => edit(bytes, edits)?,
        None => Edit::default(),
    };
    if points.windows(2).any(|pair| pair[0] >= pair[1]) {
        return None;
    }
    // Only index edits aligned to a picture. Do not guess which frame
    // should be visible at an ambiguous cut or an unmarked leading gap.
    let first = points.binary_search(&edit.start).ok()?;
    let end = match edit.duration {
        Some(duration) => duration as f64 / movie_rate as f64,
        None if open_end => return None,
        None => f64::INFINITY,
    };
    let mut times = Vec::with_capacity(points.len() - first);
    let mut period = f64::from(shortest) / rate as f64;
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
    // A decoder's frame callback may use the original media clock. Keep
    // the exact edit shift to recognize both that clock and the movie clock.
    let offset = edit.start as f64 / rate as f64;
    if *times.last()? >= end || (open_end && first + times.len() != points.len()) {
        return None;
    }
    Some(VideoTiming {
        frames: times,
        delay: edit.delay as f64 / movie_rate as f64,
        replacement: edit.replacement,
        end,
        period,
        offset,
        is_vp9,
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
        let media = atom(
            b"mdia",
            &[
                atom(b"hdlr", b"\0\0\0\0\0\0\0\0vide"),
                atom(b"mdhd", &words(&[0, 0, 0, 600, duration])),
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
}
