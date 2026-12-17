//! Chart processing for web pages: the WebAssembly library of Universal Rhythm Game.
//!
//! Built for `wasm32-unknown-unknown`, the crate exports a `Chart` class and two functions to JavaScript through
//! `wasm-bindgen`; see `docs/architecture/wasm.md` for the JavaScript API. Everything works on bytes and JSON
//! strings in memory, with no file system or network access.
//!
//! On other targets the same features are available as the plain Rust API below, which the JavaScript layer wraps
//! and the tests use.
//!
//! ```
//! use urg_wasm::{Chart, Format};
//! use urg_converter::{Options, Target};
//!
//! let simai = b"&title=Demo\n&inote_5=(120){4}1,2,3,4,E\n";
//! let chart = Chart::read(simai, None)?;
//! assert_eq!(chart.format(), Format::Simai);
//!
//! let (lines, report) = chart.convert(Target::Lines, &Options::default())?;
//! assert_eq!(report.summary.source_objects, 4);
//! let (rpe, diagnostics) = lines.export(Format::Rpe, None)?;
//! assert!(diagnostics.is_empty());
//! assert_eq!(urg_wasm::detect(&rpe), Some(Format::Rpe));
//! # Ok::<(), urg_wasm::ApiError>(())
//! ```

#[cfg(target_arch = "wasm32")]
mod bindings;

use std::io::Cursor;

use thiserror::Error;
use urg_converter::{ConversionError, Options, Report, Target};
use urg_core::Diagnostic;
use urg_format_ma2::Ma2;
use urg_format_pbc::Pbc;
use urg_format_pec::Pec;
use urg_format_pgr::Pgr;
use urg_format_rpe::Rpe;
use urg_format_simai::Simai;
use urg_urc::package::{self, ArchiveFiles, PackageError, UnpackLimits};
use urg_urc::{ChartFormat, Document, ExportOptions, FormatError, SourceMap};

/// A chart format the library reads and writes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Format {
    /// URC: `urc.json` text or a `.urc` archive.
    Urc,
    /// Simai: the text of `maidata.txt`.
    Simai,
    /// maimai MA2: the text of a `.ma2` file.
    Ma2,
    /// Re:PhiEdit JSON.
    Rpe,
    /// PhiEdit text.
    Pec,
    /// Official Phigros JSON.
    Pgr,
    /// Phira binary chart.
    Pbc,
    /// Phira package: a `.pez` archive. Read only.
    Pez,
    /// AstroDX package: an `.adx` archive. Read only.
    Adx,
}

impl Format {
    /// The name used in the JavaScript API and in the CLI: `urc`, `simai`, `ma2`, `rpe`, `pec`, `pgr`, `pbc`, `pez`
    /// or `adx`.
    pub fn name(self) -> &'static str {
        match self {
            Self::Urc => "urc",
            Self::Simai => "simai",
            Self::Ma2 => "ma2",
            Self::Rpe => "rpe",
            Self::Pec => "pec",
            Self::Pgr => "pgr",
            Self::Pbc => "pbc",
            Self::Pez => "pez",
            Self::Adx => "adx",
        }
    }

    /// Reads a format name.
    ///
    /// # Errors
    ///
    /// Returns [`ApiError::UnknownFormat`] for any other name.
    pub fn parse(name: &str) -> Result<Self, ApiError> {
        match name {
            "urc" => Ok(Self::Urc),
            "simai" => Ok(Self::Simai),
            "ma2" => Ok(Self::Ma2),
            "rpe" => Ok(Self::Rpe),
            "pec" => Ok(Self::Pec),
            "pgr" => Ok(Self::Pgr),
            "pbc" => Ok(Self::Pbc),
            "pez" => Ok(Self::Pez),
            "adx" => Ok(Self::Adx),
            other => Err(ApiError::UnknownFormat(other.to_owned())),
        }
    }

    fn adapter(self) -> Option<&'static dyn ChartFormat> {
        match self {
            Self::Urc | Self::Pez | Self::Adx => None,
            Self::Simai => Some(&Simai),
            Self::Ma2 => Some(&Ma2),
            Self::Rpe => Some(&Rpe),
            Self::Pec => Some(&Pec),
            Self::Pgr => Some(&Pgr),
            Self::Pbc => Some(&Pbc),
        }
    }
}

/// Reads a playfield name: `ring` or `lines`.
///
/// # Errors
///
/// Returns [`ApiError::UnknownTarget`] for any other name.
pub fn parse_target(name: &str) -> Result<Target, ApiError> {
    match name {
        "ring" => Ok(Target::Ring),
        "lines" => Ok(Target::Lines),
        other => Err(ApiError::UnknownTarget(other.to_owned())),
    }
}

