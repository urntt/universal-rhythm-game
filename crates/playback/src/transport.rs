//! Play, pause, seek, rate and A-B loops.

use std::num::NonZeroU32;

use crate::PlaybackError;

/// The part of the song that playback repeats, from `start` to `end` in song seconds.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LoopRange {
    start: f64,
    end: f64,
}

impl LoopRange {
    /// Builds a loop from `start` to `end`.
    ///
    /// # Errors
    ///
    /// Returns [`PlaybackError::NotFinite`] when either end is not finite, and [`PlaybackError::EmptyLoop`] when
    /// `end` is not after `start`.
    pub fn new(start: f64, end: f64) -> Result<Self, PlaybackError> {
        finite(start)?;
        finite(end)?;
        if end <= start {
            return Err(PlaybackError::EmptyLoop { start, end });
        }
        Ok(Self { start, end })
    }

    /// Where the loop starts.
    pub const fn start(self) -> f64 {
        self.start
    }

    /// Where the loop ends and playback goes back to the start.
    pub const fn end(self) -> f64 {
        self.end
    }
}

/// What playback does when it reaches the end of the loop range.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum RangeEnd {
    /// Go back to the start and play on: the A-B loop of the preview.
    #[default]
    Repeat,
    /// Go back to the start and hold there, as VISION's practice mode does at the end of the practice range, so the
    /// player can go again or change the range or rate. The playhead shows the start with one lap; the host pauses
    /// there, or plays to start the range again.
    Rewind,
}

/// Where playback is at one moment.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Playhead {
    /// The song position in seconds.
    pub position: f64,
    /// How many times playback has gone back to the loop's start since it last started, sought or changed a
    /// setting. A judge uses this to tell a second pass through the loop from the first, so that notes are not
    /// scored twice for one pass. Saturates at [`u64::MAX`].
    pub laps: u64,
    /// Whether playback has reached the end of the song and stopped there.
    pub has_ended: bool,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Anchor {
    Paused {
        position: f64,
    },
    Playing {
        since: f64,
        from: f64,
        samples: Option<NonZeroU32>,
    },
}

/// The song position under play, pause, seek, rate changes and an A-B loop.
///
/// Every method takes `now`, the host's current time in seconds from any fixed point, such as the audio clock or a
/// monotonic clock. The transport keeps only the last change and works each position out from it, so a position does
/// not drift however many frames are drawn. When `now` goes backwards, as a clock read on another thread can,
/// playback holds still rather than running backwards.
///
/// While playing, the position moves at the rate from where playback last changed. When a loop is set and the
/// position reaches its end, it goes back to its start; a position that is already past the loop's end when playback
/// changes plays on. With a length set, playback stops at the end of the song.
#[derive(Debug, Clone, PartialEq)]
pub struct Transport {
    anchor: Anchor,
    rate: f64,
    range: Option<LoopRange>,
    range_end: RangeEnd,
    length: Option<f64>,
}

impl Default for Transport {
    fn default() -> Self {
        Self::new()
    }
}

impl Transport {
    /// A paused transport at position 0, at normal speed, with no loop and no length.
    pub const fn new() -> Self {
        Self {
            anchor: Anchor::Paused { position: 0.0 },
            rate: 1.0,
            range: None,
            range_end: RangeEnd::Repeat,
            length: None,
        }
    }

    /// Whether playback is running. It stays true after the song ends; see [`Playhead::has_ended`].
    pub const fn is_playing(&self) -> bool {
        matches!(self.anchor, Anchor::Playing { .. })
    }

    /// The playback rate: 1 is normal speed and 0.5 is half speed.
    pub const fn rate(&self) -> f64 {
        self.rate
    }

    /// The loop, if one is set.
    pub const fn loop_range(&self) -> Option<LoopRange> {
        self.range
    }

    /// What playback does at the end of the loop range.
    pub const fn range_end(&self) -> RangeEnd {
        self.range_end
    }

    /// The length of the song in seconds, if known.
    pub const fn length(&self) -> Option<f64> {
        self.length
    }

    /// Use the output sample clock for the current playback. At a loop boundary
    /// the mixer and its observers must agree on the first sample of the new lap.
    /// Seeking and changing speed retain the clock. Pausing detaches it.
    /// Has no effect while paused.
    pub fn use_sample_clock(&mut self, samples_per_second: NonZeroU32) {
        if let Anchor::Playing { samples, .. } = &mut self.anchor {
            *samples = Some(samples_per_second);
        }
    }

