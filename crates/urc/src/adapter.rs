//! The interface every chart format adapter implements.

use std::borrow::Cow;
use std::collections::BTreeMap;

use thiserror::Error;
use urg_core::{Diagnostic, Location};

use crate::document::Document;

/// Where each imported object came from in the source file.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SourceMap {
    entries: BTreeMap<(String, u64), Location>,
}

impl SourceMap {
    /// Creates an empty map.
    pub fn new() -> Self {
        Self::default()
    }

    /// Records where an object came from.
    pub fn insert(&mut self, chart: impl Into<String>, object: u64, location: Location) {
        self.entries.insert((chart.into(), object), location);
    }

    /// Returns where an object came from.
    pub fn get(&self, chart: &str, object: u64) -> Option<&Location> {
        self.entries.get(&(chart.to_owned(), object))
    }

    /// Returns the number of recorded objects.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Returns `true` when nothing is recorded.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Replaces object locations in diagnostics with source locations where they are known.
    pub fn locate(&self, diagnostics: &mut [Diagnostic]) {
        for diagnostic in diagnostics {
            if let Some(Location::Object { chart, object }) = &diagnostic.location
                && let Some(source) = self.get(chart, *object)
            {
                diagnostic.location = Some(source.clone());
            }
        }
    }
}

/// The result of reading a chart file.
#[derive(Debug, Clone)]
pub struct ImportOutput {
    /// The document.
    pub document: Document,
    /// Problems found while reading. Warnings mean the document was read but something was skipped or guessed.
    pub diagnostics: Vec<Diagnostic>,
    /// Where each object came from.
    pub source_map: SourceMap,
}

/// Choices for writing a chart file.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ExportOptions {
    /// The ID of the chart to write. Without an ID, multi-chart formats write all eligible charts and
    /// single-chart formats write the first eligible chart.
    pub chart: Option<String>,
}

impl ExportOptions {
    /// Selects the charts for URC JSON and archive writers. A filtered export keeps shared resources,
    /// extensions and unknown fields. Unlike extracting a chart for a new project, it is a round trip.
    ///
    /// # Errors
    ///
    /// Returns [`FormatError::UnknownChart`] if the requested ID is missing.
    pub fn urc_document<'a>(&self, document: &'a Document) -> Result<Cow<'a, Document>, FormatError> {
        let Some(id) = &self.chart else {
            return Ok(Cow::Borrowed(document));
        };
        let chart = document
            .chart(id)
            .ok_or_else(|| FormatError::UnknownChart(id.clone()))?;
        Ok(Cow::Owned(Document {
            format: (),
            version: document.version,
            metadata: document.metadata.clone(),
            resources: document.resources.clone(),
            charts: vec![chart.clone()],
            extensions: document.extensions.clone(),
            unknown_fields: document.unknown_fields.clone(),
        }))
    }
}

/// The result of writing a chart file.
#[derive(Debug, Clone)]
pub struct ExportOutput {
    /// The file contents.
    pub bytes: Vec<u8>,
    /// Problems found while writing, such as content the format cannot hold.
    pub diagnostics: Vec<Diagnostic>,
}

/// Errors that stop a format adapter.
#[derive(Debug, Error)]
pub enum FormatError {
    /// The input is not in this format at all, or is damaged beyond reading.
    #[error("cannot read the file: {message}")]
    Unreadable {
        /// What went wrong.
        message: String,
        /// Where, if known.
        location: Option<Location>,
    },
    /// The document has nothing this format can write.
    #[error("nothing to export: {0}")]
    NothingToExport(String),
    /// The requested chart does not exist.
    #[error("no chart with ID `{0}`")]
    UnknownChart(String),
    /// The exact arithmetic of a conversion overflowed.
    #[error("number too large: {0}")]
    Overflow(String),
}

impl From<crate::IdExhausted> for FormatError {
    fn from(error: crate::IdExhausted) -> Self {
        Self::Overflow(error.to_string())
    }
}

impl FormatError {
    /// Turns the error into a diagnostic for reports.
    pub fn to_diagnostic(&self) -> Diagnostic {
        let code = match self {
            Self::Unreadable { .. } => "format.unreadable",
            Self::NothingToExport(_) => "format.nothing_to_export",
            Self::UnknownChart(_) => "format.unknown_chart",
            Self::Overflow(_) => "format.overflow",
        };
        let diagnostic = Diagnostic::error(code, self.to_string());
        match self {
            Self::Unreadable {
                location: Some(location),
                ..
            } => diagnostic.at(location.clone()),
            _ => diagnostic,
        }
    }
}

/// A chart format that can be read into URC and written back.
pub trait ChartFormat {
    /// A short lowercase ID, such as `simai`.
    fn id(&self) -> &'static str;

    /// A human-readable name.
    fn name(&self) -> &'static str;

    /// File name extensions, without the dot, that usually hold this format.
    fn file_extensions(&self) -> &'static [&'static str];

    /// Returns `true` when `bytes` look like this format. This is a quick check, not a full parse.
    fn detect(&self, bytes: &[u8]) -> bool;

    /// Reads a file.
    ///
    /// # Errors
    ///
    /// Returns an error when the file cannot be read at all. Problems in parts of the file are diagnostics instead.
    fn import(&self, bytes: &[u8]) -> Result<ImportOutput, FormatError>;

    /// Writes a file.
    ///
    /// # Errors
    ///
    /// Returns an error when there is nothing to write. Content the format cannot hold is reported as diagnostics.
    fn export(&self, document: &Document, options: &ExportOptions) -> Result<ExportOutput, FormatError>;
}

#[cfg(test)]
mod tests {
    use urg_core::{Diagnostic, Location};

    use super::{FormatError, SourceMap};

    #[test]
    fn a_source_map_counts_what_it_records_and_relocates_diagnostics() {
        let mut map = SourceMap::new();
        assert!(map.is_empty());
        map.insert("master", 3, Location::Path("notes[0]".into()));
        assert_eq!((map.len(), map.is_empty()), (1, false));
        let object = |object| Location::Object {
            chart: "master".into(),
            object,
        };
        let mut diagnostics = [
            Diagnostic::warning("test.found", "found").at(object(3)),
            Diagnostic::warning("test.unknown", "not recorded").at(object(4)),
        ];
        map.locate(&mut diagnostics);
        assert_eq!(diagnostics[0].location, Some(Location::Path("notes[0]".into())));
        assert_eq!(diagnostics[1].location, Some(object(4)));
    }

    #[test]
    fn a_number_too_large_reads_as_an_overflow() {
        let diagnostic = FormatError::Overflow("beat 1e40".into()).to_diagnostic();
        assert_eq!(diagnostic.code, "format.overflow");
        assert_eq!(diagnostic.message, "number too large: beat 1e40");
    }
}
