//! Benchmark reports for VISION's developer tools: what one run measured, saved so that later runs on other
//! devices, versions or settings can be compared with it.
//!
//! A [`Report`] names the scene, the device, the version and the settings of a run, and keeps a list of
//! [`Metric`]s. Each metric says whether it was measured or estimated, since VISION asks that the two are never
//! mixed up: a display delay worked out from the frame queue is an estimate, a frame time the clock gave is a
//! measurement. [`Report::frames`] turns the figures of a [`Monitor`](crate::Monitor) into metrics. [`compare`]
//! lines two reports up metric by metric and says which changed by more than [`SAME_WITHIN`], which way is better,
//! and which settings differ, so that a slower run on other settings is not taken for a slower version.
//!
//! ```
//! use urg_playback::benchmark::{Metric, Report, Verdict, compare};
//!
//! let mut before = Report::new("dense ring", "phone", "0.1.0");
//! before.metrics.push(Metric::measured("load_time", 2.0, "s", false));
//! let mut after = Report::new("dense ring", "phone", "0.2.0");
//! after.metrics.push(Metric::measured("load_time", 1.5, "s", false));
//! let comparison = compare(&before, &after);
//! assert_eq!(comparison.changes[0].verdict, Verdict::Better);
//! ```

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::monitor::Stats;

/// A relative change this small, either way, counts as the same: runs on one device differ by a few percent.
pub const SAME_WITHIN: f64 = 0.05;

/// One figure of a run.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Metric {
    /// What the figure is, such as `average_fps` or `load_time`. Reports are compared by name.
    pub name: String,
    /// The figure.
    pub value: f64,
    /// Its unit, such as `s`, `fps` or `MiB`, or empty for a count.
    #[serde(default)]
    pub unit: String,
    /// Whether a larger value is better, as for a frame rate; otherwise a smaller one is, as for a frame time.
    pub higher_is_better: bool,
    /// Whether the figure was worked out rather than measured, such as a display delay from the frame queue.
    #[serde(default)]
    pub is_estimate: bool,
}

impl Metric {
    /// A figure that was measured.
    pub fn measured(name: impl Into<String>, value: f64, unit: impl Into<String>, higher_is_better: bool) -> Self {
        Self {
            name: name.into(),
            value,
            unit: unit.into(),
            higher_is_better,
            is_estimate: false,
        }
    }

    /// A figure that was worked out rather than measured.
    pub fn estimated(name: impl Into<String>, value: f64, unit: impl Into<String>, higher_is_better: bool) -> Self {
        Self {
            is_estimate: true,
            ..Self::measured(name, value, unit, higher_is_better)
        }
    }
}

/// What one benchmark run measured.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Report {
    /// The scene that was run, such as the name of a standard test chart.
    pub scene: String,
    /// The device, as the host names it.
    pub device: String,
    /// The version of URG.
    pub version: String,
    /// The settings that bear on speed, such as the renderer, the quality and the judgment update mode.
    #[serde(default)]
    pub settings: BTreeMap<String, String>,
    /// When the run ended, in milliseconds since the Unix epoch.
    #[serde(default)]
    pub recorded_at: i64,
    /// The figures, in the order the host wants them shown.
    #[serde(default)]
    pub metrics: Vec<Metric>,
}

impl Report {
    /// A report with no settings or figures yet.
    pub fn new(scene: impl Into<String>, device: impl Into<String>, version: impl Into<String>) -> Self {
        Self {
            scene: scene.into(),
            device: device.into(),
            version: version.into(),
            settings: BTreeMap::new(),
            recorded_at: 0,
            metrics: Vec::new(),
        }
    }

    /// The frame figures of a performance monitor at the end of a run: the average and 1% low frame rates, the
    /// longest frame, the share of stutters and, where the host timed them, the CPU and GPU time. The recent frame
    /// rate and frame time are left out, since they describe only the last second.
    pub fn frames(stats: &Stats) -> Vec<Metric> {
        let mut metrics = vec![
            Metric::measured("average_fps", stats.average_fps, "fps", true),
            Metric::measured("low_fps", stats.low_fps, "fps", true),
            Metric::measured("longest_frame", stats.longest, "s", false),
            Metric::measured(
                "stutters_per_1000_frames",
                per_thousand(stats.stutters, stats.frames),
                "",
                false,
            ),
        ];
        if let Some(cpu) = stats.cpu_time {
            metrics.push(Metric::measured("cpu_time", cpu, "s", false));
        }
        if let Some(gpu) = stats.gpu_time {
            metrics.push(Metric::measured("gpu_time", gpu, "s", false));
        }
        metrics
    }
}

