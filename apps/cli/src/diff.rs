//! Structural and chronological comparisons between independently read chart files.

use std::path::PathBuf;
use std::process::ExitCode;

use anyhow::{Context, Result, bail};
use serde::Serialize;
use urg_playback::timing::{TimingComparison, TimingProfile, TimingShift};
use urg_urc::{Chart, PlayfieldKind};

use crate::load::{Format, Loaded, is_stdio, load_level};
use crate::{PackageArgs, PlayfieldArg, print_diagnostics};

#[derive(Debug, clap::Args)]
pub(super) struct DiffArgs {
    /// The first chart file or folder, or `-` for standard input.
    before: PathBuf,
    /// The second chart file or folder, or `-` for standard input.
    after: PathBuf,
    #[command(flatten)]
    package: PackageArgs,
    /// The format of both inputs, when it cannot be detected.
    #[arg(long)]
    format: Option<Format>,
    /// The level folder to select in the first AstroDX package.
    #[arg(long)]
    before_level: Option<String>,
    /// The level folder to select in the second AstroDX package.
    #[arg(long)]
    after_level: Option<String>,
    /// Compare only judged start and end times on one playfield, each sorted separately.
    /// This skips fake and unparsed notes. No comparable notes or different counts give status 1.
    #[arg(long)]
    timing: Option<PlayfieldArg>,
    /// Difficulty ID in the first input. Use `urg info` to list the available IDs.
    #[arg(long, requires = "timing")]
    before_chart: Option<String>,
    /// Difficulty ID in the second input. The ID can change when a chart is exported.
    #[arg(long, requires = "timing")]
    after_chart: Option<String>,
    /// Largest permitted absolute shift in milliseconds. Defaults to zero.
    #[arg(long, requires = "timing", value_parser = tolerance)]
    tolerance_ms: Option<f64>,
}

fn tolerance(text: &str) -> Result<f64, String> {
    match text.parse::<f64>() {
        Ok(value) if value.is_finite() && value >= 0.0 => Ok(value),
        _ => Err(format!(
            "expected a finite non-negative number of milliseconds, got `{text}`"
        )),
    }
}

impl DiffArgs {
    pub(super) fn run(&self, json: bool) -> Result<ExitCode> {
        if is_stdio(&self.before) && is_stdio(&self.after) {
            bail!("only one of the two charts can come from standard input");
        }
        let policy = self.package.policy();
        let before = load_level(&self.before, self.format, self.before_level.as_deref(), policy)?;
        let after = load_level(&self.after, self.format, self.after_level.as_deref(), policy)?;
        if !json {
            print_diagnostics(&before.diagnostics);
            print_diagnostics(&after.diagnostics);
        }
        let same = if let Some(field) = self.timing {
            let check = self.timing_diff(&before, &after, field.into())?;
            if json {
                println!("{}", serde_json::to_string_pretty(&check)?);
            } else {
                check.print();
            }
            check.status == Status::Matched
        } else {
            let differences = urg_converter::diff::diff(&before.document, &after.document);
            if json {
                println!("{}", serde_json::to_string_pretty(&differences)?);
            } else {
                println!("{differences}");
            }
            differences.is_empty()
        };
        Ok(if same { ExitCode::SUCCESS } else { ExitCode::FAILURE })
    }

    fn timing_diff<'a>(&self, before: &'a Loaded, after: &'a Loaded, field: PlayfieldKind) -> Result<TimingDiff<'a>> {
        if before.levels.len() > 1 && self.before_level.is_none() {
            bail!("multiple levels in the first input, select one with --before-level");
        }
        if after.levels.len() > 1 && self.after_level.is_none() {
            bail!("multiple levels in the second input, select one with --after-level");
        }
        let (left, before_profile) = select(before, self.before_chart.as_deref(), field, "before")?;
        let (right, after_profile) = select(after, self.after_chart.as_deref(), field, "after")?;
        let comparison = before_profile.compare(&after_profile);
        let tolerance_ms = self.tolerance_ms.unwrap_or_default();
        let status = match (comparison.starts, comparison.ends) {
            (Some(start), Some(end)) if within(start, tolerance_ms) && within(end, tolerance_ms) => Status::Matched,
            (Some(_), Some(_)) => Status::Shifted,
            _ if comparison.before.judged != comparison.after.judged => Status::CountMismatch,
            _ => Status::Empty,
        };
        Ok(TimingDiff {
            field,
            before_chart: &left.id,
            after_chart: &right.id,
            before_restored: restored(before),
            after_restored: restored(after),
            tolerance_ms,
            status,
            comparison,
        })
    }
}