    /// Where playback is at `now`.
    pub fn position(&self, now: f64) -> Playhead {
        let (since, from, samples) = match self.anchor {
            Anchor::Paused { position } => {
                return Playhead {
                    position,
                    laps: 0,
                    has_ended: self.length.is_some_and(|length| position >= length),
                };
            }
            Anchor::Playing { since, from, samples } => (since, from, samples),
        };
        let elapsed = if now > since { now - since } else { 0.0 };
        let raw = from + elapsed * self.rate;
        if let Some(range) = self.range {
            let end = self.length.map_or(range.end, |length| range.end.min(length));
            let span = end - range.start;
            // The sampled clock can land on either side of B. Each subsequent lap
            // also repeats the rounding of B - A, especially for short loops late in a song.
            // Leave explicit seeks alone. Only correct uncertainty below half an output
            // step and half a loop, so distinct samples and laps stay distinguishable.
            let roundoff = |spans: f64| {
                let Some(hz) = samples else { return 0.0 };
                if elapsed == 0.0 {
                    return 0.0;
                }
                let clock = (since.abs() + elapsed) * self.rate + from.abs() + end.abs();
                let repeated = spans * (range.start.abs() + end.abs());
                let bound = f64::EPSILON * (4.0 * clock + repeated);
                if 2.0 * bound < (self.rate / f64::from(hz.get())).min(span) {
                    bound
                } else {
                    0.0
                }
            };
            if from < end && span > 0.0 && (raw >= end || end - raw <= roundoff(0.0)) {
                if self.range_end == RangeEnd::Rewind {
                    return Playhead {
                        position: range.start,
                        laps: 1,
                        has_ended: false,
                    };
                }
                let past = (raw - end).max(0.0);
                let laps = (past / span).floor();
                // The product can round just past the dividend. Pin a negative remainder to the same lap's
                // start. If adding the remainder rounds up to the end, the head has entered another lap.
                let candidate = range.start + (past - laps * span);
                let error = roundoff(laps + 1.0);
                let returns = if end - candidate <= error { 2 } else { 1 };
                let position = if returns == 1 && candidate - range.start > error {
                    candidate
                } else {
                    range.start
                };
                return Playhead {
                    position,
                    laps: float_to_laps(laps).saturating_add(returns),
                    has_ended: false,
                };
            }
        }
        match self.length {
            Some(length) if raw >= length => Playhead {
                position: length,
                laps: 0,
                has_ended: true,
            },
            _ => Playhead {
                position: raw,
                laps: 0,
                has_ended: false,
            },
        }
    }

    /// Starts playback at `now` from the current position. At the end of the song it starts again from the loop's
    /// start, or from 0 when there is no loop or the loop starts after the end. Starting while already playing changes
    /// nothing, except when playback is holding at the start of the range after [`RangeEnd::Rewind`], where it plays
    /// the range again: every change counts that hold as a pause at the start.
    pub fn play(&mut self, now: f64) {
        self.play_with_origin(now, 0.0);
    }

    /// Like [`play`](Self::play), with a chart-specific restart position such as a negative lead-in.
    /// A valid loop still takes precedence. An origin outside the song's end or non-finite uses zero.
    pub fn play_with_origin(&mut self, now: f64, origin: f64) {
        self.settle(now);
        // A running anchor can reach the end between commands without an explicit pause.
        let here = self.position(now);
        if self.is_playing() && !here.has_ended {
            return;
        }
        let from = if here.has_ended {
            self.range
                .map(LoopRange::start)
                .into_iter()
                .chain([origin])
                .find(|&start| start.is_finite() && self.length.is_none_or(|length| start < length))
                .unwrap_or(0.0)
        } else {
            here.position
        };
        self.anchor = Anchor::Playing {
            since: now,
            from,
            samples: None,
        };
    }

    /// Pauses playback at `now`, keeping the position it reached.
    pub fn pause(&mut self, now: f64) {
        self.settle(now);
        let position = self.position(now).position;
        self.anchor = Anchor::Paused { position };
    }

    /// Moves to `position` at `now`, keeping playback running or paused. A position past the end of the song is
    /// moved back to the end.
    ///
    /// # Errors
    ///
    /// Returns [`PlaybackError::NotFinite`] when `position` is not finite.
    pub fn seek(&mut self, now: f64, position: f64) -> Result<(), PlaybackError> {
        finite(position)?;
        self.settle(now);
        let position = self.length.map_or(position, |length| position.min(length));
        self.anchor = match self.anchor {
            Anchor::Paused { .. } => Anchor::Paused { position },
            Anchor::Playing { samples, .. } => Anchor::Playing {
                since: now,
                from: position,
                samples,
            },
        };
        Ok(())
    }

