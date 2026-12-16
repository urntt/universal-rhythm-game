//! `urg`, the command-line chart tool of Universal Rhythm Game.
//!
//! It reads URC, Simai and RPE charts, checks them, converts between them and packs URC archives. Problems are
//! printed to standard error; `--json` prints machine-readable results to standard output. An input of `-` is read
//! from standard input, and an output of `-` is written to standard output.

mod batch;
mod info;
mod load;

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use anyhow::{Context, Result, bail};
use clap::{CommandFactory, Parser, Subcommand, ValueEnum};
use serde::Serialize;
use urg_converter::{DragMapping, FlickMapping, LaneSource, Options, Report, Strategy, Target};
use urg_core::{Diagnostic, Severity};
use urg_urc::{FormatError, package};

use crate::load::{Format, Loaded, describe_path, is_stdio, load, save};

#[derive(Debug, Parser)]
#[command(
    name = "urg",
    version,
    about = "Inspect, validate, convert, pack and unpack rhythm game charts."
)]
struct Cli {
    /// Print results as JSON on standard output.
    #[arg(long, global = true)]
    json: bool,
    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Clone, Copy, ValueEnum)]
enum StrategyArg {
    /// Stop at the first change that affects play.
    Strict,
    /// Convert what can be converted and report the rest.
    BestEffort,
}

