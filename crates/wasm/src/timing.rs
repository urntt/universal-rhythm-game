//! Timing comparisons between a playfield and a separate reading of its encoded chart.

use urg_converter::Target;
use urg_playback::timing::TimingProfile;

pub use urg_playback::timing::{TimingComparison, TimingShift, TimingSummary};

use crate::{ApiError, Chart};

fn missing(chart: &urg_urc::Chart, field: Target) -> ApiError {
    match field {
        Target::Ring => ApiError::NoRing(chart.id.clone()),
        Target::Lines => ApiError::NoLines(chart.id.clone()),
    }
}

fn profile(chart: &urg_urc::Chart, field: Target) -> Result<TimingProfile, ApiError> {
    TimingProfile::new(chart, field).ok_or_else(|| missing(chart, field))
}

impl Chart {
    /// Indexes the notes of only one playfield. [`Chart::notes`] includes all playfields.
    ///
    /// # Errors
    ///
    /// Returns the errors of [`Chart::chart`], [`ApiError::NoRing`] or [`ApiError::NoLines`] for a missing field.
    pub fn notes_for_playfield(&self, chart: Option<&str>, field: Target) -> Result<urg_playback::NoteIndex, ApiError> {
        let chart = self.chart(chart)?;
        urg_playback::NoteIndex::for_playfield(chart, field).ok_or_else(|| missing(chart, field))
    }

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
        let before = profile(self.chart(chart)?, field)?;
        let after = profile(other.chart(other_chart)?, field)?;
        Ok(before.compare(&after))
    }
}
