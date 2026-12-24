//! A conversion report for saving or sharing, including format diagnostics.

use std::collections::BTreeMap;

use serde::{Serialize, Serializer};
use urg_core::{Diagnostic, Location};
use urg_logging::Redactor;

use crate::{ChangeKind, Report, ReportEntry, Summary};

/// Counts of changes with one diagnostic code. A single note may have several changes.
#[derive(Debug, Default, PartialEq, Eq, Serialize)]
pub struct ChangeCounts {
    /// Approximations of gameplay content.
    pub approximated: usize,
    /// Dropped gameplay content.
    pub lost: usize,
    /// Changes to appearance alone.
    pub cosmetic: usize,
}

/// Groups changes by stable code and fidelity in deterministic order, without retaining a second copy of entries.
pub fn changes_by_code(entries: &[ReportEntry]) -> BTreeMap<&str, ChangeCounts> {
    let mut counts = BTreeMap::<&str, ChangeCounts>::new();
    for entry in entries {
        let group = counts.entry(&entry.diagnostic.code).or_default();
        match entry.kind {
            ChangeKind::Approximated => group.approximated += 1,
            ChangeKind::Lost => group.lost += 1,
            ChangeKind::Cosmetic => group.cosmetic += 1,
        }
    }
    counts
}

// Derive counts at the output boundary. Public entries can change after conversion and merging, and
// retaining a second set of mutable totals would let a file disagree with its own per-object changes.
#[derive(Serialize)]
struct Printable<'a> {
    entries: &'a [ReportEntry],
    summary: Summary,
    by_code: BTreeMap<&'a str, ChangeCounts>,
    #[serde(skip_serializing_if = "Option::is_none")]
    diagnostics: Option<&'a [Diagnostic]>,
}

impl Serialize for Report {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        Printable {
            entries: &self.entries,
            summary: self.summary,
            by_code: changes_by_code(&self.entries),
            diagnostics: None,
        }
        .serialize(serializer)
    }
}

/// A copy of the printable parts of a [`Report`] and the diagnostics of the surrounding operation.
/// The conversion counts describe playfield mappings only. A format writer may still report differences
/// when the playfield is unchanged. The per-note scoring tables are not copied.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileReport {
    /// Changes to the playfield and their source locations.
    pub entries: Vec<ReportEntry>,
    /// Counts of playfield changes, excluding file diagnostics.
    pub summary: Summary,
    /// Additional diagnostics, in the order the caller supplied them.
    pub diagnostics: Vec<Diagnostic>,
}

impl Serialize for FileReport {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        Printable {
            entries: &self.entries,
            summary: self.summary,
            by_code: changes_by_code(&self.entries),
            diagnostics: Some(&self.diagnostics),
        }
        .serialize(serializer)
    }
}

impl FileReport {
    /// Prepares both JSON and HTML output, redacting home directory names, email addresses and common
    /// secret values in the printable text. Callers should still let users review a report before sharing.
    #[must_use]
    pub fn new(report: &Report, diagnostics: &[Diagnostic]) -> Self {
        let mut file = Self {
            entries: report.entries.clone(),
            summary: report.summary,
            diagnostics: diagnostics.to_vec(),
        };
        let redactor = Redactor::new();
        let changes = file.entries.iter_mut().map(|entry| &mut entry.diagnostic);
        for diagnostic in changes.chain(&mut file.diagnostics) {
            diagnostic.message = redactor.redact(&diagnostic.message);
            if let Some(location) = &mut diagnostic.location {
                match location {
                    Location::Text { section: None, .. } => {}
                    Location::Text {
                        section: Some(text), ..
                    }
                    | Location::Path(text)
                    | Location::Object { chart: text, .. } => *text = redactor.redact(text),
                }
            }
        }
        file
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn redaction_covers_diagnostic_locations_without_changing_the_live_report() {
        let mut report = Report::default();
        report.entries.push(ReportEntry::new(
            ChangeKind::Lost,
            "convert.example",
            "ask author@example.org",
            Location::Object {
                chart: "/home/private/Song".into(),
                object: 9,
            },
        ));
        let diagnostics = [
            Diagnostic::warning("format.example", "token=private").at(Location::Path(r"C:\Users\private\song".into())),
            Diagnostic::info("format.section", "read").at(Location::Text {
                section: Some("author@example.org".into()),
                position: urg_core::TextPosition { line: 4, column: 7 },
            }),
        ];
        let file = FileReport::new(&report, &diagnostics);
        let json = serde_json::to_string(&file).expect("report JSON");
        assert!(!json.contains("private"), "{json}");
        assert!(!json.contains("author@example.org"), "{json}");
        assert!(json.contains("<user>") && json.contains("<email>") && json.contains("<redacted>"));
        assert_eq!(report.entries[0].diagnostic.message, "ask author@example.org");
        assert_eq!(file.summary, report.summary);
    }
}
