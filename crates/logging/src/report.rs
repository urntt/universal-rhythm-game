//! Crash and diagnostic reports, as VISION's error recovery and diagnostic reports describe them.
//!
//! A [`Report`] holds the run environment, the crash stack if there is one, the player's description and steps, and
//! the recent log entries. The host saves it locally; [`Report::redacted`] hides what the [`Redactor`] hides,
//! [`Report::without`] drops the parts the player removed in the preview, and [`Report::to_text`] gives the plain
//! text to export. Nothing here uploads: [`Upload`] only records what the host did when the player chose to upload.
//!
//! ```
//! use urg_logging::report::{Kind, Part, Report};
//! use urg_logging::Redactor;
//!
//! let mut report = Report::new("r1", Kind::Crash, 0, "0.1.0");
//! report.environment.insert("os".into(), "Linux".into());
//! report.environment.insert("home".into(), "/home/shiro".into());
//! report.stack = Some("panicked at /home/shiro/src/main.rs:3".into());
//! let report = report.redacted(&Redactor::new()).without(&[Part::Environment("home".into())]);
//! assert_eq!(report.stack.as_deref(), Some("panicked at /home/<user>/src/main.rs:3"));
//! assert!(!report.environment.contains_key("home"));
//! ```

use std::collections::BTreeMap;
use std::fmt::Write as _;

use serde::{Deserialize, Serialize};

use crate::{Entry, Filter, Redactor};

/// The most log entries a report keeps, the newest ones.
pub const MAX_LOG_ENTRIES: usize = 500;

/// What made the report.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    /// The app could not go on running.
    Crash,
    /// The player made it, for example to report a problem.
    Diagnostic,
}

/// Whether the report was uploaded.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "state")]
pub enum Upload {
    /// Only saved locally.
    #[default]
    NotUploaded,
    /// Uploaded when the player chose to.
    Uploaded {
        /// When, in milliseconds since the Unix epoch.
        at: i64,
        /// The server's name for it, to quote when following it up.
        id: String,
    },
    /// The upload the player chose did not go through.
    Failed {
        /// When, in milliseconds since the Unix epoch.
        at: i64,
        /// What went wrong, to show the player.
        error: String,
    },
}

/// A part of a report the player can remove before exporting or uploading it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Part {
    /// One environment entry, by its key.
    Environment(String),
    /// The crash stack.
    Stack,
    /// The player's description.
    Description,
    /// The steps to reproduce.
    Steps,
    /// One log entry, by its index in [`Report::log`].
    LogEntry(usize),
    /// Every log entry.
    Log,
}

/// A crash or diagnostic report.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Report {
    /// The host's name for it, such as its file name.
    pub id: String,
    /// What made it.
    pub kind: Kind,
    /// When it was made, in milliseconds since the Unix epoch.
    pub created_at: i64,
    /// The app version.
    pub version: String,
    /// The run environment, such as the system, device, renderer and audio back end.
    #[serde(default)]
    pub environment: BTreeMap<String, String>,
    /// The crash stack, when there is one.
    #[serde(default)]
    pub stack: Option<String>,
    /// What the player says happened.
    #[serde(default)]
    pub description: String,
    /// How to make it happen again.
    #[serde(default)]
    pub steps: String,
    /// The recent log entries, oldest first.
    #[serde(default)]
    pub log: Vec<Entry>,
    /// Whether it was uploaded.
    #[serde(default)]
    pub upload: Upload,
}

impl Report {
    /// An empty report.
    pub fn new(id: &str, kind: Kind, created_at: i64, version: &str) -> Self {
        Report {
            id: id.to_owned(),
            kind,
            created_at,
            version: version.to_owned(),
            environment: BTreeMap::new(),
            stack: None,
            description: String::new(),
            steps: String::new(),
            log: Vec::new(),
            upload: Upload::NotUploaded,
        }
    }

    /// Attaches the newest entries of `entries` that `filter` matches, at most [`MAX_LOG_ENTRIES`], oldest first.
    pub fn attach_log(&mut self, entries: &[Entry], filter: &Filter) {
        let mut matching: Vec<Entry> = entries.iter().filter(|entry| filter.matches(entry)).cloned().collect();
        matching.sort_by_key(|entry| entry.at);
        let skip = matching.len().saturating_sub(MAX_LOG_ENTRIES);
        self.log = matching.split_off(skip);
    }

    /// The report with every text the player or the app wrote passed through `redactor`. The id, kind, times and
    /// version are kept, since they hold nothing of the player's.
    #[must_use]
    pub fn redacted(&self, redactor: &Redactor) -> Self {
        let mut report = self.clone();
        for value in report.environment.values_mut() {
            *value = redactor.redact(value);
        }
        report.stack = report.stack.map(|stack| redactor.redact(&stack));
        report.description = redactor.redact(&report.description);
        report.steps = redactor.redact(&report.steps);
        for entry in &mut report.log {
            entry.module = redactor.redact(&entry.module);
            entry.message = redactor.redact(&entry.message);
        }
        report
    }

    /// The report without `parts`. Parts it does not have are ignored, and log entries are counted by their index
    /// in this report, before any is removed.
    #[must_use]
    pub fn without(&self, parts: &[Part]) -> Self {
        let mut report = self.clone();
        let mut dropped_entries = Vec::new();
        for part in parts {
            match part {
                Part::Environment(key) => {
                    report.environment.remove(key);
                }
                Part::Stack => report.stack = None,
                Part::Description => report.description.clear(),
                Part::Steps => report.steps.clear(),
                Part::LogEntry(index) => dropped_entries.push(*index),
                Part::Log => dropped_entries.extend(0..self.log.len()),
            }
        }
        report.log = self
            .log
            .iter()
            .enumerate()
            .filter(|(index, _)| !dropped_entries.contains(index))
            .map(|(_, entry)| entry.clone())
            .collect();
        report
    }

    /// The report as plain text, for exporting or copying. Times are in milliseconds since the Unix epoch, since the
    /// host knows the player's time zone and this crate does not.
    pub fn to_text(&self) -> String {
        let mut text = String::new();
        let kind = match self.kind {
            Kind::Crash => "crash",
            Kind::Diagnostic => "diagnostic",
        };
        // Writing to a String cannot fail, so the results are ignored.
        let _ = writeln!(text, "URG {kind} report {}", self.id);
        let _ = writeln!(text, "version: {}", self.version);
        let _ = writeln!(text, "created: {}", self.created_at);
        if !self.environment.is_empty() {
            let _ = writeln!(text, "\n[environment]");
            for (key, value) in &self.environment {
                let _ = writeln!(text, "{key}: {value}");
            }
        }
        for (heading, body) in [("description", &self.description), ("steps", &self.steps)] {
            if !body.is_empty() {
                let _ = writeln!(text, "\n[{heading}]\n{body}");
            }
        }
        if let Some(stack) = &self.stack {
            let _ = writeln!(text, "\n[stack]\n{stack}");
        }
        if !self.log.is_empty() {
            let _ = writeln!(text, "\n[log]");
            for entry in &self.log {
                let _ = writeln!(
                    text,
                    "{} {:?} {}: {}",
                    entry.at, entry.level, entry.module, entry.message
                );
            }
        }
        text
    }
}
