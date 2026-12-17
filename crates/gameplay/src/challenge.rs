//! Fail conditions of a challenge, checked judgment by judgment.
//!
//! VISION's challenge mode lets the player fail a run on a Miss, a broken combo, a grade below a chosen tier, too
//! many misses or an empty life bar, and pick what happens then. A [`Challenge`] takes the judgments of either judge
//! as they come and tells when the first condition fails; what the game does next (end, pause, retry, keep playing
//! and mark the run) is the host's choice. Targets that are only known at the end, such as a full combo, a rank or
//! a score, are [`Goal`]s, checked when the run ends.
//!
//! Grades of both kinds of chart are put on one ladder of [`Tier`]s, best first, so one set of conditions works for
//! either:
//!
//! | Tier | Ring chart | Judgment-line chart |
//! | --- | --- | --- |
//! | [`Tier::Critical`] | Critical Perfect | none |
//! | [`Tier::Perfect`] | 2nd and 3rd-band Perfect | Perfect |
//! | [`Tier::Great`] | every Great | none |
//! | [`Tier::Good`] | Good | Good |
//! | [`Tier::Bad`] | none | Bad |
//! | [`Tier::Miss`] | Miss | Miss |
//!
//! A Bad or a Miss breaks the combo, as both judges count it.
//!
//! ```
//! use urg_gameplay::challenge::{Challenge, Condition, Tier};
//!
//! // Fail on the second miss.
//! let mut challenge = Challenge::new(vec![Condition::MaxMisses { count: 1 }]);
//! assert_eq!(challenge.add(Tier::Miss, 1.0), None);
//! assert_eq!(challenge.add(Tier::Perfect, 2.0), None);
//! let failure = challenge.add(Tier::Miss, 3.0).unwrap();
//! assert_eq!((failure.condition, failure.judgment, failure.at), (0, 2, 3.0));
//! assert_eq!(challenge.failure(), Some(failure));
//! ```

use serde::{Deserialize, Serialize};

use crate::{falling, ring};

/// A grade on the ladder shared by ring and judgment-line charts, best first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Tier {
    /// A ring Critical Perfect.
    Critical,
    /// A Perfect that is not a ring Critical Perfect.
    Perfect,
    /// A ring Great.
    Great,
    /// A Good.
    Good,
    /// A judgment-line Bad.
    Bad,
    /// A Miss.
    Miss,
}

impl Tier {
    /// Every tier, best first.
    pub const ALL: [Self; 6] = [
        Self::Critical,
        Self::Perfect,
        Self::Great,
        Self::Good,
        Self::Bad,
        Self::Miss,
    ];

    /// Whether a judgment of this tier breaks the combo.
    pub const fn breaks_combo(self) -> bool {
        matches!(self, Self::Bad | Self::Miss)
    }
}

impl From<ring::Grade> for Tier {
    fn from(grade: ring::Grade) -> Self {
        match grade {
            ring::Grade::CriticalPerfect => Self::Critical,
            ring::Grade::Perfect2 | ring::Grade::Perfect3 => Self::Perfect,
            ring::Grade::Great1 | ring::Grade::Great2 | ring::Grade::Great3 => Self::Great,
            ring::Grade::Good => Self::Good,
            ring::Grade::Miss => Self::Miss,
        }
    }
}

impl From<falling::Grade> for Tier {
    fn from(grade: falling::Grade) -> Self {
        match grade {
            falling::Grade::Perfect => Self::Perfect,
            falling::Grade::Good => Self::Good,
            falling::Grade::Bad => Self::Bad,
            falling::Grade::Miss => Self::Miss,
        }
    }
}

/// A judgment a [`Challenge`] can check: its tier and when it was made.
pub trait Graded {
    /// The judgment's tier.
    fn tier(&self) -> Tier;
    /// The song time at which the judgment was made.
    fn at(&self) -> f64;
}

impl Graded for ring::Judgment {
    fn tier(&self) -> Tier {
        self.grade.into()
    }

    fn at(&self) -> f64 {
        self.at
    }
}

impl Graded for falling::Judgment {
    fn tier(&self) -> Tier {
        self.grade.into()
    }

    fn at(&self) -> f64 {
        self.at
    }
}

/// How a life bar moves. Life starts at `start`, changes by the amount of each judgment's tier and stays at or below
/// `max`; the run fails when it reaches 0. Read from JSON, each field left out takes its value in
/// [`Life::DEFAULT`].
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Life {
    /// Life at the start of the run.
    pub start: f64,
    /// The most life the bar holds.
    pub max: f64,
    /// The change for each tier, in the order of [`Tier::ALL`].
    pub changes: [f64; 6],
}

