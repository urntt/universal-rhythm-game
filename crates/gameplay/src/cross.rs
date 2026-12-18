//! Scores a play of a ring chart converted to judgment lines as the source ring chart, as VISION's cross-mode
//! scoring describes.
//!
//! A converted chart is played with [`crate::falling::KeyJudge`], whose score is the target mode's. This module
//! reads the same judgments again against the source chart, through what the conversion made of each source note,
//! and gives a [`ring::Score`] of the source chart:
//!
//! - [`Scoring::Source`] counts each source note once: a Tap, Touch or Hold takes the grade of the note it became,
//!   and each slide path the grade of its Drags ([`ring::Grade::of_check_points`]);
//! - [`Scoring::Mixed`] counts each Drag of a slide path in the combo on its own, while the Drags share the path's
//!   score ([`ring::Score::add_check_points`]).
//!
//! The judgments are carried over, not judged again, so the result is an actual score and not a simulated one. A
//! judgment-line grade becomes the ring grade [`grade_of`] gives.
//!
//! The other way round, [`line_source_score`] scores a play of a judgment-line chart converted to a ring against
//! the source lines, on the 1 000 000 scale.
//!
//! The same play can also be shown on the other scoring system: [`million_score`] puts a ring play on the
//! 1 000 000 scale and [`achievement_score`] gives a judgment-line play an achievement.

use std::collections::{HashMap, HashSet};

use urg_urc::ring::{RingNoteKind, SlideHead};
use urg_urc::{Chart, ObjectId};

use crate::{falling, ring};

/// How a play of a converted chart is scored against its source chart.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Scoring {
    /// Each source note is one judgment, and a slide path is graded from its Drags as a whole.
    #[default]
    Source,
    /// Each Drag of a slide path is a judgment of its own, and the Drags share the path's score: the two ends weigh
    /// `end_weight` and every other Drag 1 ([`ring::check_point_weights`]).
    Mixed {
        /// The weight of each end of a path.
        end_weight: u32,
    },
}

/// The Drags one path of a source slide became, in order along the path.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Path<'points> {
    /// The ID of the source slide.
    pub source: ObjectId,
    /// Which path of the slide, from 0.
    pub track: usize,
    /// The IDs of the Drags.
    pub points: &'points [ObjectId],
}

/// The score of a play against its source chart.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceScore {
    /// The score, out of the source parts that were played.
    pub score: ring::Score,
    /// How many judged parts of the source chart (notes, slide heads and paths) made no note that was judged, and
    /// so are left out of the score, such as notes the conversion merged into others.
    pub unplayed: usize,
}

/// The ring grade a judgment-line grade counts as: a Perfect as a Critical Perfect, a Good as a 1st-band Great, a
/// Bad as a Good and a Miss as a Miss. The windows of the two modes do not line up, so this follows how much of a
/// note's score each grade earns in its own mode.
#[must_use]
pub const fn grade_of(grade: falling::Grade) -> ring::Grade {
    match grade {
        falling::Grade::Perfect => ring::Grade::CriticalPerfect,
        falling::Grade::Good => ring::Grade::Great1,
        falling::Grade::Bad => ring::Grade::Good,
        falling::Grade::Miss => ring::Grade::Miss,
    }
}

/// Which way a press `offset` seconds from its note missed its time: early when negative, late when positive.
#[must_use]
pub fn timing_of(offset: Option<f64>) -> Option<ring::Timing> {
    match offset? {
        offset if offset < 0.0 => Some(ring::Timing::Fast),
        offset if offset > 0.0 => Some(ring::Timing::Late),
        _ => None,
    }
}

