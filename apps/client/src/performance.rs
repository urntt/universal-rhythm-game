//! A session-local presentation of [`urg_playback::Monitor`] for the native and browser players.
//!
//! Submission is the last point both hosts can observe. Actual display presentation,
//! GPU execution time and the physical audio output require separate measurements.

pub mod sync;

use std::time::Duration;

use serde::Serialize;
use urg_playback::Monitor;

const REFRESH: Duration = Duration::from_millis(500);

/// Maximum number of frame intervals in the scrolling graph.
pub const GRAPH_SAMPLES: usize = 60;

/// Refresh the overlay during uninterrupted playback. Allocate the histogram only on use.
#[derive(Default)]
pub struct FrameMeter {
    monitor: Option<Monitor>,
    last: Option<Duration>,
    refreshed: Duration,
    coarse: bool,
    work: f64,
    count: usize,
}

/// A time between two submissions for the frame graph.
#[derive(Debug, PartialEq, Serialize)]
pub struct Interval {
    /// Elapsed milliseconds, before clipping to the graph's range.
    pub ms: f64,
    /// Whether the shared monitor counted this interval as a stutter.
    pub stutter: bool,
}

/// A single snapshot of an active frame meter. All reported durations are milliseconds.
#[derive(Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FrameReport {
    /// Number of intervals since playback started.
    pub samples: usize,
    /// Frame rate over the most recent second.
    pub fps: f64,
    /// Frame rate over all intervals since playback started.
    pub average: f64,
    /// Reciprocal of the 99th percentile interval once at least 100 samples are available.
    pub low: Option<f64>,
    /// Total stutters since playback started. Unavailable with coarse timestamps.
    pub stutters: Option<usize>,
    /// Mean wall time from starting work to submitting a frame since the previous refresh.
    pub work_ms: Option<f64>,
    /// Mean CPU time of the submitting thread over measured frames in the last second.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cpu_ms: Option<f64>,
    /// Full-scale value of the graph, independent of stutter detection.
    pub scale_ms: f64,
    /// Most recent intervals in chronological order. Empty with coarse timestamps.
    pub graph: Vec<Interval>,
}

impl FrameMeter {
    /// Release the histogram and curve when leaving or restarting a preview.
    pub fn clear(&mut self) {
        *self = Self::default();
    }

    /// Record one successful submission at a monotonic timestamp and its wall time.
    ///
    /// Supply exactly one observation per delivered frame. Rounded browser clocks can
    /// stamp several different frames with the same time. Count them for throughput
    /// but withhold per-frame estimates until the next session. A new snapshot is
    /// available at most twice per second. Host waiting time is never passed as CPU time.
    pub fn submit(&mut self, at: Duration, work: Duration) -> Option<FrameReport> {
        self.submit_with_cpu(at, work, None)
    }

