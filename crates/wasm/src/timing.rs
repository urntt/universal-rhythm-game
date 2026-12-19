//! Timing comparisons between a playfield and a separate reading of its encoded chart.

use urg_converter::Target;
use urg_playback::{NoteIndex, Place};
use urg_urc::ring::RingNoteKind;

use crate::{ApiError, Chart};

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

struct Times {
    summary: TimingSummary,
    starts: Vec<f64>,
    ends: Vec<f64>,
}

impl Times {
    fn of(chart: &urg_urc::Chart, field: Target) -> Result<Self, ApiError> {
        let raw = match field {
            Target::Ring => chart
                .ring
                .as_ref()
                .ok_or_else(|| ApiError::NoRing(chart.id.clone()))?
                .notes
                .iter()
                .filter(|note| matches!(note.kind, RingNoteKind::Raw { .. }))
                .count(),
            Target::Lines if chart.lines.is_none() => return Err(ApiError::NoLines(chart.id.clone())),
            Target::Lines => 0,
        };
        let mut starts = Vec::new();
        let mut ends = Vec::new();
        let mut fake = 0;
        // Cross-playfield conversion deliberately keeps both fields in URC. Never count the retained source twice.
        for note in NoteIndex::new(chart).spans() {
            if (note.place == Place::Ring) != (field == Target::Ring) {
                continue;
            }
            if !note.is_judged {
                fake += 1;
                continue;
            }
            starts.push(note.start);
            ends.push(note.end);
        }
        // The index already orders starts. Holds and slides can finish in a different order.
        ends.sort_unstable_by(f64::total_cmp);
        let summary = TimingSummary {
            judged: starts.len(),
            fake,
            raw,
            offset_seconds: chart.timing.offset.to_f64(),
            first_start_seconds: starts.first().copied(),
            last_end_seconds: ends.last().copied(),
        };
        Ok(Self { summary, starts, ends })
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

impl Chart {
    /// Compares the ordered attack and release times of one playfield in two charts. Each chart can have a
    /// different ID after encoding. This compares distributions, not individual note identities or positions.
    ///
    /// # Errors
    ///
    /// Returns the errors of [`Chart::chart`], [`ApiError::NoRing`] or [`ApiError::NoLines`] for a missing field.
    pub fn compare_timing(
        &self,
        other: &Chart,
        field: Target,
        chart: Option<&str>,
        other_chart: Option<&str>,
    ) -> Result<TimingComparison, ApiError> {
        let before = Times::of(self.chart(chart)?, field)?;
        let after = Times::of(other.chart(other_chart)?, field)?;
        Ok(TimingComparison {
            before: before.summary,
            after: after.summary,
            starts: largest_shift(&before.starts, &after.starts),
            ends: largest_shift(&before.ends, &after.ends),
        })
    }
}
