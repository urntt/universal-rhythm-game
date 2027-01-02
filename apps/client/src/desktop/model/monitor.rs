//! A playfield timestamp and a separate observation of the output at submission.

use std::time::{Duration, Instant};

use anyhow::{Context, Result};

use urg_client::audio::UnderrunCounts;
use urg_playback::Playhead;

use super::Model;

/// The position used to prepare the submitted stage, including visual correction.
#[derive(Clone, Copy)]
pub struct StageTime {
    pub clipped: bool,
    pub visual: f64,
    pub laps: u64,
}

impl StageTime {
    fn lead_ms(self, head: Playhead, rate: f64) -> Option<f64> {
        // A wrap between frame preparation and submission is not a clock jump.
        // Convert song seconds to wall time before comparing different rates.
        (head.laps == self.laps && !head.has_ended && head.position >= 0.0)
            .then_some((self.visual - head.position) * 1000.0 / rate)
    }
}

/// Readouts for a single submitted frame. The graphics and device clocks are estimates.
#[derive(Clone, Copy)]
pub struct FrameAudio {
    pub rate: u32,
    pub callback: Option<usize>,
    pub queued_ms: Option<f64>,
    pub latency: Option<Duration>,
    pub underruns: UnderrunCounts,
    pub lead_ms: Option<f64>,
    pub delivered_seconds: Option<f64>,
}

impl Model {
    pub fn sync_export(&self) -> Result<String> {
        let report = self.sync_report.context("no sync readings")?;
        Ok(serde_json::to_string_pretty(&report)?)
    }

    pub fn observe_audio(&mut self, image: Option<StageTime>, submitted: Instant) {
        let frame = self.frame_audio(image, submitted);
        self.audio_reading = frame;
        let rate = self.settings.playback_rate();
        let offset = self.visual_offset_ms();
        let lead = frame
            .and_then(|reading| reading.lead_ms)
            .filter(|_| image.is_some_and(|sample| !sample.clipped));
        let at = (submitted - self.origin).as_secs_f64() * 1_000.0;
        let delivered = frame.and_then(|reading| reading.delivered_seconds);
        if self
            .sync_history
            .observe_with_delivery(at, rate, offset, lead, delivered)
        {
            self.sync_audio = frame;
        }
    }

    pub fn frame_audio(&self, image: Option<StageTime>, submitted: Instant) -> Option<FrameAudio> {
        let output = self.output.as_ref()?;
        let rate = output.rate();
        let queued = output.queued_frames();
        let pair = image.and_then(|image| {
            let song = self.song.as_ref()?;
            if queued.is_none() || self.playback_controls().music == 0.0 {
                return None;
            }
            let audible = output.delivered_time((submitted - self.origin).as_secs_f64())?;
            let transport = song.player.transport();
            let head = transport.position(audible);
            if !song.has_music_at(head.position) {
                return None;
            }
            let lead = image.lead_ms(head, transport.rate())?;
            Some((lead, audible))
        });
        Some(FrameAudio {
            rate,
            callback: output.callback_frames(),
            queued_ms: queued.map(|frames| frames as f64 * 1000.0 / f64::from(rate)),
            latency: output.callback_latency(),
            underruns: output.underrun_counts(),
            lead_ms: pair.map(|(lead, _)| lead),
            delivered_seconds: pair.map(|(_, audible)| audible),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cursor(position: f64) -> Playhead {
        Playhead {
            position,
            laps: 2,
            has_ended: false,
        }
    }

    #[test]
    fn visual_lead_uses_the_submitted_frame_and_rate_in_wall_seconds() {
        let image = StageTime {
            clipped: false,
            visual: 5.25,
            laps: 2,
        };
        assert_eq!(image.lead_ms(cursor(5.0), 2.0), Some(125.0));
        assert_eq!(image.lead_ms(cursor(5.375), 0.5), Some(-250.0));
        assert_eq!(image.lead_ms(cursor(5.25), 1.5), Some(0.0));
    }

    #[test]
    fn a_wrap_or_end_during_drawing_cannot_be_reported_as_clock_skew() {
        let image = StageTime {
            clipped: false,
            visual: 5.25,
            laps: 2,
        };
        let previous = Playhead {
            laps: 1,
            ..cursor(5.375)
        };
        let next = Playhead { laps: 3, ..cursor(2.0) };
        let ended = Playhead {
            has_ended: true,
            ..cursor(5.375)
        };
        for head in [previous, next, ended, cursor(-0.1)] {
            assert_eq!(image.lead_ms(head, 1.0), None);
        }
    }
}
