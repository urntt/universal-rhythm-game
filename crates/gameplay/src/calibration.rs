//! Offset suggestions for VISION's calibration centre: from taps along with a beat, or from the press offsets of
//! earlier runs (their Fast/Late spread).
//!
//! A suggestion only reports how far inputs land from where they should; nothing here changes a setting. The
//! offset is the median of the samples, so a few stray taps or a mistimed note barely move it, and the spread is
//! their median distance from it, to tell a steady player from guesses.
//!
//! ```
//! use urg_gameplay::calibration;
//!
//! // Taps about 20 ms after each beat, with one stray tap.
//! let beats = [0.5, 1.0, 1.5, 2.0, 2.5];
//! let taps = [0.52, 1.02, 1.32, 2.02, 2.52];
//! let suggestion = calibration::from_taps(&beats, &taps).unwrap();
//! assert!((suggestion.offset - 0.02).abs() < 1e-9);
//! assert_eq!(suggestion.count, 5);
//! ```

/// How far inputs land from their beats or notes.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Suggestion {
    /// The median of input time minus the time it was meant for, in seconds: positive when inputs land late.
    /// Subtracting it from input times lines them up.
    pub offset: f64,
    /// The median distance of the samples from `offset`, in seconds.
    pub spread: f64,
    /// How many samples it was worked out from.
    pub count: usize,
}

/// A suggestion from taps along with beats, all in song seconds.
///
/// Each tap is paired with the nearest beat, and where several taps share a beat only the nearest counts, so a
/// double tap or a tap on a beat the player missed does not count twice. The order of either list does not
/// matter. Times that are not finite are left out. Returns `None` when no tap can be paired with a beat.
#[must_use]
pub fn from_taps(beats: &[f64], taps: &[f64]) -> Option<Suggestion> {
    let mut beats: Vec<f64> = beats.iter().copied().filter(|beat| beat.is_finite()).collect();
    beats.sort_by(f64::total_cmp);
    beats.dedup();
    if beats.is_empty() {
        return None;
    }
    // The signed distance of the nearest tap to each beat.
    let mut nearest: Vec<Option<f64>> = vec![None; beats.len()];
    for &tap in taps.iter().filter(|tap| tap.is_finite()) {
        let after = beats.partition_point(|&beat| beat < tap);
        let index = match (after.checked_sub(1), beats.get(after)) {
            (Some(before), Some(&next)) if next - tap < tap - beats[before] => after,
            (Some(before), _) => before,
            (None, _) => after,
        };
        let distance = tap - beats[index];
        if nearest[index].is_none_or(|kept: f64| distance.abs() < kept.abs()) {
            nearest[index] = Some(distance);
        }
    }
    from_offsets(nearest.into_iter().flatten())
}

/// A suggestion from press offsets in seconds, negative when early, such as the `offset` of the judgments of one
/// or more runs. Offsets that are not finite are left out. Returns `None` when there are none.
///
/// For judgment-line charts, take the offsets from
/// [`falling::KeyJudge::press_offsets`](crate::falling::KeyJudge::press_offsets), which leaves out the Drags and
/// Flicks that were caught without a press.
#[must_use]
pub fn from_offsets(offsets: impl IntoIterator<Item = f64>) -> Option<Suggestion> {
    let mut samples: Vec<f64> = offsets.into_iter().filter(|offset| offset.is_finite()).collect();
    let offset = median(&mut samples)?;
    let count = samples.len();
    let mut distances: Vec<f64> = samples.iter().map(|sample| (sample - offset).abs()).collect();
    let spread = median(&mut distances).unwrap_or(0.0);
    Some(Suggestion { offset, spread, count })
}

