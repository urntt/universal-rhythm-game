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

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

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
