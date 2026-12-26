//! The figures of VISION's built-in performance monitor that come from frame timings: the current and average
//! frame rate, the 1% low, CPU and GPU frame times, stutters and the frame time curve.
//!
//! The host calls [`Monitor::record`] once a frame with the time it presented the frame and, where the platform can
//! tell, how long the CPU and GPU spent on it. Every figure is worked out from those calls alone, so the same
//! timings give the same figures on every platform, and a test can feed made-up frames.
//!
//! ```
//! use urg_playback::Monitor;
//!
//! let mut monitor = Monitor::new();
//! for frame in 0..=120 {
//!     monitor.record(f64::from(frame) / 60.0, None, None);
//! }
//! let stats = monitor.stats();
//! assert_eq!(stats.fps.round(), 60.0);
//! assert_eq!(stats.stutters, 0);
//! ```

use std::collections::VecDeque;

use serde::{Deserialize, Serialize};

/// How far back, in seconds, the current frame rate, the CPU and GPU times and stutter detection look.
pub const RECENT_SECONDS: f64 = 1.0;

/// How far back, in seconds, [`Monitor::curve`] keeps frame times.
pub const CURVE_SECONDS: f64 = 10.0;

/// A frame is a stutter when it takes more than this many times the average frame of the second before it.
pub const STUTTER_FACTOR: f64 = 2.0;

/// The fewest frames in the second before a frame for it to be judged a stutter, so that the first frames after
/// the monitor starts, or after a long hitch, do not count.
pub const STUTTER_MIN_FRAMES: usize = 10;

/// The width of a bucket of the frame time histogram behind the 1% low, in seconds.
pub const HISTOGRAM_STEP: f64 = 0.000_1;

/// The longest frame time the histogram tells apart, in seconds; longer frames share its last bucket.
pub const HISTOGRAM_MAX: f64 = 1.0;

/// One frame of the recent window or the curve.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Frame {
    /// When the frame was presented, in the host's seconds.
    pub at: f64,
    /// How long since the frame before it, in seconds.
    pub time: f64,
    /// The CPU time of the frame, in seconds, when the host knows it.
    pub cpu: Option<f64>,
    /// The GPU time of the frame, in seconds, when the host knows it.
    pub gpu: Option<f64>,
    /// Whether this frame contributed to [`Stats::stutters`] at the time of presentation.
    pub stutter: bool,
}

/// The figures at one moment.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Stats {
    /// Frames presented in the last [`RECENT_SECONDS`], per second.
    pub fps: f64,
    /// Frames per second since the monitor started or was reset.
    pub average_fps: f64,
    /// The frame rate of the slowest 1% of frames since the start: one over the frame time that 99% of frames beat.
    pub low_fps: f64,
    /// The average frame time of the last [`RECENT_SECONDS`], in seconds.
    pub frame_time: f64,
    /// The average CPU time of the recent frames that had one, in seconds.
    pub cpu_time: Option<f64>,
    /// The average GPU time of the recent frames that had one, in seconds.
    pub gpu_time: Option<f64>,
    /// The longest frame since the start, in seconds.
    pub longest: f64,
    /// How many frames since the start were stutters, as [`STUTTER_FACTOR`] says.
    pub stutters: usize,
    /// How many frames were timed since the start.
    pub frames: usize,
}

/// Keeps the frame timings for the performance monitor.
#[derive(Debug, Clone)]
pub struct Monitor {
    /// The seconds the timed frames took, together.
    elapsed: f64,
    /// The time of the last frame presented.
    last: Option<f64>,
    /// The frames of the last [`CURVE_SECONDS`].
    curve: VecDeque<Frame>,
    /// How many frames fall in each [`HISTOGRAM_STEP`] of frame time.
    histogram: Vec<u64>,
    frames: usize,
    stutters: usize,
    longest: f64,
}

impl Default for Monitor {
    fn default() -> Self {
        Self::new()
    }
}

impl Monitor {
    /// A monitor that has timed no frames.
    pub fn new() -> Self {
        Self {
            elapsed: 0.0,
            last: None,
            curve: VecDeque::new(),
            histogram: vec![0; bucket(HISTOGRAM_MAX) + 1],
            frames: 0,
            stutters: 0,
            longest: 0.0,
        }
    }

