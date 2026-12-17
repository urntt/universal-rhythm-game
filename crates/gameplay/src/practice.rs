//! Finding the parts of a run to practice.
//!
//! VISION's practice aid lets the player jump to the latest mistake or to where mistakes crowd together, and loop
//! that part. Here a mistake is a judgment at or below a chosen [`Tier`], taken from the judgments of either judge;
//! the host turns the times it gets back into a loop, for example with `urg_playback::Transport`'s A-B loop.
//!
//! ```
//! use urg_gameplay::challenge::Tier;
//! use urg_gameplay::practice::{Stretch, dense_mistakes, latest_mistake};
//!
//! // A run judged as (tier, song time): misses at 10 s, 11 s and 12.5 s, and a Good at 30 s.
//! let run = [(Tier::Perfect, 9.0), (Tier::Miss, 10.0), (Tier::Miss, 11.0), (Tier::Miss, 12.5), (Tier::Good, 30.0)];
//! // Three misses within 4 s of each other.
//! let stretches = dense_mistakes(&run, Tier::Miss, 4.0, 3);
//! assert_eq!(stretches, [Stretch { start: 10.0, end: 12.5, mistakes: 3 }]);
//! assert_eq!(latest_mistake(&run, Tier::Good), Some(30.0));
//! ```
//!
//! The same aid can change the speed as the player practices: a [`Pacer`] speeds up after a run of passes, slows
//! down after a failure and says when the target speed was passed, so that the host can go back to the whole chart.
//! The host decides what counts as a pass, for example a [`crate::challenge::Challenge`] that did not fail.
//!
//! ```
//! use urg_gameplay::practice::{Change, Pace, Pacer};
//!
//! let mut pacer = Pacer::new(Pace { start: 0.5, target: 1.0, step: 0.25, slowest: 0.5, passes: 2 }).unwrap();
//! assert_eq!(pacer.pass(), Change::Same);
//! assert_eq!(pacer.pass(), Change::Rate(0.75));
//! assert_eq!(pacer.fail(), Change::Rate(0.5));
//! ```

use serde::{Deserialize, Serialize};

use crate::challenge::{Graded, Tier};

impl Graded for (Tier, f64) {
    fn tier(&self) -> Tier {
        self.0
    }

    fn at(&self) -> f64 {
        self.1
    }
}

/// A part of a run where mistakes crowd together.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Stretch {
    /// The song time of the first mistake in it.
    pub start: f64,
    /// The song time of the last mistake in it.
    pub end: f64,
    /// How many mistakes it holds.
    pub mistakes: usize,
}

/// The song times of the judgments at or below `mistake`, in time order. Judgments at a time that is not a finite
/// number are left out.
fn mistake_times<J: Graded>(judgments: &[J], mistake: Tier) -> Vec<f64> {
    let mut times: Vec<f64> = judgments
        .iter()
        .filter(|judgment| judgment.tier() >= mistake && judgment.at().is_finite())
        .map(Graded::at)
        .collect();
    times.sort_by(f64::total_cmp);
    times
}

/// The latest song time of a judgment at or below `mistake`, such as [`Tier::Miss`] for the latest Miss, or `None`
/// when there is none.
pub fn latest_mistake<J: Graded>(judgments: &[J], mistake: Tier) -> Option<f64> {
    mistake_times(judgments, mistake).last().copied()
}

/// The parts of a run where at least `count` judgments at or below `mistake` fall within `window` seconds, in time
/// order and joined where they overlap, so each stretch runs from its first mistake to its last. A `count` of 0 is
/// taken as 1.
pub fn dense_mistakes<J: Graded>(judgments: &[J], mistake: Tier, window: f64, count: usize) -> Vec<Stretch> {
    let times = mistake_times(judgments, mistake);
    let count = count.max(1);
    let mut stretches: Vec<Stretch> = Vec::new();
    // Every group of `count` mistakes in a row that fits in the window starts or extends a stretch.
    for (first, last) in (0..times.len()).zip(count - 1..times.len()) {
        if times[last] - times[first] > window {
            continue;
        }
        match stretches.last_mut() {
            Some(stretch) if times[first] <= stretch.end => {
                stretch.end = times[last];
            }
            _ => stretches.push(Stretch {
                start: times[first],
                end: times[last],
                mistakes: 0,
            }),
        }
    }
    for stretch in &mut stretches {
        stretch.mistakes = times
            .iter()
            .filter(|time| (stretch.start..=stretch.end).contains(*time))
            .count();
    }
    stretches
}

