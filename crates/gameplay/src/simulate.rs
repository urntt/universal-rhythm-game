//! How a run's judgments change when its inputs are judged again under other rules: the simulated score of VISION's
//! results, set beside the real one and never in its place.
//!
//! A host replays the run's recorded inputs into a judge with the other rules, such as a judgment preset with
//! narrower windows (see [`crate::replay`] and [`crate::presets`]), and gives both lists of judgments to [`ring()`] or
//! [`falling()`]. The [`Comparison`] lists every part whose grade changed, in key order, and counts how many got
//! better and worse, so the results screen can show which notes the stricter rules would have cost. The
//! simulation is the host's to label with the rules it used; it is not a run and does not go into the history.
//!
//! ```
//! use urg_gameplay::simulate::compare;
//!
//! let actual = [(1, 0), (2, 1), (3, 2)];
//! let simulated = [(1, 0), (2, 2), (3, 1)];
//! let comparison = compare(actual, simulated);
//! assert_eq!((comparison.better, comparison.worse), (1, 1));
//! assert_eq!(comparison.changes.len(), 2);
//! ```

use std::collections::BTreeMap;

use urg_urc::ObjectId;

use crate::{falling, ring};

/// One part whose grade differs between the run and the simulation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Change<Key, Grade> {
    /// Which part, such as a note's ID.
    pub key: Key,
    /// The grade in the run, or `None` when the run did not judge it.
    pub actual: Option<Grade>,
    /// The grade in the simulation, or `None` when the simulation did not judge it.
    pub simulated: Option<Grade>,
}

impl<Key, Grade: Ord> Change<Key, Grade> {
    /// Whether the simulation graded the part better. Grades order from best to worst, and a part judged on one side
    /// only counts as neither better nor worse.
    pub fn is_better(&self) -> bool {
        matches!((&self.actual, &self.simulated), (Some(actual), Some(simulated)) if simulated < actual)
    }

    /// Whether the simulation graded the part worse.
    pub fn is_worse(&self) -> bool {
        matches!((&self.actual, &self.simulated), (Some(actual), Some(simulated)) if simulated > actual)
    }
}

/// The grades that differ between a run and its simulation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Comparison<Key, Grade> {
    /// Every part whose grade differs, in the order of the keys.
    pub changes: Vec<Change<Key, Grade>>,
    /// How many parts the simulation graded better.
    pub better: usize,
    /// How many parts the simulation graded worse.
    pub worse: usize,
}

/// Lines up `actual` and `simulated` grades by key. When a key comes twice in one list, its last grade counts, as a
/// judge settles each part once.
pub fn compare<Key: Ord + Copy, Grade: Ord + Copy>(
    actual: impl IntoIterator<Item = (Key, Grade)>,
    simulated: impl IntoIterator<Item = (Key, Grade)>,
) -> Comparison<Key, Grade> {
    let mut grades: BTreeMap<Key, (Option<Grade>, Option<Grade>)> = BTreeMap::new();
    for (key, grade) in actual {
        grades.entry(key).or_default().0 = Some(grade);
    }
    for (key, grade) in simulated {
        grades.entry(key).or_default().1 = Some(grade);
    }
    let changes: Vec<Change<Key, Grade>> = grades
        .into_iter()
        .filter(|(_, (actual, simulated))| actual != simulated)
        .map(|(key, (actual, simulated))| Change { key, actual, simulated })
        .collect();
    Comparison {
        better: changes.iter().filter(|change| change.is_better()).count(),
        worse: changes.iter().filter(|change| change.is_worse()).count(),
        changes,
    }
}

/// Compares the judgments of a ring run with those of its simulation, part by part.
pub fn ring(
    actual: &[ring::Judgment],
    simulated: &[ring::Judgment],
) -> Comparison<(ObjectId, ring::Part), ring::Grade> {
    let grades = |judgments: &[ring::Judgment]| {
        judgments
            .iter()
            .map(|judgment| ((judgment.id, judgment.part), judgment.grade))
            .collect::<Vec<_>>()
    };
    compare(grades(actual), grades(simulated))
}