    /// Notes a frame presented at `at`, in the host's seconds, with its CPU and GPU times in seconds where known.
    /// The first call only starts the clock. A time earlier than the last frame's, such as after the host's clock
    /// jumped back, starts the clock again without counting a frame and clears the recent frames and the curve,
    /// which can no longer be placed; the totals since the start stay. A time that is not finite is ignored, and so
    /// is a CPU or GPU time that is not finite or below zero.
    pub fn record(&mut self, at: f64, cpu: Option<f64>, gpu: Option<f64>) {
        if !at.is_finite() {
            return;
        }
        let Some(last) = self.last.filter(|&last| at >= last) else {
            self.last = Some(at);
            self.curve.clear();
            return;
        };
        self.last = Some(at);
        let time = at - last;
        let valid = |value: Option<f64>| value.filter(|value| value.is_finite() && *value >= 0.0);
        let stutter = {
            let recent = self.recent(last);
            let count = recent.len();
            count >= STUTTER_MIN_FRAMES
                && time > recent.map(|frame| frame.time).sum::<f64>() / count as f64 * STUTTER_FACTOR
        };
        if stutter {
            self.stutters += 1;
        }
        self.frames += 1;
        self.elapsed += time;
        self.longest = self.longest.max(time);
        self.histogram[bucket(time)] += 1;
        self.curve.push_back(Frame {
            at,
            time,
            cpu: valid(cpu),
            gpu: valid(gpu),
            stutter,
        });
        while self.curve.front().is_some_and(|frame| frame.at < at - CURVE_SECONDS) {
            self.curve.pop_front();
        }
    }

    /// The frames of the last [`CURVE_SECONDS`] before the latest, oldest first, for drawing the frame time curve.
    pub fn curve(&self) -> impl ExactSizeIterator<Item = &Frame> {
        self.curve.iter()
    }

    /// The figures as of the latest frame.
    pub fn stats(&self) -> Stats {
        let recent: Vec<&Frame> = self.last.map(|last| self.recent(last).collect()).unwrap_or_default();
        let span = recent.iter().map(|frame| frame.time).sum::<f64>();
        let average = |values: Vec<f64>| (!values.is_empty()).then(|| values.iter().sum::<f64>() / values.len() as f64);
        Stats {
            fps: if span > 0.0 { recent.len() as f64 / span } else { 0.0 },
            average_fps: if self.elapsed > 0.0 {
                self.frames as f64 / self.elapsed
            } else {
                0.0
            },
            low_fps: self.percentile(0.99).map_or(0.0, |time| 1.0 / time),
            frame_time: average(recent.iter().map(|frame| frame.time).collect()).unwrap_or(0.0),
            cpu_time: average(recent.iter().filter_map(|frame| frame.cpu).collect()),
            gpu_time: average(recent.iter().filter_map(|frame| frame.gpu).collect()),
            longest: self.longest,
            stutters: self.stutters,
            frames: self.frames,
        }
    }

    /// Forgets every frame, as when the player turns the monitor off and on again.
    pub fn reset(&mut self) {
        *self = Self::new();
    }

    /// The frames presented in the [`RECENT_SECONDS`] up to `until`.
    fn recent(&self, until: f64) -> impl ExactSizeIterator<Item = &Frame> {
        let cutoff = until - RECENT_SECONDS;
        // A rounded clock can assign more submissions to the tick that starts
        // the window. Only its first frame owns time from before the cutoff.
        // Subtracting a second from e.g. 1.1 can put 0.1 just outside it.
        let tolerance = f64::EPSILON * until.abs().max(RECENT_SECONDS);
        let mut first = self.curve.partition_point(|frame| frame.at < cutoff - tolerance);
        if let Some(frame) = self.curve.get(first)
            && frame.at <= cutoff + tolerance
            && frame.time > 0.0
        {
            first += 1;
        }
        self.curve.range(first..)
    }

    /// The frame time that the share `share` of frames since the start take at most, to the upper edge of its
    /// histogram bucket, so that it never reads shorter than the frames it stands for.
    fn percentile(&self, share: f64) -> Option<f64> {
        if self.frames == 0 {
            return None;
        }
        let needed = (self.frames as f64 * share).ceil().max(1.0) as u64;
        let mut seen = 0;
        let last = self.histogram.len() - 1;
        for (index, &count) in self.histogram.iter().enumerate() {
            seen += count;
            if seen >= needed {
                if index == last {
                    return Some(self.longest);
                }
                return Some(((index + 1) as f64 * HISTOGRAM_STEP).min(self.longest.max(HISTOGRAM_STEP)));
            }
        }
        Some(self.longest)
    }
}

