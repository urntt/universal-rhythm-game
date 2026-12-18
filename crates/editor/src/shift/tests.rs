use urg_core::{Rational, Span, TempoChange, TempoMap};
use urg_urc::line::LinePlayfield;
use urg_urc::meter::Meter;
use urg_urc::ring::{RingNoteKind, RingPlayfield, SlideDuration, SpeedTarget};
use urg_urc::{Chart, Document};

use super::*;
use crate::{Edit, Project};

fn r(text: &str) -> Rational {
    text.parse().expect("a rational")
}

/// A chart at 120 BPM, 240 BPM from beat 4 and 60 BPM from beat 8, in 3/4 from beat 4, with:
/// - a tap at 4, a hold from 2 to 6, a hold from 2 to 4, a tap at 8 and a slide at 3 that waits until 4 and
///   moves until 6 in two segments of one beat;
/// - speed changes at 4 and 6;
/// - a line with a note from 4 to 6, an event from 2 to 4 and an event from 3 to 5.
fn chart() -> Chart {
    let mut chart = Chart::new("master", Rational::from(120));
    chart.timing.tempo = TempoMap::new(vec![
        TempoChange {
            beat: Rational::ZERO,
            bpm: Rational::from(120),
        },
        TempoChange {
            beat: Rational::from(4),
            bpm: Rational::from(240),
        },
        TempoChange {
            beat: Rational::from(8),
            bpm: Rational::from(60),
        },
    ])
    .expect("a tempo map");
    chart.timing.meters = vec![Meter {
        beat: Rational::from(4),
        numerator: 3,
        denominator: 4,
    }];
    let ring: RingPlayfield = serde_json::from_str(
        r#"{"notes": [
            {"id": 1, "beat": "2", "type": "hold", "key": 1, "duration": {"beats": "4"}},
            {"id": 2, "beat": "2", "type": "hold", "key": 2, "duration": {"beats": "2"}},
            {"id": 3, "beat": "3", "type": "slide", "key": 3, "head": {"kind": "star"}, "tracks": [
                {"segments": [{"kind": "straight", "end": 5}, {"kind": "straight", "end": 7}],
                 "wait": {"beats": "1"}, "duration": {"per_segment": [{"beats": "1"}, {"beats": "1"}]}}]},
            {"id": 4, "beat": "4", "type": "tap", "key": 4},
            {"id": 5, "beat": "8", "type": "tap", "key": 5}
        ], "speed_changes": [
            {"beat": "4", "target": "notes", "multiplier": "2"},
            {"beat": "6", "target": "notes", "multiplier": "3"}
        ]}"#,
    )
    .expect("a ring playfield");
    chart.ring = Some(ring);
    let line = serde_json::from_str(
        r#"{"id": 10, "notes": [{"id": 11, "kind": "hold", "beat": "4", "end_beat": "6", "position_x": 0,
                "speed": 1, "size": 1, "y_offset": 0, "visible_time": 999, "alpha": 255}],
            "layers": [{"move_x": [
                {"start": "2", "end": "4", "from": 0, "to": 100, "easing": {"curve": "linear"}},
                {"start": "4", "end": "4", "from": 100, "to": 50, "easing": {"curve": "linear"}},
                {"start": "5", "end": "7", "from": 50, "to": 0, "easing": {"curve": "linear"}}
            ]}]}"#,
    )
    .expect("a line");
    chart.lines = Some(LinePlayfield {
        lines: vec![line],
        ..LinePlayfield::default()
    });
    chart
}

fn notes(chart: &Chart) -> Vec<(u64, Rational)> {
    chart
        .ring
        .as_ref()
        .unwrap()
        .notes
        .iter()
        .map(|note| (note.id.0, note.beat))
        .collect()
}

fn duration(chart: &Chart, id: u64) -> Span {
    let note = chart
        .ring
        .as_ref()
        .unwrap()
        .notes
        .iter()
        .find(|note| note.id.0 == id)
        .unwrap();
    match &note.kind {
        RingNoteKind::Hold { duration, .. } => *duration,
        _ => panic!("not a hold"),
    }
}

fn slide(chart: &Chart) -> (Span, Vec<Span>) {
    let note = chart
        .ring
        .as_ref()
        .unwrap()
        .notes
        .iter()
        .find(|note| note.id.0 == 3)
        .unwrap();
    let RingNoteKind::Slide { tracks, .. } = &note.kind else {
        panic!("not a slide")
    };
    let SlideDuration::PerSegment(spans) = &tracks[0].duration else {
        panic!("not per segment")
    };
    (tracks[0].wait, spans.clone())
}

