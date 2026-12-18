use urg_core::{Rational, Span, TempoChange, TempoMap};
use urg_urc::line::LinePlayfield;
use urg_urc::ring::{RingNoteKind, RingPlayfield, SlideDuration};
use urg_urc::{Chart, Document, Timing};

use super::*;
use crate::{Edit, Project};

fn r(text: &str) -> Rational {
    text.parse().expect("a rational")
}

fn timing(offset: &str, bpm: i64) -> Timing {
    Timing {
        offset: r(offset),
        tempo: TempoMap::constant(Rational::from(bpm)).expect("a tempo"),
        meters: Vec::new(),
    }
}

/// A chart at 120 BPM with a tap and a hold at beat 8, a slide at beat 8 that waits one beat and moves for one
/// second, a speed change at beat 4 and one line with a note and an event.
fn chart() -> Chart {
    let mut chart = Chart::new("master", Rational::from(120));
    let ring: RingPlayfield = serde_json::from_str(
        r#"{"notes": [
            {"id": 1, "beat": "8", "type": "tap", "key": 1},
            {"id": 2, "beat": "8", "type": "hold", "key": 2, "duration": {"beats": "2"}},
            {"id": 3, "beat": "8", "type": "slide", "key": 3, "head": {"kind": "star"}, "tracks": [
                {"segments": [{"kind": "straight", "end": 7}], "wait": {"beats": "1"},
                 "duration": {"total": {"seconds": "1"}}}]}
        ], "speed_changes": [{"beat": "4", "target": "notes", "multiplier": "2"}]}"#,
    )
    .expect("a ring playfield");
    chart.ring = Some(ring);
    let line = serde_json::from_str(
        r#"{"id": 10, "layers": [{"move_x": [{"start": "2", "end": "6", "from": 0, "to": 100,
                "easing": {"curve": "linear"}}]}],
            "judge_layers": [{"rotate": [{"start": "4", "end": "8", "from": 0, "to": 90,
                "easing": {"curve": "linear"}}]}],
            "notes": [{"id": 11, "kind": "hold", "beat": "4", "end_beat": "6", "position_x": 0, "speed": 1,
                "size": 1, "y_offset": 0, "visible_time": 999, "alpha": 255}]}"#,
    )
    .expect("a line");
    chart.lines = Some(LinePlayfield {
        lines: vec![line],
        ..LinePlayfield::default()
    });
    chart
}

fn seconds(chart: &Chart, beat: Rational) -> Rational {
    chart.timing.audio_seconds_at(beat).expect("a time")
}

#[test]
fn keeping_beats_only_changes_the_timing() {
    let before = chart();
    let after = retime(&before, timing("0", 150), Retime::default()).expect("retimes");
    assert_eq!(after.ring, before.ring);
    assert_eq!(after.lines, before.lines);
    assert_eq!(after.timing, timing("0", 150));
    // VISION's example: the slide still starts on beat 8 (now at 3.2 seconds) and still moves for one second.
    let RingNoteKind::Slide { tracks, .. } = &after.ring.as_ref().unwrap().notes[2].kind else {
        panic!("a slide");
    };
    assert_eq!(seconds(&after, r("8")), r("16/5"));
    assert_eq!(
        tracks[0].duration,
        SlideDuration::Total(Span::Seconds(Rational::from(1)))
    );
}

#[test]
fn keeping_seconds_moves_every_beat_to_the_same_time() {
    let before = chart();
    let rule = Retime {
        keep: Keep::Seconds,
        snap: None,
    };
    let after = retime(&before, timing("0", 150), rule).expect("retimes");
    let ring = after.ring.as_ref().expect("ring");
    // Beat 8 at 120 BPM is 4 seconds in: beat 10 at 150 BPM.
    assert!(ring.notes.iter().all(|note| note.beat == r("10")));
    let RingNoteKind::Hold { duration, .. } = &ring.notes[1].kind else {
        panic!("a hold");
    };
    // Two beats at 120 BPM last a second: two and a half beats at 150 BPM.
    assert_eq!(*duration, Span::Beats(r("5/2")));
    let RingNoteKind::Slide { tracks, .. } = &ring.notes[2].kind else {
        panic!("a slide");
    };
    assert_eq!(tracks[0].wait, Span::Beats(r("5/4")));
    assert_eq!(
        tracks[0].duration,
        SlideDuration::Total(Span::Seconds(Rational::from(1)))
    );
    assert_eq!(ring.speed_changes[0].beat, r("5"));

    let line = &after.lines.as_ref().expect("lines").lines[0];
    assert_eq!((line.notes[0].beat, line.notes[0].end_beat), (r("5"), r("15/2")));
    let moved = &line.layers[0].move_x[0];
    assert_eq!((moved.start, moved.end), (r("5/2"), r("15/2")));
    let turned = &line.judge_layers.as_ref().expect("judge layers")[0].rotate[0];
    assert_eq!((turned.start, turned.end), (r("5"), r("10")));

    // Each note still sounds when it did.
    for (old, new) in before.ring.as_ref().unwrap().notes.iter().zip(&ring.notes) {
        assert_eq!(seconds(&before, old.beat), seconds(&after, new.beat));
    }
}

