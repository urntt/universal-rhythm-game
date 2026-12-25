//! Local player diagnostics. Storage, file dialogs and the clipboard belong to the host.
//!
//! Only fixed events cross the log boundary. The viewer and report generator work on a
//! point-in-time copy, so the user can export exactly what they reviewed.

mod crash;
mod events;
mod reports;
#[cfg(test)]
mod tests;

use std::collections::BTreeSet;
use std::fmt::Write;

pub use crash::{CRASH_BYTES, CRASH_PAGE, Cause, Crash, Frame, MAX_FRAMES, WEB_SOURCES};
pub use events::{Event, Record};
pub use reports::{Draft, Environment, MAX_TEXT, Renderer, diagnostic};
use serde::{Deserialize, Serialize};
use time::OffsetDateTime;
use urg_logging::retention::{CRASH_DAYS, DAY, LOG_DAYS, LOG_MB};
pub use urg_logging::{Filter, Level};

/// Choices in the recorder. A disabled recorder has no threshold.
pub const LEVELS: [Option<Level>; 6] = [
    None,
    Some(Level::Error),
    Some(Level::Warn),
    Some(Level::Info),
    Some(Level::Debug),
    Some(Level::Trace),
];
/// Retention choices for run logs and crash reports.
pub const DAYS: [u16; 7] = [1, 3, 7, 14, 30, 90, 365];
/// Run log capacity choices in decimal MB.
pub const CAPACITIES: [u16; 6] = [1, 5, 10, 25, 50, 100];
/// Conservatively charge each event a fixed slot, larger than its largest serialized representation.
/// This bounds log payload, independently of database indexes, free pages and transaction journals.
pub const RECORD_BYTES: usize = 128;
/// The largest viewer input under any policy. Limit untrusted storage reads before decoding.
pub const MAX_RECORDS: usize = CAPACITIES[CAPACITIES.len() - 1] as usize * 1_000_000 / RECORD_BYTES;
/// Latest UTC millisecond accepted by either host for newly captured diagnostics.
pub const END_OF_YEAR_9999: i64 = 253_402_300_799_999;

/// Local privacy and retention settings. Do not include these in portable song backups.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct Policy {
    /// Maximum detail to record, or no run log.
    pub level: Option<Level>,
    /// Keep run logs for this many days.
    pub days: u16,
    /// Maximum recorded log volume, in decimal MB.
    pub capacity: u16,
    /// Keep local crash reports for this many days.
    pub crash_days: u16,
}

impl Default for Policy {
    fn default() -> Self {
        Self {
            level: Some(urg_logging::default_level(!cfg!(debug_assertions))),
            days: LOG_DAYS,
            capacity: LOG_MB,
            crash_days: CRASH_DAYS,
        }
    }
}

impl Policy {
    /// Whether every choice is available in both hosts.
    pub fn valid(self) -> bool {
        DAYS.contains(&self.days) && DAYS.contains(&self.crash_days) && CAPACITIES.contains(&self.capacity)
    }

    /// Whether to record the event. Never reinterpret the recorder level as a display filter.
    pub fn includes(self, event: Event) -> bool {
        self.level.is_some_and(|level| level.includes(event.description().0))
    }

    /// Maximum number of stored events.
    pub fn limit(self) -> usize {
        (usize::from(self.capacity).saturating_mul(1_000_000) / RECORD_BYTES).min(MAX_RECORDS)
    }

    /// Earliest retained log time, inclusive.
    pub fn since(self, now: i64) -> i64 {
        now.saturating_sub(i64::from(self.days) * DAY)
    }

    /// Earliest retained crash report time, inclusive.
    pub fn crashes_since(self, now: i64) -> i64 {
        now.saturating_sub(i64::from(self.crash_days) * DAY)
    }
}

/// Unique module names for the filter picker.
pub fn modules() -> Vec<&'static str> {
    Event::ALL
        .iter()
        .map(|event| event.description().1)
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect()
}

/// Match log text, modules and severity once per event type. Time bounds apply to each individual
/// record. A stable chronological order preserves the input order of simultaneous events.
pub fn select(records: &[Record], filter: &Filter) -> Vec<Record> {
    let fields = Filter {
        from: None,
        to: None,
        ..filter.clone()
    };
    let allowed = Event::ALL
        .iter()
        .map(|&event| fields.matches(&Record { event, at: 0 }.entry()))
        .collect::<Vec<_>>();
    let mut result: Vec<_> = records
        .iter()
        .copied()
        .filter(|record| {
            allowed[record.event as usize]
                && filter.from.is_none_or(|from| record.at >= from)
                && filter.to.is_none_or(|to| record.at < to)
        })
        .collect();
    result.sort_by_key(|record| record.at);
    result
}

/// UTC in ISO 8601 with milliseconds. Unknown dates stay explicit instead of wrapping.
pub fn timestamp(at: i64) -> String {
    let Ok(date) = OffsetDateTime::from_unix_timestamp_nanos(i128::from(at) * 1_000_000) else {
        return format!("{at} ms");
    };
    format!(
        "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}.{:03}Z",
        date.year(),
        u8::from(date.month()),
        date.day(),
        date.hour(),
        date.minute(),
        date.second(),
        date.millisecond()
    )
}

/// Copy or export the supplied entries as UTF-8. Unlike an attached report, a log export is not truncated.
pub fn log_text(records: &[Record]) -> String {
    let mut output = String::new();
    for record in records {
        let (level, module, message) = record.event.description();
        let _ = writeln!(output, "{} {level:?} {module}: {message}", timestamp(record.at));
    }
    output
}
