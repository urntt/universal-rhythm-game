use urg_core::{Rational, Span};
use urg_urc::line::{JudgeLine, LineNote, LineNoteKind, LinePlayfield, LineSide};
use urg_urc::ring::{Key, NoteModifiers, RingNote, RingNoteKind, RingPlayfield};
use urg_urc::{Chart, Extensions, ObjectId};

use super::{Area, AreaError, Reach, select};
use crate::clipboard::Selection;

fn beat(value: i64) -> Rational {
    Rational::from(value)
}

fn ring(id: u64, at: i64, kind: RingNoteKind) -> RingNote {
    RingNote {
        id: ObjectId(id),
        beat: beat(at),
        kind,
        modifiers: NoteModifiers::default(),
        extensions: Extensions::new(),
    }
}

fn tap(id: u64, at: i64) -> RingNote {
    ring(
        id,
        at,
        RingNoteKind::Tap {
            key: Key::new(1).unwrap(),
            style: Default::default(),
        },
    )
}

fn line_note(id: u64, at: i64, end: i64) -> LineNote {
    LineNote {
        tint: None,
        hit_effect_tint: None,
        id: ObjectId(id),
        kind: if end > at {
            LineNoteKind::Hold
        } else {
            LineNoteKind::Tap
        },
        beat: beat(at),
        end_beat: beat(end),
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

fn line(id: u64, notes: Vec<LineNote>) -> JudgeLine {
    let mut line: JudgeLine = serde_json::from_value(serde_json::json!({ "id": id })).expect("a line");
    line.notes = notes;
    line
}

fn chart() -> Chart {
    let mut chart = Chart::new("master", beat(120));
    let hold = ring(
        2,
        1,
        RingNoteKind::Hold {
            key: Key::new(2).unwrap(),
            duration: Span::Beats(beat(3)),
        },
    );
    chart.ring = Some(RingPlayfield {
        notes: vec![tap(3, 6), tap(1, 2), hold],
        ..Default::default()
    });
    chart.lines = Some(LinePlayfield {
        lines: vec![
            line(10, vec![line_note(11, 5, 5), line_note(12, 0, 3)]),
            line(20, vec![line_note(21, 2, 2)]),
        ],
        ..Default::default()
    });
    chart
}

#[test]
fn an_area_takes_the_notes_that_start_in_it_in_beat_order() {
    let selection = select(&chart(), &Area::new(beat(2), beat(6))).unwrap();
    assert_eq!(selection.ring_notes, [ObjectId(1)]);
    assert_eq!(selection.line_notes, [ObjectId(21), ObjectId(11)]);
    assert!(selection.lines.is_empty());
}

#[test]
fn overlapping_also_takes_long_notes_still_going() {
    let area = Area {
        reach: Reach::Overlaps,
        ..Area::new(beat(2), beat(6))
    };
    let selection = select(&chart(), &area).unwrap();
    // The ring hold runs from beat 1 to 4 and the line hold from 0 to 3.
    assert_eq!(selection.ring_notes, [ObjectId(2), ObjectId(1)]);
    assert_eq!(selection.line_notes, [ObjectId(12), ObjectId(21), ObjectId(11)]);
    // A hold that ends where the area starts does not reach into it.
    let late = Area {
        reach: Reach::Overlaps,
        ..Area::new(beat(4), beat(5))
    };
    assert!(select(&chart(), &late).unwrap().is_empty());
}

#[test]
fn an_area_can_keep_to_some_lines_and_leave_the_ring_out() {
    let area = Area {
        ring_notes: false,
        lines: Some(vec![ObjectId(20)]),
        ..Area::new(beat(0), beat(10))
    };
    let selection = select(&chart(), &area).unwrap();
    assert!(selection.ring_notes.is_empty());
    assert_eq!(selection.line_notes, [ObjectId(21)]);
    let none = Area {
        lines: Some(Vec::new()),
        ..Area::new(beat(0), beat(10))
    };
    assert!(select(&chart(), &none).unwrap().line_notes.is_empty());
}

#[test]
fn a_backwards_area_or_a_missing_line_is_refused() {
    assert_eq!(
        select(&chart(), &Area::new(beat(3), beat(2))),
        Err(AreaError::Backwards {
            from: beat(3),
            to: beat(2)
        })
    );
    let area = Area {
        lines: Some(vec![ObjectId(99)]),
        ..Area::new(beat(0), beat(1))
    };
    assert_eq!(select(&chart(), &area), Err(AreaError::LineNotFound(ObjectId(99))));
    assert!(select(&chart(), &Area::new(beat(2), beat(2))).unwrap().is_empty());
}

#[test]
fn an_area_reads_as_json_with_its_defaults() {
    let area: Area = serde_json::from_str(r#"{"from": "1/2", "to": "4", "reach": "overlaps"}"#).unwrap();
    assert_eq!(
        area,
        Area {
            reach: Reach::Overlaps,
            ..Area::new(Rational::new(1, 2).unwrap(), beat(4))
        }
    );
}

#[test]
fn selections_combine_as_clicks_with_shift_and_ctrl_do() {
    let ids = |ring: &[u64]| Selection {
        ring_notes: ring.iter().copied().map(ObjectId).collect(),
        ..Selection::default()
    };
    let mut selection = ids(&[1, 2]);
    selection.add(&ids(&[2, 3]));
    assert_eq!(selection, ids(&[1, 2, 3]));
    selection.toggle(&ids(&[1, 4]));
    assert_eq!(selection, ids(&[2, 3, 4]));
    selection.remove(&ids(&[3, 5]));
    assert_eq!(selection, ids(&[2, 4]));
    selection.remove(&ids(&[2, 4]));
    assert!(selection.is_empty());
}

#[test]
fn overlapping_follows_a_slide_to_the_end_of_its_slowest_track() {
    let mut chart = chart();
    let slide: RingNote = serde_json::from_str(
        r#"{"id": 4, "beat": "0", "type": "slide", "key": 1, "tracks": [
            {"segments": [{"kind": "straight", "end": 5}], "wait": {"beats": "1"},
             "duration": {"total": {"beats": "1"}}},
            {"segments": [{"kind": "straight", "end": 3}, {"kind": "straight", "end": 6}], "wait": {"beats": "1"},
             "duration": {"per_segment": [{"beats": "2"}, {"seconds": "1"}]}}]}"#,
    )
    .expect("a slide");
    let touch_hold: RingNote = serde_json::from_str(
        r#"{"id": 5, "beat": "0", "type": "touch_hold", "area": "C", "duration": {"beats": "1"}}"#,
    )
    .expect("a touch hold");
    let ring = chart.ring.as_mut().expect("ring");
    ring.notes.push(slide);
    ring.notes.push(touch_hold);
    let reach = |from, to| Area {
        reach: Reach::Overlaps,
        ring_notes: true,
        lines: Some(Vec::new()),
        ..Area::new(beat(from), beat(to))
    };
    // The first track ends on beat 2, the second waits a beat, moves for two and then for a second (two beats at
    // 120 BPM), so the slide lasts until beat 5. The touch hold ends on beat 1, where the area starts.
    let selection = select(&chart, &reach(1, 2)).expect("selects");
    assert_eq!(selection.ring_notes, [ObjectId(4), ObjectId(2)]);
    assert_eq!(select(&chart, &reach(4, 5)).expect("selects").ring_notes, [ObjectId(4)]);
    assert!(select(&chart, &reach(5, 6)).expect("selects").ring_notes.is_empty());
}