impl Life {
    /// A bar of 100 that a Critical Perfect or a Perfect fills by 1, a Great leaves, and a Good, a Bad and a Miss
    /// empty by 2, 5 and 10, so that ten Misses in a row end a run that has not lost any life.
    pub const DEFAULT: Self = Self {
        start: 100.0,
        max: 100.0,
        changes: [1.0, 1.0, 0.0, -2.0, -5.0, -10.0],
    };

    /// The change for a judgment of `tier`.
    pub const fn change(&self, tier: Tier) -> f64 {
        self.changes[tier as usize]
    }
}

impl Default for Life {
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// A way to fail a challenge.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Condition {
    /// Fails on the first Miss.
    NoMiss,
    /// Fails on the first judgment that breaks the combo (Full Combo).
    NoComboBreak,
    /// Fails on the first judgment below `tier`: [`Tier::Perfect`] asks for All Perfect, and [`Tier::Critical`]
    /// for All Perfect+ on ring charts.
    AtLeast {
        /// The lowest tier that keeps the challenge going.
        tier: Tier,
    },
    /// Fails once more than `count` judgments break the combo.
    MaxMisses {
        /// How many combo breaks are allowed.
        count: u32,
    },
    /// Fails when the life bar is empty.
    Life(Life),
}

/// A target of a challenge that is only known to be met when the run ends: the AP, FC, rank, score and personal
/// best of VISION's challenge mode.
///
/// A rank or a personal best is a [`Goal::Score`] with that rank's floor or the best score; the score is the one the
/// mode shows, such as a ring chart's achievement in percent or a judgment-line chart's score.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Goal {
    /// Nothing broke the combo.
    FullCombo,
    /// Every judgment is a Perfect or better.
    AllPerfect,
    /// Every judgment is a Critical: a ring chart's AP+. Judgment-line charts have no Criticals, so only a run with
    /// no judgments meets it there.
    AllCritical,
    /// The score is at least this.
    Score {
        /// The lowest score that meets the goal.
        at_least: f64,
    },
}

impl Goal {
    /// Whether a run with these `judgments` and this `score` met the goal. Judgments still to come are not
    /// counted, so ask once the run is over.
    pub fn is_met<J: Graded>(&self, judgments: &[J], score: f64) -> bool {
        let all_at_least = |tier: Tier| judgments.iter().all(|judgment| judgment.tier() <= tier);
        match *self {
            Self::FullCombo => judgments.iter().all(|judgment| !judgment.tier().breaks_combo()),
            Self::AllPerfect => all_at_least(Tier::Perfect),
            Self::AllCritical => all_at_least(Tier::Critical),
            Self::Score { at_least } => score >= at_least,
        }
    }
}

/// When and why a challenge failed.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Failure {
    /// The index of the condition that failed.
    pub condition: usize,
    /// The index of the judgment that failed it, counted from the first judgment added.
    pub judgment: usize,
    /// The song time of that judgment.
    pub at: f64,
}

/// Fail conditions checked against judgments as they come. Life and the count of combo breaks keep going after a
/// failure, so a run that goes on after failing still shows them.
#[derive(Debug, Clone, PartialEq)]
pub struct Challenge {
    conditions: Vec<Condition>,
    judged: usize,
    misses: u32,
    life: Option<(Life, f64)>,
    failure: Option<Failure>,
}

impl Challenge {
    /// A challenge with `conditions` and no judgments yet. With more than one life bar, the first one counts.
    pub fn new(conditions: Vec<Condition>) -> Self {
        let life = conditions.iter().find_map(|condition| match condition {
            Condition::Life(life) => Some((*life, life.start.min(life.max))),
            _ => None,
        });
        Self {
            conditions,
            judged: 0,
            misses: 0,
            life,
            failure: None,
        }
    }

    /// A challenge with `conditions` that has seen `judgments`, as after rebuilding it when a pause rewinds play.
    pub fn of<J: Graded>(conditions: Vec<Condition>, judgments: &[J]) -> Self {
        let mut challenge = Self::new(conditions);
        challenge.extend(judgments);
        challenge
    }

    /// The conditions.
    pub fn conditions(&self) -> &[Condition] {
        &self.conditions
    }

    /// Adds a judgment of `tier` made at `at`, and returns the failure when this judgment is the one that fails the
    /// challenge. Once failed, a challenge stays failed at its first failure.
    pub fn add(&mut self, tier: Tier, at: f64) -> Option<Failure> {
        let judgment = self.judged;
        self.judged += 1;
        if tier.breaks_combo() {
            self.misses = self.misses.saturating_add(1);
        }
        if let Some((bar, current)) = self.life.as_mut() {
            *current = (*current + bar.change(tier)).min(bar.max).max(0.0);
        }
        if self.failure.is_some() {
            return None;
        }
        let failed = self.conditions.iter().position(|condition| match condition {
            Condition::NoMiss => tier == Tier::Miss,
            Condition::NoComboBreak => tier.breaks_combo(),
            Condition::AtLeast { tier: lowest } => tier > *lowest,
            Condition::MaxMisses { count } => self.misses > *count,
            Condition::Life(_) => self.life.is_some_and(|(_, life)| life <= 0.0),
        })?;
        self.failure = Some(Failure {
            condition: failed,
            judgment,
            at,
        });
        self.failure
    }