    /// Like [`submit`](Self::submit), with an independent thread CPU clock over the same work.
    ///
    /// Include zero deltas from a coarse CPU clock when averaging, but suppress a window
    /// in which the clock never ticked. Missing measurements do not dilute the average.
    pub fn submit_with_cpu(&mut self, at: Duration, work: Duration, cpu: Option<Duration>) -> Option<FrameReport> {
        if self.last.is_some_and(|last| at < last) {
            self.clear();
        }
        let monitor = self.monitor.get_or_insert_with(Monitor::new);
        monitor.record(at.as_secs_f64(), cpu.map(|elapsed| elapsed.as_secs_f64()), None);
        let Some(last) = self.last.replace(at) else {
            self.refreshed = at;
            return None;
        };
        self.coarse |= at == last;
        self.work += work.as_secs_f64();
        self.count += 1;
        if at - self.refreshed < REFRESH {
            return None;
        }
        self.refreshed = at;
        let stats = monitor.stats();
        let work = self.work * 1000.0 / self.count as f64;
        self.work = 0.0;
        self.count = 0;
        let mut graph = Vec::new();
        if !self.coarse {
            let curve = monitor.curve();
            let skip = curve.len().saturating_sub(GRAPH_SAMPLES);
            graph.extend(curve.skip(skip).map(|frame| Interval {
                ms: frame.time * 1000.0,
                stutter: frame.stutter,
            }));
        }
        Some(FrameReport {
            samples: stats.frames,
            fps: stats.fps,
            average: stats.average_fps,
            low: (!self.coarse && stats.frames >= 100).then_some(stats.low_fps),
            stutters: (!self.coarse).then_some(stats.stutters),
            work_ms: (!self.coarse).then_some(work),
            cpu_ms: stats.cpu_time.filter(|time| *time > 0.0).map(|time| time * 1000.0),
            scale_ms: 50.0,
            graph,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn submit(meter: &mut FrameMeter, ms: u64) -> Option<FrameReport> {
        meter.submit(Duration::from_millis(ms), Duration::from_millis(4))
    }

    fn near(actual: f64, expected: f64) {
        assert!((actual - expected).abs() < 1e-8, "{actual} != {expected}");
    }

    #[test]
    fn the_first_frame_starts_the_clock_and_paused_time_never_contributes() {
        let mut meter = FrameMeter::default();
        for at in [12_345, 1_000_000, 0] {
            meter.clear();
            assert!(meter.monitor.is_none());
            for i in 0..25 {
                assert_eq!(submit(&mut meter, at + i * 20), None);
            }
            let report = submit(&mut meter, at + 500).expect("first refresh");
            assert_eq!(report.samples, 25);
            near(report.fps, 50.0);
            near(report.average, 50.0);
            near(report.work_ms.expect("frame work"), 4.0);
            assert_eq!(report.low, None);
            assert_eq!(report.stutters, Some(0));
            assert_eq!(report.graph.len(), 25);
            for interval in report.graph {
                near(interval.ms, 20.0);
                assert!(!interval.stutter);
            }
        }
    }

    #[test]
    fn the_graph_and_numbers_agree_with_the_benchmark_monitor() {
        let mut meter = FrameMeter::default();
        let mut reference = Monitor::new();
        let mut report = None;
        for i in 0..=100 {
            let at = if i < 100 { i * 10 } else { 1200 };
            report = submit(&mut meter, at);
            reference.record(at as f64 / 1000.0, None, None);
        }
        let report = report.expect("latest refresh");
        let stats = reference.stats();
        assert_eq!(report.low, (stats.frames >= 100).then_some(stats.low_fps));
        assert_eq!(report.stutters, Some(stats.stutters));
        near(report.fps, stats.fps);
        near(report.average, stats.average_fps);
        assert_eq!(report.graph.len(), GRAPH_SAMPLES);
        assert!(report.graph.last().expect("last interval").stutter);
        assert!(report.graph.iter().all(|f| f.ms > 0.0));
    }

    #[test]
    fn thread_ticks_are_averaged_separately_from_waits_and_missing_samples() {
        let mut meter = FrameMeter::default();
        let ms = Duration::from_millis;
        let mut record = |at, ticks: Option<u64>| meter.submit_with_cpu(ms(at), ms(20), ticks.map(ms));
        assert_eq!(record(0, Some(50)), None);
        assert_eq!(record(100, None), None);
        assert_eq!(record(250, Some(0)), None);
        let first = record(500, Some(16)).expect("first refresh");
        near(first.cpu_ms.expect("one tick over two measured frames"), 8.0);
        near(first.work_ms.expect("elapsed"), 20.0);
        let second = record(1000, Some(8)).expect("second refresh");
        near(second.cpu_ms.expect("three measured frames"), 8.0);
        near(
            record(1500, None).expect("third refresh").cpu_ms.expect("one frame"),
            8.0,
        );
        assert_eq!(record(2000, Some(0)).expect("no ticks").cpu_ms, None);
        assert_eq!(record(2500, None).expect("unavailable").cpu_ms, None);
        assert_eq!(record(0, Some(10)), None);
        assert_eq!(record(500, None).expect("new session").cpu_ms, None);
    }

    #[test]
    fn counters_outlive_the_curve_but_host_work_is_local_to_the_refresh() {
        let mut meter = FrameMeter::default();
        for i in 0..=1200 {
            submit(&mut meter, 10 * i);
        }
        let report = meter
            .submit(Duration::from_millis(12_500), Duration::from_millis(300))
            .expect("latest refresh");
        assert_eq!(report.samples, 1201);
        assert_eq!(report.stutters, Some(1));
        near(report.work_ms.expect("frame work"), 300.0);
        near(report.average, 1201.0 / 12.5);
        assert_eq!(report.graph.len(), GRAPH_SAMPLES);
        near(report.graph.last().expect("long interval").ms, 500.0);
    }

    #[test]
    fn coarse_timestamps_preserve_throughput_without_making_up_individual_timings() {
        let mut meter = FrameMeter::default();
        for i in 0..100 {
            submit(&mut meter, i / 10 * 100);
        }
        let report = submit(&mut meter, 1000).expect("rounded clock");
        near(report.fps, 100.0);
        near(report.average, 100.0);
        assert_eq!(report.low, None);
        assert_eq!(report.stutters, None);
        assert_eq!(report.work_ms, None);
        assert!(report.graph.is_empty());
        assert_eq!(submit(&mut meter, 0), None);
        let one = submit(&mut meter, 2000).expect("long stall after a new origin");
        near(one.fps, 0.5);
        assert_eq!(one.stutters, Some(0));
        near(one.graph[0].ms, 2000.0);
    }
}