/// The judgment-line grade a ring grade counts as on the 1 000 000 scale: a Critical Perfect or Perfect as a
/// Perfect, a Great or Good as a Good and a Miss as a Miss. A ring Good keeps the combo and earns half a note, so it
/// is closer to a Good than to a Bad, which earns nothing and breaks the combo.
#[must_use]
pub const fn falling_grade_of(grade: ring::Grade) -> falling::Grade {
    match grade.group() {
        ring::Group::CriticalPerfect | ring::Group::Perfect => falling::Grade::Perfect,
        ring::Group::Great | ring::Group::Good => falling::Grade::Good,
        ring::Group::Miss => falling::Grade::Miss,
    }
}

/// A ring play on the 1 000 000 scale of judgment-line charts, so a result can show it beside the achievement, as
/// VISION's scoring systems describe: every judged part of the chart counts as one note out of `part_count`,
/// whatever its kind, with its grade as [`falling_grade_of`] gives it.
///
/// ```
/// use urg_gameplay::cross::million_score;
/// use urg_gameplay::ring::{Grade, Judgment, Kind, Part};
/// use urg_urc::ObjectId;
///
/// let judgment = |grade| Judgment {
///     id: ObjectId(1),
///     part: Part::Note,
///     kind: Kind::Tap,
///     grade,
///     timing: None,
///     at: 0.0,
///     offset: None,
/// };
/// let score = million_score(2, &[judgment(Grade::Perfect2), judgment(Grade::Great1)]);
/// // One Perfect and one Good, both in the combo.
/// assert_eq!(score.score(), 1_000_000 * 9 / 10 * 165 / 200 + 100_000);
/// ```
#[must_use]
pub fn million_score(part_count: usize, judgments: &[ring::Judgment]) -> falling::Score {
    let mut score = falling::Score::new(part_count);
    for judgment in judgments {
        let is_early = judgment.timing.map(|timing| timing == ring::Timing::Fast);
        score.add_grade(falling_grade_of(judgment.grade), is_early);
    }
    score
}

/// A judgment-line play as an achievement, the other way round from [`million_score`]: every note of the chart
/// counts as a Tap out of `note_count`, with its grade as [`grade_of`] gives it, so the notes weigh alike as they
/// do on the 1 000 000 scale.
#[must_use]
pub fn achievement_score(note_count: usize, judgments: &[falling::Judgment]) -> ring::Score {
    let mut score = ring::Score::new(&vec![ring::Kind::Tap; note_count]);
    for judgment in judgments {
        score.add(ring::Kind::Tap, grade_of(judgment.grade), timing_of(judgment.offset));
    }
    score
}

/// One judged part of the source chart, at the song time it was settled.
enum Part {
    One(ring::Kind, ring::Grade, Option<ring::Timing>),
    Points(ring::Kind, Vec<ring::CheckPoint>),
}