/// Why a request failed.
#[derive(Debug, Error)]
pub enum ApiError {
    /// The format name is not `urc`, `simai`, `ma2`, `rpe`, `pec`, `pgr`, `pbc`, `pez` or `adx`.
    #[error("unknown format `{0}`; use urc, simai, ma2, rpe, pec, pgr, pbc, pez or adx")]
    UnknownFormat(String),
    /// The format is read but not written here.
    #[error("{0} packages are read only here; write the chart with `urg convert`, or export rpe or simai")]
    ReadOnly(&'static str),
    /// A level was asked for in something that is not an AstroDX package.
    #[error("a level can only be picked in an AstroDX package, not in {0}")]
    LevelOutsidePackage(&'static str),
    /// The playfield name is not `ring` or `lines`.
    #[error("unknown playfield `{0}`; use ring or lines")]
    UnknownTarget(String),
    /// The bytes look like no supported format.
    #[error("cannot tell the chart format; pass it explicitly")]
    UndetectedFormat,
    /// The conversion options are not valid JSON options.
    #[error("invalid conversion options: {0}")]
    Options(serde_json::Error),
    /// A Simai or RPE chart could not be read or written.
    #[error(transparent)]
    Format(#[from] FormatError),
    /// A URC document could not be read or written.
    #[error(transparent)]
    Package(#[from] PackageError),
    /// The conversion stopped.
    #[error(transparent)]
    Conversion(#[from] ConversionError),
    /// A result could not be turned into JSON.
    #[error("cannot write JSON: {0}")]
    Json(#[from] serde_json::Error),
}

/// Tells which format some bytes are in. A ZIP archive is a Phira package when it holds a Phira chart and no
/// `urc.json`, an AstroDX package when it holds `maidata.txt` and no `urc.json`, and URC otherwise. JSON with
/// `"format": "urc"` is URC, then Simai, MA2, RPE, official Phigros JSON, PEC and Phira's binary charts are tried in
/// turn.
pub fn detect(bytes: &[u8]) -> Option<Format> {
    let start = String::from_utf8_lossy(&bytes[..bytes.len().min(4096)]);
    let urc_json = start.trim_start().starts_with('{') && start.contains("\"format\"") && start.contains("\"urc\"");
    if bytes.starts_with(b"PK\x03\x04") {
        let names = ArchiveFiles::open(Cursor::new(bytes), UnpackLimits::default())
            .map(|files| files.names())
            .unwrap_or_default();
        Some(if names.iter().any(|name| name == package::DOCUMENT_FILE) {
            Format::Urc
        } else if urg_format_pez::is_package(&names) {
            Format::Pez
        } else if urg_format_adx::is_package(&names) {
            Format::Adx
        } else {
            Format::Urc
        })
    } else if urc_json {
        Some(Format::Urc)
    } else if Simai.detect(bytes) {
        Some(Format::Simai)
    } else if Ma2.detect(bytes) {
        Some(Format::Ma2)
    } else if Rpe.detect(bytes) {
        Some(Format::Rpe)
    } else if Pgr.detect(bytes) {
        Some(Format::Pgr)
    } else if Pec.detect(bytes) {
        Some(Format::Pec)
    } else if Pbc.detect(bytes) {
        Some(Format::Pbc)
    } else {
        None
    }
}

/// A chart read into memory, with the problems found while reading it.
#[derive(Debug, Clone)]
pub struct Chart {
    document: Document,
    source_map: SourceMap,
    format: Format,
    diagnostics: Vec<Diagnostic>,
    package: Option<Package>,
}

/// Where in a package the chart was read from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Package {
    /// The folder that holds the chart, such as `Song/`, or empty for the top level. Resource paths are relative
    /// to it.
    pub root: String,
    /// For an AstroDX package, every level folder in it, in the same form.
    pub levels: Vec<String>,
}

impl Chart {
    /// Reads a chart. Without `format`, the format is detected.
    ///
    /// Simai and RPE charts are read as far as possible: unreadable parts become [`Chart::diagnostics`] rather than
    /// errors.
    ///
    /// # Errors
    ///
    /// Returns an error when the format cannot be detected or the bytes cannot be read at all.
    pub fn read(bytes: &[u8], format: Option<Format>) -> Result<Self, ApiError> {
        Self::read_level(bytes, format, None)
    }

    /// Reads a chart like [`Chart::read`]. In an AstroDX package, `level` picks the level folder, such as `Song` or
    /// `Song/`, with an empty name for the top level; without it the first level is read.
    ///
    /// Packages are read without their resources: the document names them by paths relative to
    /// [`Package::root`], and the page reads those files from the archive itself.
    ///
    /// # Errors
    ///
    /// Returns the errors of [`Chart::read`], and [`ApiError::LevelOutsidePackage`] when `level` is given for any
    /// other format.
    pub fn read_level(bytes: &[u8], format: Option<Format>, level: Option<&str>) -> Result<Self, ApiError> {
        let format = format.or_else(|| detect(bytes)).ok_or(ApiError::UndetectedFormat)?;
        if level.is_some() && format != Format::Adx {
            return Err(ApiError::LevelOutsidePackage(format.name()));
        }
        if matches!(format, Format::Pez | Format::Adx) {
            let mut files = ArchiveFiles::open(Cursor::new(bytes), UnpackLimits::default())?;
            let names = files.names();
            let mut read = |name: &str| files.read(name).ok();
            let (output, root, levels) = if format == Format::Pez {
                let imported = urg_format_pez::import(&names, &mut read)?;
                (imported.output, imported.root, Vec::new())
            } else {
                let imported = urg_format_adx::import(&names, &mut read, level)?;
                (imported.output, imported.root, urg_format_adx::levels(&names))
            };
            return Ok(Self {
                document: output.document,
                source_map: output.source_map,
                format,
                diagnostics: output.diagnostics,
                package: Some(Package { root, levels }),
            });
        }
        match format.adapter() {
            None => {
                let parsed = if bytes.starts_with(b"PK\x03\x04") {
                    package::read_archive_with_diagnostics(Cursor::new(bytes), UnpackLimits::default())?
                } else {
                    package::parse_document_with_diagnostics(bytes)?
                };
                Ok(Self {
                    diagnostics: parsed.diagnostics,
                    ..Self::from_document(parsed.document)
                })
            }
            Some(adapter) => {
                let output = adapter.import(bytes)?;
                Ok(Self {
                    document: output.document,
                    source_map: output.source_map,
                    format,
                    diagnostics: output.diagnostics,
                    package: None,
                })
            }
        }
    }

    /// Wraps a URC document.
    pub fn from_document(document: Document) -> Self {
        Self {
            document,
            source_map: SourceMap::new(),
            format: Format::Urc,
            diagnostics: Vec::new(),
            package: None,
        }
    }

    /// For a chart read from a package, where in the package it was.
    pub fn package(&self) -> Option<&Package> {
        self.package.as_ref()
    }

    /// Returns the chart as a URC document.
    pub fn document(&self) -> &Document {
        &self.document
    }

    /// Returns the format the chart was read from. A converted chart is URC.
    pub fn format(&self) -> Format {
        self.format
    }

    /// Returns the problems found while reading, located in the source text where the format allows.
    pub fn diagnostics(&self) -> &[Diagnostic] {
        &self.diagnostics
    }

    /// Checks the document's structure and returns every problem, located in the source text where possible.
    pub fn validate(&self) -> Vec<Diagnostic> {
        let mut diagnostics = urg_urc::validate(&self.document);
        self.source_map.locate(&mut diagnostics);
        diagnostics
    }

    /// Lists what differs from this chart to `other`, ignoring object IDs, as [`urg_converter::diff::diff`] does.
    pub fn diff(&self, other: &Self) -> urg_converter::diff::Diff {
        urg_converter::diff::diff(&self.document, &other.document)
    }

    /// Converts every chart to `target`. The report points back into the source text where possible.
    ///
    /// # Errors
    ///
    /// Returns [`ApiError::Conversion`] when a strict conversion meets content it cannot carry over exactly.
    pub fn convert(&self, target: Target, options: &Options) -> Result<(Self, Report), ApiError> {
        let (document, mut report) = urg_converter::convert_with(&self.document, target, options)?;
        report.locate(&self.source_map);
        Ok((Self::from_document(document), report))
    }

    /// Writes the chart in `format`. Simai and RPE write the chart with the ID `chart`, or the first chart with
    /// the playfield they need; URC writes `urc.json` text.
    ///
    /// # Errors
    ///
    /// Returns an error when no chart can be written in the format, and [`ApiError::ReadOnly`] for packages.
    pub fn export(&self, format: Format, chart: Option<String>) -> Result<(Vec<u8>, Vec<Diagnostic>), ApiError> {
        if matches!(format, Format::Pez | Format::Adx) {
            return Err(ApiError::ReadOnly(format.name()));
        }
        match format.adapter() {
            None => Ok((package::document_to_json(&self.document)?, Vec::new())),
            Some(adapter) => {
                let output = adapter.export(&self.document, &ExportOptions { chart })?;
                Ok((output.bytes, output.diagnostics))
            }
        }
    }
}

/// Reads conversion options from JSON, such as `{"strategy": "strict", "flicks": "tap"}`. Missing fields keep
/// their defaults, and an empty string means the defaults.
///
/// # Errors
///
/// Returns [`ApiError::Options`] when the JSON is not valid options.
pub fn parse_options(json: &str) -> Result<Options, ApiError> {
    if json.trim().is_empty() {
        return Ok(Options::default());
    }
    serde_json::from_str(json).map_err(ApiError::Options)
}

#[cfg(test)]
mod tests;
