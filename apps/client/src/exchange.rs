//! File operations shared by the player hosts. All inputs are supplied by the caller.
//!
//! The converter never edits the live preview. The readback step inspects the actual encoded playfield,
//! even when the output package also holds a copy of the original chart for later editing.

use std::collections::BTreeSet;
use std::io::Cursor;
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use thiserror::Error;
use urg_converter::html::{ReportPage, render_file};
use urg_converter::{FileReport, Options, Report, Target};
use urg_core::{Diagnostic, Location};
use urg_format_pez::ChartEncoding;
use urg_urc::ExportOptions;
use urg_urc::package::{ArchiveFiles, PackageError};
pub use urg_wasm::retry_levels;
use urg_wasm::timing::TimingComparison;
use urg_wasm::{ApiError, Chart, Format, LIMITS};

/// A document or conversion option that cannot be used as requested.
#[derive(Debug, Error)]
pub enum Error {
    /// The underlying reader, converter or writer rejected the input.
    #[error(transparent)]
    Chart(#[from] ApiError),
    /// More than one resource has the name offered by a flat file picker.
    #[error("ambiguous resource name: {0}")]
    Ambiguous(String),
    /// The selection would overwrite another selected file.
    #[error("duplicate resource: {0}")]
    Duplicate(String),
    /// A resource is present in the input package but could not be read in full.
    #[error("cannot read packaged resource `{0}`. Select the package with a replacement file before exporting.")]
    UnreadableResource(String),
    /// An output format holds just one difficulty.
    #[error("select one difficulty for {0}")]
    SelectChart(&'static str),
    /// The requested playfield is incompatible with this writer.
    #[error("incompatible playfield for {0}")]
    InvalidField(&'static str),
    /// The requested encoding is unavailable.
    #[error("invalid PEZ chart encoding: {0}")]
    InvalidEncoding(String),
    /// The writer skipped a chart, or the reader could not find it again.
    #[error("difficulty missing from the exported file: {0}")]
    MissingChart(String),
    /// The selected files of an unpacked package could not be put together.
    #[error("cannot open the selected files as one package: {0}")]
    Loose(String),
}

impl Error {
    /// Returns the original diagnostic when strict conversion stopped before producing a file.
    pub fn strict_diagnostic(&self) -> Option<&Diagnostic> {
        match self {
            Self::Chart(ApiError::Conversion(urg_converter::ConversionError::NotExact(entry))) => {
                Some(&entry.diagnostic)
            }
            _ => None,
        }
    }
}

/// Tracks sidecars selected together with one input document.
#[derive(Debug, Default)]
pub struct PickedFiles {
    used: BTreeSet<String>,
}

impl PickedFiles {
    /// Attach an explicitly selected file. A bare filename matches a nested path only when unique.
    /// A relative path that includes directories is always used as supplied.
    ///
    /// # Errors
    ///
    /// Rejects duplicate or ambiguous selections, unsafe paths and files unrelated to the document.
    pub fn attach(&mut self, chart: &mut Chart, name: &str, bytes: Vec<u8>) -> Result<(), Error> {
        self.attach_with(chart, name, |chart, path| chart.set_file(path, bytes))
    }

    /// Attach a sidecar already held by the file picker without copying the media.
    ///
    /// # Errors
    ///
    /// Uses the same path matching, validation and duplicate checks as [`Self::attach`].
    pub fn attach_shared(&mut self, chart: &mut Chart, name: &str, bytes: Arc<[u8]>) -> Result<(), Error> {
        self.attach_with(chart, name, |chart, path| chart.set_shared_file(path, bytes))
    }

    fn attach_with(
        &mut self,
        chart: &mut Chart,
        name: &str,
        assign: impl FnOnce(&mut Chart, &str) -> Result<(), ApiError>,
    ) -> Result<(), Error> {
        let path = if name.contains('/') {
            name.to_owned()
        } else {
            let mut matches = chart
                .attachment_paths()
                .filter(|path| path.rsplit('/').next() == Some(name));
            let path = matches.next().unwrap_or(name);
            if matches.any(|other| other != path) {
                return Err(Error::Ambiguous(name.to_owned()));
            }
            path.to_owned()
        };
        if self.used.contains(&path) {
            return Err(Error::Duplicate(path));
        }
        assign(chart, &path)?;
        self.used.insert(path);
        Ok(())
    }
}

/// How the reader handled the embedded original, independently of the requested import policy.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Restoration {
    /// The imported document is the original.
    Restored,
    /// The selected file no longer matches the embedded record, so the reader kept the exported chart.
    Outdated,
    /// The listed record could not be read, parsed or validated, so the reader kept the exported chart.
    Invalid,
}

fn unreadable_resource(issue: &Diagnostic) -> Option<&str> {
    match (issue.code.as_str(), &issue.location) {
        ("wasm.unreadable_resource", Some(Location::Path(path))) => Some(path),
        _ => None,
    }
}

/// The validation pane for a document with its selected resources attached.
#[derive(Debug, Serialize)]
pub struct Inspection {
    /// Metadata, source levels and chart counts.
    pub info: urg_urc::summary::DocumentInfo,
    /// Absent for an ordinary read or when the reader found no embedded original.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub restoration: Option<Restoration>,
    /// Diagnostics emitted by the source adapter.
    pub read: Vec<Diagnostic>,
    /// Structural validation of the imported URC.
    pub validation: Vec<Diagnostic>,
    /// Resource references that the file selection did not resolve.
    pub missing: Vec<urg_urc::bundle::Missing>,
    /// Local attribution for the selected chart.
    pub credits: String,
}

impl Inspection {
    /// Inspect the input after attaching its media, independently of any later conversion.
    pub fn new(chart: &Chart) -> Self {
        // A failed checksum is a read error, not another missing file.
        let damaged: BTreeSet<_> = chart.diagnostics().iter().filter_map(unreadable_resource).collect();
        let mut missing = chart.missing_resources();
        missing.retain(|entry| !damaged.contains(entry.path.as_str()));
        Self {
            info: chart.info(),
            restoration: chart.diagnostics().iter().find_map(|item| match item.code.as_str() {
                "urc.source.restored" => Some(Restoration::Restored),
                "urc.source.outdated" => Some(Restoration::Outdated),
                "urc.source.invalid" => Some(Restoration::Invalid),
                _ => None,
            }),
            read: chart.diagnostics().to_vec(),
            validation: chart.validate(),
            missing,
            credits: chart.credits_text(),
        }
    }
}

/// Output formats accepted by the local converter, distinguishing a ZIP from a bare URC document.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Destination {
    /// Write the selected format, using plain JSON for URC.
    File(Format),
    /// Pack the document and its available resources in a URC archive.
    Archive,
}

impl Destination {
    /// All supported destinations, including both forms of URC.
    pub const ALL: &[Self] = &[
        Self::File(Format::Pez),
        Self::File(Format::Adx),
        Self::Archive,
        Self::File(Format::Urc),
        Self::File(Format::Rpe),
        Self::File(Format::Pec),
        Self::File(Format::Pbc),
        Self::File(Format::Pgr),
        Self::File(Format::Simai),
        Self::File(Format::Ma2),
    ];

