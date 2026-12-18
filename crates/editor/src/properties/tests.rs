use urg_core::{Rational, Span};
use urg_urc::line::{JudgeLine, LineNote, LineNoteKind, LinePlayfield, LineSide};
use urg_urc::ring::{
    Key, NoteModifiers, RingNote, RingNoteKind, RingPlayfield, SlideDuration, SlideSegment, SlideTrack, TapStyle,
    TouchArea,
};
use urg_urc::{Chart, Document, Extensions, ObjectId};

use super::{Adjust, Change, LineChange, PropertyError, RingChange, adjust, change, set_length};
use crate::clipboard::Selection;
use crate::{Edit, Project};

fn ring(id: u64, kind: RingNoteKind) -> RingNote {
    RingNote {
        id: ObjectId(id),
        beat: Rational::ONE,
        kind,
        modifiers: NoteModifiers::default(),
        extensions: Extensions::new(),
    }
}

fn line_note(id: u64, kind: LineNoteKind, end: i64) -> LineNote {
    LineNote {
        tint: None,
        hit_effect_tint: None,
        id: ObjectId(id),
        kind,
        beat: Rational::ONE,
        end_beat: Rational::from(end),
        position_x: 0.0,
        side: LineSide::Above,
        is_fake: false,
        speed: 1.0,
        size: 1.0,
        judge_area: 1.0,
        y_offset: 0.0,
        visible_time: 999.0,
        alpha: 255.0,
        hitsound: Some("drum.ogg".to_owned()),
        extensions: Extensions::new(),
    }
}

fn chart() -> Chart {
    let key = Key::new(1).unwrap();
    let slide = RingNoteKind::Slide {
        key,
        head: Default::default(),
        tracks: vec![SlideTrack {
            segments: vec![
                serde_json::from_value::<SlideSegment>(serde_json::json!({"kind": "straight", "end": 5}))
                    .expect("a segment"),
            ],
            wait: Span::Beats(Rational::ONE),
            duration: SlideDuration::Total(Span::Beats(Rational::ONE)),
            modifiers: NoteModifiers::default(),
        }],
    };
    let mut chart = Chart::new("master", Rational::from(120));
    chart.ring = Some(RingPlayfield {
        notes: vec![
            ring(
                1,
                RingNoteKind::Tap {
                    key,
                    style: TapStyle::Ring,
                },
            ),
            ring(2, slide),
            ring(
                3,
                RingNoteKind::Touch {
                    area: serde_json::from_value::<TouchArea>(serde_json::json!("C")).expect("C"),
                    firework: false,
                },
            ),
        ],
        ..Default::default()
    });
    let mut line: JudgeLine = serde_json::from_value(serde_json::json!({ "id": 10 })).expect("a line");
    line.notes = vec![
        line_note(11, LineNoteKind::Tap, 1),
        line_note(12, LineNoteKind::Hold, 3),
    ];
    chart.lines = Some(LinePlayfield {
        lines: vec![line],
        ..Default::default()
    });
    chart
}

fn all() -> Selection {
    Selection {
        ring_notes: vec![ObjectId(1), ObjectId(2), ObjectId(3)],
        lines: Vec::new(),
        line_notes: vec![ObjectId(11), ObjectId(12)],
    }
}

fn ring_notes(edits: &[Edit]) -> Vec<&RingNote> {
    edits
        .iter()
        .filter_map(|edit| match edit {
            Edit::UpdateRingNote { note, .. } => Some(note),
            _ => None,
        })
        .collect()
}

fn line_notes(edits: &[Edit]) -> Vec<&LineNote> {
    edits
        .iter()
        .filter_map(|edit| match edit {
            Edit::UpdateLineNote { note, .. } => Some(note),
            _ => None,
        })
        .collect()
}

#[test]
fn each_property_changes_only_the_notes_that_have_it() {
    let what = Change {
        ring: RingChange {
            tap_style: Some(TapStyle::Star),
            firework: Some(true),
            slide_break: Some(true),
            ..RingChange::default()
        },
        ..Change::default()
    };
    let edits = change(&chart(), &all(), &what).unwrap();
    let notes = ring_notes(&edits);
    assert_eq!(notes.len(), 3);
    assert!(matches!(
        notes[0].kind,
        RingNoteKind::Tap {
            style: TapStyle::Star,
            ..
        }
    ));
    assert!(matches!(&notes[1].kind, RingNoteKind::Slide { tracks, .. } if tracks[0].modifiers.is_break));
    assert!(!notes[1].modifiers.is_break, "the head stays as it was");
    assert!(matches!(notes[2].kind, RingNoteKind::Touch { firework: true, .. }));
    assert!(line_notes(&edits).is_empty(), "line notes have none of these");
}