fn tempo(chart: &Chart) -> Vec<(Rational, Rational)> {
    chart
        .timing
        .tempo
        .changes()
        .iter()
        .map(|change| (change.beat, change.bpm))
        .collect()
}

fn events(chart: &Chart) -> Vec<(Rational, Rational)> {
    let line = &chart.lines.as_ref().unwrap().lines[0];
    line.layers[0]
        .move_x
        .iter()
        .map(|event| (event.start, event.end))
        .collect()
}

#[test]
fn inserted_beats_move_what_follows_and_lengthen_what_runs_across() {
    let shifted = shift(&chart(), r("4"), r("2")).expect("shifts");
    let after = &shifted.chart;
    assert!(shifted.removed_ring_notes.is_empty());
    assert_eq!(
        notes(after),
        [(1, r("2")), (2, r("2")), (3, r("3")), (4, r("6")), (5, r("10"))]
    );
    assert_eq!(duration(after, 1), Span::Beats(r("6")), "runs across the insertion");
    assert_eq!(duration(after, 2), Span::Beats(r("2")), "ends where the beats go in");
    // The slide's movement started where the beats went in, so it starts later and keeps its segments.
    assert_eq!(
        slide(after),
        (Span::Beats(r("3")), vec![Span::Beats(r("1")), Span::Beats(r("1"))])
    );
    // Changes at the insertion point stay there; later ones move.
    assert_eq!(
        tempo(after),
        [(r("0"), r("120")), (r("4"), r("240")), (r("10"), r("60"))]
    );
    assert_eq!(after.timing.meters[0].beat, r("4"));
    let speeds: Vec<_> = after
        .ring
        .as_ref()
        .unwrap()
        .speed_changes
        .iter()
        .map(|c| c.beat)
        .collect();
    assert_eq!(speeds, [r("4"), r("8")]);
    let line = &after.lines.as_ref().unwrap().lines[0];
    assert_eq!((line.notes[0].beat, line.notes[0].end_beat), (r("6"), r("8")));
    assert_eq!(events(after), [(r("2"), r("4")), (r("6"), r("6")), (r("7"), r("9"))]);
}

#[test]
fn taken_out_beats_remove_their_notes_and_shorten_what_runs_into_them() {
    let shifted = shift(&chart(), r("4"), r("-2")).expect("shifts");
    let after = &shifted.chart;
    assert_eq!(shifted.removed_ring_notes, [ObjectId(4)]);
    assert_eq!(shifted.removed_line_notes, [ObjectId(11)]);
    assert_eq!(notes(after), [(1, r("2")), (2, r("2")), (3, r("3")), (5, r("6"))]);
    assert_eq!(
        duration(after, 1),
        Span::Beats(r("2")),
        "the part in the removed beats is gone"
    );
    assert_eq!(duration(after, 2), Span::Beats(r("2")));
    assert_eq!(
        slide(after),
        (Span::Beats(r("1")), vec![Span::Beats(r("0")), Span::Beats(r("0"))])
    );
    assert_eq!(
        tempo(after),
        [(r("0"), r("120")), (r("4"), r("240")), (r("6"), r("60"))]
    );
    // The speed change at 4 and the one at 6, the end of the removed beats, collapse onto 4; the later one wins.
    let speeds: Vec<_> = after
        .ring
        .as_ref()
        .unwrap()
        .speed_changes
        .iter()
        .map(|change| (change.beat, change.multiplier, change.target))
        .collect();
    assert_eq!(speeds, [(r("4"), r("3"), SpeedTarget::Notes)]);
    assert_eq!(events(after), [(r("2"), r("4")), (r("4"), r("4")), (r("4"), r("5"))]);
}

