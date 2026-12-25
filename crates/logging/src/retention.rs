//! How long run logs and crash reports are kept, from VISION's data retention policy: logs for at most 14 days
//! and 100 MB in all, crash reports for 90 days. Benchmark reports are left for the player to clear.
//!
//! The host lists its files and deletes what [`plan`] returns.
//!
//! ```
//! use urg_logging::retention::{File, Kind, Retention, plan};
//!
//! const DAY: i64 = 24 * 60 * 60 * 1000;
//! let files = [
//!     File { name: "old.log".into(), kind: Kind::Log, created_at: 0, bytes: 10 },
//!     File { name: "new.log".into(), kind: Kind::Log, created_at: 20 * DAY, bytes: 10 },
//! ];
//! assert_eq!(plan(&files, 20 * DAY, &Retention::default()), ["old.log"]);
//! ```

use serde::{Deserialize, Serialize};

/// Milliseconds per retention day. Retention is independent of calendar time zones.
pub const DAY: i64 = 24 * 60 * 60 * 1000;
/// Default maximum age of run logs, in days.
pub const LOG_DAYS: u16 = 14;
/// Default capacity of the run log, in decimal megabytes.
pub const LOG_MB: u16 = 100;
/// Default maximum age of a local crash report, in days.
pub const CRASH_DAYS: u16 = 90;

/// What a file holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    /// A run log.
    Log,
    /// A crash report.
    CrashReport,
    /// A benchmark report, which only the player deletes.
    Benchmark,
}

/// A file the host keeps.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct File {
    /// The host's name for it, returned by [`plan`].
    pub name: String,
    /// What it holds.
    pub kind: Kind,
    /// When it was written, in milliseconds since the Unix epoch.
    pub created_at: i64,
    /// Its size.
    pub bytes: u64,
}

/// How long files are kept. `None` keeps them however old or large.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Retention {
    /// How long run logs are kept, in milliseconds.
    pub log_age: Option<i64>,
    /// The most bytes all run logs may take; the oldest go first.
    pub log_bytes: Option<u64>,
    /// How long crash reports are kept, in milliseconds.
    pub crash_report_age: Option<i64>,
}

impl Default for Retention {
    fn default() -> Self {
        Self {
            log_age: Some(i64::from(LOG_DAYS) * DAY),
            log_bytes: Some(u64::from(LOG_MB) * 1_000_000),
            crash_report_age: Some(i64::from(CRASH_DAYS) * DAY),
        }
    }
}

/// The names of the files to delete at `now`, oldest first: logs and crash reports past their age, then the
/// oldest logs until the rest fit in [`Retention::log_bytes`]. A file dated after `now`, as when the clock was put
/// back, counts as new. The log being written now is the newest and is never deleted for its size.
pub fn plan(files: &[File], now: i64, retention: &Retention) -> Vec<String> {
    let mut sorted: Vec<&File> = files.iter().collect();
    sorted.sort_by(|a, b| a.created_at.cmp(&b.created_at).then_with(|| a.name.cmp(&b.name)));
    let is_too_old = |file: &File, age: Option<i64>| age.is_some_and(|age| now.saturating_sub(file.created_at) > age);
    let mut deleted: Vec<&File> = sorted
        .iter()
        .copied()
        .filter(|file| match file.kind {
            Kind::Log => is_too_old(file, retention.log_age),
            Kind::CrashReport => is_too_old(file, retention.crash_report_age),
            Kind::Benchmark => false,
        })
        .collect();
    if let Some(limit) = retention.log_bytes {
        let logs: Vec<&File> = sorted
            .iter()
            .copied()
            .filter(|file| file.kind == Kind::Log && !deleted.iter().any(|old| std::ptr::eq(*old, *file)))
            .collect();
        let mut total: u64 = logs.iter().map(|file| file.bytes).sum();
        for file in logs.iter().take(logs.len().saturating_sub(1)) {
            if total <= limit {
                break;
            }
            total -= file.bytes;
            deleted.push(file);
        }
    }
    deleted.sort_by(|a, b| a.created_at.cmp(&b.created_at).then_with(|| a.name.cmp(&b.name)));
    deleted.into_iter().map(|file| file.name.clone()).collect()
}
