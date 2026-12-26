//! `urg batch`: validating, converting, packing and unpacking many charts in one run.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use anyhow::{Context, Result, bail};
use clap::ValueEnum;
use serde::Serialize;
use urg_converter::{Options, Summary};
use urg_core::Diagnostic;
use urg_urc::package::{self, DOCUMENT_FILE, UnpackLimits};
use urg_urc::source::SourcePolicy;

use crate::load::{
    ChartFile, Destination, Format, Loaded, WriteOptions, extension_of, has_extension, is_chart_json, is_pez_folder,
    load, load_level, plan_chart_folder, save, simai_chart_in,
};
use crate::naming::NameTemplate;
use crate::output::{FileTarget, FolderPlan, SourceFiles, check_parents, entry_exists, path_key};
use crate::{PlayfieldArg, adapt, describe, write_report};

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
    /// Write next to it under a new name, adding ` (2)`, ` (3)` and so on. Charts in the same batch that would
    /// share a name are told apart the same way.
    Rename,
}

/// One chart found in the inputs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Job {
    /// The chart file or folder.
    pub input: PathBuf,
    /// The output name, relative to the output folder and without an extension. It mirrors where the chart was
    /// found under the folder given on the command line.
    pub name: PathBuf,
    /// For an AstroDX package with several levels, the level folder this job reads, such as `Song/`. Each level
    /// is a job of its own, named after its folder inside the package's name.
    pub level: Option<String>,
    /// A bad input occupies its position in the queue so it obeys the same fail-fast and progress rules.
    discovery_error: Option<String>,
}

impl Job {
    fn invalid(input: &Path, message: String) -> Self {
        Self {
            input: input.to_owned(),
            name: PathBuf::new(),
            level: None,
            discovery_error: Some(message),
        }
    }
}

/// What a search collects.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Select {
    /// Charts in any format: folders with `urc.json`, `maidata.txt` or a Phira information file; `.urc`, `.pez`,
    /// `.adx`, `.pec`, `.pbc` and `.ma2` files; and `.json` files that read as URC, RPE or official Phigros charts.
    Charts,
    /// URC folders, which hold `urc.json`.
    UrcFolders,
    /// `.urc` archives.
    UrcArchives,
}

impl Select {
    /// Whether a folder is itself a job, rather than a folder to search.
    fn takes_folder(self, folder: &Path) -> bool {
        match self {
            Self::Charts => {
                folder.join(DOCUMENT_FILE).is_file() || simai_chart_in(folder).is_some() || is_pez_folder(folder)
            }
            Self::UrcFolders => folder.join(DOCUMENT_FILE).is_file(),
            Self::UrcArchives => false,
        }
    }

    /// Whether a file found by the search is a job.
    fn takes_file(self, path: &Path) -> bool {
        let extension = extension_of(path);
        let extension = extension.as_deref();
        match self {
            Self::Charts => match extension {
                Some("urc" | "pez" | "adx" | "pec" | "pbc" | "ma2") => true,
                Some("json") => is_chart_json(path),
                _ => false,
            },
            Self::UrcFolders => false,
            Self::UrcArchives => extension == Some("urc"),
        }
    }
}

/// Characters that make an input a pattern to expand rather than a path.
const PATTERN_CHARACTERS: [char; 3] = ['*', '?', '['];

/// Expands inputs that do not exist but hold `*`, `?` or `[` as patterns, in sorted order. Unix shells already do
/// this; the Windows command prompt and PowerShell pass the pattern on as it is.
pub fn expand(inputs: &[PathBuf]) -> Result<Vec<PathBuf>> {
    let mut expanded = Vec::new();
    for input in inputs {
        let text = input.to_string_lossy();
        if input.exists() || !text.contains(PATTERN_CHARACTERS) {
            expanded.push(input.clone());
            continue;
        }
        let mut matches: Vec<PathBuf> = glob::glob(&text)
            .with_context(|| format!("`{text}` is not a valid pattern"))?
            .collect::<Result<_, _>>()
            .with_context(|| format!("cannot expand `{text}`"))?;
        if matches.is_empty() {
            bail!("`{text}` matches nothing");
        }
        matches.sort();
        expanded.extend(matches);
    }
    Ok(expanded)
}