/// Compares the judgments of a judgment-line run with those of its simulation, note by note.
pub fn falling(actual: &[falling::Judgment], simulated: &[falling::Judgment]) -> Comparison<ObjectId, falling::Grade> {
    let grades = |judgments: &[falling::Judgment]| {
        judgments
            .iter()
            .map(|judgment| (judgment.id, judgment.grade))
            .collect::<Vec<_>>()
    };
    compare(grades(actual), grades(simulated))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_changed_grades_are_listed() {
        let comparison = compare([(1, 'a'), (2, 'b')], [(1, 'a'), (2, 'b')]);
        assert!(comparison.changes.is_empty());
        assert_eq!((comparison.better, comparison.worse), (0, 0));
    }

    #[test]
    fn a_part_judged_on_one_side_only_is_listed_but_not_counted() {
        let comparison = compare([(1, 0), (2, 0)], [(1, 0), (3, 1)]);
        assert_eq!(
            comparison.changes,
            [
                Change {
                    key: 2,
                    actual: Some(0),
                    simulated: None
                },
                Change {
                    key: 3,
                    actual: None,
                    simulated: Some(1)
                },
            ]
        );
        assert_eq!((comparison.better, comparison.worse), (0, 0));
    }

    #[test]
    fn the_last_grade_of_a_key_counts() {
        let comparison = compare([(1, 2), (1, 0)], [(1, 0)]);
        assert!(comparison.changes.is_empty());
    }

    #[test]
    fn narrower_windows_cost_grades_in_a_replay() {
        use crate::falling::{KeyJudge, Limits};
        use crate::replay::{Input, play};
        use urg_format_rpe::Rpe;
        use urg_urc::ChartFormat;

        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/samples/rpe/features/chart.json");
        let document = Rpe.import(&std::fs::read(path).unwrap()).unwrap().document;
        let chart = &document.charts[0];
        let mut actual = KeyJudge::new(chart, 1.0).unwrap();
        // Press every note a little late, then let the stricter judge take the same inputs.
        let inputs: Vec<Input> = actual
            .auto_inputs()
            .into_iter()
            .map(|input| match input {
                Input::Press { key, at } => Input::Press { key, at: at + 0.06 },
                Input::Release { key, at } => Input::Release { key, at: at + 0.06 },
                other => other,
            })
            .collect();
        play(&mut actual, &inputs).unwrap();
        actual.finish();
        let mut strict = KeyJudge::with_limits(chart, 1.0, Limits::PHIRA.scaled(0.5)).unwrap();
        play(&mut strict, &inputs).unwrap();
        strict.finish();
        let comparison = falling(actual.judgments(), strict.judgments());
        // A wide window can let one press take a nearby note early, so a stricter judge may also lift a grade.
        assert!(comparison.worse > comparison.better);
        assert_eq!(comparison.better + comparison.worse, comparison.changes.len());
    }

    #[test]
    fn a_ring_run_is_compared_part_by_part() {
        use crate::ring::{Grade, KeyJudge, Part, Rules, Schemes, Strictness};
        use urg_format_simai::Simai;
        use urg_urc::ChartFormat;

        let simai = b"&first=0\n&inote_5=(120){4}1,2h[4:1],E\n";
        let document = Simai.import(simai).unwrap().document;
        let chart = &document.charts[0];
        let run = |rules: Rules| {
            let mut judge = KeyJudge::with_rules(chart, 1.0, Schemes::AUTO, rules).unwrap();
            // The tap is pressed 40 ms late, which the strictest rules do not take.
            judge.press(1, 0.04).unwrap();
            judge.press(2, 0.5).unwrap();
            judge.release(2, 1.0).unwrap();
            judge.finish();
            judge.judgments().to_vec()
        };
        let actual = run(Rules::default());
        let strict = run(Rules {
            strictness: Strictness::Gori,
            ..Rules::default()
        });
        let comparison = ring(&actual, &strict);
        assert_eq!((comparison.better, comparison.worse), (0, 1));
        let change = &comparison.changes[0];
        assert_eq!((change.key.1, change.simulated), (Part::Note, Some(Grade::Miss)));
    }
}