/// Scores `judgments` of the converted chart against the ring notes of `source`. `origins` pairs each note of the
/// converted chart with the source note it was made from, in the order the conversion made them, and `paths` lists
/// the Drags of each slide path. The first judged note a source note made that is not a Drag of a path is the note
/// itself, or the slide's head. The parts are added in the order they were settled, so the combo follows play.
///
/// ```
/// use urg_gameplay::cross::{Scoring, source_score};
/// use urg_gameplay::falling::{Grade, Judgment};
/// use urg_urc::{Chart, ObjectId};
///
/// let document = urg_urc::package::parse_document_with_diagnostics(
///     br#"{"format": "urc", "version": "0.1", "metadata": {"title": "Test"}, "charts": [
///         {"id": "c", "timing": {"tempo": [{"beat": "0", "bpm": "120"}]},
///          "ring": {"notes": [{"id": 1, "beat": "0", "type": "tap", "key": 1}]}}
///     ]}"#,
/// )
/// .unwrap()
/// .document;
/// let source: &Chart = &document.charts[0];
/// let judgments = [Judgment { id: ObjectId(10), line: 0, grade: Grade::Good, at: 0.1, offset: Some(0.1) }];
/// let played = source_score(source, &[(ObjectId(10), ObjectId(1))], &[], &judgments, Scoring::Source);
/// assert_eq!(played.unplayed, 0);
/// // A Good is a Great, which earns 80% of a Tap.
/// assert!((played.score.achievement() - 80.0).abs() < 1e-9);
/// assert_eq!(played.score.fast_late(), (0, 1));
/// ```
#[must_use]
pub fn source_score(
    source: &Chart,
    origins: &[(ObjectId, ObjectId)],
    paths: &[Path<'_>],
    judgments: &[falling::Judgment],
    scoring: Scoring,
) -> SourceScore {
    let judged: HashMap<ObjectId, &falling::Judgment> =
        judgments.iter().map(|judgment| (judgment.id, judgment)).collect();
    let drags: HashSet<ObjectId> = paths.iter().flat_map(|path| path.points.iter().copied()).collect();
    let mut made: HashMap<ObjectId, Vec<ObjectId>> = HashMap::new();
    for &(note, from) in origins {
        made.entry(from).or_default().push(note);
    }
    let path_of: HashMap<(ObjectId, usize), &[ObjectId]> = paths
        .iter()
        .map(|path| ((path.source, path.track), path.points))
        .collect();

    let mut parts: Vec<(f64, Part)> = Vec::new();
    let mut unplayed = 0;
    let mut one = |id: ObjectId, kind: ring::Kind, parts: &mut Vec<(f64, Part)>| {
        let judgment = made
            .get(&id)
            .into_iter()
            .flatten()
            .filter(|note| !drags.contains(note))
            .find_map(|note| judged.get(note));
        match judgment {
            Some(judgment) => parts.push((
                judgment.at,
                Part::One(kind, grade_of(judgment.grade), timing_of(judgment.offset)),
            )),
            None => unplayed += 1,
        }
    };
    let mut path_parts = Vec::new();
    for note in source.ring.iter().flat_map(|ring| &ring.notes) {
        let or_break = |kind: ring::Kind, is_break: bool| if is_break { ring::Kind::Break } else { kind };
        let is_break = note.modifiers.is_break;
        match &note.kind {
            RingNoteKind::Tap { .. } => one(note.id, or_break(ring::Kind::Tap, is_break), &mut parts),
            RingNoteKind::Touch { .. } => one(note.id, or_break(ring::Kind::Touch, is_break), &mut parts),
            RingNoteKind::Hold { .. } | RingNoteKind::TouchHold { .. } => {
                one(note.id, or_break(ring::Kind::Hold, is_break), &mut parts);
            }
            RingNoteKind::Slide { head, tracks, .. } => {
                if !matches!(head, SlideHead::Hidden { .. }) {
                    one(note.id, or_break(ring::Kind::Tap, is_break), &mut parts);
                }
                for (track, path) in tracks.iter().enumerate() {
                    let kind = or_break(ring::Kind::Slide, path.modifiers.is_break);
                    path_parts.push((kind, path_of.get(&(note.id, track)).copied()));
                }
            }
            RingNoteKind::Raw { .. } => {}
        }
    }
    for (kind, points) in path_parts {
        let settled: Option<Vec<&falling::Judgment>> = points
            .filter(|points| !points.is_empty())
            .and_then(|points| points.iter().map(|point| judged.get(point).copied()).collect());
        let Some(settled) = settled else {
            unplayed += 1;
            continue;
        };
        let at = settled
            .iter()
            .map(|judgment| judgment.at)
            .fold(f64::NEG_INFINITY, f64::max);
        let hits: Vec<bool> = settled
            .iter()
            .map(|judgment| judgment.grade != falling::Grade::Miss)
            .collect();
        let part = match scoring {
            Scoring::Source => Part::One(kind, ring::Grade::of_check_points(&hits), None),
            Scoring::Mixed { end_weight } => {
                let weights = ring::check_point_weights(hits.len(), end_weight);
                let points = hits
                    .iter()
                    .zip(weights)
                    .map(|(&is_hit, weight)| ring::CheckPoint {
                        grade: if is_hit {
                            ring::Grade::CriticalPerfect
                        } else {
                            ring::Grade::Miss
                        },
                        timing: None,
                        weight,
                    })
                    .collect();
                Part::Points(kind, points)
            }
        };
        parts.push((at, part));
    }

    parts.sort_by(|(a, _), (b, _)| a.total_cmp(b));
    let kinds: Vec<ring::Kind> = parts
        .iter()
        .map(|(_, part)| match part {
            Part::One(kind, ..) | Part::Points(kind, _) => *kind,
        })
        .collect();
    let mut score = ring::Score::new(&kinds);
    for (_, part) in parts {
        match part {
            Part::One(kind, grade, timing) => score.add(kind, grade, timing),
            Part::Points(kind, points) => score.add_check_points(kind, &points),
        }
    }
    SourceScore { score, unplayed }
}

/// The score of a play of a converted ring chart against its source judgment lines.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LineSourceScore {
    /// The score on the 1 000 000 scale, out of the source notes that were played.
    pub score: falling::Score,
    /// How many judged notes of the source lines made no ring note that was judged, and so are left out of the
    /// score, such as notes the conversion dropped.
    pub unplayed: usize,
}

