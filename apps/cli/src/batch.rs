//! `urg batch`: validating and converting many charts in one run.

use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use clap::ValueEnum;
use serde::Serialize;
use urg_converter::{Options, Summary};
use urg_core::Diagnostic;
use urg_urc::package::DOCUMENT_FILE;

use crate::load::{Format, Loaded, detect_file, load, save};
use crate::{PlayfieldArg, adapt, describe};

/// What to do when an output path already exists.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum, serde::Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Existing {
    /// Report the chart as failed and leave the existing output alone.
    Error,
    /// Leave the existing output alone and move on.
    Skip,
    /// Write over files with the same names. Other files in an output folder stay.
    Overwrite,
}

/// One chart found in the inputs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Job {
    /// The chart file or folder.
    pub input: PathBuf,
    /// The output name, relative to the output folder and without an extension. It mirrors where the chart was
    /// found under the folder given on the command line.
    pub name: PathBuf,
}

/// Finds the charts in the inputs. A chart file or chart folder given directly is one job. Any other folder is
/// searched recursively: a folder holding `urc.json` or `maidata.txt` is one chart, and so is every `.urc` file and
/// every `.json` file that reads as URC or RPE. Hidden entries, symbolic links and `exclude` are not searched.
pub fn discover(inputs: &[PathBuf], exclude: Option<&Path>) -> Result<Vec<Job>> {
    let exclude = exclude.and_then(|path| fs::canonicalize(path).ok());
    let mut jobs = Vec::new();
    for input in inputs {
        let base = PathBuf::from(file_stem(input));
        if input.is_dir() {
            if is_chart_folder(input) {
                jobs.push(Job {
                    input: input.clone(),
                    name: base,
                });
            } else {
                walk(input, Path::new(""), exclude.as_deref(), &mut jobs)?;
            }
        } else if input.is_file() {
            jobs.push(Job {
                input: input.clone(),
                name: base,
            });
        } else {
            bail!("{} does not exist", input.display());
        }
    }
    Ok(jobs)
}

/// The output name of a chart: a folder's name, or a file's name without its extension. `.` and `..` use the name
/// of the folder they stand for.
fn file_stem(path: &Path) -> String {
    let named = if path.is_dir() {
        path.file_name()
    } else {
        path.file_stem()
    };
    let name = match named {
        Some(name) => Some(name.to_string_lossy().into_owned()),
        None => path
            .canonicalize()
            .ok()
            .and_then(|path| path.file_name().map(|name| name.to_string_lossy().into_owned())),
    };
    name.unwrap_or_else(|| "chart".into())
}

fn is_chart_folder(folder: &Path) -> bool {
    folder.join(DOCUMENT_FILE).is_file() || folder.join("maidata.txt").is_file()
}

fn walk(folder: &Path, relative: &Path, exclude: Option<&Path>, jobs: &mut Vec<Job>) -> Result<()> {
    let mut entries: Vec<fs::DirEntry> = fs::read_dir(folder)
        .with_context(|| format!("cannot read {}", folder.display()))?
        .collect::<Result<_, _>>()
        .with_context(|| format!("cannot read {}", folder.display()))?;
    entries.sort_by_key(fs::DirEntry::file_name);
    for entry in entries {
        let name = entry.file_name();
        if name.to_string_lossy().starts_with('.') {
            continue;
        }
        let path = entry.path();
        // `file_type` does not follow symbolic links, so a link back up the tree cannot make the walk loop.
        let kind = entry
            .file_type()
            .with_context(|| format!("cannot read {}", path.display()))?;
        if exclude.is_some_and(|exclude| fs::canonicalize(&path).is_ok_and(|path| path == exclude)) {
            continue;
        }
        if kind.is_dir() {
            let relative = relative.join(&name);
            if is_chart_folder(&path) {
                jobs.push(Job {
                    input: path,
                    name: relative,
                });
            } else {
                walk(&path, &relative, exclude, jobs)?;
            }
        } else if kind.is_file() && is_chart_file(&path) {
            jobs.push(Job {
                input: path.clone(),
                name: relative.join(file_stem(&path)),
            });
        }
    }
    Ok(())
}

fn is_chart_file(path: &Path) -> bool {
    match path.extension().and_then(|ext| ext.to_str()) {
        Some("urc") => true,
        Some("json") => {
            fs::read(path).is_ok_and(|bytes| matches!(detect_file(path, &bytes), Some(Format::Urc | Format::Rpe)))
        }
        _ => false,
    }
}

/// How one chart fared.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    /// The output was written.
    Written,
    /// Checked without writing: a validation, or a conversion in a dry run.
    Checked,
    /// Not written because the output already exists.
    Skipped,
    /// The chart could not be read, converted or written, or it has errors.
    Failed,
}

/// The result for one chart.
#[derive(Debug, Serialize)]
pub struct JobResult {
    /// The chart file or folder.
    pub input: String,
    /// Where the output goes, for conversions.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub output: Option<String>,
    /// How it went.
    pub status: Status,
    /// What went wrong when the chart could not be handled at all.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    /// Problems found while reading, checking, converting and writing.
    pub diagnostics: Vec<Diagnostic>,
    /// The conversion counts, when the gameplay style changed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub conversion: Option<Summary>,
}

