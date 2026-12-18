//! Finding a song's BPM and offset from taps along with the music (D257), for the BPM and offset adjustment that
//! VISION lists among the tools both playfields share.
//!
//! The charter taps once a beat while the song plays, and [`from_taps`] fits a steady beat through the taps:
//! the BPM, and the offset, the time in the audio of the beat the taps fall on that comes first after the audio
//! starts, which is where URC's `timing.offset` puts beat 0. Taps do not have to cover every beat: a gap of about two
//! beats counts as two beats, so a missed tap or a pause to breathe does not halve the tempo, and a second tap much
//! closer than a beat after another is taken as a double tap and left out, and so is a tap more beats away than any
//! song has, as after a tight cluster of taps. After the first fit, taps more than a
//! quarter of a beat from their fitted beat are left out and the rest fitted again, so one stray tap does not pull
//! the result.
//!
//! The result is in floating point, as taps are; the workbench rounds the BPM to what the charter accepts before
//! writing it into the chart's timing. [`Estimate::spread`] says how steady the taps were.
//!
//! ```
//! use urg_editor::tempo::from_taps;
//!
//! // Taps at 120 BPM, a beat every half second, starting 0.3 s into the song, with the fourth beat missed.
//! let taps = [0.3, 0.8, 1.3, 2.3, 2.8, 3.3];
//! let estimate = from_taps(&taps).unwrap();
//! assert!((estimate.bpm - 120.0).abs() < 1e-9);
//! assert!((estimate.offset - 0.3).abs() < 1e-9);
//! assert_eq!(estimate.beats, 7);
//! ```

use serde::{Deserialize, Serialize};

/// The fewest taps [`from_taps`] fits a beat through.
pub const MIN_TAPS: usize = 4;

/// The most beats taps are numbered over; a tap further on is left out.
const MAX_BEATS: u64 = u32::MAX as u64;

/// How far from its fitted beat, as a share of a beat, a tap may be before the second fit leaves it out.
const STRAY: f64 = 0.25;

/// A steady beat fitted through taps.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Estimate {
    /// Beats per minute.
    pub bpm: f64,
    /// The time in seconds of the first fitted beat at or after the start of the audio, to use as the offset of
    /// beat 0.
    pub offset: f64,
    /// The time in seconds of the fitted beat of the first tap used.
    pub first: f64,
    /// How many beats the used taps span, from the first to the last, both counted.
    pub beats: u64,
    /// How many taps were used.
    pub used: usize,
    /// How many taps were left out, as double taps or strays.
    pub dropped: usize,
    /// The typical distance of a used tap from its fitted beat, in seconds (the root mean square).
    pub spread: f64,
}

/// A steady beat through `taps`, times in seconds in the audio in any order, as the module describes, or `None`
/// with fewer than [`MIN_TAPS`] usable taps, taps that do not move forward or taps too close together to give a
/// finite BPM. Times that are not finite are left out.
#[must_use]
pub fn from_taps(taps: &[f64]) -> Option<Estimate> {
    let mut times: Vec<f64> = taps.iter().copied().filter(|time| time.is_finite()).collect();
    times.sort_by(f64::total_cmp);
    let given = times.len();
    let gaps: Vec<f64> = times
        .windows(2)
        .map(|pair| pair[1] - pair[0])
        .filter(|gap| *gap > 0.0)
        .collect();
    let typical = median(gaps)?;
    // Number the taps by beat, leaving out taps closer than half a beat to the one before.
    let mut numbered = vec![(0_u64, *times.first()?)];
    for &time in &times[1..] {
        let (beat, previous) = *numbered.last()?;
        let steps = ((time - previous) / typical).round();
        // A tap more beats away than any song has, as past a tight cluster of taps, is left out rather than
        // numbered past what a beat count holds (D359).
        #[allow(clippy::cast_precision_loss)]
        if steps >= 1.0 && steps <= (MAX_BEATS - beat) as f64 {
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            numbered.push((beat + steps as u64, time));
        }
    }
    let (mut period, mut intercept) = fit(&numbered)?;
    let kept: Vec<_> = numbered
        .iter()
        .copied()
        .filter(|&(beat, time)| (time - predict(beat, period, intercept)).abs() <= STRAY * period)
        .collect();
    if kept.len() < numbered.len() && kept.len() >= MIN_TAPS {
        (period, intercept) = fit(&kept)?;
        numbered = kept;
    }
    let first_beat = numbered.first()?.0;
    let last_beat = numbered.last()?.0;
    let first = predict(first_beat, period, intercept);
    let squares: f64 = numbered
        .iter()
        .map(|&(beat, time)| (time - predict(beat, period, intercept)).powi(2))
        .sum();
    #[allow(clippy::cast_precision_loss)]
    let spread = (squares / numbered.len() as f64).sqrt();
    Some(Estimate {
        bpm: 60.0 / period,
        offset: first.rem_euclid(period),
        first,
        beats: last_beat - first_beat + 1,
        used: numbered.len(),
        dropped: given - numbered.len(),
        spread,
    })
}

#[allow(clippy::cast_precision_loss)]
fn predict(beat: u64, period: f64, intercept: f64) -> f64 {
    intercept + beat as f64 * period
}

/// The least-squares period and intercept of `time = intercept + beat × period`, or `None` with fewer than
/// [`MIN_TAPS`] points or a period that is not positive or so short that its BPM is not a finite number, as taps a
/// few hundred decimal places of a second apart give (D367).
#[allow(clippy::cast_precision_loss)]
fn fit(points: &[(u64, f64)]) -> Option<(f64, f64)> {
    if points.len() < MIN_TAPS {
        return None;
    }
    let count = points.len() as f64;
    let mean_beat = points.iter().map(|&(beat, _)| beat as f64).sum::<f64>() / count;
    let mean_time = points.iter().map(|&(_, time)| time).sum::<f64>() / count;
    let (mut covariance, mut variance) = (0.0, 0.0);
    for &(beat, time) in points {
        let beat = beat as f64 - mean_beat;
        covariance += beat * (time - mean_time);
        variance += beat * beat;
    }
    let period = covariance / variance;
    (period.is_finite() && period > 0.0 && (60.0 / period).is_finite())
        .then_some((period, mean_time - period * mean_beat))
}

fn median(mut values: Vec<f64>) -> Option<f64> {
    if values.is_empty() {
        return None;
    }
    values.sort_by(f64::total_cmp);
    let middle = values.len() / 2;
    Some(if values.len().is_multiple_of(2) {
        f64::midpoint(values[middle - 1], values[middle])
    } else {
        values[middle]
    })
}

#[cfg(test)]
mod tests;