/// Finds the jobs in the inputs. A file, or a folder that `select` takes, given directly is one job. Any other
/// folder is searched recursively for what `select` takes. Hidden entries, symbolic links and `exclude` are not
/// searched.
pub fn discover(inputs: &[PathBuf], exclude: Option<&Path>, select: Select) -> Vec<Job> {
    let exclude = exclude.and_then(|path| fs::canonicalize(path).ok());
    let mut jobs = Vec::new();
    for arg in inputs {
        let expanded = match expand(std::slice::from_ref(arg)) {
            Ok(paths) => paths,
            Err(error) => {
                jobs.push(Job::invalid(arg, describe(&error)));
                continue;
            }
        };
        for input in expanded {
            let name = PathBuf::from(file_stem(&input));
            if input.is_dir() {
                if select.takes_folder(&input) {
                    jobs.push(Job {
                        input,
                        name,
                        level: None,
                        discovery_error: None,
                    });
                } else if let Err(error) = walk(&input, Path::new(""), exclude.as_deref(), select, &mut jobs) {
                    jobs.push(Job::invalid(&input, describe(&error)));
                }
            } else if !input.is_file() {
                jobs.push(Job::invalid(&input, format!("{} does not exist", input.display())));
            } else if select == Select::UrcFolders {
                jobs.push(Job::invalid(
                    &input,
                    format!("{} is a file; batch pack takes URC folders", input.display()),
                ));
            } else {
                push_file(splits_levels(select), input, name, &mut jobs);
            }
        }
    }
    jobs
}

/// Whether the files a search finds are charts, whose AstroDX packages split into one job per level.
fn splits_levels(select: Select) -> bool {
    select == Select::Charts
}

/// Adds the job for one file. An AstroDX package with several levels becomes one job for each level, named after
/// the level folder inside the package's name; its top level, if it has a chart, keeps the package's name.
fn push_file(split_levels: bool, input: PathBuf, name: PathBuf, jobs: &mut Vec<Job>) {
    let levels = if split_levels && has_extension(&input, "adx") {
        package_levels(&input)
    } else {
        Vec::new()
    };
    if levels.len() < 2 {
        jobs.push(Job {
            input,
            name,
            level: None,
            discovery_error: None,
        });
        return;
    }
    for level in levels {
        let folder = level.trim_end_matches('/');
        jobs.push(Job {
            input: input.clone(),
            discovery_error: None,
            name: if folder.is_empty() {
                name.clone()
            } else {
                name.join(folder)
            },
            level: Some(if folder.is_empty() {
                ".".to_owned()
            } else {
                level.clone()
            }),
        });
    }
}

/// The level folders of an AstroDX archive, or none when it cannot be opened; reading it later reports why.
fn package_levels(path: &Path) -> Vec<String> {
    fs::File::open(path)
        .ok()
        .and_then(|file| package::ArchiveFiles::open(file, UnpackLimits::default()).ok())
        .map(|files| urg_format_adx::levels(&files.names()))
        .unwrap_or_default()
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

fn walk(folder: &Path, relative: &Path, exclude: Option<&Path>, select: Select, jobs: &mut Vec<Job>) -> Result<()> {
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
            if select.takes_folder(&path) {
                jobs.push(Job {
                    input: path,
                    name: relative,
                    level: None,
                    discovery_error: None,
                });
            } else if let Err(error) = walk(&path, &relative, exclude, select, jobs) {
                jobs.push(Job::invalid(&path, describe(&error)));
            }
        } else if kind.is_file() && select.takes_file(&path) {
            push_file(
                splits_levels(select),
                path.clone(),
                relative.join(file_stem(&path)),
                jobs,
            );
        }
    }
    Ok(())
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
    /// The level folder read from an AstroDX package with several levels.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub level: Option<String>,
    /// Where the output goes, for conversions.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub output: Option<String>,
    /// The report file written next to the output, for conversions with `--reports`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub report: Option<String>,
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
    /// Individual changes are available without writing a report in preview mode.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub changes: Vec<urg_converter::ReportEntry>,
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
    /// Charts not reached because the batch stopped at the first failure or was cancelled.
    pub not_run: usize,
}

/// What a batch run did.
#[derive(Debug, Serialize)]
pub struct BatchOutcome {
    /// Whether every chart that ran succeeded and the batch was not cancelled.
    pub ok: bool,
    /// Whether the batch was cancelled with Ctrl+C before every chart ran.
    pub cancelled: bool,
    /// One entry for each chart that ran, in the order they ran.
    pub jobs: Vec<JobResult>,
    /// The counts.
    pub totals: Totals,
}

/// The settings of `urg batch convert`.
pub struct ConvertSettings {
    pub destination: Destination,
    pub output: PathBuf,
    pub playfield: Option<PlayfieldArg>,
    pub options: Options,
    /// Mirrors, rotations and note changes made before writing.
    pub mods: crate::Mods,
    pub existing: Existing,
    pub dry_run: bool,
    pub reports: Option<ReportKind>,
    /// How outputs are named under `output`.
    pub name: NameTemplate,
    /// Store the original document in `.pez` and `.adx` outputs.
    pub keep_source: bool,
}