    /// Changes the rate at `now` without moving the position.
    ///
    /// # Errors
    ///
    /// Returns [`PlaybackError::InvalidRate`] when `rate` is not a finite number above zero.
    pub fn set_rate(&mut self, now: f64, rate: f64) -> Result<(), PlaybackError> {
        if !rate.is_finite() || rate <= 0.0 {
            return Err(PlaybackError::InvalidRate(rate));
        }
        self.reanchor(now);
        self.rate = rate;
        Ok(())
    }

    /// Sets or clears the loop at `now` without moving the position.
    ///
    /// # Errors
    ///
    /// Never fails today; the `Result` leaves room for checks against the song's length.
    pub fn set_loop(&mut self, now: f64, range: Option<LoopRange>) -> Result<(), PlaybackError> {
        self.reanchor(now);
        self.range = range;
        Ok(())
    }

    /// Sets what playback does at the end of the loop range, at `now` and without moving the position.
    pub fn set_range_end(&mut self, now: f64, range_end: RangeEnd) {
        self.reanchor(now);
        self.range_end = range_end;
    }

    /// Sets or clears the length of the song at `now`. A position past the new end moves back to it.
    ///
    /// # Errors
    ///
    /// Returns [`PlaybackError::NotFinite`] when `length` is not finite.
    pub fn set_length(&mut self, now: f64, length: Option<f64>) -> Result<(), PlaybackError> {
        if let Some(length) = length {
            finite(length)?;
        }
        let position = self.position(now).position;
        self.length = length;
        self.seek(now, position)
    }

    /// Starts the current state again from the position at `now`, so that a change from now on does not alter where
    /// playback already went.
    fn reanchor(&mut self, now: f64) {
        self.settle(now);
        let position = self.position(now).position;
        self.anchor = match self.anchor {
            Anchor::Paused { .. } => Anchor::Paused { position },
            Anchor::Playing { samples, .. } => Anchor::Playing {
                since: now,
                from: position,
                samples,
            },
        };
    }
}

impl Transport {
    /// Turns a hold at the start of the range after [`RangeEnd::Rewind`] into a pause there, so that a change from
    /// now on starts from the hold rather than from where playback last started.
    fn settle(&mut self, now: f64) {
        if self.is_playing() && self.range_end == RangeEnd::Rewind && self.position(now).laps > 0 {
            self.anchor = Anchor::Paused {
                position: self.position(now).position,
            };
        }
    }
}

fn finite(value: f64) -> Result<f64, PlaybackError> {
    if value.is_finite() {
        Ok(value)
    } else {
        Err(PlaybackError::NotFinite(value))
    }
}