/// The histogram bucket of a frame time.
fn bucket(time: f64) -> usize {
    let last = (HISTOGRAM_MAX / HISTOGRAM_STEP).round() as usize;
    if time.is_nan() || time <= 0.0 {
        return 0;
    }
    ((time / HISTOGRAM_STEP).floor() as usize).min(last)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn steady(monitor: &mut Monitor, from: f64, frames: u32, step: f64) -> f64 {
        let mut at = from;
        for _ in 0..frames {
            at += step;
            monitor.record(at, Some(step / 2.0), None);
        }
        at
    }

    #[test]
    fn frames_sharing_the_first_tick_of_each_full_second_count_towards_throughput() {
        let mut monitor = Monitor::new();
        for i in 0..=230 {
            monitor.record(f64::from(i / 10) / 10.0, None, None);
            if i >= 100 && i % 10 == 0 {
                let stats = monitor.stats();
                assert!((stats.fps - 100.0).abs() < 1e-8, "{i}: {}", stats.fps);
                assert!((stats.average_fps - 100.0).abs() < 1e-8);
            }
        }
    }

    #[test]
    fn a_real_gap_before_the_window_does_not_add_the_previous_ticks_ties() {
        let mut monitor = Monitor::new();
        for at in [0.0, 0.0, 0.0, 0.5, 1.0 + 1e-6] {
            monitor.record(at, None, None);
        }
        assert!((monitor.stats().fps - 2.0 / (1.0 + 1e-6)).abs() < 1e-8);
    }

    #[test]
    fn a_steady_rate_reads_as_itself() {
        let mut monitor = Monitor::new();
        monitor.record(0.0, None, None);
        steady(&mut monitor, 0.0, 600, 1.0 / 120.0);
        let stats = monitor.stats();
        assert!((stats.fps - 120.0).abs() < 1.5, "{}", stats.fps);
        assert!((stats.average_fps - 120.0).abs() < 1e-6);
        assert!((stats.low_fps - 120.0).abs() < 2.0, "{}", stats.low_fps);
        assert!((stats.cpu_time.unwrap() - 1.0 / 240.0).abs() < 1e-9);
        assert_eq!(stats.gpu_time, None);
        assert_eq!(stats.stutters, 0);
        assert_eq!(stats.frames, 600);
    }

    #[test]
    fn hitches_count_as_stutters_and_pull_the_low_down() {
        let mut monitor = Monitor::new();
        monitor.record(0.0, None, None);
        let mut at = steady(&mut monitor, 0.0, 300, 1.0 / 60.0);
        for _ in 0..5 {
            at += 0.1;
            monitor.record(at, None, None);
            at = steady(&mut monitor, at, 60, 1.0 / 60.0);
        }
        let stats = monitor.stats();
        assert_eq!(stats.stutters, 5);
        assert_eq!(monitor.curve().filter(|frame| frame.stutter).count(), 5);
        assert!((stats.longest - 0.1).abs() < 1e-9);
        // 5 of 605 frames is under 1%, so the low sits near the steady rate; ten more hitches pass 1%.
        assert!(stats.low_fps > 50.0);
        for _ in 0..10 {
            at += 0.1;
            monitor.record(at, None, None);
            at = steady(&mut monitor, at, 20, 1.0 / 60.0);
        }
        assert!(
            (monitor.stats().low_fps - 10.0).abs() < 0.5,
            "{}",
            monitor.stats().low_fps
        );
    }

    #[test]
    fn the_first_frames_and_clock_jumps_are_not_frames() {
        let mut monitor = Monitor::new();
        assert_eq!(monitor.stats().fps, 0.0);
        monitor.record(5.0, None, None);
        assert_eq!(monitor.stats().frames, 0);
        monitor.record(5.5, Some(f64::NAN), Some(-1.0));
        monitor.record(1.0, None, None);
        monitor.record(f64::INFINITY, None, None);
        let stats = monitor.stats();
        assert_eq!(stats.frames, 1);
        assert_eq!((stats.cpu_time, stats.gpu_time), (None, None));
        // After the jump back, the recent frames are gone, so a slow frame is no stutter.
        monitor.record(3.0, None, None);
        let stats = monitor.stats();
        assert_eq!((stats.stutters, stats.frames), (0, 2));
        assert!((stats.average_fps - 2.0 / 2.5).abs() < 1e-9);
        monitor.reset();
        assert_eq!(monitor.stats().frames, 0);
    }

    #[test]
    fn the_curve_keeps_the_last_ten_seconds() {
        let mut monitor = Monitor::new();
        monitor.record(0.0, None, None);
        steady(&mut monitor, 0.0, 1200, 1.0 / 60.0);
        let curve: Vec<&Frame> = monitor.curve().collect();
        assert!(curve.len() <= 601 && curve.len() >= 599, "{}", curve.len());
        assert!(curve.windows(2).all(|pair| pair[0].at < pair[1].at));
    }

    #[test]
    fn very_long_frames_share_the_last_bucket() {
        assert_eq!(bucket(5.0), bucket(HISTOGRAM_MAX));
        assert_eq!(bucket(-1.0), 0);
        assert_eq!(bucket(f64::NAN), 0);
        let mut monitor = Monitor::new();
        monitor.record(0.0, None, None);
        monitor.record(3.0, None, None);
        assert!((monitor.stats().low_fps - 1.0 / 3.0).abs() < 1e-9);
    }
}