#[allow(clippy::cast_precision_loss)]
fn per_thousand(count: usize, of: usize) -> f64 {
    if of == 0 {
        0.0
    } else {
        count as f64 * 1000.0 / of as f64
    }
}

/// Whether a figure got better.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Verdict {
    /// It moved the better way by more than [`SAME_WITHIN`].
    Better,
    /// It moved the worse way by more than [`SAME_WITHIN`].
    Worse,
    /// It moved by [`SAME_WITHIN`] or less.
    Same,
    /// It cannot be judged: one report lacks it, it is not a finite number, or the two runs disagree on which way
    /// is better or on its unit.
    Unknown,
}

/// One figure in two runs.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Change {
    /// The figure's name.
    pub name: String,
    /// Its unit, from the later report when both have it.
    pub unit: String,
    /// The earlier value.
    pub before: Option<f64>,
    /// The later value.
    pub after: Option<f64>,
    /// How much it changed, as a share of the earlier value: 0.25 is a quarter more. `None` without both values or
    /// when the earlier one is 0 and the later one is not.
    pub relative: Option<f64>,
    /// Whether it got better.
    pub verdict: Verdict,
    /// Whether either value was an estimate.
    pub is_estimate: bool,
}

/// A setting that differs between two runs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SettingChange {
    /// The setting.
    pub name: String,
    /// The earlier value, or `None` when the earlier run did not have it.
    pub before: Option<String>,
    /// The later value.
    pub after: Option<String>,
}

/// Two runs side by side.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Comparison {
    /// Whether both ran the same scene. Figures of different scenes say little about each other.
    pub same_scene: bool,
    /// Whether both ran on the same device.
    pub same_device: bool,
    /// The figures, in the later report's order, then those only the earlier one has.
    pub changes: Vec<Change>,
    /// The settings that differ, by name.
    pub settings: Vec<SettingChange>,
}

/// `after` against `before`, figure by figure.
pub fn compare(before: &Report, after: &Report) -> Comparison {
    let mut changes: Vec<Change> = after
        .metrics
        .iter()
        .map(|metric| change(before.metrics.iter().find(|old| old.name == metric.name), Some(metric)))
        .collect();
    changes.extend(
        before
            .metrics
            .iter()
            .filter(|old| !after.metrics.iter().any(|metric| metric.name == old.name))
            .map(|old| change(Some(old), None)),
    );
    let names: std::collections::BTreeSet<&String> = before.settings.keys().chain(after.settings.keys()).collect();
    let settings = names
        .into_iter()
        .filter(|name| before.settings.get(*name) != after.settings.get(*name))
        .map(|name| SettingChange {
            name: name.clone(),
            before: before.settings.get(name).cloned(),
            after: after.settings.get(name).cloned(),
        })
        .collect();
    Comparison {
        same_scene: before.scene == after.scene,
        same_device: before.device == after.device,
        changes,
        settings,
    }
}

