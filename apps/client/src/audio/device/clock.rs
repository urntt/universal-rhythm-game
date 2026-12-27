//! Estimate the audible part of each delivered period on the transport's monotonic time base.

use std::cell::Cell;

use crossbeam_queue::ArrayQueue;

use super::Shared;

// Holds timestamps, never samples. At 48 kHz this covers 170 ms even for 16-frame callbacks.
// If the UI sleeps longer, the newest periods still describe the live playhead on return.
const HISTORY: usize = 512;

#[derive(Clone, Copy)]
pub(super) struct Delivery {
    pub revision: u64,
    pub first: f64,
    pub through: f64,
    pub delay: f64,
}

pub(super) struct History(ArrayQueue<Delivery>);

impl Default for History {
    fn default() -> Self {
        Self(ArrayQueue::new(HISTORY))
    }
}

impl History {
    pub fn record(&self, period: Delivery) {
        self.0.force_push(period);
    }
}

// Only the host owns this cursor. The audio callback writes to History without waiting for it.
#[derive(Default)]
pub(super) struct Clock {
    pub start: Option<f64>,
    heard: Cell<f64>,
    pending: Cell<Option<Delivery>>,
}

impl Clock {
    pub fn new(start: Option<f64>) -> Self {
        Self {
            start,
            heard: Cell::new(start.unwrap_or_default()),
            pending: Cell::default(),
        }
    }

    pub fn delivered_at(&self, shared: &Shared, now: f64) -> Option<f64> {
        if !now.is_finite() {
            return None;
        }
        let (at, live) = self.read(shared, now);
        live.then_some(at)
    }

    pub fn at(&self, shared: &Shared, now: f64) -> f64 {
        self.read(shared, now).0
    }