#[test]
fn a_new_offset_moves_beats_and_lengths_follow_tempo_changes() {
    let before = chart();
    let rule = Retime {
        keep: Keep::Seconds,
        snap: None,
    };
    // Beat 0 now comes half a second into the audio, so 4 seconds is 3.5 seconds of tempo: beat 7.
    let later = retime(&before, timing("1/2", 120), rule).expect("retimes");
    assert_eq!(later.ring.as_ref().unwrap().notes[0].beat, r("7"));

    // From beat 8.5 the tempo doubles, so the second the hold lasts is half a beat and then three beats.
    let changing = Timing {
        offset: Rational::ZERO,
        tempo: TempoMap::new(vec![
            TempoChange {
                beat: Rational::ZERO,
                bpm: Rational::from(120),
            },
            TempoChange {
                beat: r("17/2"),
                bpm: Rational::from(240),
            },
        ])
        .expect("a tempo"),
        meters: Vec::new(),
    };
    let after = retime(&before, changing, rule).expect("retimes");
    let ring = after.ring.as_ref().unwrap();
    assert_eq!(ring.notes[1].beat, r("8"));
    let RingNoteKind::Hold { duration, .. } = &ring.notes[1].kind else {
        panic!("a hold");
    };
    assert_eq!(*duration, Span::Beats(r("7/2")));
}

#[test]
fn snapping_rounds_moved_beats_to_the_grid() {
    let rule = Retime {
        keep: Keep::Seconds,
        snap: Some(crate::snap::Grid::new(4).expect("a grid")),
    };
    // 4 seconds at 130 BPM is beat 26/3, about 8.667, which rounds to 8.75 on a quarter-beat grid.
    let after = retime(&chart(), timing("0", 130), rule).expect("retimes");
    assert_eq!(after.ring.as_ref().unwrap().notes[0].beat, r("35/4"));
}

#[test]
fn snapping_counts_the_grid_from_the_new_bar_lines() {
    let rule = Retime {
        keep: Keep::Seconds,
        snap: Some(crate::snap::Grid::new(1).expect("a grid")),
    };
    let mut new = timing("0", 66);
    new.meters = vec![urg_urc::meter::Meter {
        beat: Rational::ZERO,
        numerator: 7,
        denominator: 8,
    }];
    // 4 seconds at 66 BPM is beat 4.4, in the 7/8 bar from beat 3.5, whose quarter-note lines are 3.5 and 4.5.
    let after = retime(&chart(), new, rule).expect("retimes");
    assert_eq!(after.ring.as_ref().unwrap().notes[0].beat, r("9/2"));
}

#[test]
fn a_retime_edit_is_one_undo_step() {
    let mut document = Document::new();
    document.charts.push(chart());
    let mut project = Project::new(document.clone());
    let rule = Retime {
        keep: Keep::Seconds,
        snap: None,
    };
    project
        .apply(
            "Change the tempo",
            [Edit::Retime {
                chart: "master".into(),
                timing: timing("0", 150),
                rule,
                shared: false,
            }],
        )
        .expect("the edit applies");
    assert_eq!(
        project.document().charts[0].ring.as_ref().unwrap().notes[0].beat,
        r("10")
    );
    assert!(project.undo().is_some());
    assert_eq!(project.document(), &document);
    let missing = project.apply(
        "Change the tempo",
        [Edit::Retime {
            chart: "basic".into(),
            timing: timing("0", 150),
            rule,
            shared: false,
        }],
    );
    assert!(missing.is_err());
}