fn change(before: Option<&Metric>, after: Option<&Metric>) -> Change {
    let either = after.or(before).map_or_else(String::new, |metric| metric.name.clone());
    let unit = after.or(before).map_or_else(String::new, |metric| metric.unit.clone());
    let is_estimate = before.is_some_and(|metric| metric.is_estimate) || after.is_some_and(|metric| metric.is_estimate);
    let (old, new) = (before.map(|metric| metric.value), after.map(|metric| metric.value));
    let relative = match (old, new) {
        (Some(old), Some(new)) if old.is_finite() && new.is_finite() => {
            if old == 0.0 {
                (new == 0.0).then_some(0.0)
            } else {
                Some((new - old) / old.abs())
            }
        }
        _ => None,
    };
    let verdict = match (before, after, relative) {
        (Some(old), Some(new), Some(relative))
            if old.higher_is_better == new.higher_is_better && old.unit == new.unit =>
        {
            if relative.abs() <= SAME_WITHIN {
                Verdict::Same
            } else if (relative > 0.0) == new.higher_is_better {
                Verdict::Better
            } else {
                Verdict::Worse
            }
        }
        // From nothing to something: the way that is better decides.
        (Some(old), Some(new), None)
            if old.higher_is_better == new.higher_is_better
                && old.unit == new.unit
                && old.value == 0.0
                && new.value.is_finite() =>
        {
            if (new.value > 0.0) == new.higher_is_better {
                Verdict::Better
            } else {
                Verdict::Worse
            }
        }
        _ => Verdict::Unknown,
    };
    Change {
        name: either,
        unit,
        before: old,
        after: new,
        relative,
        verdict,
        is_estimate,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn report(version: &str, metrics: Vec<Metric>) -> Report {
        Report {
            metrics,
            ..Report::new("lines", "desktop", version)
        }
    }

    #[test]
    fn changes_within_noise_count_as_the_same() {
        let before = report("1", vec![Metric::measured("average_fps", 60.0, "fps", true)]);
        let after = report("2", vec![Metric::measured("average_fps", 58.0, "fps", true)]);
        let change = &compare(&before, &after).changes[0];
        assert_eq!(change.verdict, Verdict::Same);
        assert!((change.relative.unwrap() + 2.0 / 60.0).abs() < 1e-12);
    }

    #[test]
    fn the_better_way_depends_on_the_figure() {
        let before = report(
            "1",
            vec![
                Metric::measured("average_fps", 60.0, "fps", true),
                Metric::measured("longest_frame", 0.05, "s", false),
            ],
        );
        let after = report(
            "2",
            vec![
                Metric::measured("average_fps", 45.0, "fps", true),
                Metric::measured("longest_frame", 0.02, "s", false),
            ],
        );
        let verdicts: Vec<_> = compare(&before, &after)
            .changes
            .iter()
            .map(|change| change.verdict)
            .collect();
        assert_eq!(verdicts, [Verdict::Worse, Verdict::Better]);
    }

    #[test]
    fn missing_and_mismatched_figures_cannot_be_judged() {
        let before = report(
            "1",
            vec![
                Metric::measured("memory", 100.0, "MiB", false),
                Metric::measured("old_only", 1.0, "", false),
            ],
        );
        let after = report(
            "2",
            vec![
                Metric::measured("memory", 0.2, "GiB", false),
                Metric::measured("new_only", 1.0, "", false),
            ],
        );
        let changes = compare(&before, &after).changes;
        let names: Vec<_> = changes.iter().map(|change| change.name.as_str()).collect();
        assert_eq!(names, ["memory", "new_only", "old_only"]);
        assert!(changes.iter().all(|change| change.verdict == Verdict::Unknown));
        assert_eq!(changes[1].before, None);
        assert_eq!(changes[2].after, None);
    }

    #[test]
    fn starting_from_zero_goes_by_the_better_way() {
        let before = report("1", vec![Metric::measured("stutters_per_1000_frames", 0.0, "", false)]);
        let after = report("2", vec![Metric::measured("stutters_per_1000_frames", 3.0, "", false)]);
        let change = &compare(&before, &after).changes[0];
        assert_eq!((change.relative, change.verdict), (None, Verdict::Worse));
    }

    #[test]
    fn estimates_and_settings_are_reported() {
        let mut before = report("1", vec![Metric::estimated("display_delay", 0.03, "s", false)]);
        before.settings.insert("renderer".to_owned(), "vulkan".to_owned());
        before.settings.insert("quality".to_owned(), "high".to_owned());
        let mut after = report("2", vec![Metric::measured("display_delay", 0.02, "s", false)]);
        after.settings.insert("renderer".to_owned(), "vulkan".to_owned());
        after.settings.insert("vsync".to_owned(), "off".to_owned());
        after.device = "phone".to_owned();
        let comparison = compare(&before, &after);
        assert!(comparison.changes[0].is_estimate);
        assert!(comparison.same_scene && !comparison.same_device);
        let names: Vec<_> = comparison
            .settings
            .iter()
            .map(|setting| setting.name.as_str())
            .collect();
        assert_eq!(names, ["quality", "vsync"]);
        assert_eq!(comparison.settings[0].after, None);
    }

    #[test]
    fn monitor_figures_become_metrics() {
        let mut monitor = crate::Monitor::new();
        for frame in 0..=120 {
            monitor.record(f64::from(frame) / 60.0, Some(0.004), None);
        }
        let metrics = Report::frames(&monitor.stats());
        let names: Vec<_> = metrics.iter().map(|metric| metric.name.as_str()).collect();
        assert_eq!(
            names,
            [
                "average_fps",
                "low_fps",
                "longest_frame",
                "stutters_per_1000_frames",
                "cpu_time"
            ]
        );
        assert!((metrics[0].value - 60.0).abs() < 0.5);
        assert!(metrics.iter().all(|metric| !metric.is_estimate));
    }

    #[test]
    fn reports_read_back_from_json() {
        let mut report = report("1", Report::frames(&crate::Monitor::new().stats()));
        report.settings.insert("judgment".to_owned(), "fixed".to_owned());
        let json = serde_json::to_string(&report).unwrap();
        assert_eq!(serde_json::from_str::<Report>(&json).unwrap(), report);
    }
}
