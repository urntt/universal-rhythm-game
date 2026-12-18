use urg_core::{Rational, Span};
use urg_urc::line::{JudgeLine, LineNote, LineNoteKind, LinePlayfield, LineSide};
use urg_urc::ring::{Key, NoteModifiers, RingNote, RingNoteKind, RingPlayfield, TouchArea};
use urg_urc::{Chart, Extensions, ObjectId};

use super::{Filter, Group, RingKind, select};
use crate::clipboard::Selection;

fn ring(id: u64, at: i64, kind: RingNoteKind, is_break: bool) -> RingNote {
    RingNote {
        id: ObjectId(id),
        beat: Rational::from(at),
        kind,
        modifiers: NoteModifiers {
            is_break,
            ..NoteModifiers::default()
        },
        extensions: Extensions::new(),
    }
}

fn key(number: u8) -> Key {
    Key::new(number).unwrap()
}

fn line_note(id: u64, at: i64, kind: LineNoteKind, is_fake: bool, side: LineSide) -> LineNote {
    LineNote {
        tint: None,
        hit_effect_tint: None,
        id: ObjectId(id),
        kind,
        beat: Rational::from(at),
        end_beat: Rational::from(at),
        position_x: 0.0,
        side,
        is_fake,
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

/// Ring notes 1 to 5 and line notes 11 to 14 on lines 100 and 200.
fn chart() -> Chart {
    let mut chart = Chart::new("master", Rational::from(120));
    let tap = |key_number| RingNoteKind::Tap {
        key: key(key_number),
        style: Default::default(),
    };
    let hold = RingNoteKind::Hold {
        key: key(2),
        duration: Span::Beats(Rational::ONE),
    };
    let touch = |area: &str| RingNoteKind::Touch {
        area: area.parse::<TouchArea>().unwrap(),
        firework: false,
    };
    chart.ring = Some(RingPlayfield {
        notes: vec![
            ring(1, 0, tap(1), false),
            ring(2, 1, tap(5), true),
            ring(3, 2, hold, true),
            ring(4, 3, touch("C"), false),
            ring(5, 4, touch("B3"), true),
        ],
        ..Default::default()
    });
    chart.lines = Some(LinePlayfield {
        lines: vec![
            line(
                100,
                vec![
                    line_note(11, 0, LineNoteKind::Tap, false, LineSide::Above),
                    line_note(12, 2, LineNoteKind::Flick, true, LineSide::Below),
                ],
            ),
            line(
                200,
                vec![
                    line_note(13, 1, LineNoteKind::Flick, false, LineSide::Above),
                    line_note(14, 3, LineNoteKind::Drag, false, LineSide::Below),
                ],
            ),
        ],
        ..Default::default()
    });
    chart
}

fn ids(values: &[u64]) -> Vec<ObjectId> {
    values.iter().copied().map(ObjectId).collect()
}

#[test]
fn an_empty_filter_takes_every_note_in_beat_order() {
    let selection = select(&chart(), &Filter::default(), None);
    assert_eq!(selection.ring_notes, ids(&[1, 2, 3, 4, 5]));
    assert_eq!(selection.line_notes, ids(&[11, 13, 12, 14]));
    assert!(selection.lines.is_empty());
}

#[test]
fn ring_properties_leave_out_line_notes() {
    let chart = chart();
    let breaks = Filter {
        is_break: Some(true),
        ..Filter::default()
    };
    assert_eq!(
        select(&chart, &breaks, None),
        Selection {
            ring_notes: ids(&[2, 3, 5]),
            ..Selection::default()
        }
    );
    let holds_and_touches = Filter {
        ring_kinds: Some(vec![RingKind::Hold, RingKind::Touch]),
        ..Filter::default()
    };
    assert_eq!(select(&chart, &holds_and_touches, None).ring_notes, ids(&[3, 4, 5]));
    assert!(select(&chart, &holds_and_touches, None).line_notes.is_empty());
}

#[test]
fn keys_and_touch_groups_pick_places() {
    let chart = chart();
    let keys = Filter {
        keys: Some(vec![1, 2]),
        ..Filter::default()
    };
    assert_eq!(select(&chart, &keys, None).ring_notes, ids(&[1, 3]));
    let center = Filter {
        groups: Some(vec![Group::C]),
        ..Filter::default()
    };
    assert_eq!(select(&chart, &center, None).ring_notes, ids(&[4]));
    let both = Filter {
        keys: Some(vec![5]),
        groups: Some(vec![Group::B]),
        ..Filter::default()
    };
    assert_eq!(select(&chart, &both, None).ring_notes, ids(&[2, 5]));
}

#[test]
fn line_properties_leave_out_ring_notes() {
    let chart = chart();
    let flicks = Filter {
        line_kinds: Some(vec![LineNoteKind::Flick]),
        ..Filter::default()
    };
    assert_eq!(
        select(&chart, &flicks, None),
        Selection {
            line_notes: ids(&[13, 12]),
            ..Selection::default()
        }
    );
    let real_below = Filter {
        side: Some(LineSide::Below),
        is_fake: Some(false),
        ..Filter::default()
    };
    assert_eq!(select(&chart, &real_below, None).line_notes, ids(&[14]));
    let one_line = Filter {
        lines: Some(ids(&[100])),
        ..Filter::default()
    };
    assert_eq!(select(&chart, &one_line, None).line_notes, ids(&[11, 12]));
}

#[test]
fn an_empty_kind_list_keeps_to_the_other_playfield() {
    let chart = chart();
    let no_ring = Filter {
        ring_kinds: Some(Vec::new()),
        ..Filter::default()
    };
    let selection = select(&chart, &no_ring, None);
    assert!(selection.ring_notes.is_empty());
    assert_eq!(selection.line_notes.len(), 4);
}

#[test]
fn selecting_within_looks_only_among_what_is_selected() {
    let chart = chart();
    let within = Selection {
        ring_notes: ids(&[1, 2]),
        lines: ids(&[200]),
        line_notes: ids(&[12]),
    };
    let selection = select(&chart, &Filter::default(), Some(&within));
    assert_eq!(selection.ring_notes, ids(&[1, 2]));
    assert_eq!(selection.line_notes, ids(&[13, 12, 14]));
    let breaks = Filter {
        is_break: Some(true),
        ..Filter::default()
    };
    assert_eq!(select(&chart, &breaks, Some(&within)).ring_notes, ids(&[2]));
}

#[test]
fn filters_read_from_json() {
    let filter: Filter =
        serde_json::from_str(r#"{"ring_kinds": ["touch_hold"], "groups": ["E"], "side": "below"}"#).unwrap();
    assert_eq!(filter.ring_kinds, Some(vec![RingKind::TouchHold]));
    assert_eq!(filter.groups, Some(vec![Group::E]));
    assert_eq!(filter.side, Some(LineSide::Below));
    assert_eq!(serde_json::to_string(&Filter::default()).unwrap(), "{}");
    assert!(serde_json::from_str::<Filter>(r#"{"is_breaks": true}"#).is_err());
}