    /// Parse the format identifier supplied by a host.
    ///
    /// # Errors
    ///
    /// Returns [`ApiError::UnknownFormat`] if there is no matching writer.
    pub fn parse(id: &str) -> Result<Self, ApiError> {
        if id == Self::Archive.id() {
            Ok(Self::Archive)
        } else {
            Ok(Self::File(Format::parse(id)?))
        }
    }

    /// Reader to use for the exact bytes returned by this writer.
    pub fn format(self) -> Format {
        match self {
            Self::Archive => Format::Urc,
            Self::File(format) => format,
        }
    }

    /// Fixed playfield of the destination or the requested additional layout for a URC.
    pub fn target(self, requested: Option<Target>) -> Option<Target> {
        match self.format() {
            Format::Urc => requested,
            Format::Simai | Format::Ma2 | Format::Adx => Some(Target::Ring),
            Format::Rpe | Format::Pgr | Format::Pec | Format::Pbc | Format::Pez => Some(Target::Lines),
        }
    }

    /// Identifier for [`Request::to`].
    pub fn id(self) -> &'static str {
        match self {
            Self::File(format) => format.name(),
            Self::Archive => "urc-archive",
        }
    }

    /// Filename suffix for a suggested export path, without a leading dot.
    pub fn suffix(self) -> &'static str {
        match self {
            Self::File(Format::Urc) => "urc.json",
            Self::File(Format::Simai) => "txt",
            Self::File(Format::Pgr) => "pgr.json",
            Self::File(Format::Rpe) => "rpe.json",
            Self::Archive => "urc",
            _ => self.id(),
        }
    }

    /// Whether the destination can preserve multiple playfields.
    pub fn native(self) -> bool {
        matches!(self, Self::Archive | Self::File(Format::Urc))
    }

    /// Whether the writer accepts more than one difficulty.
    pub fn multiple(self) -> bool {
        self.native() || matches!(self, Self::File(Format::Simai | Format::Adx))
    }

    /// Whether the package can embed a separate restorable original.
    pub fn keep_source(self) -> bool {
        matches!(self, Self::File(Format::Adx | Format::Pez))
    }
}

