//! The latency and sync self-check of VISION's calibration center: what the host timed, summed up per figure, with
//! the clock drift over a long run, as benchmark metrics to save and export.
//!
//! The host times each [`Measure`] while the check runs and passes the samples in seconds. [`Summary::of`] gives the
//! median, the mean, the jitter (the standard deviation) and the range, skipping samples that are not finite numbers.
//! [`Drift::fit`] fits a straight line through the sync offset over the time played: its slope is how fast audio and
//! picture drift apart, and what is left around the line is how much they wander.
//!
//! VISION asks that measured and estimated figures are never mixed up. The figures that start at the player's own
//! action or end at what the player sees or hears, such as the input delay or the hitsound delay, cannot be timed by
//! software alone: [`Measure::is_physical`] says which, and their metrics are estimates unless the host measured
//! them another way, such as with a microphone or a high-speed camera.
//!
//! ```
//! use urg_playback::sync_check::{Drift, Measure, Summary};
//!
//! let judge = Summary::of(Measure::Judge, &[0.001, 0.002, 0.004], false).unwrap();
//! assert_eq!(judge.median, 0.002);
//!
//! // The picture falls behind the music by 1 ms every 10 seconds.
//! let drift = Drift::fit(&[(0.0, 0.0), (10.0, 0.001), (20.0, 0.002)]).unwrap();
//! assert!((drift.per_minute - 0.006).abs() < 1e-12);
//! ```

use serde::{Deserialize, Serialize};

use crate::benchmark::Metric;

/// The shortest stretch of play, in seconds, that a drift is fitted over: a shorter one says too little.
pub const MIN_DRIFT_SPAN: f64 = 10.0;

/// A figure the self-check times.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Measure {
    /// From the player's action to the app receiving the input event.
    Input,
    /// From the app receiving the input event to the judgment being made.
    Judge,
    /// From the player's action to the judgment feedback showing on screen.
    Visual,
    /// From the player's action to the hitsound being heard.
    Hitsound,
    /// How far the note reaching its judgment place is from the music's beat, later picture positive.
    Sync,
}

impl Measure {
    /// Every measure, in the order of VISION's table.
    pub const ALL: [Self; 5] = [Self::Input, Self::Judge, Self::Visual, Self::Hitsound, Self::Sync];

    /// The name metrics start with, such as `input_latency`.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Input => "input_latency",
            Self::Judge => "judge_latency",
            Self::Visual => "visual_latency",
            Self::Hitsound => "hitsound_latency",
            Self::Sync => "sync_offset",
        }
    }

    /// Whether the figure starts at the player's action or ends at what the player sees or hears, so software alone
    /// can only estimate it. Only the judgment delay and the sync offset, both between the app's own clocks, are
    /// measured.
    #[must_use]
    pub const fn is_physical(self) -> bool {
        matches!(self, Self::Input | Self::Visual | Self::Hitsound)
    }
}

/// The samples of one measure, summed up. Times are in seconds.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Summary {
    /// What was timed.
    pub measure: Measure,
    /// Whether the samples were worked out rather than timed.
    pub is_estimate: bool,
    /// How many samples were used.
    pub count: usize,
    /// The middle sample, or the mean of the two middle ones.
    pub median: f64,
    /// The mean.
    pub mean: f64,
    /// How much the samples vary: their standard deviation.
    pub jitter: f64,
    /// The smallest sample.
    pub min: f64,
    /// The largest sample.
    pub max: f64,
}

impl Summary {
    /// Sums up `samples` of `measure`, skipping those that are not finite numbers, or `None` when none is left.
    /// `is_estimate` says whether the host worked the samples out; for a [physical](Measure::is_physical) measure it
    /// should be true unless the host timed the samples outside the app.
    #[must_use]
    pub fn of(measure: Measure, samples: &[f64], is_estimate: bool) -> Option<Self> {
        let mut sorted: Vec<f64> = samples.iter().copied().filter(|sample| sample.is_finite()).collect();
        if sorted.is_empty() {
            return None;
        }
        sorted.sort_by(f64::total_cmp);
        let count = sorted.len();
        let middle = count / 2;
        let median = if count.is_multiple_of(2) {
            f64::midpoint(sorted[middle - 1], sorted[middle])
        } else {
            sorted[middle]
        };
        let mean = mean(&sorted);
        let variance = sorted.iter().map(|sample| (sample - mean).powi(2)).sum::<f64>() / len(count);
        Some(Self {
            measure,
            is_estimate,
            count,
            median,
            mean,
            jitter: variance.sqrt(),
            min: sorted[0],
            max: sorted[count - 1],
        })
    }

    /// The summary as benchmark metrics: `<name>` for the median and `<name>_jitter`, both in seconds and better
    /// when smaller. For the sync offset, which can be either side of zero, the metric is how far the median is
    /// from zero.
    #[must_use]
    pub fn metrics(&self) -> Vec<Metric> {
        let name = self.measure.name();
        let median = if self.measure == Measure::Sync {
            self.median.abs()
        } else {
            self.median
        };
        let metric = if self.is_estimate {
            Metric::estimated
        } else {
            Metric::measured
        };
        vec![
            metric(name.to_owned(), median, "s".to_owned(), false),
            metric(format!("{name}_jitter"), self.jitter, "s".to_owned(), false),
        ]
    }
}

