use urg_core::{Rational, Span};
use urg_urc::Extensions;
use urg_urc::line::{
    Easing, Event, EventLayer, EventValue, JudgeLine, LineNote, LineNoteKind, LinePlayfield, LineSide,
};
use urg_urc::meter::Meter;
use urg_urc::ring::{Key, NoteModifiers, RingNote, RingNoteKind, RingPlayfield, SlideDuration};
use urg_urc::{Chart, ObjectId};

use super::{NudgeError, move_by, quantize, stretch};
use crate::Edit;
use crate::clipboard::Selection;
use crate::snap::Grid;

fn beat(text: &str) -> Rational {
    text.parse().expect("a beat")
}

fn tap(id: u64, at: &str) -> RingNote {
    RingNote {
        id: ObjectId(id),
        beat: beat(at),
        kind: RingNoteKind::Tap {
            key: Key::new(1).expect("a key"),
            style: Default::default(),
        },
        modifiers: NoteModifiers::default(),
        extensions: Extensions::new(),
    }
}

fn hold(id: u64, start: &str, end: &str) -> LineNote {
    LineNote {
        tint: None,
        hit_effect_tint: None,
        id: ObjectId(id),
        kind: LineNoteKind::Hold,
        beat: beat(start),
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

fn chart() -> Chart {
    let mut line: JudgeLine = serde_json::from_value(serde_json::json!({ "id": 1 })).expect("a line");
    line.layers = vec![EventLayer {
        move_x: vec![Event {
            start: beat("1"),
            end: beat("3"),
            from: EventValue::Number(0.0),
            to: EventValue::Number(100.0),
            easing: Easing::LINEAR,
            extensions: Extensions::new(),
        }],
        ..EventLayer::default()
    }];
    line.notes = vec![hold(10, "1/3", "5/3")];
    let mut other: JudgeLine = serde_json::from_value(serde_json::json!({ "id": 2 })).expect("a line");
    other.notes = vec![hold(20, "2", "2"), hold(21, "9/4", "7/3")];
    let mut chart = Chart::new("master", Rational::from(120));
    chart.ring = Some(RingPlayfield {
        notes: vec![tap(30, "1/2"), tap(31, "7/8")],
        ..RingPlayfield::default()
    });
    chart.lines = Some(LinePlayfield {
        lines: vec![line, other],
        ..LinePlayfield::default()
    });
    chart
}

fn moved_beats(edits: &[Edit]) -> Vec<(u64, Rational, Option<Rational>)> {
    edits
        .iter()
        .filter_map(|edit| match edit {
            Edit::UpdateRingNote { note, .. } => Some((note.id.0, note.beat, None)),
            Edit::UpdateLineNote { note, .. } => Some((note.id.0, note.beat, Some(note.end_beat))),
            _ => None,
        })
        .collect()
}

#[test]
fn a_moved_line_takes_its_animations_and_notes() {
    let selection = Selection {
        ring_notes: vec![ObjectId(30)],
        lines: vec![ObjectId(1)],
        line_notes: vec![ObjectId(10), ObjectId(21)],
    };
    let edits = move_by(&chart(), &selection, beat("1/2")).expect("moves");
    assert_eq!(
        moved_beats(&edits),
        [
            (30, beat("1"), None),
            (10, beat("5/6"), Some(beat("13/6"))),
            (21, beat("11/4"), Some(beat("17/6"))),
        ]
    );
    let line = edits
        .iter()
        .find_map(|edit| match edit {
            Edit::UpdateLine { line, .. } => Some(line),
            _ => None,
        })
        .expect("the line");
    assert_eq!(
        (line.layers[0].move_x[0].start, line.layers[0].move_x[0].end),
        (beat("3/2"), beat("7/2"))
    );
    assert_eq!(move_by(&chart(), &selection, Rational::ZERO), Ok(Vec::new()));
}

#[test]
fn nothing_moves_before_the_first_beat() {
    let selection = Selection {
        lines: vec![ObjectId(1)],
        ..Selection::default()
    };
    // Line 1's hold starts at 1/3, so the line can move back a third of a beat but not half a beat.
    assert_eq!(
        move_by(&chart(), &selection, beat("-1/2")),
        Err(NudgeError::BeforeStart)
    );
    assert!(move_by(&chart(), &selection, beat("-1/3")).is_ok());
    assert_eq!(
        move_by(
            &chart(),
            &Selection {
                line_notes: vec![ObjectId(99)],
                ..Selection::default()
            },
            beat("1")
        ),
        Err(NudgeError::LineNoteNotFound(ObjectId(99)))
    );
}

#[test]
fn notes_snap_to_the_grid_and_only_moved_notes_become_edits() {
    let selection = Selection {
        ring_notes: vec![ObjectId(30), ObjectId(31)],
        lines: vec![ObjectId(2)],
        line_notes: Vec::new(),
    };
    let edits = quantize(&chart(), &selection, Grid::new(2).expect("a grid")).expect("snaps");
    // 1/2 and 2 are on the grid already; 9/4 to 7/3 snaps to 5/2, and its end follows.
    assert_eq!(
        moved_beats(&edits),
        [(31, beat("1"), None), (21, beat("5/2"), Some(beat("5/2")))]
    );
}

#[test]
fn bars_set_where_the_grid_starts() {
    let mut chart = chart();
    // A bar of 3/8 first: bar lines at 3/2 and then every 3/2 beats.
    chart.timing.meters = vec![Meter {
        beat: Rational::ZERO,
        numerator: 3,
        denominator: 8,
    }];
    let selection = Selection {
        line_notes: vec![ObjectId(10)],
        ..Selection::default()
    };
    let edits = quantize(&chart, &selection, Grid::new(1).expect("a grid")).expect("snaps");
    // In the first bar the whole-beat lines are 0, 1 and the bar line at 3/2.
    assert_eq!(moved_beats(&edits), [(10, beat("0"), Some(beat("3/2")))]);
}

#[test]
fn a_stretch_scales_beats_lengths_and_animations_around_the_anchor() {
    let mut chart = chart();
    let hold = RingNote {
        kind: RingNoteKind::Hold {
            key: Key::new(2).expect("a key"),
            duration: Span::Seconds(beat("1/2")),
        },
        ..tap(32, "2")
    };
    chart.ring.as_mut().expect("a ring").notes.push(hold);
    let selection = Selection {
        ring_notes: vec![ObjectId(31), ObjectId(32)],
        lines: vec![ObjectId(1)],
        line_notes: vec![ObjectId(21)],
    };
    let edits = stretch(&chart, &selection, beat("1"), beat("1/2")).expect("the stretch");
    assert_eq!(
        moved_beats(&edits),
        [
            (31, beat("15/16"), None),
            (32, beat("3/2"), None),
            (10, beat("2/3"), Some(beat("4/3"))),
            (21, beat("13/8"), Some(beat("5/3"))),
        ]
    );
    let Edit::UpdateRingNote { note, .. } = &edits[1] else {
        panic!("the hold comes second");
    };
    assert!(matches!(note.kind, RingNoteKind::Hold { duration: Span::Seconds(length), .. } if length == beat("1/4")));
    let Some(Edit::UpdateLine { line, .. }) = edits.iter().find(|edit| matches!(edit, Edit::UpdateLine { .. })) else {
        panic!("the line moves");
    };
    let event = &line.layers[0].move_x[0];
    assert_eq!((event.start, event.end), (beat("1"), beat("2")));
}

#[test]
fn a_stretch_needs_a_positive_factor_and_stays_after_the_first_beat() {
    let selection = Selection {
        ring_notes: vec![ObjectId(30)],
        ..Selection::default()
    };
    assert_eq!(
        stretch(&chart(), &selection, beat("1"), beat("0")),
        Err(NudgeError::Factor(beat("0")))
    );
    assert_eq!(
        stretch(&chart(), &selection, beat("1"), beat("3")),
        Err(NudgeError::BeforeStart)
    );
    assert!(
        stretch(&chart(), &selection, beat("1"), beat("1"))
            .expect("no stretch")
            .is_empty()
    );
}

#[test]
fn a_stretch_scales_every_slide_length_and_counts_a_twice_selected_note_once() {
    let mut chart = chart();
    let slide: RingNote = serde_json::from_str(
        r#"{"id": 33, "beat": "2", "type": "slide", "key": 1, "tracks": [
            {"segments": [{"kind": "straight", "end": 5}], "wait": {"beats": "1"},
             "duration": {"total": {"beats": "2"}}},
            {"segments": [{"kind": "straight", "end": 3}, {"kind": "straight", "end": 6}], "wait": {"beats": "1"},
             "duration": {"per_segment": [{"beats": "1"}, {"seconds": "1"}]}}]}"#,
    )
    .expect("a slide");
    chart.ring.as_mut().expect("a ring").notes.push(slide);
    let selection = Selection {
        ring_notes: vec![ObjectId(33), ObjectId(33)],
        lines: vec![ObjectId(1), ObjectId(1)],
        line_notes: Vec::new(),
    };
    let edits = stretch(&chart, &selection, beat("0"), beat("2")).expect("the stretch");
    // The slide, the line and the line's note each give one edit, though the slide and the line were picked twice.
    assert_eq!(edits.len(), 3, "{edits:?}");
    let Edit::UpdateRingNote { note, .. } = &edits[0] else {
        panic!("the slide comes first");
    };
    assert_eq!(note.beat, beat("4"));
    let RingNoteKind::Slide { tracks, .. } = &note.kind else {
        panic!("a slide");
    };
    assert_eq!(tracks[0].wait, Span::Beats(beat("2")));
    assert_eq!(tracks[0].duration, SlideDuration::Total(Span::Beats(beat("4"))));
    assert_eq!(
        tracks[1].duration,
        SlideDuration::PerSegment(vec![Span::Beats(beat("2")), Span::Seconds(beat("2"))])
    );
}