/// Conversion settings. Use `urc-archive` for a packed URC and `urc` for the JSON document alone.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Request {
    /// Output format name as in the CLI.
    pub to: String,
    /// Source difficulty. Omit for multi-chart output or a single-chart input.
    pub chart: Option<String>,
    /// Optional playfield to add to URC. Other writers have a fixed playfield.
    pub field: Option<Target>,
    /// Conversion defaults follow the selected strategy.
    #[serde(default)]
    pub options: Options,
    /// Embed a restorable original in an ADX or PEZ.
    #[serde(default)]
    pub keep_source: bool,
    /// Inside a PEZ, write RPE by default, or PEC, official JSON or PBC.
    pub pez_format: Option<String>,
}

/// What a second, independent read found in a written difficulty.
#[derive(Debug, Serialize)]
pub struct CheckedTiming {
    /// Original chart ID.
    pub chart: String,
    /// ID assigned by the target reader.
    pub written: String,
    /// Playfield compared before and after encoding.
    pub field: Target,
    /// Ordered note counts and largest shifts in song seconds.
    pub timing: TimingComparison,
}

/// A second reading of a complete output, independent of any retained source.
#[derive(Debug, Serialize)]
pub struct Readback {
    /// File reader and structural validation diagnostics.
    pub diagnostics: Vec<Diagnostic>,
    /// Timing differences on the written playfields.
    pub charts: Vec<CheckedTiming>,
}

/// Bytes ready to save and the results of the conversion and verification steps.
pub struct Output {
    /// The exact file that was checked.
    pub bytes: Vec<u8>,
    /// Format to pass to the preview reader, even when auto-detection is ambiguous.
    pub format: Format,
    /// The destination playfield, if any.
    pub target: Option<Target>,
    /// Redacted mapping changes and input/output diagnostics.
    pub report: FileReport,
    /// Keep useful output even when readback fails.
    pub readback: Result<Readback, Error>,
}

/// A self-contained, redacted conversion report for a playfield writer.
/// A plain archive operation without a playfield has no mapping to visualize.
pub fn html_report(source: Format, target: Option<Target>, report: &FileReport) -> Option<String> {
    target.map(|target| {
        render_file(
            report,
            &ReportPage {
                source: source.name(),
                target,
            },
        )
    })
}

impl Request {
    /// Write the selected charts and verify the resulting bytes without modifying the source.
    ///
    /// # Errors
    ///
    /// Rejects packaging unreadable resources, invalid options, unsupported combinations, unknown chart IDs
    /// and strict conversion losses.
    pub fn write(&self, source: &Chart) -> Result<Output, Error> {
        let dest = Destination::parse(&self.to)?;
        // Check the original read before conversion creates a fresh document. Bare charts never copy media.
        if matches!(
            dest,
            Destination::Archive | Destination::File(Format::Pez | Format::Adx)
        ) && let Some(path) = source.diagnostics().iter().find_map(unreadable_resource)
        {
            return Err(Error::UnreadableResource(path.to_owned()));
        }
        let format = dest.format();
        let target = dest.target(self.field);
        if self.field.is_some() && target != self.field {
            return Err(Error::InvalidField(format.name()));
        }
        if !dest.multiple() && self.chart.is_none() && source.document().charts.len() > 1 {
            return Err(Error::SelectChart(format.name()));
        }
        if self.keep_source && !dest.keep_source() {
            return Err(ApiError::SourceOutsidePackage(format.name()).into());
        }
        let encoding = match self.pez_format.as_deref() {
            None => ChartEncoding::default(),
            Some(id) if format == Format::Pez => {
                ChartEncoding::from_id(id).ok_or_else(|| Error::InvalidEncoding(id.to_owned()))?
            }
            Some(id) => return Err(Error::InvalidEncoding(id.to_owned())),
        };
        let converted;
        let (chart, report) = if let Some(field) = target {
            let (document, report) = source.convert_selected(field, &self.options, self.chart.clone())?;
            converted = document;
            (&converted, report)
        } else {
            (source, Report::default())
        };
        let original = self.keep_source.then_some(source);
        let (bytes, written) = if dest == Destination::Archive {
            chart.pack_selected(self.chart.clone())?
        } else if format == Format::Pez {
            chart.export_pez(encoding, self.chart.clone(), original)?
        } else {
            chart.export_with_source(format, self.chart.clone(), original)?
        };
        let mut diagnostics = source.diagnostics().to_vec();
        diagnostics.extend(written);
        let report = FileReport::new(&report, &diagnostics);
        let readback = self.check(chart, &bytes, format, target);
        Ok(Output {
            bytes,
            format,
            target,
            report,
            readback,
        })
    }

