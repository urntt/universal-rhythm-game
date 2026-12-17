//! Picking play back up after a pause: a countdown, then a replay of the song before the pause point, then judging
//! again from the pause point, as VISION's resume rules describe.

use crate::PlaybackError;

/// How play picks up after a pause.
///
/// The countdown comes first, with the song held at the point the replay starts from; then the song replays from
/// `rewind` before the pause point, so the player can take hold of notes that run across it, and judging picks up
/// at the pause point. A rewind of 0 gives only a countdown, and both at 0 go straight on.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ResumeRules {
    /// How long the replay before the pause point lasts, in real seconds: at half speed it covers half as much of
    /// the song, so the player always has the same time to get ready.
    pub rewind: f64,
    /// How long the countdown before the replay lasts, in real seconds.
    pub countdown: f64,
}

impl ResumeRules {
    /// VISION's example: 3 seconds of replay and no countdown, so the music itself is the run-up.
    pub const REPLAY: Self = Self {
        rewind: 3.0,
        countdown: 0.0,
    };
    /// A 3-second countdown with the song held at the pause point, and no replay.
    pub const COUNTDOWN: Self = Self {
        rewind: 0.0,
        countdown: 3.0,
    };
    /// Straight on, with neither.
    pub const IMMEDIATE: Self = Self {
        rewind: 0.0,
        countdown: 0.0,
    };

    /// The resume from a pause at song position `paused_at`, playing at `rate`. The replay starts no earlier than
    /// `earliest`, such as the start of the song, unless the pause point itself is earlier.
    ///
    /// # Errors
    ///
    /// Returns [`PlaybackError::InvalidWait`] when the rewind or the countdown is not a finite number of seconds, 0
    /// or more, [`PlaybackError::InvalidRate`] for a rate that is not a finite number above zero, and
    /// [`PlaybackError::NotFinite`] for a position that is not finite.
    pub fn resume(self, paused_at: f64, rate: f64, earliest: f64) -> Result<Resume, PlaybackError> {
        for wait in [self.rewind, self.countdown] {
            if !wait.is_finite() || wait < 0.0 {
                return Err(PlaybackError::InvalidWait(wait));
            }
        }
        if !rate.is_finite() || rate <= 0.0 {
            return Err(PlaybackError::InvalidRate(rate));
        }
        for position in [paused_at, earliest] {
            if !position.is_finite() {
                return Err(PlaybackError::NotFinite(position));
            }
        }
        let from = (paused_at - self.rewind * rate).max(earliest.min(paused_at));
        Ok(Resume {
            from,
            paused_at,
            rate,
            countdown: self.countdown,
        })
    }
}

impl Default for ResumeRules {
    fn default() -> Self {
        Self::REPLAY
    }
}

/// Where a resume is, some real time after the player chose to go on.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Phase {
    /// Counting down, with the song held at `position`; `left` real seconds remain until judging picks up.
    Countdown {
        /// Where the song is held.
        position: f64,
        /// Real seconds until judging picks up.
        left: f64,
    },
    /// Replaying the song before the pause point, without judging: inputs may take hold of notes but score
    /// nothing; `left` real seconds remain until judging picks up.
    Replay {
        /// The song position.
        position: f64,
        /// Real seconds until judging picks up.
        left: f64,
    },
    /// Judging again, at song position `position`.
    Judging {
        /// The song position.
        position: f64,
    },
}

/// A resume from one pause, as [`ResumeRules::resume`] plans it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Resume {
    from: f64,
    paused_at: f64,
    rate: f64,
    countdown: f64,
}

impl Resume {
    /// The song position the replay starts from, where the song is held during the countdown: seek there and
    /// play when the countdown ends.
    #[must_use]
    pub fn from(&self) -> f64 {
        self.from
    }

    /// The pause point, where judging picks up.
    #[must_use]
    pub fn paused_at(&self) -> f64 {
        self.paused_at
    }

    /// How long the whole resume lasts, in real seconds, from the choice to go on until judging picks up.
    #[must_use]
    pub fn length(&self) -> f64 {
        self.countdown + (self.paused_at - self.from) / self.rate
    }

    /// Where the resume is `elapsed` real seconds after the player chose to go on. A time before 0 or that is not
    /// a number counts as 0.
    #[must_use]
    pub fn phase(&self, elapsed: f64) -> Phase {
        let elapsed = if elapsed > 0.0 { elapsed } else { 0.0 };
        let left = self.length() - elapsed;
        if elapsed < self.countdown {
            return Phase::Countdown {
                position: self.from,
                left,
            };
        }
        let position = self.from + (elapsed - self.countdown) * self.rate;
        if position < self.paused_at {
            Phase::Replay { position, left }
        } else {
            Phase::Judging { position }
        }
    }