/// Counts over the whole batch.
#[derive(Debug, Default, Serialize)]
pub struct Totals {
    /// Charts written.
    pub written: usize,
    /// Charts checked without writing.
    pub checked: usize,
    /// Charts skipped because their output exists.
    pub skipped: usize,
    /// Charts that failed.
    pub failed: usize,
    /// Charts not reached because the batch stopped at the first failure.
    pub not_run: usize,
}

/// What a batch run did.
#[derive(Debug, Serialize)]
pub struct BatchOutcome {
    /// Whether every chart that ran succeeded.
    pub ok: bool,
    /// One entry for each chart that ran, in the order they ran.
    pub jobs: Vec<JobResult>,
    /// The counts.
    pub totals: Totals,
}

/// The settings of `urg batch convert`.
pub struct ConvertSettings {
    pub to: Format,
    pub output: PathBuf,
    pub playfield: Option<PlayfieldArg>,
    pub options: Options,
    pub existing: Existing,
    pub dry_run: bool,
}

impl ConvertSettings {
    /// Where a job's output goes: a `.urc` archive for URC, and a folder with the chart and its resources for
    /// Simai and RPE.
    fn output_of(&self, job: &Job) -> PathBuf {
        let path = self.output.join(&job.name);
        match self.to {
            Format::Urc => path.with_extension("urc"),
            Format::Simai | Format::Rpe => path,
        }
    }
}

/// Runs `step` on every job, printing progress to standard error unless `quiet`.
pub fn run_jobs(jobs: &[Job], quiet: bool, fail_fast: bool, mut step: impl FnMut(&Job) -> JobResult) -> BatchOutcome {
    let mut results = Vec::new();
    let mut totals = Totals::default();
    for (index, job) in jobs.iter().enumerate() {
        let result = step(job);
        match result.status {
            Status::Written => totals.written += 1,
            Status::Checked => totals.checked += 1,
            Status::Skipped => totals.skipped += 1,
            Status::Failed => totals.failed += 1,
        }
        if !quiet {
            print_job(index + 1, jobs.len(), &result);
        }
        let failed = result.status == Status::Failed;
        results.push(result);
        if failed && fail_fast {
            totals.not_run = jobs.len() - index - 1;
            break;
        }
    }
    if !quiet {
        print_totals(&totals, jobs.is_empty());
    }
    BatchOutcome {
        ok: totals.failed == 0,
        jobs: results,
        totals,
    }
}

fn print_job(number: usize, count: usize, result: &JobResult) {
    let status = match result.status {
        Status::Written => "written",
        Status::Checked => "ok",
        Status::Skipped => "skipped, output exists",
        Status::Failed => "failed",
    };
    let target = result
        .output
        .as_ref()
        .map(|output| format!(" -> {output}"))
        .unwrap_or_default();
    eprintln!("[{number}/{count}] {}{target}: {status}", result.input);
    if let Some(error) = &result.error {
        eprintln!("    error: {error}");
    }
    for diagnostic in &result.diagnostics {
        eprintln!("    {diagnostic}");
    }
    if let Some(summary) = &result.conversion {
        eprintln!(
            "    converted {} object(s) into {}: {} exact, {} approximated, {} lost, {} cosmetic change(s)",
            summary.source_objects,
            summary.target_objects,
            summary.exact,
            summary.approximated,
            summary.lost,
            summary.cosmetic
        );
    }
}

fn print_totals(totals: &Totals, empty: bool) {
    if empty {
        eprintln!("No charts found.");
        return;
    }
    let mut parts = Vec::new();
    for (count, label) in [
        (totals.written, "written"),
        (totals.checked, "ok"),
        (totals.skipped, "skipped"),
        (totals.failed, "failed"),
        (totals.not_run, "not run"),
    ] {
        if count > 0 {
            parts.push(format!("{count} {label}"));
        }
    }
    eprintln!("{}.", parts.join(", "));
}

fn failed(input: &Path, output: Option<&Path>, error: &anyhow::Error) -> JobResult {
    JobResult {
        input: input.display().to_string(),
        output: output.map(|path| path.display().to_string()),
        status: Status::Failed,
        error: Some(describe(error)),
        diagnostics: Vec::new(),
        conversion: None,
    }
}

fn status_of(diagnostics: &[Diagnostic], done: Status) -> Status {
    if urg_core::diagnostics::has_errors(diagnostics) {
        Status::Failed
    } else {
        done
    }
}

/// Reads and checks one chart, as `urg validate` does.
pub fn validate_job(job: &Job) -> JobResult {
    let loaded = match load(&job.input, None) {
        Ok(loaded) => loaded,
        Err(error) => return failed(&job.input, None, &error),
    };
    let mut diagnostics = loaded.diagnostics.clone();
    let mut checks = urg_urc::validate(&loaded.document);
    loaded.source_map.locate(&mut checks);
    diagnostics.extend(checks);
    JobResult {
        input: job.input.display().to_string(),
        output: None,
        status: status_of(&diagnostics, Status::Checked),
        error: None,
        diagnostics,
        conversion: None,
    }
}

