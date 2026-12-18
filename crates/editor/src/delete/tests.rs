use urg_core::Rational;
use urg_urc::animation::Poser;
use urg_urc::line::{
    Easing, Event, EventLayer, EventValue, JudgeLine, LineNote, LineNoteKind, LinePlayfield, LineSide,
};
use urg_urc::{Chart, Document, Extensions, ObjectId};

use super::{DeleteError, Followers, delete};
use crate::Project;
use crate::clipboard::Selection;

fn ramp(from: f64, to: f64) -> Event {
    Event {
        start: Rational::ZERO,
        end: Rational::from(8),
        from: EventValue::Number(from),
        to: EventValue::Number(to),
        easing: Easing::LINEAR,
        extensions: Extensions::new(),
    }
}

fn note(id: u64) -> LineNote {
    LineNote {
        tint: None,
        hit_effect_tint: None,
        id: ObjectId(id),
        kind: LineNoteKind::Tap,
        beat: Rational::ONE,
        end_beat: Rational::ONE,
        position_x: 0.0,
        side: LineSide::Above,
        is_fake: false,
        speed: 1.0,
        size: 1.0,
        judge_area: 1.0,
        y_offset: 0.0,
        visible_time: 999.0,
        alpha: 255.0,
        hitsound: None,
        extensions: Extensions::new(),
    }
}

fn line(id: u64, parent: Option<u64>) -> JudgeLine {
    let mut line: JudgeLine = serde_json::from_value(serde_json::json!({ "id": id })).expect("a line");
    line.parent = parent.map(ObjectId);
    line.rotate_with_parent = true;
    line.layers = vec![EventLayer {
        move_x: vec![ramp(-50.0 * id as f64, 100.0)],
        move_y: vec![ramp(0.0, 30.0 * id as f64)],
        rotate: vec![ramp(0.0, 20.0 * id as f64)],
        ..EventLayer::default()
    }];
    line.notes = vec![note(10 + id)];
    line
}

/// Line 3 follows line 2, which follows line 1; line 4 is on its own.
fn project() -> Project {
    let mut chart = Chart::new("master", Rational::from(120));
    chart.lines = Some(LinePlayfield {
        lines: vec![line(1, None), line(2, Some(1)), line(3, Some(2)), line(4, None)],
        ..LinePlayfield::default()
    });
    let mut document = Document::new();
    document.charts.push(chart);
    Project::new(document)
}

fn chart(project: &Project) -> &Chart {
    project.document().chart("master").expect("the chart")
}

fn line_ids(project: &Project) -> Vec<u64> {
    let lines = &chart(project).lines.as_ref().expect("lines").lines;
    lines.iter().map(|line| line.id.0).collect()
}

fn middle() -> Selection {
    Selection {
        lines: vec![ObjectId(2)],
        ..Selection::default()
    }
}

#[test]
fn a_followed_line_is_not_deleted_without_a_choice() {
    let project = project();
    assert_eq!(
        delete(chart(&project), &middle(), Followers::Refuse),
        Err(DeleteError::Followed {
            line: ObjectId(2),
            follower: ObjectId(3),
        })
    );
}

#[test]
fn followers_can_go_with_the_line() {
    let mut project = project();
    let mut selection = middle();
    // A note on a removed line is not removed twice.
    selection.line_notes = vec![ObjectId(12), ObjectId(14)];
    let edits = delete(chart(&project), &selection, Followers::Remove).expect("deletes");
    project.apply("Delete", edits).expect("the edits apply");
    assert_eq!(line_ids(&project), [1, 4]);
    let notes: Vec<u64> = chart(&project).lines.as_ref().expect("lines").lines[1]
        .notes
        .iter()
        .map(|note| note.id.0)
        .collect();
    assert!(notes.is_empty(), "{notes:?}");
    assert_eq!(project.undo().as_deref(), Some("Delete"));
    assert_eq!(line_ids(&project), [1, 2, 3, 4]);
}