/// The kind of report file written next to each converted chart.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum ReportKind {
    /// The JSON report that `urg convert --report <file>.json` writes.
    Json,
    /// The page that `urg convert --report <file>.html` writes.
    Html,
}

impl ReportKind {
    fn suffix(self) -> &'static str {
        match self {
            Self::Json => ".report.json",
            Self::Html => ".report.html",
        }
    }
}

/// Appends `suffix` to the last part of `path`. Unlike [`Path::with_extension`], it keeps dots already in the name,
/// so `a.b` and `a.c` do not both become `a.urc`.
fn with_suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(suffix);
    PathBuf::from(name)
}

impl ConvertSettings {
    /// What a job's output adds to its name: `.urc` for a URC archive, nothing for the folder that holds a Simai
    /// or RPE chart and its resources.
    fn output_suffix(&self) -> &'static str {
        match self.destination.to {
            Format::Urc => ".urc",
            Format::Pez => ".pez",
            Format::Adx => ".adx",
            Format::Simai | Format::Ma2 | Format::Rpe | Format::Pec | Format::Pgr | Format::Pbc => "",
        }
    }
}

/// Runs `step` on every job, printing progress to standard error unless `quiet`. Once `cancel` is set, the batch
/// stops before the next job; the job that is running finishes first.
pub fn run_jobs(
    jobs: &[Job],
    quiet: bool,
    fail_fast: bool,
    cancel: &AtomicBool,
    mut step: impl FnMut(&Job) -> JobResult,
) -> BatchOutcome {
    let mut results = Vec::new();
    let mut totals = Totals::default();
    let mut cancelled = false;
    for (index, job) in jobs.iter().enumerate() {
        if cancel.load(Ordering::SeqCst) {
            cancelled = true;
            totals.not_run = jobs.len() - index;
            break;
        }
        let mut result = match &job.discovery_error {
            Some(message) => failed(&job.input, None, &anyhow::Error::msg(message.clone())),
            None => step(job),
        };
        result.level.clone_from(&job.level);
        match result.status {
            Status::Written => totals.written += 1,
            Status::Checked => totals.checked += 1,
            Status::Skipped => totals.skipped += 1,
            Status::Failed => totals.failed += 1,
        }
        if !quiet {
            print_job(index + 1, jobs.len(), &result);
            // A long terminal preview can release each chart's details immediately.
            result.changes = Vec::new();
        }
        let failed = result.status == Status::Failed;
        results.push(result);
        if failed && fail_fast {
            totals.not_run = jobs.len() - index - 1;
            break;
        }
    }
    if !quiet {
        if cancelled {
            eprintln!("Cancelled.");
        }
        print_totals(&totals, jobs.is_empty());
    }
    BatchOutcome {
        ok: totals.failed == 0 && !cancelled,
        cancelled,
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
    let level = result
        .level
        .as_ref()
        .map(|level| format!(" (level {level})"))
        .unwrap_or_default();
    eprintln!("[{number}/{count}] {}{level}{target}: {status}", result.input);
    if let Some(error) = &result.error {
        eprintln!("    error: {error}");
    }
    if result.error.is_none() {
        for diagnostic in &result.diagnostics {
            eprintln!("    {diagnostic}");
        }
    }
    crate::print_changes(&result.changes);
    if let Some(summary) = &result.conversion
        && (summary.source_objects > 0 || summary.target_objects > 0)
    {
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
    if let Some(report) = &result.report {
        eprintln!("    report: {report}");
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
        level: None,
        output: output.map(|path| path.display().to_string()),
        report: None,
        status: Status::Failed,
        error: Some(describe(error)),
        diagnostics: crate::strict_diagnostic(error).into_iter().collect(),
        conversion: None,
        changes: Vec::new(),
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
pub fn validate_job(job: &Job, fingers: Option<usize>, policy: SourcePolicy) -> JobResult {
    let loaded = match load_level(&job.input, None, job.level.as_deref(), policy) {
        Ok(loaded) => loaded,
        Err(error) => return failed(&job.input, None, &error),
    };
    let mut diagnostics = loaded.diagnostics.clone();
    let mut checks = urg_urc::validate(&loaded.document);
    if let Some(limit) = fingers {
        checks.extend(crate::crowded_fingers(&loaded.document, limit));
    }
    loaded.source_map.locate(&mut checks);
    diagnostics.extend(checks);
    JobResult {
        input: job.input.display().to_string(),
        level: None,
        output: None,
        report: None,
        status: status_of(&diagnostics, Status::Checked),
        error: None,
        diagnostics,
        conversion: None,
        changes: Vec::new(),
    }
}

/// A name is claimed by an output, but an input is protected regardless of job order or overwrite policy.
pub struct BatchPaths {
    claimed: OutputTree,
    inputs: SourceFiles,
    policy: SourcePolicy,
}

impl BatchPaths {
    pub fn new(
        jobs: &[Job],
        select: Select,
        output: &Path,
        existing: Existing,
        policy: SourcePolicy,
        cancel: &AtomicBool,
    ) -> Result<Self> {
        let mut paths = Self {
            claimed: OutputTree::new(output),
            inputs: SourceFiles::default(),
            policy,
        };
        let root = path_key(output)?;
        let replacing = existing == Existing::Overwrite && output.is_dir();
        for job in jobs {
            if cancel.load(Ordering::SeqCst) {
                break;
            }
            if job.input.is_file() {
                paths.inputs.add(&job.input)?;
            }
            if job.discovery_error.is_some() || jobs.len() < 2 || select == Select::UrcArchives {
                continue;
            }
            // Archives are self-contained. Do not unpack them, or hold all loaded charts in memory, for preflight.
            let Some(folder) = package::resource_root(&job.input) else {
                continue;
            };
            if !replacing {
                let base = path_key(&folder)?;
                if !base.starts_with(&root) && !root.starts_with(&base) {
                    continue;
                }
            }
            let format = (select == Select::UrcFolders).then_some(Format::Urc);
            match load_level(&job.input, format, job.level.as_deref(), policy) {
                Ok(loaded) => paths.inputs.include(&loaded)?,
                // The job itself will explain why it cannot load. Until then protect its entire folder.
                Err(_) if job.input.is_dir() => paths.inputs.add(&job.input)?,
                Err(_) => {} // The unreadable file itself was reserved above.
            }
        }
        Ok(paths)
    }
}

/// Model both explicitly named outputs and the directories that writing them will create.
/// This lets previews see the same paths as a subsequent real job without touching the disk.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Planned {
    File,
    Song,
    Parent,
}

struct OutputTree {
    root: PathBuf,
    entries: HashMap<PathBuf, Planned>,
}

impl OutputTree {
    fn new(root: &Path) -> Self {
        Self {
            root: root.to_owned(),
            entries: HashMap::new(),
        }
    }

    fn key(&self, path: &Path) -> Result<PathBuf> {
        let key = path_key(path)?;
        if key
            .ancestors()
            .skip(1)
            .any(|p| self.entries.get(p) == Some(&Planned::File))
        {
            bail!("another chart in this batch writes a file above {}", path.display());
        }
        Ok(key)
    }

    fn register(&mut self, key: PathBuf, kind: Planned) {
        for parent in key.ancestors().skip(1) {
            if self.entries.contains_key(parent) {
                break;
            }
            self.entries.insert(parent.to_owned(), Planned::Parent);
        }
        self.entries.insert(key, kind);
    }

    /// Names within a song are fixed by the chart. A nested output can add siblings but cannot replace them.
    fn reserve_files<'a>(&mut self, root: &Path, names: impl Iterator<Item = &'a str>) -> Result<()> {
        let mut keys = Vec::new();
        for name in names {
            let path = root.join(name);
            check_parents(root, &path)?;
            let key = self.key(&path)?;
            if self.entries.contains_key(&key) {
                bail!("another chart in this batch also writes {}", path.display());
            }
            keys.push(key);
        }
        for key in keys {
            self.register(key, Planned::File);
        }
        Ok(())
    }
}

/// A batch reserves both names at once, including in dry runs. An orphaned report is still a conflict.
struct Claimed {
    output: PathBuf,
    report: Option<PathBuf>,
}

fn claim(
    job: &Job,
    base: &Path,
    suffix: &str,
    report: Option<ReportKind>,
    existing: Existing,
    claimed: &mut OutputTree,
) -> Result<Claimed, Box<JobResult>> {
    // Renaming only changes the final component. No suffix can repair a blocked parent.
    check_parents(&claimed.root, base).map_err(|error| Box::new(failed(&job.input, Some(base), &error)))?;
    for number in 1_u64.. {
        let name = if number == 1 {
            base.to_owned()
        } else {
            with_suffix(base, &format!(" ({number})"))
        };
        let target = Claimed {
            output: with_suffix(&name, suffix),
            report: report.map(|kind| with_suffix(&name, kind.suffix())),
        };
        let failure = |error| Box::new(failed(&job.input, Some(&target.output), &error));
        let mut keys = Vec::with_capacity(2);
        let mut occupied = None;
        let mut shared = None;
        for path in std::iter::once(&target.output).chain(&target.report) {
            let key = claimed.key(path).map_err(failure)?;
            let kind = if path == &target.output && suffix.is_empty() {
                Planned::Song
            } else {
                Planned::File
            };
            match claimed.entries.get(&key) {
                Some(Planned::Parent) if kind == Planned::Song => occupied = Some(path),
                Some(_) => shared = Some(path),
                None if entry_exists(path).map_err(failure)? => occupied = Some(path),
                None => {}
            }
            keys.push((key, kind));
        }
        if existing == Existing::Rename && (shared.is_some() || occupied.is_some()) {
            continue;
        }
        if let Some(path) = shared {
            return Err(failure(anyhow::anyhow!(
                "another chart in this batch also writes {}",
                path.display()
            )));
        }
        if let Some(path) = occupied {
            match existing {
                Existing::Error => {
                    return Err(failure(anyhow::anyhow!(
                        "{} already exists; pass --existing skip, overwrite or rename",
                        path.display()
                    )));
                }
                Existing::Skip => {
                    return Err(Box::new(JobResult {
                        input: job.input.display().to_string(),
                        level: None,
                        output: Some(target.output.display().to_string()),
                        report: None,
                        status: Status::Skipped,
                        error: None,
                        diagnostics: Vec::new(),
                        conversion: None,
                        changes: Vec::new(),
                    }));
                }
                Existing::Overwrite | Existing::Rename => {}
            }
        }
        for (key, kind) in keys {
            claimed.register(key, kind);
        }
        return Ok(target);
    }
    unreachable!("the file system cannot hold u64::MAX outputs")
}

/// Converts one chart, as `urg convert` does, into the output folder. The chart is read before its output is
/// claimed, since the name template can use its metadata.
pub fn convert_job(job: &Job, settings: &ConvertSettings, paths: &mut BatchPaths) -> JobResult {
    let mut loaded = match load_level(&job.input, None, job.level.as_deref(), paths.policy) {
        Ok(loaded) => loaded,
        Err(error) => return failed(&job.input, None, &error),
    };
    let base = match settings
        .name
        .render(&job.name, &loaded.document.metadata, settings.destination.to)
    {
        Ok(name) => settings.output.join(name),
        Err(error) => return failed(&job.input, None, &error),
    };
    let target = match claim(
        job,
        &base,
        settings.output_suffix(),
        settings
            .reports
            .filter(|_| settings.destination.to != Format::Urc || settings.playfield.is_some()),
        settings.existing,
        &mut paths.claimed,
    ) {
        Ok(target) => target,
        Err(result) => return *result,
    };
    match convert_one(job, &mut loaded, settings, &target, paths) {
        Ok(result) => result,
        Err(error) => failed(&job.input, Some(&target.output), &error),
    }
}

fn convert_one(
    job: &Job,
    loaded: &mut Loaded,
    settings: &ConvertSettings,
    target: &Claimed,
    paths: &mut BatchPaths,
) -> Result<JobResult> {
    let BatchPaths { inputs, claimed, .. } = paths;
    let output = &target.output;
    // Extracted files live only for this job. The archive itself is already in the batch's input index.
    if !matches!(loaded.format, Format::Pez | Format::Adx) || job.input.is_dir() {
        inputs.include(loaded)?;
    }
    if let Some(report) = &target.report {
        inputs.check(report)?;
    }
    if settings.destination.to.adapter().is_none() {
        inputs.check(output)?;
    }
    let crate::Adapted {
        original,
        report,
        selected,
    } = adapt(
        loaded,
        settings.destination.to,
        settings.playfield,
        &settings.options,
        settings.keep_source,
        None,
        crate::convert_written_charts(settings.destination.to, true),
    )?;
    let mut diagnostics = std::mem::take(&mut loaded.diagnostics);
    diagnostics.extend(
        settings
            .mods
            .apply(&mut loaded.document, settings.destination.to, selected.as_deref())?,
    );
    let document = &loaded.document;
    if settings.keep_source && settings.destination.to == Format::Urc {
        diagnostics.push(crate::load::source_not_kept());
    }
    let pending = target
        .report
        .as_deref()
        .map(|path| FileTarget::report(path, loaded))
        .transpose()?;
    let pending = pending
        .filter(|_| !settings.dry_run)
        .map(|report| report.stage(settings.existing == Existing::Overwrite))
        .transpose()?;
    let destination = settings.destination;
    let write = WriteOptions {
        chart: selected,
        source: original,
        strategy: settings.options.strategy,
    };
    if destination.to.adapter().is_some() {
        let charts = chart_files(document, destination, &mut diagnostics)?;
        if settings.keep_source {
            diagnostics.push(crate::load::source_not_kept());
        }
        let song = plan_chart_folder(
            loaded,
            write.strategy,
            document,
            destination.to,
            settings.dry_run,
            charts,
            &mut diagnostics,
        )?;
        claimed.reserve_files(output, song.names())?;
        song.folder(inputs, output, settings.dry_run)?;
    } else if settings.dry_run {
        FileTarget::check(output, loaded)?;
        diagnostics.extend(check_archive(loaded, document, destination, output, write)?);
    } else {
        if let Some(parent) = output.parent() {
            fs::create_dir_all(parent).with_context(|| format!("cannot create {}", parent.display()))?;
        }
        diagnostics.extend(save(loaded, document, destination, output, write)?);
    }
    let mut report_path = None;
    if let (Some(pending), Some((target_style, report))) = (pending, &report) {
        report_path = Some(pending.path.display().to_string());
        write_report(pending, &job.input, *target_style, report, &diagnostics)?;
    }
    let done = if settings.dry_run {
        Status::Checked
    } else {
        Status::Written
    };
    Ok(JobResult {
        input: job.input.display().to_string(),
        level: None,
        output: Some(output.display().to_string()),
        report: report_path,
        status: status_of(&diagnostics, done),
        error: None,
        diagnostics,
        conversion: report.as_ref().map(|(_, report)| report.summary),
        changes: report
            .filter(|_| settings.dry_run)
            .map(|(_, r)| r.entries)
            .unwrap_or_default(),
    })
}

/// Check each archive format without creating files.
fn check_archive(
    loaded: &Loaded,
    document: &urg_urc::Document,
    destination: Destination,
    output: &Path,
    write: WriteOptions,
) -> Result<Vec<Diagnostic>> {
    match destination.to {
        Format::Pez => {
            let encoding = destination.pez_format.unwrap_or_default();
            crate::load::save_pez(loaded, document, output, write, encoding, true)
        }
        Format::Adx => crate::load::save_adx(loaded, document, output, write, true),
        Format::Urc => {
            if let Some(archive) = &loaded.archive {
                return Ok(crate::load::open_archive(archive)?.check_repack(document)?);
            }
            package::check_pack(document, None)?;
            package::document_to_json(document)?;
            Ok(Vec::new())
        }
        _ => bail!("{} is not an archive", destination.to.name()),
    }
}

/// Simai uses one file for every difficulty together. Other folder exports name each difficulty separately.
/// Choose all names up front, so no temporary chart overwrites a file from a previous export.
fn chart_files(
    document: &urg_urc::Document,
    destination: Destination,
    diagnostics: &mut Vec<Diagnostic>,
) -> Result<Vec<ChartFile>> {
    let ids: Vec<_> = document
        .charts
        .iter()
        .filter(|chart| match destination.to {
            Format::Ma2 => chart.ring.is_some(),
            Format::Simai => false,
            _ => chart.lines.is_some(),
        })
        .map(|chart| &chart.id)
        .collect();
    let generic = destination.chart_file();
    if ids.len() < 2 {
        return Ok(vec![ChartFile {
            chart: ids.first().copied().cloned(),
            name: generic.into(),
        }]);
    }
    let (_, extension) = generic.rsplit_once('.').context("missing chart file extension")?;
    let mut counts = HashMap::new();
    let mut unique_ids = HashSet::new();
    let mut files = Vec::with_capacity(ids.len());
    for id in ids {
        if !unique_ids.insert(id) {
            bail!("duplicate chart ID `{id}` cannot select two different difficulties");
        }
        let stem = safe_file_name(id);
        // Spaces and parentheses never survive safe_file_name, so only stems in this group can
        // produce this numbered name. Count each spelling once even for many equivalent IDs.
        let number = counts.entry(stem.to_lowercase()).or_insert(0_usize);
        *number += 1;
        let name = if *number == 1 {
            format!("{stem}.{extension}")
        } else {
            let name = format!("{stem} ({number}).{extension}");
            diagnostics.push(Diagnostic::warning(
                "cli.chart_renamed",
                format!("chart `{id}` is written as `{name}` to avoid a duplicate file name"),
            ));
            name
        };
        files.push(ChartFile {
            chart: Some(id.clone()),
            name,
        });
    }
    Ok(files)
}

/// The settings of `urg batch pack` and `urg batch unpack`.
pub struct PackSettings {
    pub output: PathBuf,
    pub existing: Existing,
    pub dry_run: bool,
}

/// Packs one URC folder into `<name>.urc`, as `urg pack` does. A dry run reads the folder and checks that the
/// resources it lists are there.
pub fn pack_job(job: &Job, settings: &PackSettings, paths: &mut BatchPaths) -> JobResult {
    let base = settings.output.join(&job.name);
    let output = match claim(job, &base, ".urc", None, settings.existing, &mut paths.claimed) {
        Ok(target) => target.output,
        Err(result) => return *result,
    };
    let run = || -> Result<(Vec<Diagnostic>, Status)> {
        paths.inputs.check(&output)?;
        let loaded = load(&job.input, Some(Format::Urc))?;
        package::check_pack(&loaded.document, None)?;
        FileTarget::check(&output, &loaded)?;
        if settings.dry_run {
            return Ok((loaded.diagnostics, Status::Checked));
        }
        if let Some(parent) = output.parent() {
            fs::create_dir_all(parent).with_context(|| format!("cannot create {}", parent.display()))?;
        }
        Ok((package::pack(&loaded.document, &job.input, &output)?, Status::Written))
    };
    finish_job(job, &output, run())
}

/// Unpacks one `.urc` archive into the folder `<name>`, as `urg unpack` does. Overwriting unpacks into a
/// temporary folder first and moves the staged files over after checking all destinations. A dry run
/// checks every entry without writing.
pub fn unpack_job(job: &Job, settings: &PackSettings, paths: &mut BatchPaths) -> JobResult {
    let base = settings.output.join(&job.name);
    let output = match claim(job, &base, "", None, settings.existing, &mut paths.claimed) {
        Ok(target) => target.output,
        Err(result) => return *result,
    };
    let mut run = || -> Result<(Vec<Diagnostic>, Status)> {
        let limits = UnpackLimits::default();
        let names = crate::load::open_archive(&job.input)?.names();
        paths.claimed.reserve_files(&output, names.iter().map(String::as_str))?;
        if !entry_exists(&output)? {
            if settings.dry_run {
                package::inspect(&job.input, limits)?;
                return Ok((Vec::new(), Status::Checked));
            }
            package::unpack(&job.input, &output, limits)?;
            return Ok((Vec::new(), Status::Written));
        }
        let mut plan = FolderPlan::new(&output)?;
        for name in names {
            plan.add(&name)?;
            paths.inputs.check(&output.join(&name))?;
        }
        if settings.dry_run {
            package::inspect(&job.input, limits)?;
            return Ok((Vec::new(), Status::Checked));
        }
        let temp = plan.stage()?;
        let unpacked = temp.path().join("unpacked");
        package::unpack(&job.input, &unpacked, limits)?;
        plan.publish(&unpacked)?;
        Ok((Vec::new(), Status::Written))
    };
    finish_job(job, &output, run())
}

fn finish_job(job: &Job, output: &Path, result: Result<(Vec<Diagnostic>, Status)>) -> JobResult {
    match result {
        Ok((diagnostics, done)) => JobResult {
            input: job.input.display().to_string(),
            level: None,
            output: Some(output.display().to_string()),
            report: None,
            status: status_of(&diagnostics, done),
            error: None,
            diagnostics,
            conversion: None,
            changes: Vec::new(),
        },
        Err(error) => failed(&job.input, Some(output), &error),
    }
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

    fn job(name: &str) -> Job {
        Job {
            input: PathBuf::from(name),
            name: PathBuf::from(name),
            level: None,
            discovery_error: None,
        }
    }

    fn checked(job: &Job) -> JobResult {
        JobResult {
            input: job.input.display().to_string(),
            level: None,
            output: None,
            report: None,
            status: Status::Checked,
            error: None,
            diagnostics: Vec::new(),
            conversion: None,
            changes: Vec::new(),
        }
    }

    #[test]
    fn output_names_keep_dots_in_chart_names() {
        assert_eq!(
            with_suffix(Path::new("out/songs/a.b"), ".urc"),
            Path::new("out/songs/a.b.urc")
        );
        assert_ne!(
            with_suffix(Path::new("a.b"), ".urc"),
            with_suffix(Path::new("a.c"), ".urc")
        );
        assert_eq!(
            with_suffix(Path::new("out/a.b"), ReportKind::Html.suffix()),
            Path::new("out/a.b.report.html")
        );
    }

    #[test]
    fn renaming_finds_a_free_name_for_existing_and_shared_outputs() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let base = dir.path().join("song");
        fs::write(dir.path().join("song.urc"), b"")?;
        fs::write(dir.path().join("song (2).urc"), b"")?;
        let mut claimed = OutputTree::new(dir.path());
        let first = claim(
            &job("a"),
            &base,
            ".urc",
            Some(ReportKind::Html),
            Existing::Rename,
            &mut claimed,
        )
        .map_err(|_| anyhow::anyhow!("renaming never fails"))?;
        assert_eq!(first.output, dir.path().join("song (3).urc"));
        assert_eq!(
            first.report,
            Some(dir.path().join("song (3).report.html")),
            "the report follows the new name"
        );
        let second = claim(
            &job("b"),
            &base,
            ".urc",
            Some(ReportKind::Html),
            Existing::Rename,
            &mut claimed,
        )
        .map_err(|_| anyhow::anyhow!("renaming never fails"))?;
        assert_eq!(second.output, dir.path().join("song (4).urc"));

        let mut claimed = OutputTree::new(dir.path());
        let fresh = dir.path().join("other");
        assert!(claim(&job("a"), &fresh, "", None, Existing::Error, &mut claimed).is_ok());
        let shared = claim(&job("b"), &fresh, "", None, Existing::Error, &mut claimed);
        assert!(shared.is_err_and(|result| result.status == Status::Failed));
        Ok(())
    }

    #[test]
    fn a_batch_reserves_the_report_even_before_it_is_written() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let mut claimed = OutputTree::new(dir.path());
        let first = dir.path().join("song");
        let second = dir.path().join("song.report.html");
        claim(
            &job("a"),
            &first,
            "",
            Some(ReportKind::Html),
            Existing::Overwrite,
            &mut claimed,
        )
        .map_err(|_| anyhow::anyhow!("fresh destinations should be free"))?;
        let colliding = claim(&job("b"), &second, "", None, Existing::Overwrite, &mut claimed);
        assert!(colliding.is_err_and(|result| result.status == Status::Failed));
        let renamed = claim(&job("b"), &second, "", None, Existing::Rename, &mut claimed)
            .map_err(|_| anyhow::anyhow!("the second name should be free"))?;
        assert_eq!(renamed.output, dir.path().join("song.report.html (2)"));
        assert_eq!(fs::read_dir(dir.path())?.count(), 0);
        Ok(())
    }

    #[test]
    fn cancelling_stops_before_the_next_chart() {
        let jobs = [job("a"), job("b"), job("c")];
        let cancel = AtomicBool::new(false);
        let outcome = run_jobs(&jobs, true, false, &cancel, |job| {
            if job.input == Path::new("a") {
                cancel.store(true, Ordering::SeqCst);
            }
            checked(job)
        });
        assert!(outcome.cancelled);
        assert!(!outcome.ok);
        assert_eq!(outcome.jobs.len(), 1, "the chart that was running finishes");
        assert_eq!(outcome.totals.checked, 1);
        assert_eq!(outcome.totals.not_run, 2);

        let outcome = run_jobs(&jobs, true, false, &AtomicBool::new(false), checked);
        assert!(outcome.ok && !outcome.cancelled);
        assert_eq!(outcome.totals.checked, 3);
    }

    #[test]
    fn patterns_expand_only_when_no_such_path_exists() -> Result<()> {
        let dir = tempfile::tempdir()?;
        for name in ["b.urc", "a.urc", "c.txt", "[x].urc"] {
            fs::write(dir.path().join(name), b"")?;
        }
        let pattern = dir.path().join("*.urc");
        let expanded = expand(std::slice::from_ref(&pattern))?;
        let names: Vec<_> = expanded.iter().filter_map(|path| path.file_name()).collect();
        assert_eq!(names, ["[x].urc", "a.urc", "b.urc"]);
        let literal = dir.path().join("[x].urc");
        assert_eq!(
            expand(std::slice::from_ref(&literal))?,
            [literal],
            "an existing path is not a pattern"
        );
        let error = expand(&[dir.path().join("*.json")]).unwrap_err();
        assert!(error.to_string().contains("matches nothing"));
        Ok(())
    }

    #[test]
    fn chart_ids_become_safe_file_names() {
        assert_eq!(safe_file_name("master"), "master");
        assert_eq!(safe_file_name("../../etc"), "_.._etc");
        assert_eq!(safe_file_name("a b/c"), "a_b_c");
        assert_eq!(safe_file_name(".."), "chart");
        assert_eq!(safe_file_name("难度"), "难度");
    }
}