#[test]
fn only_notes_that_change_become_edits() {
    let what = Change {
        line: LineChange {
            alpha: Some(255.0),
            size: Some(2.0),
            ..LineChange::default()
        },
        ..Change::default()
    };
    let selection = Selection {
        line_notes: vec![ObjectId(11)],
        ..Selection::default()
    };
    let edits = change(&chart(), &selection, &what).unwrap();
    let notes = line_notes(&edits);
    assert_eq!(notes.len(), 1);
    assert!((notes[0].size - 2.0).abs() < f64::EPSILON);
    let same = Change {
        line: LineChange {
            alpha: Some(255.0),
            ..LineChange::default()
        },
        ..Change::default()
    };
    assert!(change(&chart(), &all(), &same).unwrap().is_empty());
}

#[test]
fn a_kind_change_keeps_or_drops_the_length() {
    let flick = Change {
        line: LineChange {
            kind: Some(LineNoteKind::Flick),
            ..LineChange::default()
        },
        ..Change::default()
    };
    let edits = change(&chart(), &all(), &flick).unwrap();
    let notes = line_notes(&edits);
    assert_eq!(notes.len(), 2);
    assert!(
        notes
            .iter()
            .all(|note| note.kind == LineNoteKind::Flick && note.end_beat == note.beat)
    );
    let hold = Change {
        line: LineChange {
            kind: Some(LineNoteKind::Hold),
            ..LineChange::default()
        },
        ..Change::default()
    };
    assert_eq!(
        change(&chart(), &all(), &hold),
        Err(PropertyError::NoLength(ObjectId(11)))
    );
}

#[test]
fn out_of_range_numbers_and_missing_notes_are_refused() {
    for (line, property) in [
        (
            LineChange {
                alpha: Some(300.0),
                ..LineChange::default()
            },
            "alpha",
        ),
        (
            LineChange {
                size: Some(-1.0),
                ..LineChange::default()
            },
            "size",
        ),
        (
            LineChange {
                speed: Some(f64::NAN),
                ..LineChange::default()
            },
            "speed",
        ),
    ] {
        let what = Change {
            line,
            ..Change::default()
        };
        let refused = change(&chart(), &all(), &what);
        assert!(matches!(refused, Err(PropertyError::Invalid { property: name, .. }) if name == property));
    }
    let missing = Selection {
        line_notes: vec![ObjectId(99)],
        ..Selection::default()
    };
    assert_eq!(
        change(&chart(), &missing, &Change::default()),
        Err(PropertyError::LineNoteNotFound(ObjectId(99)))
    );
}