    /// The number to show `elapsed` real seconds after the player chose to go on: the whole seconds left until
    /// judging picks up, rounded up, or `None` once it has. A host can play a tick each time the number changes.
    #[must_use]
    pub fn count(&self, elapsed: f64) -> Option<u32> {
        match self.phase(elapsed) {
            // At most a few seconds, so the cast cannot overflow.
            #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            Phase::Countdown { left, .. } | Phase::Replay { left, .. } => {
                Some(left.ceil().min(f64::from(u32::MAX)) as u32)
            }
            Phase::Judging { .. } => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-9
    }

    #[test]
    fn vision_example_replays_three_seconds_before_the_pause() {
        // A pause at 10 s rewinds to 7 s; judging picks up at 10 s.
        let resume = ResumeRules::REPLAY.resume(10.0, 1.0, 0.0).unwrap();
        assert_eq!((resume.from(), resume.paused_at(), resume.length()), (7.0, 10.0, 3.0));
        assert_eq!(
            resume.phase(-1.0),
            Phase::Replay {
                position: 7.0,
                left: 3.0
            }
        );
        assert_eq!(
            resume.phase(1.0),
            Phase::Replay {
                position: 8.0,
                left: 2.0
            }
        );
        assert_eq!(resume.phase(3.0), Phase::Judging { position: 10.0 });
        assert_eq!(resume.count(0.0), Some(3));
        assert_eq!(resume.count(0.5), Some(3));
        assert_eq!(resume.count(2.5), Some(1));
        assert_eq!(resume.count(3.0), None);
    }

    #[test]
    fn a_countdown_holds_the_song_before_the_replay() {
        let rules = ResumeRules {
            rewind: 2.0,
            countdown: 1.0,
        };
        // At half speed two real seconds replay one second of song.
        let resume = rules.resume(10.0, 0.5, 0.0).unwrap();
        assert_eq!((resume.from(), resume.length()), (9.0, 3.0));
        assert_eq!(
            resume.phase(0.5),
            Phase::Countdown {
                position: 9.0,
                left: 2.5
            }
        );
        let Phase::Replay { position, left } = resume.phase(2.0) else {
            panic!("replaying");
        };
        assert!(close(position, 9.5) && close(left, 1.0));
        let countdown = ResumeRules::COUNTDOWN.resume(10.0, 1.0, 0.0).unwrap();
        assert_eq!(countdown.from(), 10.0);
        assert_eq!(
            countdown.phase(2.9),
            Phase::Countdown {
                position: 10.0,
                left: 3.0 - 2.9
            }
        );
        assert_eq!(countdown.phase(3.0), Phase::Judging { position: 10.0 });
        let immediate = ResumeRules::IMMEDIATE.resume(10.0, 1.0, 0.0).unwrap();
        assert_eq!((immediate.length(), immediate.count(0.0)), (0.0, None));
        assert_eq!(ResumeRules::default(), ResumeRules::REPLAY);
    }

    #[test]
    fn the_replay_stops_at_the_start_of_the_song() {
        let resume = ResumeRules::REPLAY.resume(1.0, 1.0, 0.0).unwrap();
        assert_eq!((resume.from(), resume.length()), (0.0, 1.0));
        // A pause in the lead-in before the song starts rewinds no further.
        let early = ResumeRules::REPLAY.resume(-0.5, 1.0, 0.0).unwrap();
        assert_eq!(early.from(), -0.5);
    }

    #[test]
    fn invalid_rules_rates_and_positions_are_refused() {
        let bad = ResumeRules {
            rewind: -1.0,
            countdown: 0.0,
        };
        assert_eq!(bad.resume(1.0, 1.0, 0.0), Err(PlaybackError::InvalidWait(-1.0)));
        let bad = ResumeRules {
            rewind: 0.0,
            countdown: f64::INFINITY,
        };
        assert_eq!(
            bad.resume(1.0, 1.0, 0.0),
            Err(PlaybackError::InvalidWait(f64::INFINITY))
        );
        assert_eq!(
            ResumeRules::REPLAY.resume(1.0, 0.0, 0.0),
            Err(PlaybackError::InvalidRate(0.0))
        );
        assert!(matches!(
            ResumeRules::REPLAY.resume(f64::NAN, 1.0, 0.0),
            Err(PlaybackError::NotFinite(_))
        ));
        assert!(matches!(
            ResumeRules::REPLAY.resume(1.0, 1.0, f64::NAN),
            Err(PlaybackError::NotFinite(_))
        ));
    }
}