/// How the sync offset changed over a long run.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Drift {
    /// How much the offset grows each minute played, in seconds; positive when the picture falls behind.
    pub per_minute: f64,
    /// The offset the line gives at the start, in seconds.
    pub start: f64,
    /// How far the samples stray from the line: the root mean square of what is left, in seconds.
    pub wander: f64,
    /// How many seconds of play the samples cover.
    pub span: f64,
    /// How many samples were used.
    pub count: usize,
}

impl Drift {
    /// Fits a line through `samples` of `(seconds played, sync offset)`, skipping pairs that are not finite
    /// numbers, or `None` when they cover less than [`MIN_DRIFT_SPAN`] seconds.
    #[must_use]
    pub fn fit(samples: &[(f64, f64)]) -> Option<Self> {
        let samples: Vec<(f64, f64)> = samples
            .iter()
            .copied()
            .filter(|(at, offset)| at.is_finite() && offset.is_finite())
            .collect();
        let first = samples.iter().map(|sample| sample.0).fold(f64::INFINITY, f64::min);
        let last = samples.iter().map(|sample| sample.0).fold(f64::NEG_INFINITY, f64::max);
        let span = last - first;
        if span.is_nan() || span < MIN_DRIFT_SPAN {
            return None;
        }
        let count = samples.len();
        let times: Vec<f64> = samples.iter().map(|sample| sample.0).collect();
        let offsets: Vec<f64> = samples.iter().map(|sample| sample.1).collect();
        let (mean_time, mean_offset) = (mean(&times), mean(&offsets));
        let spread: f64 = times.iter().map(|at| (at - mean_time).powi(2)).sum();
        let together: f64 = samples
            .iter()
            .map(|(at, offset)| (at - mean_time) * (offset - mean_offset))
            .sum();
        let slope = together / spread;
        let start = mean_offset - slope * mean_time;
        let left = samples
            .iter()
            .map(|(at, offset)| (offset - (start + slope * at)).powi(2))
            .sum::<f64>()
            / len(count);
        Some(Self {
            per_minute: slope * 60.0,
            start,
            wander: left.sqrt(),
            span,
            count,
        })
    }

    /// The drift as benchmark metrics: `clock_drift`, how far the offset moves each minute either way, and
    /// `clock_wander`, both in seconds, measured and better when smaller.
    #[must_use]
    pub fn metrics(&self) -> Vec<Metric> {
        vec![
            Metric::measured("clock_drift", self.per_minute.abs(), "s/min", false),
            Metric::measured("clock_wander", self.wander, "s", false),
        ]
    }
}

#[allow(clippy::cast_precision_loss)]
fn len(count: usize) -> f64 {
    count as f64
}

fn mean(values: &[f64]) -> f64 {
    values.iter().sum::<f64>() / len(values.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_summary_skips_samples_that_are_not_numbers() {
        let summary = Summary::of(Measure::Hitsound, &[0.03, f64::NAN, 0.01, 0.02, 0.04], true).unwrap();
        assert_eq!(summary.count, 4);
        assert!((summary.median - 0.025).abs() < 1e-12);
        assert!((summary.mean - 0.025).abs() < 1e-12);
        assert!((summary.jitter - 0.000_125_f64.sqrt()).abs() < 1e-12);
        assert_eq!((summary.min, summary.max), (0.01, 0.04));
        assert!(Summary::of(Measure::Input, &[f64::INFINITY], true).is_none());
        assert!(Summary::of(Measure::Input, &[], true).is_none());
    }

    #[test]
    fn physical_measures_are_estimates_and_the_sync_metric_is_how_far_from_zero() {
        assert_eq!(Measure::ALL.map(Measure::is_physical), [true, false, true, true, false]);
        let visual = Summary::of(Measure::Visual, &[0.05], true).unwrap().metrics();
        assert!(visual.iter().all(|metric| metric.is_estimate));
        assert_eq!(visual[0].name, "visual_latency");
        assert_eq!(visual[1].name, "visual_latency_jitter");
        let sync = Summary::of(Measure::Sync, &[-0.004, -0.002], false).unwrap();
        assert!((sync.median + 0.003).abs() < 1e-12);
        let metrics = sync.metrics();
        assert!((metrics[0].value - 0.003).abs() < 1e-12);
        assert!(!metrics[0].is_estimate && !metrics[0].higher_is_better);
    }

    #[test]
    fn drift_fits_a_line_and_leaves_the_wander() {
        // Audio runs ahead 2 ms a minute, with ±1 ms of noise around it.
        let samples: Vec<(f64, f64)> = (0..=60_u32)
            .map(|second| {
                let at = f64::from(second);
                let noise = if second.is_multiple_of(2) { 0.001 } else { -0.001 };
                (at, 0.005 - 0.002 * at / 60.0 + noise)
            })
            .collect();
        let drift = Drift::fit(&samples).unwrap();
        assert!((drift.per_minute + 0.002).abs() < 1e-4, "{drift:?}");
        assert!((drift.start - 0.005).abs() < 1e-3);
        assert!((drift.wander - 0.001).abs() < 1e-4);
        assert_eq!((drift.span, drift.count), (60.0, 61));
        assert!((drift.metrics()[0].value - 0.002).abs() < 1e-4);
    }

    #[test]
    fn drift_needs_a_long_enough_run() {
        assert!(Drift::fit(&[(0.0, 0.0), (5.0, 0.001)]).is_none());
        assert!(Drift::fit(&[(3.0, 0.0), (3.0, 0.1)]).is_none());
        assert!(Drift::fit(&[(f64::NAN, 0.0), (0.0, 0.0)]).is_none());
        assert!(Drift::fit(&[]).is_none());
    }
}
