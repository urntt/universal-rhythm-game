//! Diagnostics that point at the place in a chart where something went wrong.

use std::fmt;

use serde::{Deserialize, Serialize};

/// How serious a [`Diagnostic`] is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum Severity {
    /// Extra information, such as a value that was normalized.
    Info,
    /// The input was read, but some content was skipped, approximated or guessed.
    Warning,
    /// The input could not be read as written.
    Error,
}

impl fmt::Display for Severity {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Info => "info",
            Self::Warning => "warning",
            Self::Error => "error",
        })
    }
}

/// A one-based line and column in a text file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct TextPosition {
    /// The line, starting at 1.
    pub line: u32,
    /// The column in characters, starting at 1.
    pub column: u32,
}

impl fmt::Display for TextPosition {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}:{}", self.line, self.column)
    }
}

/// Where a diagnostic applies.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum Location {
    /// A position in a text file, optionally inside a named section such as `inote_5`.
    Text {
        /// The section of the file, if the format has sections.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        section: Option<String>,
        /// The position.
        position: TextPosition,
    },
    /// A path inside a structured document, such as `judgeLineList[2].notes[14]` in a JSON chart.
    Path(String),
    /// An object in a URC document, identified by chart and object ID.
    Object {
        /// The chart ID.
        chart: String,
        /// The object ID inside the chart.
        object: u64,
    },
}

impl fmt::Display for Location {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Text {
                section: Some(section),
                position,
            } => write!(f, "{section} {position}"),
            Self::Text {
                section: None,
                position,
            } => write!(f, "{position}"),
            Self::Path(path) => f.write_str(path),
            Self::Object { chart, object } => write!(f, "chart {chart}, object #{object}"),
        }
    }
}

/// A message about a chart, with a stable machine-readable code.
///
/// Codes are dotted lowercase identifiers such as `simai.unknown_note`. Tools can match on them, and user interfaces
/// can use them to look up translated messages. The `message` field is an English fallback.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct Diagnostic {
    /// How serious the problem is.
    pub severity: Severity,
    /// A stable identifier for the kind of problem.
    pub code: String,
    /// A human-readable English description.
    pub message: String,
    /// Where the problem is, if known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub location: Option<Location>,
}

impl Diagnostic {
    /// Creates a diagnostic without a location.
    pub fn new(severity: Severity, code: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            severity,
            code: code.into(),
            message: message.into(),
            location: None,
        }
    }

    /// Creates an error.
    pub fn error(code: impl Into<String>, message: impl Into<String>) -> Self {
        Self::new(Severity::Error, code, message)
    }

    /// Creates a warning.
    pub fn warning(code: impl Into<String>, message: impl Into<String>) -> Self {
        Self::new(Severity::Warning, code, message)
    }

    /// Creates an informational message.
    pub fn info(code: impl Into<String>, message: impl Into<String>) -> Self {
        Self::new(Severity::Info, code, message)
    }

    /// Attaches a location.
    #[must_use]
    pub fn at(mut self, location: Location) -> Self {
        self.location = Some(location);
        self
    }
}

impl fmt::Display for Diagnostic {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.location {
            Some(location) => write!(f, "{} [{}] {}: {}", self.severity, self.code, location, self.message),
            None => write!(f, "{} [{}] {}", self.severity, self.code, self.message),
        }
    }
}

/// Returns `true` when any diagnostic is an error.
pub fn has_errors(diagnostics: &[Diagnostic]) -> bool {
    diagnostics
        .iter()
        .any(|diagnostic| diagnostic.severity == Severity::Error)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn display_includes_code_and_location() {
        let diagnostic = Diagnostic::warning("simai.unknown_note", "cannot read `9x`").at(Location::Text {
            section: Some("inote_5".into()),
            position: TextPosition { line: 3, column: 7 },
        });
        assert_eq!(
            diagnostic.to_string(),
            "warning [simai.unknown_note] inote_5 3:7: cannot read `9x`"
        );
        assert!(!has_errors(&[diagnostic]));
    }

    #[test]
    fn locations_without_a_section_or_in_an_object_read_plainly() {
        let text = Location::Text {
            section: None,
            position: TextPosition { line: 1, column: 2 },
        };
        assert_eq!(text.to_string(), "1:2");
        assert_eq!(Location::Path("lines[0]".into()).to_string(), "lines[0]");
    }
}
