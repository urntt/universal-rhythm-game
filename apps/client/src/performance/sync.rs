//! Estimate changes in picture lead at frame submission during one monitored playback segment.
//!
//! Only the short list of usable software timestamps stays in memory. This does not measure when
//! a frame becomes visible or when the listener hears the music.

use std::collections::VecDeque;
use std::time::Duration;

use serde::Serialize;
use urg_playback::sync_check::{Drift, MIN_DRIFT_SPAN, Measure, Summary};

use crate::choices::CHOICES;

#[cfg(test)]
mod tests;

struct Reading {
    at_ms: f64,
    lead_ms: f64,
    delivered_seconds: Option<f64>,
}

/// A bounded history for one player. A pause keeps the last segment available for inspection.
#[derive(Default)]
pub struct SyncHistory {
    active: bool,
    rate: f64,
    offset_ms: i32,
    readings: VecDeque<Reading>,
}

impl SyncHistory {
    /// End a segment at a pause, seek, output change or other change of clock.
    /// The next observation, even one without usable audio, starts a new segment.
    pub fn finish(&mut self) {
        self.active = false;
    }

    /// Discard all retained observations, including the segment kept after pausing.
    pub fn clear(&mut self) {
        *self = Self::default();
    }

    /// Observe a submitted frame at a monotonic host time in milliseconds.
    ///
    /// Positive lead means the picture is ahead of the estimated audio position. Supply `None`
    /// for silence, unpaired observations and frames clamped to a loop or song boundary.
    /// Ignore invalid host times, unknown speed settings and repeated timestamps.
    /// Clock reversals and changes to speed or offset start over.
    /// Returns true if this pair was retained so the host can keep matching audio readings.
    pub fn observe(&mut self, at_ms: f64, rate: f64, offset_ms: i32, lead_ms: Option<f64>) -> bool {
        self.observe_with_delivery(at_ms, rate, offset_ms, lead_ms, None)
    }

    /// Like [Self::observe], optionally pairing the frame with the absolute delivery clock in seconds.
    ///
    /// This clock measures progress through the periods delivered to the output, independent of
    /// song speed or lap count. A change of clock or a reversal starts a new segment. The delivery
    /// readings are local to the host and are never included in the serialized report.
    pub fn observe_with_delivery(
        &mut self,
        at_ms: f64,
        rate: f64,
        offset_ms: i32,
        lead_ms: Option<f64>,
        delivered_seconds: Option<f64>,
    ) -> bool {
        let valid = |ms: f64| Duration::try_from_secs_f64(ms.abs() / 1_000.0).is_ok();
        if at_ms < 0.0 || !valid(at_ms) || !CHOICES.rates.contains(&rate) {
            return false;
        }
        if !self.active
            || self.rate != rate
            || self.offset_ms != offset_ms
            || self.readings.back().is_some_and(|last| at_ms < last.at_ms)
        {
            self.readings.clear();
            self.rate = rate;
            self.offset_ms = offset_ms;
            self.active = true;
        }
        let Some(lead_ms) = lead_ms.filter(|&ms| valid(ms)) else {
            return false;
        };
        if delivered_seconds.is_some_and(|clock| Duration::try_from_secs_f64(clock).is_err()) {
            return false;
        }
        if let Some(last) = self.readings.back() {
            if at_ms == last.at_ms {
                return false;
            }
            if last.delivered_seconds.is_some() != delivered_seconds.is_some()
                || last
                    .delivered_seconds
                    .zip(delivered_seconds)
                    .is_some_and(|(a, b)| b < a)
            {
                self.readings.clear();
            }
        }
        if self.readings.len() == CHOICES.sync_samples {
            self.readings.pop_front();
        }
        self.readings.push_back(Reading {
            at_ms,
            lead_ms,
            delivered_seconds,
        });
        true
    }

    /// Elapsed audio in seconds over the report's exact sample window, if at least two pairs exist.
    pub fn delivery_span(&self) -> Option<f64> {
        if self.readings.len() < 2 {
            return None;
        }
        Some(self.readings.back()?.delivered_seconds? - self.readings.front()?.delivered_seconds?)
    }

    /// Summarize the retained segment on request, outside the rendering and audio loops.
    pub fn report(&self) -> Option<SyncReport> {
        let first = self.readings.front()?.at_ms;
        let last = self.readings.back()?.at_ms;
        // The core measures lateness in seconds. The monitor and report both show lead in ms.
        let samples: Vec<_> = self
            .readings
            .iter()
            .map(|sample| ((sample.at_ms - first) / 1_000.0, -sample.lead_ms / 1_000.0))
            .collect();
        let offsets: Vec<_> = samples.iter().map(|&(_, offset)| offset).collect();
        let summary = Summary::of(Measure::Sync, &offsets, true)?;
        let drift = Drift::fit(&samples);
        Some(SyncReport {
            format: "urg-playback-sync-1",
            estimated: summary.is_estimate,
            sample_limit: CHOICES.sync_samples,
            count: summary.count,
            span_seconds: (last - first) / 1_000.0,
            rate: self.rate,
            offset_ms: self.offset_ms,
            median_lead_ms: -summary.median * 1_000.0,
            mean_lead_ms: -summary.mean * 1_000.0,
            min_lead_ms: -summary.max * 1_000.0,
            max_lead_ms: -summary.min * 1_000.0,
            jitter_ms: summary.jitter * 1_000.0,
            minimum_drift_seconds: MIN_DRIFT_SPAN,
            drift_ms_per_minute: drift.map(|line| -line.per_minute * 1_000.0),
            residual_ms: drift.map(|line| line.wander * 1_000.0),
        })
    }
}

/// Exportable statistics for software timing at submission. No user, track or device identifiers.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncReport {
    /// Versioned local export format.
    pub format: &'static str,
    /// True for software observations of frame submission and estimated music position.
    pub estimated: bool,
    /// Maximum number of recent samples retained.
    pub sample_limit: usize,
    /// Number of paired measurements.
    pub count: usize,
    /// Time between the first and last retained observations in real seconds.
    pub span_seconds: f64,
    /// Song speed throughout the segment.
    pub rate: f64,
    /// Applied visual offset, included in all lead measurements.
    pub offset_ms: i32,
    /// Median picture lead. A positive value means the picture is ahead.
    pub median_lead_ms: f64,
    /// Arithmetic mean picture lead.
    pub mean_lead_ms: f64,
    /// Smallest signed lead.
    pub min_lead_ms: f64,
    /// Largest signed lead.
    pub max_lead_ms: f64,
    /// Population standard deviation of the lead.
    pub jitter_ms: f64,
    /// Minimum time span for fitting a trend.
    pub minimum_drift_seconds: f64,
    /// Fitted change per minute. Positive means the picture is getting further ahead.
    pub drift_ms_per_minute: Option<f64>,
    /// Root mean square of the deviations from the fitted line.
    pub residual_ms: Option<f64>,
}