/// Converts one chart, as `urg convert` does, into the output folder.
pub fn convert_job(job: &Job, settings: &ConvertSettings, claimed: &mut HashSet<PathBuf>) -> JobResult {
    let output = settings.output_of(job);
    if !claimed.insert(output.clone()) {
        let error = anyhow::anyhow!("another chart in this batch also writes {}", output.display());
        return failed(&job.input, Some(&output), &error);
    }
    let exists = output.exists();
    if exists && !settings.dry_run {
        match settings.existing {
            Existing::Error => {
                let error = anyhow::anyhow!("{} already exists; pass --existing skip or overwrite", output.display());
                return failed(&job.input, Some(&output), &error);
            }
            Existing::Skip => {
                return JobResult {
                    input: job.input.display().to_string(),
                    output: Some(output.display().to_string()),
                    status: Status::Skipped,
                    error: None,
                    diagnostics: Vec::new(),
                    conversion: None,
                };
            }
            Existing::Overwrite => {}
        }
    }
    match convert_one(job, settings, &output) {
        Ok(result) => result,
        Err(error) => failed(&job.input, Some(&output), &error),
    }
}

fn convert_one(job: &Job, settings: &ConvertSettings, output: &Path) -> Result<JobResult> {
    let loaded = load(&job.input, None)?;
    let (document, report) = adapt(&loaded, settings.to, settings.playfield, &settings.options)?;
    let mut diagnostics = loaded.diagnostics.clone();
    let done = if settings.dry_run {
        diagnostics.extend(check_export(&document, settings.to)?);
        Status::Checked
    } else {
        diagnostics.extend(write(&loaded, &document, settings.to, output)?);
        Status::Written
    };
    Ok(JobResult {
        input: job.input.display().to_string(),
        output: Some(output.display().to_string()),
        status: status_of(&diagnostics, done),
        error: None,
        diagnostics,
        conversion: report.map(|(_, report)| report.summary),
    })
}

/// Exports in memory, so a dry run finds the same problems as a real run without writing anything.
fn check_export(document: &urg_urc::Document, to: Format) -> Result<Vec<Diagnostic>> {
    match to.adapter() {
        Some(adapter) => {
            let mut diagnostics = Vec::new();
            for chart in charts_for(document, to) {
                let exported = adapter.export(document, &urg_urc::ExportOptions { chart })?;
                diagnostics.extend(exported.diagnostics);
            }
            Ok(diagnostics)
        }
        None => {
            urg_urc::package::document_to_json(document)?;
            Ok(Vec::new())
        }
    }
}

/// The charts written for a document: Simai holds every chart in one file, and RPE gets one file per chart with
/// judgment lines.
fn charts_for(document: &urg_urc::Document, to: Format) -> Vec<Option<String>> {
    if to == Format::Rpe {
        let charts: Vec<Option<String>> = document
            .charts
            .iter()
            .filter(|chart| chart.lines.is_some())
            .map(|chart| Some(chart.id.clone()))
            .collect();
        if !charts.is_empty() {
            return charts;
        }
    }
    vec![None]
}

fn write(loaded: &Loaded, document: &urg_urc::Document, to: Format, output: &Path) -> Result<Vec<Diagnostic>> {
    if let Some(parent) = output.parent() {
        fs::create_dir_all(parent).with_context(|| format!("cannot create {}", parent.display()))?;
    }
    let charts = charts_for(document, to);
    if to != Format::Rpe || charts.len() < 2 {
        return save(loaded, document, to, output, charts.into_iter().next().flatten());
    }
    // Several RPE charts: the first call writes the folder with the resources, then each chart gets a file named
    // after its ID, and the generic `chart.json` from the first call goes.
    let mut diagnostics = save(loaded, document, to, output, None)?;
    fs::remove_file(output.join("chart.json")).with_context(|| format!("cannot tidy {}", output.display()))?;
    for chart in charts.into_iter().flatten() {
        let file = output.join(format!("{}.json", safe_file_name(&chart)));
        diagnostics.extend(save(loaded, document, to, &file, Some(chart))?);
    }
    Ok(diagnostics)
}

/// Keeps letters, digits, `-`, `_` and `.` of a chart ID, so that any ID makes a valid file name.
fn safe_file_name(id: &str) -> String {
    let name: String = id
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || matches!(c, '-' | '_' | '.') {
                c
            } else {
                '_'
            }
        })
        .collect();
    let name = name.trim_matches('.');
    if name.is_empty() { "chart".into() } else { name.into() }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chart_ids_become_safe_file_names() {
        assert_eq!(safe_file_name("master"), "master");
        assert_eq!(safe_file_name("../../etc"), "_.._etc");
        assert_eq!(safe_file_name("a b/c"), "a_b_c");
        assert_eq!(safe_file_name(".."), "chart");
        assert_eq!(safe_file_name("难度"), "难度");
    }
}