    fn check(&self, chart: &Chart, bytes: &[u8], format: Format, target: Option<Target>) -> Result<Readback, Error> {
        let written = Chart::read_as_written(bytes, Some(format), None, false)?;
        let mut diagnostics = written.diagnostics().to_vec();
        diagnostics.extend(written.validate());
        let options = ExportOptions {
            chart: self.chart.clone(),
        };
        let slots = if matches!(format, Format::Simai | Format::Adx) {
            urg_format_simai::export_difficulties(chart.document(), &options).map_err(ApiError::from)?
        } else {
            Vec::new()
        };
        let mut charts = Vec::new();
        for before in &chart.document().charts {
            if self.chart.as_ref().is_some_and(|id| *id != before.id) {
                continue;
            }
            let after = match format {
                Format::Urc => Some(before.id.as_str()),
                Format::Simai | Format::Adx => slots.iter().find(|s| s.chart == before.id).map(|s| s.read_id.as_str()),
                _ => written.document().charts.first().map(|c| c.id.as_str()),
            }
            .ok_or_else(|| Error::MissingChart(before.id.clone()))?;
            for field in [Target::Ring, Target::Lines] {
                // A URC carries both layouts even when the request asked to add just one.
                let omitted = format != Format::Urc && target != Some(field);
                if omitted || !before.has_playfield(field) {
                    continue;
                }
                charts.push(CheckedTiming {
                    chart: before.id.clone(),
                    written: after.to_owned(),
                    field,
                    timing: chart.compare_timing(&written, field, Some(&before.id), Some(after))?,
                });
            }
        }
        Ok(Readback { diagnostics, charts })
    }
}

/// Phira's information files. A selection of several files with one of them is an unpacked package (D804).
pub const PHIRA_INFO: [&str; 3] = ["info.yml", "info.txt", "info.csv"];

/// Whether several selected files, by name, are the files of an unpacked Phira package.
pub fn is_loose_package<'a>(names: impl IntoIterator<Item = &'a str>) -> bool {
    let mut count = 0;
    let mut info = false;
    for name in names {
        count += 1;
        info |= PHIRA_INFO.iter().any(|known| name.eq_ignore_ascii_case(known));
    }
    count > 1 && info
}

/// Pack the files of an unpacked Phira package into a PEZ in memory, so it opens like the package itself (D804).
/// Each file keeps its name at the top of the archive, as in a package Phira writes.
///
/// # Errors
///
/// Fails when two files share a name or the archive cannot be written.
pub fn pack_loose<'a>(files: impl IntoIterator<Item = (&'a str, &'a [u8])>) -> Result<Vec<u8>, Error> {
    use std::io::Write;
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let options = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    let mut names = BTreeSet::new();
    let failed = |error: &dyn std::fmt::Display| Error::Loose(error.to_string());
    for (name, bytes) in files {
        if !names.insert(name.to_owned()) {
            return Err(Error::Loose(format!("two selected files are named `{name}`")));
        }
        zip.start_file(name, options).map_err(|e| failed(&e))?;
        zip.write_all(bytes).map_err(|e| failed(&e))?;
    }
    Ok(zip.finish().map_err(|e| failed(&e))?.into_inner())
}

/// Open the original package, including unreferenced files, with the same path and size checks as the SDK.
/// Callers must only publish an extracted file after its entire read succeeds.
///
/// # Errors
///
/// Rejects malformed directories, conflicting paths and entries exceeding the archive limits.
pub fn archive(bytes: Vec<u8>) -> Result<ArchiveFiles<Cursor<Vec<u8>>>, PackageError> {
    ArchiveFiles::open(Cursor::new(bytes), LIMITS)
}