/// How a [`Pacer`] changes the speed, as playback rates where 1 is normal speed.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Pace {
    /// The rate to start at.
    pub start: f64,
    /// The rate to reach.
    pub target: f64,
    /// How much a change moves the rate.
    pub step: f64,
    /// The slowest rate a failure goes down to.
    pub slowest: f64,
    /// How many passes in a row speed up, and how many at the target finish; 0 counts as 1.
    pub passes: u32,
}

/// Why a [`Pace`] was refused.
#[derive(Debug, Clone, Copy, PartialEq, thiserror::Error)]
pub enum PaceError {
    /// A rate or the step is not a finite number above zero.
    #[error("the rates and the step must be finite numbers above zero")]
    NotPositive,
    /// The rates are not in order: slowest, then start, then target.
    #[error("the slowest rate must be at most the start, and the start at most the target")]
    OutOfOrder,
}

/// What a pass or a failure did to the speed.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Change {
    /// The rate stays.
    Same,
    /// The rate is now this.
    Rate(f64),
    /// The player passed often enough at the target rate.
    Reached,
}

/// Speeds practice up after passes in a row and down after a failure, as VISION's quick practice aid does.
///
/// Every [`Pace::passes`] passes in a row move the rate up by [`Pace::step`], never past the target; a failure
/// starts the count again and moves the rate down by a step, never below [`Pace::slowest`]. Once the rate is at the
/// target, that many passes in a row give [`Change::Reached`], and later passes give it again.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Pacer {
    pace: Pace,
    rate: f64,
    streak: u32,
}

impl Pacer {
    /// A pacer at the start rate of `pace`.
    ///
    /// # Errors
    ///
    /// Returns [`PaceError::NotPositive`] when a rate or the step is not a finite number above zero, and
    /// [`PaceError::OutOfOrder`] when the slowest rate is above the start or the start above the target.
    pub fn new(pace: Pace) -> Result<Self, PaceError> {
        let values = [pace.start, pace.target, pace.step, pace.slowest];
        if !values.iter().all(|value| value.is_finite() && *value > 0.0) {
            return Err(PaceError::NotPositive);
        }
        if pace.slowest > pace.start || pace.start > pace.target {
            return Err(PaceError::OutOfOrder);
        }
        Ok(Self {
            pace,
            rate: pace.start,
            streak: 0,
        })
    }

    /// The rate to play the next attempt at.
    pub const fn rate(&self) -> f64 {
        self.rate
    }

    /// The passes in a row since the last change of rate or failure.
    pub const fn streak(&self) -> u32 {
        self.streak
    }

    /// The pace.
    pub const fn pace(&self) -> Pace {
        self.pace
    }

    /// Counts a passed attempt.
    pub fn pass(&mut self) -> Change {
        self.streak = self.streak.saturating_add(1);
        if self.streak < self.pace.passes.max(1) {
            return Change::Same;
        }
        if self.rate >= self.pace.target {
            return Change::Reached;
        }
        self.streak = 0;
        self.rate = (self.rate + self.pace.step).min(self.pace.target);
        Change::Rate(self.rate)
    }