/// Scores `judgments` of a ring chart converted from judgment lines against the judged notes of `source`, the other
/// way round from [`source_score`]. `origins` pairs each note of the converted chart with every source note it was
/// made from: a ring note made from several merged source notes, such as a slide made from a chain of Drags, is
/// paired with each of them.
///
/// Every judged source note counts as one note, as judgment-line charts count them. It takes the worst grade, as
/// [`falling_grade_of`] gives it, of all the judgments of the ring notes it was made from, since the conversion
/// plays merged notes as one: a Drag of a chain shares the grade of its slide, and a Tap a slide starts from the
/// worse of the head and the paths. A Good counts as early or late from the side of that judgment. The notes are
/// added in the order their last judgment was made, so the combo follows play.
///
/// ```
/// use urg_gameplay::cross::line_source_score;
/// use urg_gameplay::ring::{Grade, Judgment, Kind, Part, Timing};
/// use urg_urc::{Chart, ObjectId};
///
/// let document = urg_urc::package::parse_document_with_diagnostics(
///     br#"{"format": "urc", "version": "0.1", "metadata": {"title": "Test"}, "charts": [
///         {"id": "c", "timing": {"tempo": [{"beat": "0", "bpm": "120"}]},
///          "lines": {"canvas_width": 1350, "canvas_height": 900, "lines": [{"id": 0, "notes": [
///              {"id": 1, "kind": "tap", "beat": "0", "end_beat": "0", "position_x": 0, "speed": 1, "size": 1,
///               "y_offset": 0, "visible_time": 999, "alpha": 255},
///              {"id": 2, "kind": "drag", "beat": "1", "end_beat": "1", "position_x": 0, "speed": 1, "size": 1,
///               "y_offset": 0, "visible_time": 999, "alpha": 255}]}]}}
///     ]}"#,
/// )
/// .unwrap()
/// .document;
/// let source: &Chart = &document.charts[0];
/// // Both notes became one ring note 10, played as a Great a little early.
/// let judgment = Judgment {
///     id: ObjectId(10),
///     part: Part::Note,
///     kind: Kind::Tap,
///     grade: Grade::Great1,
///     timing: Some(Timing::Fast),
///     at: 0.0,
///     offset: Some(-0.05),
/// };
/// let origins = [(ObjectId(10), ObjectId(1)), (ObjectId(10), ObjectId(2))];
/// let played = line_source_score(source, &origins, &[judgment]);
/// assert_eq!(played.unplayed, 0);
/// assert_eq!(played.score.count(urg_gameplay::falling::Grade::Good), 2);
/// assert_eq!(played.score.early_late(), (2, 0));
/// ```
#[must_use]
pub fn line_source_score(
    source: &Chart,
    origins: &[(ObjectId, ObjectId)],
    judgments: &[ring::Judgment],
) -> LineSourceScore {
    let mut by_note: HashMap<ObjectId, Vec<&ring::Judgment>> = HashMap::new();
    for judgment in judgments {
        by_note.entry(judgment.id).or_default().push(judgment);
    }
    let mut made: HashMap<ObjectId, Vec<ObjectId>> = HashMap::new();
    for &(note, from) in origins {
        let notes = made.entry(from).or_default();
        if !notes.contains(&note) {
            notes.push(note);
        }
    }

    let mut played: Vec<(f64, falling::Grade, Option<bool>)> = Vec::new();
    let mut unplayed = 0;
    let notes = source
        .lines
        .iter()
        .flat_map(|lines| &lines.lines)
        .flat_map(|line| &line.notes)
        .filter(|note| !note.is_fake);
    for note in notes {
        let settled: Vec<&ring::Judgment> = made
            .get(&note.id)
            .into_iter()
            .flatten()
            .filter_map(|made| by_note.get(made))
            .flatten()
            .copied()
            .collect();
        // The first of the worst judgments, so ties keep the order the ring judge made them in.
        let Some(worst) = settled.iter().copied().reduce(|worst, judgment| {
            if falling_grade_of(judgment.grade) > falling_grade_of(worst.grade) {
                judgment
            } else {
                worst
            }
        }) else {
            unplayed += 1;
            continue;
        };
        let at = settled
            .iter()
            .map(|judgment| judgment.at)
            .fold(f64::NEG_INFINITY, f64::max);
        let is_early = worst.timing.map(|timing| timing == ring::Timing::Fast);
        played.push((at, falling_grade_of(worst.grade), is_early));
    }

    played.sort_by(|(a, ..), (b, ..)| a.total_cmp(b));
    let mut score = falling::Score::new(played.len());
    for (_, grade, is_early) in played {
        score.add_grade(grade, is_early);
    }
    LineSourceScore { score, unplayed }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn judgment(id: u64, grade: falling::Grade, at: f64) -> falling::Judgment {
        falling::Judgment {
            id: ObjectId(id),
            line: 0,
            grade,
            at,
            offset: (grade != falling::Grade::Miss).then_some(0.0),
        }
    }

    #[test]
    fn a_play_shows_on_both_scoring_systems() {
        let ring_judgment = |grade, timing| ring::Judgment {
            id: ObjectId(1),
            part: ring::Part::Note,
            kind: ring::Kind::Break,
            grade,
            timing,
            at: 0.0,
            offset: None,
        };
        let million = million_score(
            3,
            &[
                ring_judgment(ring::Grade::CriticalPerfect, None),
                ring_judgment(ring::Grade::Good, Some(ring::Timing::Fast)),
                ring_judgment(ring::Grade::Miss, None),
            ],
        );
        assert_eq!(million.count(falling::Grade::Good), 1);
        assert_eq!((million.max_combo(), million.early_late()), (2, (1, 0)));
        let all = million_score(1, &[ring_judgment(ring::Grade::Perfect3, Some(ring::Timing::Late))]);
        assert_eq!(all.score(), 1_000_000);

        let falling_judgments = [
            judgment(1, falling::Grade::Perfect, 0.0),
            judgment(2, falling::Grade::Bad, 0.5),
            judgment(3, falling::Grade::Miss, 1.0),
            judgment(4, falling::Grade::Good, 1.5),
        ];
        let achievement = achievement_score(4, &falling_judgments);
        // 500 + 250 + 0 + 400 of 2000, and no Breaks for a bonus.
        assert!((achievement.achievement() - 57.5).abs() < 1e-9);
        assert!((achievement.achievement_left() - 57.5).abs() < 1e-9);
        assert_eq!(achievement.max_dx_score(), 12);
    }

    #[test]
    fn grades_and_timings_carry_over() {
        assert_eq!(grade_of(falling::Grade::Bad), ring::Grade::Good);
        assert_eq!(timing_of(Some(-0.01)), Some(ring::Timing::Fast));
        assert_eq!(timing_of(Some(0.0)), None);
        assert_eq!(timing_of(None), None);
    }

    fn slide_chart() -> Chart {
        let document = br#"{"format": "urc", "version": "0.1", "metadata": {"title": "Test"}, "charts": [
            {"id": "c", "timing": {"tempo": [{"beat": "0", "bpm": "120"}]}, "ring": {"notes": [
                {"id": 1, "beat": "0", "type": "slide", "key": 1, "head": {"kind": "star"}, "tracks": [
                    {"segments": [{"kind": "straight", "end": 5}],
                     "wait": {"beats": "1"}, "duration": {"total": {"beats": "1"}}}
                ]},
                {"id": 2, "beat": "4", "type": "tap", "key": 3},
                {"id": 3, "beat": "8", "type": "tap", "key": 4}
            ]}}
        ]}"#;
        urg_urc::package::parse_document_with_diagnostics(document)
            .expect("a ring chart")
            .document
            .charts
            .remove(0)
    }

    #[test]
    fn a_slide_path_is_one_judgment_by_source_and_many_mixed() {
        let chart = slide_chart();
        let points = [ObjectId(11), ObjectId(12), ObjectId(13), ObjectId(14)];
        let origins = [
            (ObjectId(10), ObjectId(1)),
            (ObjectId(11), ObjectId(1)),
            (ObjectId(12), ObjectId(1)),
            (ObjectId(13), ObjectId(1)),
            (ObjectId(14), ObjectId(1)),
            (ObjectId(20), ObjectId(2)),
        ];
        let paths = [Path {
            source: ObjectId(1),
            track: 0,
            points: &points,
        }];
        let perfect = falling::Grade::Perfect;
        let judgments = [
            judgment(10, perfect, 0.0),
            judgment(11, perfect, 0.5),
            judgment(12, falling::Grade::Miss, 0.6),
            judgment(13, falling::Grade::Miss, 0.7),
            judgment(14, perfect, 1.0),
            judgment(20, perfect, 2.0),
        ];

        let by_source = source_score(&chart, &origins, &paths, &judgments, Scoring::Source);
        // The Tap of beat 8 made no note.
        assert_eq!(by_source.unplayed, 1);
        let score = &by_source.score;
        // Head, path and Tap: the path is a Perfect from its two ends.
        assert_eq!(score.count(ring::Grade::CriticalPerfect), 2);
        assert_eq!(score.count(ring::Grade::Perfect2), 1);
        assert_eq!((score.combo(), score.max_dx_score()), (3, 9));
        assert!((score.achievement() - 100.0).abs() < 1e-9);

        let mixed = source_score(&chart, &origins, &paths, &judgments, Scoring::Mixed { end_weight: 2 });
        let score = &mixed.score;
        // Head, four Drags and the Tap; the Drags break the combo in the middle.
        assert_eq!(score.count(ring::Grade::Miss), 2);
        assert_eq!((score.combo(), score.max_combo()), (2, 2));
        // The path earns 4 of 6 shares of 1500: 1000 of 2500 base in all, plus 1000 for the head and Tap.
        assert!((score.achievement() - 2000.0 / 2500.0 * 100.0).abs() < 1e-9);
    }

    #[test]
    fn a_path_with_an_unjudged_drag_is_unplayed() {
        let chart = slide_chart();
        let points = [ObjectId(11), ObjectId(12)];
        let paths = [Path {
            source: ObjectId(1),
            track: 0,
            points: &points,
        }];
        let origins = [(ObjectId(11), ObjectId(1)), (ObjectId(12), ObjectId(1))];
        let judgments = [judgment(11, falling::Grade::Perfect, 0.5)];
        let played = source_score(&chart, &origins, &paths, &judgments, Scoring::Source);
        // The head made no note of its own, the path is not settled and the Taps made nothing.
        assert_eq!(played.unplayed, 4);
        assert_eq!(played.score.max_dx_score(), 0);
    }

    fn line_chart() -> Chart {
        let note = |id: u64, kind: &str, beat: &str, is_fake: bool| {
            format!(
                r#"{{"id": {id}, "kind": "{kind}", "beat": "{beat}", "end_beat": "{beat}", "position_x": 0,
                    "speed": 1, "size": 1, "y_offset": 0, "visible_time": 999, "alpha": 255, "is_fake": {is_fake}}}"#
            )
        };
        let notes = [
            note(1, "tap", "0", false),
            note(2, "drag", "1", false),
            note(3, "drag", "2", false),
            note(4, "tap", "4", false),
            note(5, "tap", "6", false),
            note(6, "tap", "6", true),
        ]
        .join(",");
        let document = format!(
            r#"{{"format": "urc", "version": "0.1", "metadata": {{"title": "Test"}}, "charts": [
                {{"id": "c", "timing": {{"tempo": [{{"beat": "0", "bpm": "120"}}]}},
                  "lines": {{"canvas_width": 1350, "canvas_height": 900, "lines": [{{"id": 0, "notes": [{notes}]}}]}}}}
            ]}}"#
        );
        urg_urc::package::parse_document_with_diagnostics(document.as_bytes())
            .expect("a line chart")
            .document
            .charts
            .remove(0)
    }

    fn ring_judgment(id: u64, part: ring::Part, grade: ring::Grade, at: f64) -> ring::Judgment {
        ring::Judgment {
            id: ObjectId(id),
            part,
            kind: ring::Kind::Tap,
            grade,
            timing: (grade != ring::Grade::CriticalPerfect && grade != ring::Grade::Miss).then_some(ring::Timing::Late),
            at,
            offset: None,
        }
    }

    #[test]
    fn merged_line_notes_share_the_worst_grade_of_what_they_became() {
        let chart = line_chart();
        // The tap and both drags became slide 10; tap 4 became tap 11 and tap 5 nothing.
        let origins = [
            (ObjectId(10), ObjectId(1)),
            (ObjectId(10), ObjectId(2)),
            (ObjectId(10), ObjectId(3)),
            (ObjectId(11), ObjectId(4)),
        ];
        let judgments = [
            ring_judgment(10, ring::Part::Head, ring::Grade::CriticalPerfect, 0.0),
            ring_judgment(11, ring::Part::Note, ring::Grade::Perfect2, 2.0),
            ring_judgment(10, ring::Part::Path(0), ring::Grade::Good, 2.5),
        ];
        let played = line_source_score(&chart, &origins, &judgments);
        // Tap 5 made nothing, and the fake tap is not counted at all.
        assert_eq!(played.unplayed, 1);
        assert_eq!(played.score.count(falling::Grade::Good), 3, "the path's Good");
        assert_eq!(played.score.count(falling::Grade::Perfect), 1);
        assert_eq!(played.score.early_late(), (0, 3));
        assert_eq!(played.score.max_combo(), 4);

        // A missed path breaks the combo after tap 4, which was settled first.
        let missed = [
            judgments[0],
            judgments[1],
            ring_judgment(10, ring::Part::Path(0), ring::Grade::Miss, 2.5),
        ];
        let played = line_source_score(&chart, &origins, &missed);
        assert_eq!(played.score.count(falling::Grade::Miss), 3);
        assert_eq!(played.score.max_combo(), 1);
    }

    #[test]
    fn line_notes_with_no_judged_ring_note_are_unplayed() {
        let chart = line_chart();
        let played = line_source_score(&chart, &[(ObjectId(10), ObjectId(1))], &[]);
        assert_eq!(played.unplayed, 5);
        assert_eq!(played.score.max_combo(), 0);
    }
}