/// The chart in a project, with the objects that `picks` turns on selected: taps 30 and 31, lines 1 and 2, and line
/// notes 10, 20 and 21, which may also come with their line.
fn picked(picks: [bool; 7]) -> (crate::Project, Selection) {
    let mut document = urg_urc::Document::new();
    document.charts.push(chart());
    let ids = |range: std::ops::Range<usize>, values: &[u64]| -> Vec<ObjectId> {
        range
            .zip(values)
            .filter(|&(index, _)| picks[index])
            .map(|(_, &id)| ObjectId(id))
            .collect()
    };
    let selection = Selection {
        ring_notes: ids(0..2, &[30, 31]),
        lines: ids(2..4, &[1, 2]),
        line_notes: ids(4..7, &[10, 20, 21]),
    };
    (crate::Project::new(document), selection)
}

proptest::proptest! {
    /// Moving a selection later and back, or stretching it and stretching it back, gives the chart it started from,
    /// and undoing the first step does too.
    #[test]
    fn moves_and_stretches_undo_each_other(
        picks in proptest::prelude::any::<[bool; 7]>(),
        offset in (1i64..40, 1i64..9),
        factor in (1i64..9, 1i64..9),
        anchor in (0i64..12, 1i64..5),
    ) {
        let offset = Rational::new(offset.0.into(), offset.1.into()).expect("an offset");
        let factor = Rational::new(factor.0.into(), factor.1.into()).expect("a factor");
        let anchor = Rational::new(anchor.0.into(), anchor.1.into()).expect("an anchor");
        let (mut project, selection) = picked(picks);
        let before = project.document().charts[0].clone();
        let there = move_by(&before, &selection, offset).expect("the move");
        project.apply("Move", there).expect("applies");
        let back = move_by(&project.document().charts[0], &selection, -offset).expect("the move back");
        project.apply("Back", back).expect("applies");
        proptest::prop_assert_eq!(&project.document().charts[0], &before);
        let (mut project, selection) = picked(picks);
        // A stretch around an anchor after some of the notes can push them before the first beat.
        let Ok(there) = stretch(&before, &selection, anchor, factor) else {
            return Ok(());
        };
        project.apply("Stretch", there).expect("applies");
        let back = stretch(&project.document().charts[0], &selection, anchor, Rational::ONE / factor)
            .expect("the stretch back");
        project.apply("Back", back).expect("applies");
        proptest::prop_assert_eq!(&project.document().charts[0], &before);
        project.undo();
        project.undo();
        proptest::prop_assert_eq!(&project.document().charts[0], &before);
    }
}