    /// Counts a failed attempt.
    pub fn fail(&mut self) -> Change {
        self.streak = 0;
        let slower = (self.rate - self.pace.step).max(self.pace.slowest);
        if slower == self.rate {
            return Change::Same;
        }
        self.rate = slower;
        Change::Rate(slower)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn pace() -> Pace {
        Pace {
            start: 0.75,
            target: 1.0,
            step: 0.125,
            slowest: 0.5,
            passes: 2,
        }
    }

    #[test]
    fn passes_speed_up_failures_slow_down_and_the_target_finishes() {
        let mut pacer = Pacer::new(pace()).unwrap();
        assert_eq!((pacer.rate(), pacer.pace()), (0.75, pace()));
        assert_eq!(pacer.pass(), Change::Same);
        assert_eq!(pacer.streak(), 1);
        // A failure starts the count again.
        assert_eq!(pacer.fail(), Change::Rate(0.625));
        assert_eq!(pacer.fail(), Change::Rate(0.5));
        assert_eq!(pacer.fail(), Change::Same);
        for rate in [0.625, 0.75, 0.875, 1.0] {
            assert_eq!(pacer.pass(), Change::Same);
            assert_eq!(pacer.pass(), Change::Rate(rate));
            assert_eq!(pacer.streak(), 0);
        }
        assert_eq!(pacer.pass(), Change::Same);
        assert_eq!(pacer.pass(), Change::Reached);
        assert_eq!(pacer.pass(), Change::Reached);
        // A step past the target stops at it.
        let mut pacer = Pacer::new(Pace {
            step: 0.5,
            passes: 0,
            ..pace()
        })
        .unwrap();
        assert_eq!(pacer.pass(), Change::Rate(1.0));
        assert_eq!(pacer.pass(), Change::Reached);
    }

    #[test]
    fn a_pace_needs_positive_rates_in_order() {
        for pace in [
            Pace { step: 0.0, ..pace() },
            Pace {
                slowest: f64::NAN,
                ..pace()
            },
            Pace {
                target: f64::INFINITY,
                ..pace()
            },
        ] {
            assert_eq!(Pacer::new(pace), Err(PaceError::NotPositive));
        }
        for pace in [Pace { start: 0.4, ..pace() }, Pace { start: 1.5, ..pace() }] {
            assert_eq!(Pacer::new(pace), Err(PaceError::OutOfOrder));
        }
        let json = r#"{"start": 0.5, "target": 1, "step": 0.25, "slowest": 0.25, "passes": 3}"#;
        let read: Pace = serde_json::from_str(json).unwrap();
        assert_eq!(read.passes, 3);
    }

    #[test]
    fn overlapping_groups_join_into_one_stretch() {
        let run = [
            (Tier::Miss, 1.0),
            (Tier::Bad, 2.0),
            (Tier::Miss, 3.0),
            (Tier::Miss, 4.5),
            (Tier::Great, 5.0),
            (Tier::Miss, 20.0),
            (Tier::Miss, 21.0),
        ];
        assert_eq!(
            dense_mistakes(&run, Tier::Bad, 2.0, 2),
            [
                Stretch {
                    start: 1.0,
                    end: 4.5,
                    mistakes: 4
                },
                Stretch {
                    start: 20.0,
                    end: 21.0,
                    mistakes: 2
                },
            ]
        );
        // Only Misses, three within 2 s: none.
        assert!(dense_mistakes(&run, Tier::Miss, 2.0, 3).is_empty());
        // A Great counts once mistakes start at Greats.
        assert_eq!(dense_mistakes(&run, Tier::Great, 1.0, 2)[1].end, 5.0);
        assert_eq!(dense_mistakes(&run, Tier::Miss, 0.0, 0).len(), 5);
        assert_eq!(latest_mistake(&run, Tier::Great), Some(21.0));
        assert_eq!(latest_mistake(&run[..1], Tier::Critical), Some(1.0));
        assert_eq!(latest_mistake(&run[4..5], Tier::Good), None);
        assert!(dense_mistakes(&[] as &[(Tier, f64)], Tier::Miss, 1.0, 1).is_empty());
    }

    #[test]
    fn judgments_need_not_come_in_time_order() {
        let run = [(Tier::Miss, 5.0), (Tier::Miss, f64::NAN), (Tier::Miss, 4.0)];
        assert_eq!(
            dense_mistakes(&run, Tier::Miss, 1.0, 2),
            [Stretch {
                start: 4.0,
                end: 5.0,
                mistakes: 2
            }]
        );
        assert_eq!(latest_mistake(&run, Tier::Miss), Some(5.0));
    }

    proptest! {
        #[test]
        fn stretches_hold_enough_mistakes_and_do_not_overlap(
            times in proptest::collection::vec(0.0_f64..60.0, 0..40),
            window in 0.0_f64..10.0,
            count in 1_usize..6,
        ) {
            let run: Vec<(Tier, f64)> = times.iter().map(|time| (Tier::Miss, *time)).collect();
            let stretches = dense_mistakes(&run, Tier::Miss, window, count);
            for pair in stretches.windows(2) {
                prop_assert!(pair[0].end < pair[1].start);
            }
            for stretch in &stretches {
                prop_assert!(stretch.mistakes >= count && stretch.start <= stretch.end);
            }
            let total: usize = stretches.iter().map(|stretch| stretch.mistakes).sum();
            prop_assert!(total <= times.len());
        }
    }
}