#[test]
fn kept_followers_take_the_nearest_kept_ancestor_and_stay_in_place() {
    let mut project = project();
    let keep_at = Rational::from(5);
    let before = Poser::new(chart(&project).lines.as_ref().expect("lines")).pose(2, keep_at);
    let edits = delete(chart(&project), &middle(), Followers::Release { keep_at }).expect("deletes");
    project.apply("Delete", edits).expect("the edits apply");
    assert_eq!(line_ids(&project), [1, 3, 4]);
    let lines = chart(&project).lines.as_ref().expect("lines");
    assert_eq!(lines.lines[1].parent, Some(ObjectId(1)));
    let after = Poser::new(lines).pose(1, keep_at);
    assert!((after.x - before.x).abs() < 1e-9 && (after.y - before.y).abs() < 1e-9);
    assert!((after.rotation - before.rotation).abs() < 1e-9);

    // With its whole family deleted but itself, line 3 follows nothing.
    let mut project = self::project();
    let selection = Selection {
        lines: vec![ObjectId(1), ObjectId(2)],
        ..Selection::default()
    };
    let edits = delete(chart(&project), &selection, Followers::Release { keep_at }).expect("deletes");
    project.apply("Delete", edits).expect("the edits apply");
    assert_eq!(line_ids(&project), [3, 4]);
    assert_eq!(chart(&project).lines.as_ref().expect("lines").lines[0].parent, None);
}

#[test]
fn unknown_ids_are_named() {
    let project = project();
    let wrong = |selection: Selection| delete(chart(&project), &selection, Followers::Remove);
    assert_eq!(
        wrong(Selection {
            lines: vec![ObjectId(9)],
            ..Selection::default()
        }),
        Err(DeleteError::LineNotFound(ObjectId(9)))
    );
    assert_eq!(
        wrong(Selection {
            line_notes: vec![ObjectId(9)],
            ..Selection::default()
        }),
        Err(DeleteError::LineNoteNotFound(ObjectId(9)))
    );
    assert_eq!(
        wrong(Selection {
            ring_notes: vec![ObjectId(9)],
            ..Selection::default()
        }),
        Err(DeleteError::RingNoteNotFound(ObjectId(9)))
    );
}

#[test]
fn each_selected_object_is_removed_once() {
    let mut project = project();
    let tap: urg_urc::ring::RingNote = serde_json::from_value(serde_json::json!({
        "id": 30, "beat": "1", "type": "tap", "key": 1
    }))
    .expect("a tap");
    let mut with_ring = chart(&project).clone();
    with_ring.ring = Some(urg_urc::ring::RingPlayfield {
        notes: vec![tap],
        ..Default::default()
    });
    project
        .apply("Ring", [crate::Edit::ReplaceChart(Box::new(with_ring))])
        .expect("replaces");
    let selection = Selection {
        ring_notes: vec![ObjectId(30), ObjectId(30)],
        lines: vec![ObjectId(4)],
        // The note of line 4 goes with its line; the note of line 1 is selected twice.
        line_notes: vec![ObjectId(14), ObjectId(11), ObjectId(11)],
    };
    let edits = delete(chart(&project), &selection, Followers::Refuse).expect("the edits");
    assert_eq!(edits.len(), 3, "{edits:?}");
    project.apply("Delete", edits).expect("deletes");
    assert_eq!(line_ids(&project), [1, 2, 3]);
    let lines = &chart(&project).lines.as_ref().expect("lines").lines;
    assert!(lines[0].notes.is_empty());
    assert!(chart(&project).ring.as_ref().expect("the ring").notes.is_empty());
}

#[test]
fn a_parent_loop_releases_a_follower_to_no_line() {
    let mut looped = Chart::new("master", Rational::from(120));
    looped.lines = Some(LinePlayfield {
        // Lines 1 and 2 follow each other, which a chart should not do; line 3 follows line 2.
        lines: vec![line(1, Some(2)), line(2, Some(1)), line(3, Some(2))],
        ..LinePlayfield::default()
    });
    let selection = Selection {
        lines: vec![ObjectId(1), ObjectId(2)],
        ..Selection::default()
    };
    let edits = delete(
        &looped,
        &selection,
        Followers::Release {
            keep_at: Rational::ZERO,
        },
    )
    .expect("the edits");
    let crate::Edit::UpdateLine { line, .. } = &edits[0] else {
        panic!("the follower is released first: {edits:?}");
    };
    assert_eq!((line.id, line.parent), (ObjectId(3), None));
}