#[test]
fn taking_out_beats_keeps_the_tempo_in_effect_after_them() {
    // Taking out beats 2 to 6 removes the tempo change at 4, but the 240 BPM it set is still in effect at 6.
    let after = shift(&chart(), r("2"), r("-4")).expect("shifts").chart;
    assert_eq!(
        tempo(&after),
        [(r("0"), r("120")), (r("2"), r("240")), (r("4"), r("60"))]
    );
    assert_eq!(after.timing.meters[0].beat, r("2"));
    // Taking out from the very start keeps a tempo at beat 0.
    let from_start = shift(&chart(), r("0"), r("-5")).expect("shifts").chart;
    assert_eq!(tempo(&from_start), [(r("0"), r("240")), (r("3"), r("60"))]);
    // Inserting at the very start keeps the first tempo for the inserted beats.
    let at_start = shift(&chart(), r("0"), r("4")).expect("shifts").chart;
    assert_eq!(
        tempo(&at_start),
        [(r("0"), r("120")), (r("8"), r("240")), (r("12"), r("60"))]
    );
}

#[test]
fn lengths_in_seconds_keep_their_length() {
    let mut chart = chart();
    let note = &mut chart.ring.as_mut().unwrap().notes[0];
    let RingNoteKind::Hold { duration: length, .. } = &mut note.kind else {
        panic!("a hold")
    };
    *length = Span::Seconds(r("1"));
    let after = shift(&chart, r("3"), r("1")).expect("shifts").chart;
    assert_eq!(duration(&after, 1), Span::Seconds(r("1")));
}

#[test]
fn a_shift_needs_beats_from_the_start_on() {
    assert_eq!(shift(&chart(), r("-1"), r("1")), Err(ShiftError::BeforeStart(r("-1"))));
    assert_eq!(shift(&chart(), r("1"), Rational::ZERO), Err(ShiftError::Nothing));
}

#[test]
fn a_shift_edit_is_one_undo_step() {
    let mut document = Document::new();
    document.charts.push(chart());
    let mut project = Project::new(document.clone());
    project
        .apply(
            "Delete a bar",
            [Edit::ShiftBeats {
                chart: "master".into(),
                at: r("4"),
                beats: r("-2"),
                shared: false,
            }],
        )
        .expect("applies");
    assert_eq!(notes(&project.document().charts[0]).len(), 4);
    assert_eq!(project.history().count(), 1);
    project.undo();
    assert_eq!(project.document(), &document);
    let missing = project.apply(
        "Delete a bar",
        [Edit::ShiftBeats {
            chart: "nope".into(),
            at: r("4"),
            beats: r("-2"),
            shared: false,
        }],
    );
    assert!(matches!(missing, Err(crate::EditError::ChartNotFound(_))));
}

#[test]
fn taking_out_inserted_beats_gives_the_chart_back() {
    let original = chart();
    for at in 0..20 {
        for beats in 1..5 {
            let at = Rational::new(at, 2).expect("a beat");
            let beats = Rational::new(beats, 3).expect("a length");
            let inserted = shift(&original, at, beats).expect("inserts").chart;
            let back = shift(&inserted, at, -beats).expect("takes out");
            assert!(back.removed_ring_notes.is_empty(), "at {at}, {beats} beats");
            assert_eq!(back.chart, original, "at {at}, {beats} beats");
        }
    }
}

#[test]
fn simai_end_marks_and_comments_move_with_the_beats() {
    let mut original = chart();
    let data = serde_json::json!({
        "difficulty": 5,
        "end_beat": "9",
        "comments": [{ "beat": "2", "text": "intro" }, { "beat": "5", "text": "chorus" }, { "beat": "x", "text": "?" }],
    });
    original.extensions.insert("simai", 1, data);
    let beats_of = |chart: &Chart| {
        let data = chart.extensions.object("simai").expect("the extension");
        let comments = data["comments"].as_array().expect("comments");
        let mut beats = vec![data["end_beat"].as_str().expect("an end").to_owned()];
        beats.extend(
            comments
                .iter()
                .map(|entry| entry["beat"].as_str().expect("a beat").to_owned()),
        );
        beats
    };
    let inserted = shift(&original, Rational::from(4), Rational::from(3))
        .expect("inserts")
        .chart;
    assert_eq!(beats_of(&inserted), ["12", "2", "8", "x"]);
    assert_eq!(inserted.extensions.get("simai").expect("the extension").version, 1);
    let deleted = shift(&original, Rational::from(4), Rational::from(-2))
        .expect("takes out")
        .chart;
    assert_eq!(beats_of(&deleted), ["7", "2", "4", "x"]);
    assert_eq!(
        shift(&inserted, Rational::from(4), Rational::from(-3))
            .expect("takes out")
            .chart,
        original
    );
}
