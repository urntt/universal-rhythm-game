//! Opt-in sound and sight trials for the two player hosts.
//!
//! Both clocks are uncorrected. The first trial uses estimated audible time. The second records the
//! timestamp of the first rendered frame after each crossing. Subtraction cancels a repeatable input
//! delay, but cannot distinguish input jitter or anticipation from actual device latency.

use serde::{Deserialize, Serialize};
use urg_gameplay::calibration::{Suggestion, from_taps, visual};

use crate::choices::CHOICES;

const PULSES: usize = 12;
const PERIOD: f64 = 60.0 / 100.0;
const LEAD: f64 = 0.9;
const MAX_FRAME_LATENESS: f64 = 0.1;
const WINDOW: f64 = (PERIOD - MAX_FRAME_LATENESS) / 2.0;
const SPREAD_WARNING: f64 = 0.05;

/// Schedule in elapsed real seconds. Independent of the loaded chart and playback speed.
#[derive(Debug, Clone, Copy, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Pattern {
    /// Beat times, including warmup.
    pub beats: [f64; PULSES],
    /// Seconds between adjacent beats.
    pub period: f64,
    /// End of the trial, including time to finish a late tap.
    pub duration: f64,
    /// Number of introductory beats ignored when scoring.
    pub warmup: usize,
    /// Minimum distinct beats per trial before reporting a suggestion.
    pub required: usize,
    /// Upper bound on taps recorded per trial, including stray and repeated taps.
    pub max_taps: usize,
    /// Upper bound on frame timestamps per silent trial.
    pub max_frames: usize,
}

/// Return the player's common calibration schedule.
pub fn pattern() -> Pattern {
    Pattern {
        beats: std::array::from_fn(|index| LEAD + PERIOD * index as f64),
        period: PERIOD,
        duration: LEAD + PULSES as f64 * PERIOD,
        warmup: 2,
        required: 6,
        max_taps: 64,
        max_frames: 16_384,
    }
}

/// Elapsed times in seconds, from a single trial. Never combine samples across devices or trials.
#[derive(Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Trial {
    /// Press times in the trial clock.
    pub taps: Vec<f64>,
    /// Actual frame times in the silent trial. No timestamps are needed for sound.
    pub frames: Vec<f64>,
}

impl Trial {
    /// Record an input edge. The score only considers one input per beat.
    pub fn tap(&mut self, elapsed: f64) {
        let plan = pattern();
        if self.taps.len() < plan.max_taps && (0.0..plan.duration).contains(&elapsed) {
            self.taps.push(elapsed);
        }
    }

    /// Record a rendered frame. Ignore duplicate timestamps and invalid samples.
    pub fn frame(&mut self, elapsed: f64) {
        let plan = pattern();
        if self.frames.len() < plan.max_frames
            && (0.0..plan.duration).contains(&elapsed)
            && self.frames.last().is_none_or(|last| elapsed > *last)
        {
            self.frames.push(elapsed);
        }
    }

    fn score(&self, silent: bool) -> Option<Suggestion> {
        let plan = pattern();
        if self.taps.len() > plan.max_taps || self.frames.len() > plan.max_frames {
            return None;
        }
        if silent && (self.frames.iter().any(|f| !f.is_finite()) || self.frames.windows(2).any(|p| p[0] > p[1])) {
            return None;
        }
        let cues: Vec<_> = plan.beats[plan.warmup..]
            .iter()
            .filter_map(|&beat| {
                if !silent {
                    return Some(beat);
                }
                let first = self.frames.partition_point(|&frame| frame < beat);
                self.frames
                    .get(first)
                    .copied()
                    .filter(|&frame| frame - beat <= MAX_FRAME_LATENESS)
            })
            .collect();
        // Excluding taps outside every cue window prevents a dropped frame or a warmup tap from
        // becoming a distant match when it happens to be the first or last input.
        let taps: Vec<_> = self
            .taps
            .iter()
            .copied()
            .filter(|tap| cues.iter().any(|cue| (tap - cue).abs() < WINDOW))
            .collect();
        from_taps(&cues, &taps)
    }
}

/// Robust estimates for one round. These include the player's input timing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Statistics {
    /// Distinct matched beats, excluding warmup.
    pub count: usize,
    /// Median tap minus cue time in milliseconds. Positive means late.
    pub median_ms: i32,
    /// Median absolute deviation from the median, in milliseconds.
    pub spread_ms: u32,
}

impl From<Suggestion> for Statistics {
    fn from(value: Suggestion) -> Self {
        Self {
            count: value.count,
            median_ms: (value.offset * 1000.0).round() as i32,
            spread_ms: (value.spread * 1000.0).round() as u32,
        }
    }
}

/// The result of both trials. This object cannot change user preferences.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Assessment {
    /// Taps relative to the estimated sound clock.
    pub sound: Option<Statistics>,
    /// Taps relative to actual rendered frames.
    pub sight: Option<Statistics>,
    /// Absolute visual correction in milliseconds, independent of the current correction.
    pub suggested_ms: Option<i32>,
    /// The scatter in at least one trial warrants another attempt.
    pub unsteady: bool,
}

/// Estimate the visual offset relative to sound (D183). A missing or short trial never recommends zero.
///
/// ```rust
/// use urg_client::calibration::{Trial, assess, pattern};
/// let mut sound = Trial::default();
/// let mut sight = Trial::default();
/// for at in pattern().beats {
///     sound.tap(at + 0.025);
///     sight.frame(at);
///     sight.tap(at + 0.065);
/// }
/// assert_eq!(assess(&sound, &sight).suggested_ms, Some(40));
/// ```
pub fn assess(sound: &Trial, sight: &Trial) -> Assessment {
    let sound = sound.score(false);
    let sight = sight.score(true);
    let enough = |s: &Suggestion| s.count >= pattern().required;
    let suggested_ms = sound
        .filter(enough)
        .zip(sight.filter(enough))
        .map(|(heard, seen)| (visual(seen, heard.offset).offset * 1000.0).round() as i32)
        .filter(|v| v.abs() <= CHOICES.offset_limit_ms);
    Assessment {
        sound: sound.map(Into::into),
        sight: sight.map(Into::into),
        suggested_ms,
        unsteady: [sound, sight].into_iter().flatten().any(|s| s.spread > SPREAD_WARNING),
    }
}

#[cfg(test)]
mod tests;
