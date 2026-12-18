use urg_converter::transform::Transform;
use urg_core::Rational;
use urg_urc::animation::{LinePose, Poser};
use urg_urc::id::ObjectId;
use urg_urc::line::{
    Easing, Event, EventLayer, EventValue, JudgeLine, LineNote, LineNoteKind, LinePlayfield, LineSide, OffsetAxes,
};
use urg_urc::ring::{Key, NoteModifiers, RingNote, RingNoteKind, RingPlayfield};
use urg_urc::{Chart, Extensions};

use super::{FlipError, flip};
use crate::Edit;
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

fn note(id: u64, x: f64) -> LineNote {
    LineNote {
        tint: None,
        hit_effect_tint: None,
        id: ObjectId(id),
        kind: LineNoteKind::Tap,
        beat: Rational::from(2),
        end_beat: Rational::from(2),
        position_x: x,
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

fn line(id: u64, x: Event, y: Event, rotate: Event) -> JudgeLine {
    let mut line: JudgeLine = serde_json::from_value(serde_json::json!({ "id": id })).expect("a line");
    line.layers = vec![EventLayer {
        move_x: vec![x],
        move_y: vec![y],
        rotate: vec![rotate],
        ..EventLayer::default()
    }];
    line
}

/// A moving, turning parent with a note, a child that turns with it, and a third line on its own.
fn chart() -> Chart {
    let mut parent = line(1, ramp(-100.0, 300.0), ramp(0.0, 50.0), ramp(10.0, 100.0));
    parent.notes = vec![note(10, 40.0)];
    let mut child = line(2, ramp(150.0, 150.0), ramp(20.0, -60.0), ramp(0.0, 45.0));
    child.parent = Some(ObjectId(1));
    child.rotate_with_parent = true;
    child.offset_axes = OffsetAxes::Parent;
    child.notes = vec![note(11, -30.0)];
    let mut other = line(3, ramp(0.0, 0.0), ramp(0.0, 0.0), ramp(0.0, 0.0));
    other.notes = vec![note(12, 70.0)];
    let mut chart = Chart::new("master", Rational::from(120));
    chart.lines = Some(LinePlayfield {
        lines: vec![parent, child, other],
        ..LinePlayfield::default()
    });
    chart
}

/// `chart` with the flip's edits applied the way the project applies them.
fn applied(chart: &Chart, edits: &[Edit]) -> Chart {
    let mut chart = chart.clone();
    let lines = &mut chart.lines.as_mut().expect("lines").lines;
    for edit in edits {
        match edit {
            Edit::UpdateLine { line, .. } => {
                let old = lines.iter_mut().find(|old| old.id == line.id).expect("the line");
                let notes = std::mem::take(&mut old.notes);
                *old = JudgeLine { notes, ..line.clone() };
            }
            Edit::UpdateLineNote { note, .. } => {
                let old = lines
                    .iter_mut()
                    .flat_map(|line| &mut line.notes)
                    .find(|old| old.id == note.id)
                    .expect("the note");
                *old = note.clone();
            }
            other => panic!("unexpected edit {other:?}"),
        }
    }
    chart
}

fn pose(chart: &Chart, index: usize, beat: i32) -> LinePose {
    Poser::new(chart.lines.as_ref().expect("lines")).pose(index, Rational::from(beat))
}

fn position(chart: &Chart, id: u64) -> (f64, LineSide) {
    let note = chart
        .lines
        .as_ref()
        .expect("lines")
        .lines
        .iter()
        .flat_map(|line| &line.notes)
        .find(|note| note.id == ObjectId(id))
        .expect("the note");
    (note.position_x, note.side)
}

fn near(left: f64, right: f64) {
    assert!((left - right).abs() < 1e-9, "{left} is not {right}");
}

#[test]
fn a_mirrored_line_takes_the_lines_that_follow_it() {
    let before = chart();
    let selection = Selection {
        lines: vec![ObjectId(1)],
        ..Selection::default()
    };
    let flipped = flip(&before, &selection, Transform::MirrorLeftRight).expect("flips");
    let after = applied(&before, &flipped.edits);
    for beat in 0..=8 {
        for index in [0, 1] {
            let (old, new) = (pose(&before, index, beat), pose(&after, index, beat));
            near(new.x, -old.x);
            near(new.y, old.y);
            near(new.rotation, -old.rotation);
        }
        let (old, new) = (pose(&before, 2, beat), pose(&after, 2, beat));
        assert_eq!((new.x, new.y, new.rotation), (old.x, old.y, old.rotation));
    }
    assert_eq!(position(&after, 10), (-40.0, LineSide::Above));
    assert_eq!(position(&after, 11), (30.0, LineSide::Above));
    assert_eq!(position(&after, 12), (70.0, LineSide::Above));
}

#[test]
fn a_half_turn_is_both_mirrors() {
    let before = chart();
    let selection = Selection {
        lines: vec![ObjectId(1)],
        ..Selection::default()
    };
    let flipped = flip(&before, &selection, Transform::Rotate { steps: 4 }).expect("turns");
    let after = applied(&before, &flipped.edits);
    let (old, new) = (pose(&before, 1, 5), pose(&after, 1, 5));
    near(new.x, -old.x);
    near(new.y, -old.y);
    near(new.rotation, old.rotation);
    assert_eq!(position(&after, 11), (30.0, LineSide::Below));
    assert_eq!(
        flip(&before, &selection, Transform::Rotate { steps: 2 }),
        Err(FlipError::LineRotation { steps: 2 })
    );
}

#[test]
fn a_line_note_alone_moves_on_its_line() {
    let before = chart();
    let selection = Selection {
        lines: vec![ObjectId(2)],
        line_notes: vec![ObjectId(11), ObjectId(12), ObjectId(12)],
        ..Selection::default()
    };
    let flipped = flip(&before, &selection, Transform::MirrorUpDown).expect("flips");
    let after = applied(&before, &flipped.edits);
    // The note on the mirrored line flips once, with its line.
    assert_eq!(position(&after, 11), (-30.0, LineSide::Below));
    assert_eq!(position(&after, 12), (70.0, LineSide::Below));
    assert_eq!(position(&after, 10), (40.0, LineSide::Above));
    // A child whose parent stays is mirrored across its parent.
    let (old, new) = (pose(&before, 1, 3), pose(&after, 1, 3));
    let parent = pose(&before, 0, 3);
    assert_eq!(pose(&after, 0, 3), parent);
    near(
        (new.x - parent.x).hypot(new.y - parent.y),
        (old.x - parent.x).hypot(old.y - parent.y),
    );
    assert_eq!(
        flip(
            &before,
            &Selection {
                line_notes: vec![ObjectId(99)],
                ..Selection::default()
            },
            Transform::MirrorUpDown
        ),
        Err(FlipError::LineNoteNotFound(ObjectId(99)))
    );
}

#[test]
fn ring_notes_turn_by_keys_and_raw_notes_stay() {
    let mut chart = Chart::new("master", Rational::from(120));
    let tap = RingNote {
        id: ObjectId(1),
        beat: Rational::ZERO,
        kind: RingNoteKind::Tap {
            key: Key::new(1).expect("a key"),
            style: Default::default(),
        },
        modifiers: NoteModifiers::default(),
        extensions: Extensions::new(),
    };
    let raw = RingNote {
        id: ObjectId(2),
        kind: RingNoteKind::Raw {
            format: "simai".into(),
            text: "1-?".into(),
        },
        ..tap.clone()
    };
    chart.ring = Some(RingPlayfield {
        notes: vec![tap, raw],
        ..RingPlayfield::default()
    });
    let selection = Selection {
        ring_notes: vec![ObjectId(1), ObjectId(2)],
        ..Selection::default()
    };
    let flipped = flip(&chart, &selection, Transform::Rotate { steps: 2 }).expect("turns");
    assert_eq!(flipped.raw_notes, [ObjectId(2)]);
    let [Edit::UpdateRingNote { note, .. }] = flipped.edits.as_slice() else {
        panic!("one edit: {:?}", flipped.edits);
    };
    assert!(matches!(note.kind, RingNoteKind::Tap { key, .. } if key.number() == 3));
    // A whole turn leaves the tap where it was, so it gives no edit and the flip adds no undo step.
    let round = flip(&chart, &selection, Transform::Rotate { steps: 8 }).expect("turns");
    assert!(round.edits.is_empty(), "{:?}", round.edits);
    assert_eq!(round.raw_notes, [ObjectId(2)]);
    assert_eq!(
        flip(
            &chart,
            &Selection {
                lines: vec![ObjectId(5)],
                ..Selection::default()
            },
            Transform::MirrorUpDown
        ),
        Err(FlipError::LineNotFound(ObjectId(5)))
    );
}

#[test]
fn a_line_note_on_the_mirror_gives_no_edit() {
    let mut chart = chart();
    chart.lines.as_mut().expect("lines").lines[2].notes[0].position_x = 0.0;
    let selection = Selection {
        line_notes: vec![ObjectId(12)],
        ..Selection::default()
    };
    let flipped = flip(&chart, &selection, Transform::MirrorLeftRight).expect("mirrors");
    assert!(flipped.edits.is_empty(), "{:?}", flipped.edits);
}

#[test]
fn a_whole_turn_of_lines_and_a_note_picked_twice_give_one_edit_at_most() {
    let chart = chart();
    let selection = Selection {
        lines: vec![ObjectId(1), ObjectId(3)],
        ..Selection::default()
    };
    // Eight steps of a ring are a whole turn, which leaves every line where it was.
    let flipped = flip(&chart, &selection, Transform::Rotate { steps: -8 }).expect("turns");
    assert!(flipped.edits.is_empty(), "{:?}", flipped.edits);

    let mut ring = Chart::new("master", Rational::from(120));
    let tap = RingNote {
        id: ObjectId(1),
        beat: Rational::ZERO,
        kind: RingNoteKind::Tap {
            key: Key::new(1).expect("a key"),
            style: Default::default(),
        },
        modifiers: NoteModifiers::default(),
        extensions: Extensions::new(),
    };
    ring.ring = Some(RingPlayfield {
        notes: vec![tap],
        ..RingPlayfield::default()
    });
    let twice = Selection {
        ring_notes: vec![ObjectId(1), ObjectId(1)],
        ..Selection::default()
    };
    let flipped = flip(&ring, &twice, Transform::MirrorLeftRight).expect("mirrors");
    assert_eq!(flipped.edits.len(), 1, "{:?}", flipped.edits);
}