impl From<StrategyArg> for Strategy {
    fn from(value: StrategyArg) -> Self {
        match value {
            StrategyArg::Strict => Self::Strict,
            StrategyArg::BestEffort => Self::BestEffort,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
enum PlayfieldArg {
    /// The ring of eight keys and touch areas (Simai).
    Ring,
    /// Judgment lines (RPE).
    Lines,
}

impl From<PlayfieldArg> for Target {
    fn from(value: PlayfieldArg) -> Self {
        match value {
            PlayfieldArg::Ring => Self::Ring,
            PlayfieldArg::Lines => Self::Lines,
        }
    }
}

#[derive(Debug, Clone, Copy, ValueEnum)]
enum LanesArg {
    /// Where a note is on screen when it is judged.
    Screen,
    /// Where a note is along its own line, as if the line never moved.
    Line,
}

#[derive(Debug, Clone, Copy, ValueEnum)]
enum DragsArg {
    /// Drags that trail one another become slides; a lone drag becomes an EX tap.
    Slide,
    /// Every drag becomes an EX tap.
    Tap,
}

#[derive(Debug, Clone, Copy, ValueEnum)]
enum FlicksArg {
    /// Break EX taps.
    BreakEx,
    /// Break taps.
    Break,
    /// EX taps.
    Ex,
    /// Plain taps.
    Tap,
}

/// Choices for converting judgment lines to the ring.
#[derive(Debug, Clone, Copy, clap::Args)]
struct MappingArgs {
    /// Lines to ring: which position of a note decides its key.
    #[arg(long, value_enum, default_value = "screen")]
    lanes: LanesArg,
    /// Lines to ring: the width of one lane in canvas units, instead of fitting the lanes to the chart.
    #[arg(long, value_parser = parse_lane_width)]
    lane_width: Option<f64>,
    /// Lines to ring: what drags become.
    #[arg(long, value_enum, default_value = "slide")]
    drags: DragsArg,
    /// Lines to ring: what flicks become.
    #[arg(long, value_enum, default_value = "break-ex")]
    flicks: FlicksArg,
}

fn parse_lane_width(text: &str) -> Result<f64, String> {
    match text.parse::<f64>() {
        Ok(width) if width.is_finite() && width > 0.0 => Ok(width),
        _ => Err(format!("`{text}` is not a positive number")),
    }
}

impl MappingArgs {
    fn options(self, strategy: Strategy) -> Options {
        Options {
            strategy,
            lanes: match self.lanes {
                LanesArg::Screen => LaneSource::Screen,
                LanesArg::Line => LaneSource::Line,
            },
            lane_width: self.lane_width,
            drags: match self.drags {
                DragsArg::Slide => DragMapping::Slide,
                DragsArg::Tap => DragMapping::Tap,
            },
            flicks: match self.flicks {
                FlicksArg::BreakEx => FlickMapping::BreakEx,
                FlicksArg::Break => FlickMapping::Break,
                FlicksArg::Ex => FlickMapping::Ex,
                FlicksArg::Tap => FlickMapping::Tap,
            },
        }
    }
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Show what a chart contains.
    Info {
        /// A chart file or folder, or `-` for standard input.
        input: PathBuf,
        /// The input format, when it cannot be detected.
        #[arg(long)]
        format: Option<Format>,
    },
    /// Check a chart and list every problem. Exits with status 1 when there are errors.
    Validate {
        /// A chart file or folder, or `-` for standard input.
        input: PathBuf,
        /// The input format, when it cannot be detected.
        #[arg(long)]
        format: Option<Format>,
    },
    /// Read a chart in any format and save it as URC.
    Import {
        /// A chart file or folder, or `-` for standard input.
        input: PathBuf,
        /// A `.urc` archive, a `.json` file, a folder, or `-` for `urc.json` text on standard output.
        #[arg(short, long)]
        output: PathBuf,
        /// The input format, when it cannot be detected.
        #[arg(long)]
        format: Option<Format>,
    },
    /// Write a URC document in another format, without changing its gameplay style.
    Export {
        /// A URC archive, folder or `urc.json` file, or `-` for standard input.
        input: PathBuf,
        /// The format to write.
        #[arg(long)]
        to: Format,
        /// The output file, a folder that also receives the resources, or `-` for standard output.
        #[arg(short, long)]
        output: PathBuf,
        /// The chart to write, for formats that hold one chart per file.
        #[arg(long)]
        chart: Option<String>,
    },
    /// Convert a chart to another format, changing its gameplay style when the target needs it.
    Convert {
        /// A chart file or folder, or `-` for standard input.
        input: PathBuf,
        /// The format to write.
        #[arg(long)]
        to: Format,
        /// The output file, a folder that also receives the resources, or `-` for standard output.
        #[arg(short, long)]
        output: PathBuf,
        /// The input format, when it cannot be detected.
        #[arg(long)]
        format: Option<Format>,
        /// What to do with content the target cannot hold exactly.
        #[arg(long, value_enum, default_value = "best-effort")]
        strategy: StrategyArg,
        /// The chart to write, for formats that hold one chart per file.
        #[arg(long)]
        chart: Option<String>,
        /// Also write the conversion report to this file: as a web page if the name ends in .html or .htm, and as
        /// JSON otherwise.
        #[arg(long)]
        report: Option<PathBuf>,
        /// The gameplay style to add. Simai and RPE outputs pick it themselves; for URC output the converted
        /// playfield is stored next to the original one.
        #[arg(long, value_enum)]
        playfield: Option<PlayfieldArg>,
        #[command(flatten)]
        mapping: MappingArgs,
    },
    /// Pack a URC folder into a `.urc` archive.
    Pack {
        /// A folder with `urc.json`.
        input: PathBuf,
        /// The `.urc` file to write.
        #[arg(short, long)]
        output: PathBuf,
    },
    /// Unpack a `.urc` archive into a folder.
    Unpack {
        /// The `.urc` file.
        input: PathBuf,
        /// A folder that does not exist yet or is empty.
        #[arg(short, long)]
        output: PathBuf,
    },
    /// Validate or convert every chart found in files and folders.
    Batch {
        #[command(subcommand)]
        command: BatchCommand,
    },
    /// Print a shell completion script, for example
    /// `urg completions bash > ~/.local/share/bash-completion/completions/urg`.
    Completions {
        /// The shell to write the script for.
        shell: clap_complete::Shell,
    },
}

#[derive(Debug, Subcommand)]
enum BatchCommand {
    /// Check every chart. Exits with status 1 when any chart has errors.
    Validate {
        /// Chart files, chart folders, or folders to search recursively.
        #[arg(required = true)]
        inputs: Vec<PathBuf>,
        /// Stop at the first chart that fails.
        #[arg(long)]
        fail_fast: bool,
    },
    /// Convert every chart into one output folder, mirroring where each chart was found.
    Convert {
        /// Chart files, chart folders, or folders to search recursively.
        #[arg(required = true)]
        inputs: Vec<PathBuf>,
        /// The format to write.
        #[arg(long)]
        to: Format,
        /// The folder that receives the converted charts.
        #[arg(short, long)]
        output: PathBuf,
        /// What to do with content the target cannot hold exactly.
        #[arg(long, value_enum, default_value = "best-effort")]
        strategy: StrategyArg,
        /// The gameplay style to add, for URC output.
        #[arg(long, value_enum)]
        playfield: Option<PlayfieldArg>,
        #[command(flatten)]
        mapping: MappingArgs,
        /// What to do when an output already exists.
        #[arg(long, value_enum, default_value = "error")]
        existing: batch::Existing,
        /// Read, convert and check every chart without writing anything.
        #[arg(long)]
        dry_run: bool,
        /// Stop at the first chart that fails.
        #[arg(long)]
        fail_fast: bool,
    },
}

#[derive(Serialize)]
struct Outcome<'a> {
    ok: bool,
    diagnostics: &'a [Diagnostic],
    #[serde(skip_serializing_if = "Option::is_none")]
    report: Option<&'a Report>,
    #[serde(skip_serializing_if = "Option::is_none")]
    output: Option<String>,
}

fn print_diagnostics(diagnostics: &[Diagnostic]) {
    for diagnostic in diagnostics {
        eprintln!("{diagnostic}");
    }
}

fn finish(cli: &Cli, diagnostics: &[Diagnostic], report: Option<&Report>, output: Option<String>) -> Result<ExitCode> {
    let ok = !urg_core::diagnostics::has_errors(diagnostics);
    if cli.json {
        println!(
            "{}",
            serde_json::to_string_pretty(&Outcome {
                ok,
                diagnostics,
                report,
                output: output.clone()
            })?
        );
    } else {
        print_diagnostics(diagnostics);
        if let Some(report) = report {
            print_report(report);
        }
        if let Some(output) = output.filter(|output| output != "-") {
            eprintln!("Wrote {output}");
        }
    }
    Ok(if ok { ExitCode::SUCCESS } else { ExitCode::FAILURE })
}

fn print_report(report: &Report) {
    for entry in &report.entries {
        let produced = if entry.produced.is_empty() {
            String::new()
        } else {
            let ids: Vec<String> = entry.produced.iter().map(ToString::to_string).collect();
            format!(" -> {}", ids.join(" "))
        };
        eprintln!("{}{produced}", entry.diagnostic);
    }
    let summary = &report.summary;
    eprintln!(
        "Converted {} object(s) into {}: {} exact, {} approximated, {} lost, {} cosmetic change(s).",
        summary.source_objects,
        summary.target_objects,
        summary.exact,
        summary.approximated,
        summary.lost,
        summary.cosmetic
    );
}

/// Converts the gameplay style for the target format and locates the report entries in the source file.
fn adapt(
    loaded: &Loaded,
    to: Format,
    playfield: Option<PlayfieldArg>,
    options: &Options,
) -> Result<(urg_urc::Document, Option<(Target, Report)>)> {
    let target = match (to, playfield) {
        (Format::Simai, None | Some(PlayfieldArg::Ring)) => Target::Ring,
        (Format::Rpe, None | Some(PlayfieldArg::Lines)) => Target::Lines,
        (Format::Urc, Some(playfield)) => playfield.into(),
        (Format::Urc, None) => return Ok((loaded.document.clone(), None)),
        (_, Some(playfield)) => bail!("{} charts cannot hold the {playfield:?} playfield", to.name()),
    };
    let (document, mut report) = urg_converter::convert_with(&loaded.document, target, options).map_err(|error| {
        let mut error_report = Report::default();
        if let urg_converter::ConversionError::NotExact(entry) = &error {
            error_report.entries.push((**entry).clone());
            error_report.locate(&loaded.source_map);
            if let Some(entry) = error_report.entries.first() {
                return anyhow::anyhow!("strict conversion stopped: {}", entry.diagnostic);
            }
        }
        anyhow::Error::new(error)
    })?;
    report.locate(&loaded.source_map);
    Ok((document, Some((target, report))))
}

/// Writes a conversion report as a web page when the file name ends in `.html` or `.htm`, and as JSON otherwise.
fn write_report(path: &Path, input: &Path, target: Target, report: &Report) -> Result<()> {
    let is_html = path
        .extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| extension.eq_ignore_ascii_case("html") || extension.eq_ignore_ascii_case("htm"));
    let bytes = if is_html {
        let source = match input.file_name() {
            _ if is_stdio(input) => describe_path(input),
            Some(name) => name.to_string_lossy().into_owned(),
            None => input.display().to_string(),
        };
        let page = urg_converter::html::ReportPage {
            source: &source,
            target,
        };
        urg_converter::html::render(report, &page).into_bytes()
    } else {
        serde_json::to_vec_pretty(report)?
    };
    std::fs::write(path, bytes).with_context(|| format!("cannot write {}", path.display()))
}

/// Refuses `--json` when the chart itself goes to standard output, since both would be mixed there.
fn check_output(cli: &Cli, output: &Path) -> Result<()> {
    if cli.json && is_stdio(output) {
        bail!("--json and `-o -` both write to standard output; write the chart to a file instead");
    }
    Ok(())
}

fn run(cli: &Cli) -> Result<ExitCode> {
    match &cli.command {
        Command::Info { input, format } => {
            let loaded = load(input, *format)?;
            let info = info::document_info(&loaded.document, loaded.format.name());
            if cli.json {
                println!("{}", serde_json::to_string_pretty(&info)?);
            } else {
                print!("{}", info::render(&info));
                print_diagnostics(&loaded.diagnostics);
            }
            Ok(ExitCode::SUCCESS)
        }
        Command::Validate { input, format } => {
            let loaded = load(input, *format)?;
            let mut diagnostics = loaded.diagnostics.clone();
            let mut checks = urg_urc::validate(&loaded.document);
            loaded.source_map.locate(&mut checks);
            diagnostics.extend(checks);
            if !cli.json && diagnostics.is_empty() {
                eprintln!("No problems found.");
            }
            finish(cli, &diagnostics, None, None)
        }
        Command::Import { input, output, format } => {
            check_output(cli, output)?;
            let loaded = load(input, *format)?;
            let mut diagnostics = loaded.diagnostics.clone();
            diagnostics.extend(save(&loaded, &loaded.document, Format::Urc, output, None)?);
            finish(cli, &diagnostics, None, Some(output.display().to_string()))
        }
        Command::Export {
            input,
            to,
            output,
            chart,
        } => {
            check_output(cli, output)?;
            let loaded =
                load(input, Some(Format::Urc)).context("export reads URC; use `urg convert` for other formats")?;
            let mut diagnostics = loaded.diagnostics.clone();
            diagnostics.extend(save(&loaded, &loaded.document, *to, output, chart.clone())?);
            finish(cli, &diagnostics, None, Some(output.display().to_string()))
        }
        Command::Convert {
            input,
            to,
            output,
            format,
            strategy,
            chart,
            report: report_path,
            playfield,
            mapping,
        } => {
            check_output(cli, output)?;
            if report_path.as_deref().is_some_and(is_stdio) {
                bail!("--report needs a file name");
            }
            let loaded = load(input, *format)?;
            let options = mapping.options((*strategy).into());
            let (document, converted) = adapt(&loaded, *to, *playfield, &options)?;
            let mut diagnostics = loaded.diagnostics.clone();
            diagnostics.extend(save(&loaded, &document, *to, output, chart.clone())?);
            if let (Some(path), Some((target, report))) = (report_path, &converted) {
                write_report(path, input, *target, report)?;
            }
            let report = converted.as_ref().map(|(_, report)| report);
            finish(cli, &diagnostics, report, Some(output.display().to_string()))
        }
        Command::Pack { input, output } => {
            if !input.is_dir() {
                bail!("{} is not a folder", input.display());
            }
            let document = package::read_document(input)?;
            let diagnostics = package::pack(&document, input, output)?;
            finish(cli, &diagnostics, None, Some(output.display().to_string()))
        }
        Command::Unpack { input, output } => {
            package::unpack(input, output, package::UnpackLimits::default())?;
            finish(cli, &[], None, Some(output.display().to_string()))
        }
        Command::Batch { command } => run_batch(cli, command),
        Command::Completions { shell } => {
            clap_complete::generate(*shell, &mut Cli::command(), "urg", &mut std::io::stdout());
            Ok(ExitCode::SUCCESS)
        }
    }
}

fn run_batch(cli: &Cli, command: &BatchCommand) -> Result<ExitCode> {
    let (BatchCommand::Validate { inputs, .. } | BatchCommand::Convert { inputs, .. }) = command;
    if inputs.iter().any(|input| is_stdio(input)) {
        bail!("batch commands read files and folders, not standard input");
    }
    let outcome = match command {
        BatchCommand::Validate { inputs, fail_fast } => {
            let jobs = batch::discover(inputs, None)?;
            batch::run_jobs(&jobs, cli.json, *fail_fast, batch::validate_job)
        }
        BatchCommand::Convert {
            inputs,
            to,
            output,
            strategy,
            playfield,
            mapping,
            existing,
            dry_run,
            fail_fast,
        } => {
            if output.is_file() {
                bail!("{} is a file; batch conversions write into a folder", output.display());
            }
            let settings = batch::ConvertSettings {
                to: *to,
                output: output.clone(),
                playfield: *playfield,
                options: mapping.options((*strategy).into()),
                existing: *existing,
                dry_run: *dry_run,
            };
            let jobs = batch::discover(inputs, Some(output))?;
            let mut claimed = HashSet::new();
            batch::run_jobs(&jobs, cli.json, *fail_fast, |job| {
                batch::convert_job(job, &settings, &mut claimed)
            })
        }
    };
    if cli.json {
        println!("{}", serde_json::to_string_pretty(&outcome)?);
    }
    Ok(if outcome.ok {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    })
}

/// Joins an error and its causes with `: `, skipping a cause whose text the message before it already ends with.
/// Library errors often print their source too, so the plain `{:#}` form repeats it.
fn describe(error: &anyhow::Error) -> String {
    let mut text = String::new();
    for cause in error.chain() {
        let cause = cause.to_string();
        if text.ends_with(&cause) {
            continue;
        }
        if !text.is_empty() {
            text.push_str(": ");
        }
        text.push_str(&cause);
    }
    text
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    match run(&cli) {
        Ok(code) => code,
        Err(error) => {
            let format_error = error.chain().find_map(|cause| cause.downcast_ref::<FormatError>());
            if let Some(format_error) = format_error {
                let diagnostic = format_error.to_diagnostic();
                if cli.json {
                    let outcome = Outcome {
                        ok: false,
                        diagnostics: std::slice::from_ref(&diagnostic),
                        report: None,
                        output: None,
                    };
                    println!("{}", serde_json::to_string_pretty(&outcome).unwrap_or_default());
                } else {
                    eprintln!("error: {error}");
                    eprintln!("{diagnostic}");
                }
            } else if cli.json {
                let diagnostic = Diagnostic::new(Severity::Error, "cli.failed", describe(&error));
                let outcome = Outcome {
                    ok: false,
                    diagnostics: std::slice::from_ref(&diagnostic),
                    report: None,
                    output: None,
                };
                println!("{}", serde_json::to_string_pretty(&outcome).unwrap_or_default());
            } else {
                eprintln!("error: {}", describe(&error));
            }
            ExitCode::FAILURE
        }
    }
}