/// The visual offset from a silent test where the player taps to a cue seen on screen (D183), as VISION's visual
/// calibration needs: `seen` is [`from_taps`] with the playhead times the cue frames were drawn and the playhead times
/// the taps arrived, no offsets applied, and `input` is the device's input offset in real seconds, as
/// `urg_playback::Offsets` keeps it. Taps to a seen cue land late by the visual offset plus the input offset, so the
/// visual offset is what is left after taking `input` away. Spread and count are those of `seen`.
///
/// When the input offset came from taps to sound alone with no audio offset set, it holds the audio delay too, and
/// the result is then the visual offset relative to sound, which is what lines frames up with what is heard.
#[must_use]
pub fn visual(seen: Suggestion, input: f64) -> Suggestion {
    Suggestion {
        offset: seen.offset - input,
        ..seen
    }
}

/// The median of `values`, sorting them.
fn median(values: &mut [f64]) -> Option<f64> {
    values.sort_by(f64::total_cmp);
    let middle = values.len() / 2;
    match values.len() {
        0 => None,
        length if length % 2 == 1 => Some(values[middle]),
        _ => Some(f64::midpoint(values[middle - 1], values[middle])),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-9
    }

    #[test]
    fn offsets_give_their_median_and_spread() {
        let suggestion = from_offsets([0.01, -0.02, 0.03, 0.05, f64::NAN]).unwrap();
        assert!(close(suggestion.offset, 0.02));
        // Distances 0.01, 0.04, 0.01, 0.03: median 0.02.
        assert!(close(suggestion.spread, 0.02));
        assert_eq!(suggestion.count, 4);
        assert_eq!(from_offsets([]), None);
        assert_eq!(from_offsets([f64::INFINITY]), None);
        let one = from_offsets([-0.01]).unwrap();
        assert_eq!((one.offset, one.spread, one.count), (-0.01, 0.0, 1));
    }

    #[test]
    fn the_visual_offset_is_what_the_input_offset_leaves() {
        let seen = from_taps(&[1.0, 2.0, 3.0], &[1.07, 2.07, 3.07]).unwrap();
        let shown = visual(seen, 0.03);
        assert!(close(shown.offset, 0.04));
        assert_eq!((shown.spread, shown.count), (seen.spread, 3));
    }

    #[test]
    fn taps_pair_with_their_nearest_beat_once() {
        let beats = [2.0, 0.5, 1.0, 1.5, 1.0];
        // An early tap before the first beat, a double tap on 1.0 and a late tap after the last.
        let taps = [0.45, 0.98, 1.04, 1.47, 2.05];
        let suggestion = from_taps(&beats, &taps).unwrap();
        assert_eq!(suggestion.count, 4);
        // Distances -0.05, -0.02, -0.03, 0.05: median -0.025.
        assert!(close(suggestion.offset, -0.025));
        // A tap halfway between two beats goes to the earlier one.
        let halfway = from_taps(&[1.0, 2.0], &[1.5]).unwrap();
        assert!(close(halfway.offset, 0.5));
        assert_eq!(from_taps(&[], &[1.0]), None);
        assert_eq!(from_taps(&[1.0], &[]), None);
        assert_eq!(from_taps(&[f64::NAN], &[1.0]), None);
    }

    proptest! {
        #[test]
        fn steady_taps_give_their_lag(lag in -0.2_f64..0.2, beats in 2_usize..40) {
            let beats: Vec<f64> = (0..beats).map(|beat| beat as f64 * 0.5).collect();
            let taps: Vec<f64> = beats.iter().map(|beat| beat + lag).collect();
            let suggestion = from_taps(&beats, &taps).unwrap();
            prop_assert!((suggestion.offset - lag).abs() < 1e-9);
            prop_assert!(suggestion.spread < 1e-9);
            prop_assert_eq!(suggestion.count, beats.len());
        }

        #[test]
        fn the_offset_lies_within_the_samples(samples in prop::collection::vec(-1.0_f64..1.0, 1..50)) {
            let suggestion = from_offsets(samples.iter().copied()).unwrap();
            let low = samples.iter().copied().fold(f64::INFINITY, f64::min);
            let high = samples.iter().copied().fold(f64::NEG_INFINITY, f64::max);
            prop_assert!(low <= suggestion.offset && suggestion.offset <= high);
            prop_assert!(suggestion.spread >= 0.0 && suggestion.spread <= high - low);
        }
    }
}