/// Converts a whole, non-negative count of laps; a count too large to hold saturates.
fn float_to_laps(laps: f64) -> u64 {
    if laps <= 0.0 {
        0
    } else if laps >= u64::MAX as f64 {
        u64::MAX
    } else {
        laps as u64
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    #[test]
    fn settings_read_back_as_they_were_set() {
        let mut transport = Transport::default();
        assert_eq!(transport.rate(), 1.0);
        assert_eq!(transport.loop_range(), None);
        assert_eq!(transport.length(), None);
        let range = LoopRange::new(2.0, 4.5).unwrap();
        transport.set_rate(0.0, 1.5).unwrap();
        transport.set_loop(0.0, Some(range)).unwrap();
        transport.set_length(0.0, Some(90.0)).unwrap();
        assert_eq!(transport.rate(), 1.5);
        assert_eq!(
            transport.loop_range().map(|range| (range.start(), range.end())),
            Some((2.0, 4.5))
        );
        assert_eq!(transport.length(), Some(90.0));
    }

    #[test]
    fn a_paused_transport_stays_where_it_is() {
        let mut transport = Transport::new();
        assert_eq!(transport.position(5.0).position, 0.0);
        transport.seek(5.0, 3.0).unwrap();
        assert_eq!(transport.position(100.0).position, 3.0);
        assert!(!transport.is_playing());
    }

    #[test]
    fn a_custom_origin_is_only_used_when_restarting_without_a_playable_loop() {
        let mut transport = Transport::new();
        transport.set_length(0.0, Some(2.0)).expect("valid duration");
        transport.play_with_origin(0.0, -0.5);
        transport.play_with_origin(1.0, -0.5);
        assert_eq!(transport.position(1.0).position, 1.0);
        for (origin, expected) in [(-0.5, -0.5), (0.75, 0.75), (f64::NAN, 0.0), (2.0, 0.0)] {
            transport.seek(2.0, 2.0).expect("finite end");
            transport.play_with_origin(2.0, origin);
            assert_eq!(transport.position(2.0).position, expected);
        }
    }

    #[test]
    fn playing_moves_at_the_rate_and_pausing_keeps_the_position() {
        let mut transport = Transport::new();
        transport.play(1.0);
        transport.play(2.0);
        assert_eq!(transport.position(3.0).position, 2.0);
        transport.set_rate(3.0, 0.5).unwrap();
        assert_eq!(transport.position(5.0).position, 3.0);
        transport.pause(5.0);
        assert_eq!(transport.position(9.0).position, 3.0);
        assert_eq!(transport.position(4.0).position, 3.0);
        transport.play(10.0);
        assert_eq!(
            transport.position(9.0).position,
            3.0,
            "a clock that goes back holds playback still"
        );
        assert_eq!(transport.position(12.0).position, 4.0);
    }

    #[test]
    fn a_loop_goes_back_to_its_start_and_counts_laps() {
        let mut transport = Transport::new();
        transport
            .set_loop(0.0, Some(LoopRange::new(2.0, 4.0).unwrap()))
            .unwrap();
        transport.play(0.0);
        assert_eq!(
            transport.position(3.0),
            Playhead {
                position: 3.0,
                laps: 0,
                has_ended: false
            }
        );
        assert_eq!(
            transport.position(4.0),
            Playhead {
                position: 2.0,
                laps: 1,
                has_ended: false
            }
        );
        assert_eq!(
            transport.position(9.5),
            Playhead {
                position: 3.5,
                laps: 3,
                has_ended: false
            }
        );
        transport.seek(9.5, 6.0).unwrap();
        assert_eq!(
            transport.position(12.0).position,
            8.5,
            "a position past the loop plays on"
        );
        transport.set_loop(12.0, None).unwrap();
        assert_eq!(transport.position(13.0).position, 9.5);
    }

    #[test]
    fn short_loops_keep_the_head_inside_each_lap() {
        let mut transport = Transport::new();
        transport
            .set_loop(0.0, Some(LoopRange::new(0.075, 0.155).unwrap()))
            .unwrap();
        transport.seek(0.0, 0.075).unwrap();
        transport.set_rate(0.0, 0.5).unwrap();
        transport.play(0.0);
        let head = transport.position(13.44);
        assert_eq!(head.laps, 84);
        assert_eq!(head.position, 0.075);
    }

    #[test]
    fn a_position_rounding_to_the_loop_end_counts_the_return_to_the_start() {
        let mut transport = Transport::new();
        transport
            .set_loop(0.0, Some(LoopRange::new(0.001, 0.008).unwrap()))
            .unwrap();
        transport.play(0.0);
        let head = transport.position(0.015);
        assert_eq!(head.position, 0.001);
        assert_eq!(head.laps, 2);
    }

    #[test]
    fn sampled_wraps_keep_the_exact_lap_through_a_pause_and_ignore_explicit_seeks() {
        let (a, b) = (1001.0 / 8000.0, 2007.0 / 8000.0);
        let mut transport = Transport::new();
        transport.set_loop(0.0, Some(LoopRange::new(a, b).unwrap())).unwrap();
        transport.seek(0.0, a).unwrap();
        transport.play(0.0);
        let boundary = 1006.0 / 8000.0;
        // A continuous clock must distinguish adjacent instants, even next to a sampled edge.
        assert_eq!(transport.position(boundary).laps, 0);
        transport.use_sample_clock(NonZeroU32::new(8000).unwrap());
        for lap in 1..=64 {
            let at = (1006 * lap) as f64 / 8000.0;
            let head = transport.position(at);
            assert_eq!((head.position, head.laps), (a, lap));
            let last = transport.position(at - 1.0 / 8000.0);
            assert_eq!(last.laps, lap - 1);
            assert!((last.position - 2006.0 / 8000.0).abs() < 1e-12);
        }
        transport.pause(boundary);
        assert_eq!(transport.position(1.0).position, a);
        transport.play(0.0);
        assert_eq!(transport.position(boundary).laps, 0);
        transport.use_sample_clock(NonZeroU32::new(48000).unwrap());
        transport.seek(0.5, b.next_down()).unwrap();
        for time in [0.49, 0.5] {
            assert_eq!(transport.position(time).position, b.next_down());
            assert_eq!(transport.position(time).laps, 0);
        }
        transport.seek(1.0, b).unwrap();
        assert_eq!(transport.position(2.0).position, b + 1.0);
    }

    #[test]
    fn many_short_laps_late_in_a_song_preserve_aligned_and_fractional_edges() {
        let start = 68.25;
        for (hz, rate) in [(8000, 1.0), (44100, 0.5), (48000, 2.0), (384000, 4.0)] {
            let mut t = Transport::new();
            t.seek(0.0, start).unwrap();
            t.set_rate(0.0, rate).unwrap();
            t.play(0.0);
            t.use_sample_clock(NonZeroU32::new(hz).unwrap());
            for quarters in [4u64, 129 * 4, 1006 * 4, 1006 * 4 + 1] {
                let step = rate / f64::from(hz);
                let end = start + quarters as f64 * step / 4.0;
                t.set_loop(0.0, Some(LoopRange::new(start, end).unwrap())).unwrap();
                for lap in [1, 4, 63, 100, 499, 1000, 5000] {
                    let last = quarters * lap;
                    // Keep a fractional loop duration. The first output sample after
                    // the boundary can be partway into the next lap.
                    for frame in [last.div_ceil(4) - 1, last.div_ceil(4)] {
                        let head = t.position(frame as f64 / f64::from(hz));
                        assert_eq!(head.laps, frame * 4 / quarters);
                        let rest = frame * 4 % quarters;
                        let expected = start + rest as f64 * step / 4.0;
                        if rest == 0 {
                            assert_eq!(head.position, start);
                        } else {
                            assert!((head.position - expected).abs() < 1e-9);
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn enormous_lap_counts_saturate_even_when_the_first_lap_is_added() {
        let mut transport = Transport::new();
        transport
            .set_loop(0.0, Some(LoopRange::new(0.0, 1e-30).unwrap()))
            .unwrap();
        transport.play(0.0);
        for now in [1.0, f64::MAX] {
            let head = transport.position(now);
            assert_eq!(head.laps, u64::MAX);
            assert!((0.0..1e-30).contains(&head.position));
        }
    }

    #[test]
    fn play_after_natural_end_restarts_without_an_extra_pause() {
        let mut transport = Transport::new();
        transport.set_length(0.0, Some(3.0)).unwrap();
        transport.play(0.0);
        transport.play(1.0);
        assert!(transport.position(3.0).has_ended);
        transport.play(4.0);
        assert_eq!(transport.position(4.5).position, 0.5);
        transport
            .set_loop(5.0, Some(LoopRange::new(1.0, 2.0).unwrap()))
            .unwrap();
        transport.seek(5.0, 2.5).unwrap();
        assert!(transport.position(6.0).has_ended);
        transport.play(6.0);
        assert_eq!(transport.position(6.0).position, 1.0);
    }

    #[test]
    fn playback_stops_at_the_end_and_starts_again_from_the_top() {
        let mut transport = Transport::new();
        transport.set_length(0.0, Some(10.0)).unwrap();
        transport.play(0.0);
        assert_eq!(
            transport.position(12.0),
            Playhead {
                position: 10.0,
                laps: 0,
                has_ended: true
            }
        );
        transport.pause(12.0);
        assert!(transport.position(12.0).has_ended);
        transport.play(13.0);
        assert_eq!(transport.position(14.0).position, 1.0);
        transport.seek(14.0, 99.0).unwrap();
        assert_eq!(transport.position(14.0).position, 10.0);
        transport
            .set_loop(14.0, Some(LoopRange::new(4.0, 30.0).unwrap()))
            .unwrap();
        transport.seek(14.0, 5.0).unwrap();
        assert_eq!(
            transport.position(20.0).position,
            5.0,
            "a loop past the end wraps at the end"
        );
        transport.pause(20.0);
        transport.set_length(20.0, Some(2.0)).unwrap();
        assert!(transport.position(20.0).has_ended);
        transport.play(20.0);
        assert_eq!(
            transport.position(20.0).position,
            0.0,
            "a loop that starts after the end is not used"
        );
        transport.pause(20.0);
        transport.set_length(20.0, Some(8.0)).unwrap();
        transport.seek(20.0, 8.0).unwrap();
        transport.play(20.0);
        assert_eq!(
            transport.position(20.0).position,
            4.0,
            "the next play starts at the loop's start"
        );
    }

    #[test]
    fn bad_settings_are_refused_and_change_nothing() {
        let mut transport = Transport::new();
        let before = transport.clone();
        assert_eq!(transport.set_rate(0.0, 0.0), Err(PlaybackError::InvalidRate(0.0)));
        assert!(transport.set_rate(0.0, f64::NAN).is_err());
        assert!(transport.seek(0.0, f64::INFINITY).is_err());
        assert!(transport.set_length(0.0, Some(f64::NAN)).is_err());
        assert_eq!(transport, before);
        assert_eq!(
            LoopRange::new(2.0, 2.0),
            Err(PlaybackError::EmptyLoop { start: 2.0, end: 2.0 })
        );
        assert!(LoopRange::new(f64::NAN, 2.0).is_err());
        assert_eq!(float_to_laps(1e30), u64::MAX);
        assert_eq!(Transport::default(), Transport::new());
    }

    #[test]
    fn a_practice_range_rewinds_and_holds_at_its_start() {
        let mut transport = Transport::new();
        transport
            .set_loop(0.0, Some(LoopRange::new(2.0, 4.0).unwrap()))
            .unwrap();
        transport.set_range_end(0.0, RangeEnd::Rewind);
        assert_eq!(transport.range_end(), RangeEnd::Rewind);
        transport.seek(0.0, 1.0).unwrap();
        transport.play(10.0);
        assert_eq!(transport.position(12.5).position, 3.5);
        // Past the end it holds at the start, however long the host waits.
        for now in [13.0, 14.0, 100.0] {
            let held = transport.position(now);
            assert_eq!((held.position, held.laps, held.has_ended), (2.0, 1, false));
        }
        // A change counts the hold as a pause: a new rate keeps holding.
        transport.set_rate(20.0, 0.5).unwrap();
        assert!(!transport.is_playing());
        assert_eq!(transport.position(30.0).position, 2.0);
        // Playing again runs the range again from its start.
        transport.play(30.0);
        assert_eq!(transport.position(32.0).position, 3.0);
        assert_eq!(transport.position(35.0).position, 2.0);
        // Play while holding also starts it again, without a pause in between.
        transport.play(40.0);
        assert_eq!(transport.position(41.0).position, 2.5);
        // Back to repeating: it plays on through the start.
        transport.set_range_end(41.0, RangeEnd::Repeat);
        assert_eq!(transport.position(45.0).position, 2.5);
        assert_eq!(transport.position(45.0).laps, 1);
    }

    #[test]
    fn a_rewinding_range_is_left_alone_from_past_its_end() {
        let mut transport = Transport::new();
        transport.set_range_end(0.0, RangeEnd::Rewind);
        transport
            .set_loop(0.0, Some(LoopRange::new(2.0, 4.0).unwrap()))
            .unwrap();
        transport.seek(0.0, 5.0).unwrap();
        transport.play(0.0);
        assert_eq!(transport.position(1.0).position, 6.0);
        transport.pause(1.0);
        assert_eq!(transport.position(9.0).position, 6.0);
    }

    proptest! {
        /// Changing nothing at any moment leaves where playback goes unchanged, so the position at a time is the
        /// same whether the transport was touched on the way or not.
        #[test]
        fn touching_the_transport_on_the_way_changes_no_position(
            rate in 0.25f64..4.0,
            start in -5.0f64..20.0,
            span in 0.5f64..10.0,
            from in -5.0f64..40.0,
            touches in proptest::collection::vec(0.0f64..60.0, 0..8),
            at in 0.0f64..60.0,
        ) {
            let mut plain = Transport::new();
            plain.set_rate(0.0, rate).unwrap();
            plain.set_loop(0.0, Some(LoopRange::new(start, start + span).unwrap())).unwrap();
            plain.seek(0.0, from).unwrap();
            plain.play(0.0);
            let mut touched = plain.clone();
            let mut touches = touches;
            touches.retain(|&touch| touch <= at);
            touches.sort_by(f64::total_cmp);
            for touch in touches {
                touched.set_rate(touch, rate).unwrap();
            }
            let expected = plain.position(at).position;
            let actual = touched.position(at).position;
            prop_assert!((expected - actual).abs() < 1e-9, "{expected} against {actual}");
            if from < start + span {
                prop_assert!(actual < start + span);
            }
        }
    }
}