#[test]
fn keeping_seconds_moves_touch_holds_and_extended_line_events() {
    let mut before = chart();
    let ring = before.ring.as_mut().expect("ring");
    ring.notes.push(
        serde_json::from_str(
            r#"{"id": 4, "beat": "4", "type": "touch_hold", "area": "C", "duration": {"beats": "2"}}"#,
        )
        .expect("a touch hold"),
    );
    ring.notes
        .push(serde_json::from_str(r#"{"id": 5, "beat": "2", "type": "touch", "area": "C"}"#).expect("a touch"));
    let line = &mut before.lines.as_mut().expect("lines").lines[0];
    let event = |start: &str, end: &str| -> Event {
        serde_json::from_value(serde_json::json!({
            "start": start, "end": end, "from": 0, "to": 1, "easing": {"curve": "linear"}
        }))
        .expect("an event")
    };
    line.extended.scale_x = vec![event("2", "4")];
    line.extended.text = vec![event("4", "8")];
    line.extended.gif = Some(vec![event("0", "2")]);
    let rule = Retime {
        keep: Keep::Seconds,
        snap: None,
    };
    let after = retime(&before, timing("0", 60), rule).expect("retimes");

    // At 60 BPM a beat lasts twice as long, so every beat halves and so does every length in beats.
    let ring = after.ring.as_ref().expect("ring");
    let RingNoteKind::TouchHold { duration, .. } = &ring.notes[3].kind else {
        panic!("a touch hold");
    };
    assert_eq!((ring.notes[3].beat, *duration), (r("2"), Span::Beats(r("1"))));
    assert_eq!(ring.notes[4].beat, r("1"));
    let extended = &after.lines.as_ref().expect("lines").lines[0].extended;
    assert_eq!((extended.scale_x[0].start, extended.scale_x[0].end), (r("1"), r("2")));
    assert_eq!((extended.text[0].start, extended.text[0].end), (r("2"), r("4")));
    let gif = &extended.gif.as_ref().expect("gif events")[0];
    assert_eq!((gif.start, gif.end), (Rational::ZERO, r("1")));
}

#[test]
fn beats_that_do_not_fit_name_what_could_not_move() {
    let rule = Retime {
        keep: Keep::Seconds,
        snap: None,
    };
    let huge = Rational::new(i128::MAX, 1).expect("a beat");
    let mut ring_chart = chart();
    ring_chart.ring.as_mut().expect("ring").notes[0].beat = huge;
    let error = retime(&ring_chart, timing("0", 7), rule).expect_err("the beat overflows");
    assert!(
        matches!(&error, RetimeError::Time { what, .. } if what == "ring note #1"),
        "{error:?}"
    );
    assert!(
        error.to_string().starts_with("ring note #1 cannot be moved: "),
        "{error}"
    );

    let mut line_chart = chart();
    line_chart.lines.as_mut().expect("lines").lines[0].layers[0].move_x[0].end = huge;
    let error = retime(&line_chart, timing("0", 7), rule).expect_err("the event overflows");
    assert!(
        matches!(&error, RetimeError::Time { what, .. } if what == "line #10 event"),
        "{error:?}"
    );

    // The same tempo keeps every beat, but a beat this large is past the last bar that can be counted.
    let mut snapped = chart();
    snapped.ring.as_mut().expect("ring").notes[0].beat = Rational::new(i128::MAX / 1000, 1).expect("a beat");
    let grid = Retime {
        keep: Keep::Seconds,
        snap: Some(crate::snap::Grid::new(4).expect("a grid")),
    };
    let error = retime(&snapped, timing("0", 120), grid).expect_err("the grid overflows");
    assert!(
        matches!(&error, RetimeError::Snap { what, .. } if what == "ring note #1"),
        "{error:?}"
    );
    assert!(
        error
            .to_string()
            .starts_with("ring note #1 cannot be rounded to the grid: "),
        "{error}"
    );
}

#[test]
fn keeping_seconds_moves_the_simai_marks_and_leaves_unreadable_beats() {
    let mut before = chart();
    before.extensions.insert_object(
        "simai",
        1,
        serde_json::json!({
            "end_beat": "8",
            "comments": [{"beat": "4", "text": "verse"}, {"beat": "not a beat", "text": "kept"}],
            "signatures": [{"beat": "2"}]
        })
        .as_object()
        .expect("an object")
        .clone(),
    );
    let rule = Retime {
        keep: Keep::Seconds,
        snap: None,
    };
    let after = retime(&before, timing("0", 60), rule).expect("retimes");
    let data = after.extensions.object("simai").expect("the extension");
    assert_eq!(data["end_beat"], "4");
    assert_eq!(data["comments"][0]["beat"], "2");
    assert_eq!(data["comments"][1]["beat"], "not a beat");
    assert_eq!(data["signatures"][0]["beat"], "1");
    assert_eq!(after.extensions.get("simai").expect("the extension").version, 1);
}

proptest::proptest! {
    /// Keeping seconds under a new tempo and offset, then going back to the old timing, puts every beat and length
    /// back where it was.
    #[test]
    fn keeping_seconds_there_and_back_restores_the_chart(
        changes in proptest::collection::vec((1i64..24, 1i64..4, 60i64..300, 1i64..4), 0..4),
        bpm in (60i64..300, 1i64..4),
        offset in (-4i64..4, 1i64..8),
    ) {
        let rational = |(num, den): (i64, i64)| Rational::new(num.into(), den.into()).expect("a fraction");
        let mut tempo = vec![TempoChange { beat: Rational::ZERO, bpm: rational(bpm) }];
        let mut beat = Rational::ZERO;
        for (step, steps, bpm, den) in changes {
            beat = beat + rational((step, steps));
            tempo.push(TempoChange { beat, bpm: rational((bpm, den)) });
        }
        let new = Timing {
            offset: rational(offset),
            tempo: TempoMap::new(tempo).expect("a tempo"),
            meters: Vec::new(),
        };
        let before = chart();
        let rule = Retime { keep: Keep::Seconds, snap: None };
        let there = retime(&before, new, rule).expect("the new timing");
        let back = retime(&there, before.timing.clone(), rule).expect("the way back");
        proptest::prop_assert_eq!(back, before);
    }
}