fn restored(song: &Loaded) -> bool {
    song.diagnostics.iter().any(|item| item.code == "urc.source.restored")
}

fn select<'a>(
    song: &'a Loaded,
    id: Option<&str>,
    field: PlayfieldKind,
    side: &str,
) -> Result<(&'a Chart, TimingProfile)> {
    let hint = if restored(song) {
        " (a saved source was restored, use --as-written to inspect the exported chart)"
    } else {
        ""
    };
    let charts = &song.document.charts;
    let chart = if let Some(id) = id {
        charts
            .iter()
            .find(|chart| chart.id == id)
            .with_context(|| format!("no chart has the ID `{id}` in the {side} input{hint}"))?
    } else {
        let mut candidates = charts.iter().filter(|chart| chart.has_playfield(field));
        let chart = candidates
            .next()
            .with_context(|| format!("no {field:?} playfield in the {side} input{hint}"))?;
        if candidates.next().is_some() {
            bail!("multiple {field:?} charts in the {side} input, select one with --{side}-chart");
        }
        chart
    };
    let profile = TimingProfile::new(chart, field)
        .with_context(|| format!("no {field:?} playfield in the {side} chart `{}`{hint}", chart.id))?;
    Ok((chart, profile))
}

// Subtracting 7.9125 s from 7.913 s gives slightly more than 0.5 ms in binary floating point.
// At a positive boundary allow one rounding interval, capped at a nanosecond even on very distant charts.
fn within(shift: TimingShift, tolerance_ms: f64) -> bool {
    const NANOSECOND: f64 = 1.0e-9;
    const ONE_PPM: f64 = 1.0e-6;
    let limit = tolerance_ms / 1000.0;
    let rounding = shift.before_seconds.abs().max(shift.after_seconds.abs()) * f64::EPSILON;
    shift.delta_seconds.abs() <= limit + rounding.min(NANOSECOND).min(limit * ONE_PPM)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
enum Status {
    Matched,
    Shifted,
    CountMismatch,
    Empty,
}

#[derive(Serialize)]
struct TimingDiff<'a> {
    field: PlayfieldKind,
    before_chart: &'a str,
    after_chart: &'a str,
    before_restored: bool,
    after_restored: bool,
    tolerance_ms: f64,
    status: Status,
    #[serde(flatten)]
    comparison: TimingComparison,
}

fn signed_ms(seconds: f64) -> String {
    let ms = seconds * 1000.0;
    if ms == 0.0 {
        return "0".to_owned();
    }
    if ms.abs() < 0.000001 {
        return format!("{ms:+.3e}");
    }
    format!("{ms:+.9}")
        .trim_end_matches('0')
        .trim_end_matches('.')
        .to_owned()
}

impl TimingDiff<'_> {
    fn print(&self) {
        let data = &self.comparison;
        let (a, b) = (data.before, data.after);
        println!("{:?} timing: {} -> {}", self.field, self.before_chart, self.after_chart);
        if self.before_restored || self.after_restored {
            println!("Compared restored source data. Use --as-written to check the files intended for the player.");
        }
        println!(
            "Judged: {} -> {}, fake: {} -> {}, raw: {} -> {}",
            a.judged, b.judged, a.fake, b.fake, a.raw, b.raw
        );
        println!("Beat zero: {} s -> {} s", a.offset_seconds, b.offset_seconds);
        for (kind, shift) in [("start", data.starts), ("end", data.ends)] {
            if let Some(shift) = shift {
                println!(
                    "Largest {kind} shift: {} ms at rank {} ({} s -> {} s)",
                    signed_ms(shift.delta_seconds),
                    shift.rank,
                    shift.before_seconds,
                    shift.after_seconds,
                );
            }
        }
        let message = match self.status {
            Status::Matched => "Judged times match",
            Status::Shifted => "Judged times differ",
            Status::CountMismatch => "Different judged counts, no rank comparison",
            Status::Empty => "No judged notes to compare",
        };
        println!("{message} (tolerance {} ms).", self.tolerance_ms);
    }
}