    /// Adds each of `judgments` in turn, and returns the failure if one of them fails the challenge.
    pub fn extend<J: Graded>(&mut self, judgments: &[J]) -> Option<Failure> {
        judgments
            .iter()
            .filter_map(|judgment| self.add(judgment.tier(), judgment.at()))
            .last()
    }

    /// The first failure, if the challenge has failed.
    pub const fn failure(&self) -> Option<Failure> {
        self.failure
    }

    /// How many judgments have been added.
    pub const fn judged(&self) -> usize {
        self.judged
    }

    /// How many judgments broke the combo.
    pub const fn misses(&self) -> u32 {
        self.misses
    }

    /// The life left, when a condition has a life bar.
    pub fn life(&self) -> Option<f64> {
        self.life.map(|(_, life)| life)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use urg_urc::ChartFormat;

    #[test]
    fn each_condition_fails_on_its_own_judgment() {
        let tiers = [
            Tier::Critical,
            Tier::Perfect,
            Tier::Great,
            Tier::Good,
            Tier::Bad,
            Tier::Miss,
        ];
        let cases = [
            (Condition::NoMiss, Some(5)),
            (Condition::NoComboBreak, Some(4)),
            (Condition::AtLeast { tier: Tier::Critical }, Some(1)),
            (Condition::AtLeast { tier: Tier::Perfect }, Some(2)),
            (Condition::AtLeast { tier: Tier::Miss }, None),
            (Condition::MaxMisses { count: 1 }, Some(5)),
            (Condition::MaxMisses { count: 2 }, None),
        ];
        for (condition, expected) in cases {
            let mut challenge = Challenge::new(vec![condition]);
            for (index, tier) in tiers.into_iter().enumerate() {
                challenge.add(tier, index as f64);
            }
            assert_eq!(
                challenge.failure().map(|failure| failure.judgment),
                expected,
                "{condition:?}"
            );
            assert_eq!(challenge.misses(), 2);
        }
    }

    #[test]
    fn falling_grades_take_their_tiers_and_the_conditions_read_back() {
        let tiers: Vec<Tier> = [
            falling::Grade::Perfect,
            falling::Grade::Good,
            falling::Grade::Bad,
            falling::Grade::Miss,
        ]
        .into_iter()
        .map(Tier::from)
        .collect();
        assert_eq!(tiers, [Tier::Perfect, Tier::Good, Tier::Bad, Tier::Miss]);
        let conditions = vec![Condition::NoMiss, Condition::MaxMisses { count: 3 }];
        assert_eq!(Challenge::new(conditions.clone()).conditions(), conditions.as_slice());
    }

    #[test]
    fn goals_are_met_by_the_whole_run() {
        let clean = [(Tier::Critical, 1.0), (Tier::Perfect, 2.0)];
        let good = [(Tier::Critical, 1.0), (Tier::Good, 2.0)];
        let missed = [(Tier::Critical, 1.0), (Tier::Miss, 2.0)];
        let cases = [
            (Goal::FullCombo, [true, true, false]),
            (Goal::AllPerfect, [true, false, false]),
            (Goal::AllCritical, [false, false, false]),
            (Goal::Score { at_least: 97.0 }, [true, true, true]),
            (Goal::Score { at_least: 99.0 }, [false, false, false]),
        ];
        for (goal, expected) in cases {
            let met = [&clean[..], &good, &missed].map(|run| goal.is_met(run, 98.0));
            assert_eq!(met, expected, "{goal:?}");
        }
        assert!(Goal::AllCritical.is_met::<(Tier, f64)>(&[], 0.0));
        let read: Vec<Goal> =
            serde_json::from_str(r#"[{"kind": "all_perfect"}, {"kind": "score", "at_least": 100.5}]"#).expect("goals");
        assert_eq!(read, [Goal::AllPerfect, Goal::Score { at_least: 100.5 }]);
    }

    #[test]
    fn the_first_condition_to_fail_is_kept() {
        let mut challenge = Challenge::new(vec![Condition::NoMiss, Condition::NoComboBreak]);
        assert_eq!(challenge.add(Tier::Perfect, 0.5), None);
        let failure = challenge.add(Tier::Miss, 1.5).expect("a miss fails both");
        assert_eq!((failure.condition, failure.judgment, failure.at), (0, 1, 1.5));
        assert_eq!(challenge.add(Tier::Miss, 2.5), None);
        assert_eq!(challenge.failure(), Some(failure));
        assert_eq!((challenge.judged(), challenge.misses()), (3, 2));
    }

    #[test]
    fn life_fills_up_to_its_bar_and_fails_when_empty() {
        let life = Life {
            start: 15.0,
            max: 20.0,
            changes: [3.0, 1.0, 0.0, -1.0, -5.0, -10.0],
        };
        let mut challenge = Challenge::new(vec![Condition::NoComboBreak, Condition::Life(life)]);
        challenge.add(Tier::Critical, 0.0);
        challenge.add(Tier::Critical, 1.0);
        assert_eq!(challenge.life(), Some(20.0));
        assert_eq!(challenge.add(Tier::Good, 2.0), None);
        assert_eq!(challenge.life(), Some(19.0));
        // The first Miss fails the Full Combo condition; life goes on.
        assert_eq!(challenge.add(Tier::Miss, 3.0).map(|failure| failure.condition), Some(0));
        challenge.add(Tier::Miss, 4.0);
        assert_eq!(challenge.life(), Some(0.0));
        assert_eq!(challenge.failure().map(|failure| failure.judgment), Some(3));
        let mut alone = Challenge::new(vec![Condition::Life(life)]);
        for (index, tier) in [Tier::Miss, Tier::Good].into_iter().enumerate() {
            assert_eq!(alone.add(tier, index as f64), None);
        }
        assert_eq!(alone.life(), Some(4.0));
        assert_eq!(alone.add(Tier::Bad, 2.0).map(|failure| failure.judgment), Some(2));
        assert!(Challenge::new(vec![Condition::NoMiss]).life().is_none());
    }

    #[test]
    fn grades_of_both_charts_find_their_tier() {
        assert!(
            ring::Grade::ALL
                .windows(2)
                .all(|pair| Tier::from(pair[0]) <= Tier::from(pair[1]))
        );
        assert_eq!(Tier::from(ring::Grade::Perfect3), Tier::Perfect);
        assert_eq!(Tier::from(falling::Grade::Bad), Tier::Bad);
        assert!(Tier::from(falling::Grade::Bad).breaks_combo());
        assert!(!Tier::from(falling::Grade::Good).breaks_combo());
        assert!(!Tier::from(ring::Grade::Good).breaks_combo());
        assert_eq!(Tier::ALL.map(|tier| Life::DEFAULT.change(tier))[5], -10.0);
    }

    #[test]
    fn judges_give_judgments_a_challenge_can_check() {
        let simai = b"&first=0\n&inote_5=(120){4}1,1,1,E\n";
        let chart = &urg_format_simai::Simai
            .import(simai)
            .expect("the chart reads")
            .document
            .charts[0];
        let mut judge = ring::KeyJudge::new(chart, 1.0, ring::Schemes::AUTO).expect("a judge");
        judge.press(1, 0.0).expect("a press");
        judge.release(1, 0.05).expect("a release");
        judge.finish();
        let challenge = Challenge::of(vec![Condition::NoMiss], judge.judgments());
        let failure = challenge.failure().expect("two notes were missed");
        assert_eq!(failure.judgment, 1);
        assert_eq!(failure.at, judge.judgments()[1].at);
        let rpe = br#"{"META": {"RPEVersion": 150, "offset": 0}, "BPMList": [{"bpm": 120, "startTime": [0, 0, 1]}],
          "judgeLineList": [{"notes": [{"type": 1, "startTime": [1, 0, 1], "endTime": [1, 0, 1], "positionX": 0,
          "above": 1, "isFake": 0, "speed": 1, "size": 1, "yOffset": 0, "visibleTime": 999, "alpha": 255}],
          "eventLayers": []}]}"#;
        let chart = &urg_format_rpe::Rpe
            .import(rpe)
            .expect("the chart reads")
            .document
            .charts[0];
        let mut judge = falling::KeyJudge::new(chart, 1.0).expect("a judge");
        judge.press(0.5).expect("a press");
        judge.release(0.6).expect("a release");
        judge.finish();
        let mut challenge = Challenge::new(vec![Condition::AtLeast { tier: Tier::Perfect }]);
        assert_eq!(challenge.extend(judge.judgments()), None);
        assert_eq!(challenge.judged(), 1);
    }

    #[test]
    fn conditions_read_from_json() {
        let conditions: Vec<Condition> = serde_json::from_str(
            r#"[{"kind": "no_miss"}, {"kind": "at_least", "tier": "great"}, {"kind": "max_misses", "count": 3},
                {"kind": "life", "start": 50}]"#,
        )
        .expect("the conditions read");
        assert_eq!(conditions[1], Condition::AtLeast { tier: Tier::Great });
        assert_eq!(
            conditions[3],
            Condition::Life(Life {
                start: 50.0,
                ..Life::DEFAULT
            })
        );
    }
}
