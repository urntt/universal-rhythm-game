//! Comparing song times across imports, playfields and exported charts.

use urg_urc::{Chart, PlayfieldKind};

use crate::notes::visit_spans;

/// Note times in song seconds on one playfield. Fake notes and unparsed text do not take part in timing comparisons.
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize)]
pub struct TimingSummary {
    /// Number of judged notes with a known time.
    pub judged: usize,
    /// Number of fake notes on judgment lines.
    pub fake: usize,
    /// Number of unparsed ring notes.
    pub raw: usize,
    /// Song time of beat zero.
    pub offset_seconds: f64,
    /// Earliest attack, including negative song times.
    pub first_start_seconds: Option<f64>,
    /// Latest release or slide end. A tap ends at its start.
    pub last_end_seconds: Option<f64>,
}

/// The largest absolute difference in one of the two chronological lists. Ties pick the earliest rank.
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize)]
pub struct TimingShift {
    /// One-based position in the ordered list of starts or ends. This is not a note identifier.
    pub rank: usize,
    /// Song time at this rank before encoding.
    pub before_seconds: f64,
    /// Song time at this rank after reading the exported file.
    pub after_seconds: f64,
    /// Signed change, positive for a later time in the exported file.
    pub delta_seconds: f64,
}

impl TimingShift {
    /// Formats the signed shift in milliseconds, without a unit. A positive value means a later time in the
    /// exported file. Very small shifts use scientific notation so only an exact match is displayed as zero.
    #[must_use]
    pub fn signed_milliseconds(self) -> String {
        let ms = self.delta_seconds * 1000.0;
        if ms == 0.0 {
            return "0".to_owned();
        }
        if ms.abs() < 0.000001 {
            return format!("{ms:+.3e}");
        }
        format!("{ms:+.9}")
            .trim_end_matches('0')
            .trim_end_matches('.')
            .to_owned()
    }
}

/// Two playfields' note timing, ordered by start and end independently. A chord can be written in any order.
/// If there are no judged notes or the counts differ, there is no rank comparison.
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize)]
pub struct TimingComparison {
    /// The playfield before encoding.
    pub before: TimingSummary,
    /// The playfield read from the encoded file.
    pub after: TimingSummary,
    /// Largest absolute shift in the ordered starts.
    pub starts: Option<TimingShift>,
    /// Largest absolute shift in the ordered ends.
    pub ends: Option<TimingShift>,
}

/// The ordered attacks and releases of a single playfield, reusable across multiple exports.
#[derive(Debug, Clone, PartialEq)]
pub struct TimingProfile {
    summary: TimingSummary,
    starts: Vec<f64>,
    ends: Vec<f64>,
}

impl TimingProfile {
    /// Returns `None` for a missing playfield. A present but empty field has an empty profile.
    pub fn new(chart: &Chart, field: PlayfieldKind) -> Option<Self> {
        if !chart.has_playfield(field) {
            return None;
        }
        let mut starts = Vec::new();
        let mut ends = Vec::new();
        let mut fake = 0;
        // Only the two sorted lists are needed here. Avoid building the interval index and its prefix maxima.
        let raw = visit_spans(chart, Some(field), |note| {
            if note.is_judged {
                starts.push(note.start);
                ends.push(note.end);
            } else {
                fake += 1;
            }
        });
        starts.sort_unstable_by(f64::total_cmp);
        ends.sort_unstable_by(f64::total_cmp);
        let summary = TimingSummary {
            judged: starts.len(),
            fake,
            raw,
            offset_seconds: chart.timing.offset.to_f64(),
            first_start_seconds: starts.first().copied(),
            last_end_seconds: ends.last().copied(),
        };
        Some(Self { summary, starts, ends })
    }

    /// Counts, beat-zero offset and the bounds of the judged notes.
    pub fn summary(&self) -> TimingSummary {
        self.summary
    }

    /// Compares starts and ends by independent chronological ranks. Positions and identities are ignored.
    pub fn compare(&self, after: &Self) -> TimingComparison {
        TimingComparison {
            before: self.summary,
            after: after.summary,
            starts: largest_shift(&self.starts, &after.starts),
            ends: largest_shift(&self.ends, &after.ends),
        }
    }
}

fn largest_shift(before: &[f64], after: &[f64]) -> Option<TimingShift> {
    if before.len() != after.len() {
        return None;
    }
    let mut largest: Option<TimingShift> = None;
    for (index, (&a, &b)) in before.iter().zip(after).enumerate() {
        let delta = b - a;
        if largest.is_none_or(|previous| delta.abs() > previous.delta_seconds.abs()) {
            largest = Some(TimingShift {
                rank: index + 1,
                before_seconds: a,
                after_seconds: b,
                delta_seconds: delta,
            });
        }
    }
    largest
}