    // Report whether a timestamp comes from a delivered frame. The queue can be empty
    // while the device is playing, or full during a gap between two delivered periods.
    fn read(&self, shared: &Shared, now: f64) -> (f64, bool) {
        if self.start.is_none() {
            return (now, false);
        }
        let revision = shared.current();
        let interrupted = shared.interrupted_at();
        let wall = now.min(interrupted);
        let mut heard = self.heard.get();
        let mut live = false;
        // A later callback's delay must never move a previously submitted period. During gaps
        // hold its end, ignoring any silence inserted by the backend. Bound work even if the
        // callback keeps publishing while the host catches up.
        for _ in 0..=HISTORY {
            let Some(period) = self.pending.take().or_else(|| shared.history.0.pop()) else {
                break;
            };
            if period.revision != revision {
                continue;
            }
            let cursor = wall - period.delay;
            if cursor >= period.first {
                heard = heard.max(cursor.min(period.through));
            }
            if cursor < period.through {
                // A late observation can precede the monotonic cursor. Holding that
                // cursor is right for playback but cannot provide a paired sample.
                live = now < interrupted && cursor >= period.first && cursor >= heard;
                self.pending.set(Some(period));
                break;
            }
        }
        self.heard.set(heard);
        (heard, live)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::Ordering;

    use super::*;

    fn delivery(first: f64, delay: f64) -> Delivery {
        Delivery {
            revision: 1,
            first,
            through: first + 0.125,
            delay,
        }
    }

    fn output() -> Shared {
        let shared = Shared::new(8192);
        shared.revision.store(1, Ordering::Release);
        shared
    }

    #[test]
    fn sync_samples_are_only_valid_inside_a_delivered_period() {
        let shared = output();
        let clock = Clock::new(Some(0.0));
        assert_eq!(clock.delivered_at(&shared, 0.0), None);
        shared.history.record(delivery(0.0, 0.25));
        shared.history.record(delivery(0.125, 0.5));
        shared.observed.store(1, Ordering::Release);

        // The queue has already drained into the device. Its predicted first period is still audible.
        assert_eq!(shared.queued_frames(), Some(0));
        assert_eq!(clock.delivered_at(&shared, 0.125), None);
        assert_eq!(clock.delivered_at(&shared, f64::NAN), None);
        assert_eq!(clock.delivered_at(&shared, 0.25), Some(0.0));
        assert_eq!(clock.delivered_at(&shared, 0.3125), Some(0.0625));
        assert_eq!(clock.delivered_at(&shared, 0.3), None);
        assert_eq!(clock.delivered_at(&shared, 0.375), None);
        assert_eq!(clock.at(&shared, 0.5), 0.125);
        assert_eq!(clock.delivered_at(&shared, 0.5), None);
        assert_eq!(clock.delivered_at(&shared, 0.625), Some(0.125));
        assert_eq!(clock.delivered_at(&shared, 0.6875), Some(0.1875));
        assert_eq!(clock.delivered_at(&shared, 0.75), None);
        assert_eq!(clock.delivered_at(&shared, 1.0), None);
        assert_eq!(clock.at(&shared, 1.0), 0.25);
    }

    #[test]
    fn a_held_clock_cannot_masquerade_as_a_live_observation_after_output_loss() {
        let shared = output();
        let clock = Clock::new(Some(0.0));
        shared.history.record(delivery(0.0, 0.25));
        shared.observed.store(1, Ordering::Release);
        assert_eq!(clock.delivered_at(&shared, 0.3125), Some(0.0625));
        shared.event(cpal::ErrorKind::DeviceNotAvailable, 0.34375);
        assert_eq!(clock.at(&shared, 0.35), 0.09375);
        assert_eq!(clock.delivered_at(&shared, 0.35), None);
    }

    #[test]
    fn time_holds_in_a_gap_even_when_the_host_did_not_draw_the_preceding_frames() {
        let shared = output();
        let clock = Clock::new(Some(0.0));
        shared.history.record(delivery(0.0, 0.25));
        shared.history.record(delivery(0.125, 0.5));
        assert_eq!(clock.at(&shared, 0.5), 0.125);
        shared.event(cpal::ErrorKind::DeviceNotAvailable, 0.5625);
        assert_eq!(clock.at(&shared, 5.0), 0.125);
    }

    #[test]
    fn a_seek_discards_pending_periods_and_ignores_stale_publications() {
        let shared = output();
        let mut clock = Clock::new(Some(0.0));
        shared.history.record(delivery(0.0, 0.125));
        assert_eq!(clock.at(&shared, 0.1875), 0.0625);
        shared.revision.store(2, Ordering::Release);
        assert_eq!(clock.delivered_at(&shared, 0.2), None);
        clock = Clock::new(Some(1.0));
        shared.history.record(delivery(1.0, 0.0));
        assert_eq!(clock.at(&shared, 1.25), 1.0);
        shared.history.record(Delivery {
            revision: 2,
            ..delivery(1.0, 0.375)
        });
        assert_eq!(clock.delivered_at(&shared, 1.4375), Some(1.0625));
        assert_eq!(clock.at(&shared, 1.425), 1.0625);
        assert_eq!(clock.at(&shared, 2.0), 1.125);
    }

    #[test]
    fn a_long_suspend_keeps_the_newest_timestamps_and_never_extrapolates_past_them() {
        let shared = output();
        let clock = Clock::new(Some(0.0));
        shared.history.record(delivery(0.0, 0.125));
        assert_eq!(clock.at(&shared, 0.1875), 0.0625);
        for i in 1..=3 * HISTORY {
            shared.history.record(delivery(i as f64 * 0.125, 0.125));
        }
        let last = (3 * HISTORY) as f64 * 0.125;
        assert_eq!(clock.at(&shared, last + 0.1875), last + 0.0625);
        assert_eq!(clock.at(&shared, last + 60.0), last + 0.125);
    }

    #[test]
    fn repeated_seeks_and_rate_changes_keep_the_loop_and_slide_at_the_audible_sample() -> anyhow::Result<()> {
        use crate::Player;
        use urg_urc::PlayfieldKind::{Lines, Ring};

        let shared = output();
        let mut player = Player::read(b"&first=0\n&inote_5=(120){4}1-5[4:2],,3h[4:2],,4b,E\n", None, None)?;
        player.set_loop(0.0, Some((0.5, 1.0)))?;
        for i in 0..32 {
            let revision = i + 1;
            let start = revision as f64;
            let target = if i % 2 == 0 { 0.9375 } else { 0.5625 };
            let rate = [0.5, 0.75, 1.0, 1.5, 2.0][i as usize % 5];
            player.seek(start, target)?;
            player.set_rate(start, rate)?;
            player.play(start);
            shared.revision.store(revision, Ordering::Release);
            let clock = Clock::new(Some(start));
            // The last period remains queued when the next seek invalidates the plan.
            for (offset, delay) in [(0.0, 0.25), (0.125, 0.375), (0.25, 0.375)] {
                shared.history.record(Delivery {
                    revision,
                    ..delivery(start + offset, delay)
                });
            }
            for (wall, elapsed) in [(0.125, 0.0), (0.3125, 0.0625), (0.4375, 0.125), (0.5625, 0.1875)] {
                let audible = clock.at(&shared, start + wall);
                let expected = 0.5 + (target - 0.5 + elapsed * rate) % 0.5;
                for field in [Lines, Ring] {
                    player.switch(field)?;
                    assert_eq!(player.frame(audible), player.frame_at(expected));
                }
            }
            let audible = clock.at(&shared, start + 0.5625);
            let last = player.frame(audible);
            player.pause(audible);
            assert_eq!(last, player.frame(start + 0.875));
        }
        Ok(())
    }

    #[test]
    fn irregular_periods_and_silence_match_the_sample_count_at_different_display_rates() {
        // Build an independent frame-by-frame reference. Publish whole periods several frames
        // ahead of the cursor, including across gaps where only silence reaches the device.
        let rate = 8192.0;
        let mut periods = Vec::new();
        let mut reference = vec![0; 1024];
        let mut frames = 0;
        for i in 0..1200 {
            let count = [16, 128, 512, 96, 72][i % 5];
            if i % 11 == 0 {
                reference.resize(reference.len() + 123, frames);
            }
            let wall = reference.len();
            periods.push((
                wall - 1024,
                Delivery {
                    revision: 1,
                    first: frames as f64 / rate,
                    through: (frames + count) as f64 / rate,
                    delay: (wall - frames) as f64 / rate,
                },
            ));
            reference.extend(frames..frames + count);
            frames += count;
        }
        reference.resize(reference.len() + 1024, frames);
        for stride in [1, 34, 114, 512, 997] {
            let shared = output();
            let clock = Clock::new(Some(0.0));
            let mut feed = periods.iter().peekable();
            for frame in (0..reference.len()).step_by(stride) {
                while let Some((_, period)) = feed.next_if(|(due, _)| *due <= frame) {
                    shared.history.record(*period);
                }
                let now = frame as f64 / rate;
                assert_eq!(clock.at(&shared, now) * rate, reference[frame] as f64);
            }
        }
    }
}