#[test]
fn a_change_reads_from_json_and_null_clears_the_hit_sound() {
    let what: Change =
        serde_json::from_str(r#"{"line": {"hitsound": null, "side": "below"}, "ring": {"is_ex": true}}"#).unwrap();
    assert_eq!(what.line.hitsound, Some(None));
    assert_eq!(what.line.side, Some(LineSide::Below));
    assert_eq!(what.ring.is_ex, Some(true));
    let untouched: Change = serde_json::from_str(r#"{"line": {}}"#).unwrap();
    assert_eq!(untouched.line.hitsound, None);
    assert!(serde_json::from_str::<Change>(r#"{"line": {"colour": 1}}"#).is_err());
    let selection = Selection {
        line_notes: vec![ObjectId(12)],
        ..Selection::default()
    };
    let mut document = Document::new();
    document.charts.push(chart());
    let mut project = Project::new(document);
    let edits = change(project.document().chart("master").unwrap(), &selection, &what).unwrap();
    project.apply("Change", edits).unwrap();
    let (_, note) = project.line_note("master", ObjectId(12)).unwrap();
    assert_eq!((note.hitsound.as_deref(), note.side), (None, LineSide::Below));
}

#[test]
fn a_length_turns_notes_into_holds_and_zero_turns_them_back() {
    let two = Rational::from(2);
    let edits = set_length(&chart(), &all(), two).unwrap();
    let rings = ring_notes(&edits);
    assert_eq!(rings.len(), 2, "the slide keeps its own timing");
    assert!(matches!(rings[0].kind, RingNoteKind::Hold { duration: Span::Beats(length), .. } if length == two));
    assert!(matches!(rings[1].kind, RingNoteKind::TouchHold { duration: Span::Beats(length), .. } if length == two));
    let lines = line_notes(&edits);
    assert!(
        lines
            .iter()
            .all(|note| note.kind == LineNoteKind::Hold && note.end_beat == Rational::from(3))
    );
    assert_eq!(lines.len(), 1, "the hold already ends at beat 3");

    let mut document = Document::new();
    document.charts.push(chart());
    let mut project = Project::new(document);
    project.apply("Long", edits).unwrap();
    let back = set_length(project.document().chart("master").unwrap(), &all(), Rational::ZERO).unwrap();
    let rings = ring_notes(&back);
    assert!(matches!(rings[0].kind, RingNoteKind::Tap { .. }));
    assert!(matches!(rings[1].kind, RingNoteKind::Touch { .. }));
    assert!(
        line_notes(&back)
            .iter()
            .all(|note| note.kind == LineNoteKind::Tap && note.end_beat == note.beat)
    );
}

#[test]
fn a_negative_length_is_refused() {
    let minus = Rational::from(-1);
    assert_eq!(
        set_length(&chart(), &all(), minus),
        Err(PropertyError::NegativeLength(minus))
    );
}

#[test]
fn adjustments_add_and_multiply_and_keep_the_differences() {
    let mut chart = chart();
    let notes = &mut chart.lines.as_mut().expect("lines").lines[0].notes;
    notes[1].position_x = -100.0;
    notes[1].alpha = 100.0;
    notes[1].speed = 2.0;
    let how: Adjust = serde_json::from_value(serde_json::json!({
        "add": {"position_x": 50.0, "alpha": -150.0, "visible_time": -1000.0},
        "multiply": {"speed": 1.5, "size": 2.0}
    }))
    .expect("an adjustment");
    let edits = adjust(&chart, &all(), &how).expect("the adjustment");
    let notes = line_notes(&edits);
    assert_eq!(notes.len(), 2);
    assert_eq!((notes[0].position_x, notes[1].position_x), (50.0, -50.0));
    assert_eq!((notes[0].alpha, notes[1].alpha), (105.0, 0.0));
    assert_eq!((notes[0].speed, notes[1].speed), (1.5, 3.0));
    assert_eq!(
        (notes[0].size, notes[0].judge_area, notes[0].visible_time),
        (2.0, 1.0, 0.0)
    );
    // Ring notes are left alone.
    assert!(ring_notes(&edits).is_empty());
}

#[test]
fn adjustments_that_change_nothing_and_bad_amounts() {
    let chart = chart();
    let nothing = Adjust {
        add: super::Additions {
            position_x: Some(0.0),
            ..Default::default()
        },
        ..Default::default()
    };
    assert!(adjust(&chart, &all(), &nothing).expect("nothing").is_empty());
    for json in [
        serde_json::json!({"add": {"alpha": 300.0}}),
        serde_json::json!({"multiply": {"size": -1.0}}),
        serde_json::json!({"multiply": {"judge_area": -0.5}}),
    ] {
        let how: Adjust = serde_json::from_value(json).expect("an adjustment");
        assert!(matches!(
            adjust(&chart, &all(), &how),
            Err(PropertyError::Invalid { .. })
        ));
    }
    let how = Adjust {
        add: super::Additions {
            y_offset: Some(f64::NAN),
            ..Default::default()
        },
        ..Default::default()
    };
    assert!(matches!(
        adjust(&chart, &all(), &how),
        Err(PropertyError::Invalid {
            property: "add.y_offset",
            ..
        })
    ));
    let missing = Selection {
        line_notes: vec![ObjectId(99)],
        ..Default::default()
    };
    assert_eq!(
        adjust(&chart, &missing, &nothing),
        Err(PropertyError::LineNoteNotFound(ObjectId(99)))
    );
    assert!(serde_json::from_value::<Adjust>(serde_json::json!({"add": {"speed": 1}})).is_err());
}
