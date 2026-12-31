use urg_audio::cues::{Cue, Trigger, schedule};
use urg_core::Rational;

use super::*;

fn note(id: u64, kind: &str, beat: i64, end_beat: i64, is_fake: bool) -> urg_urc::line::LineNote {
    serde_json::from_value(serde_json::json!({
        "id": id, "kind": kind, "beat": beat, "end_beat": end_beat, "is_fake": is_fake, "position_x": 0.0,
        "speed": 1.0, "size": 1.0, "y_offset": 0.0, "visible_time": 999.0, "alpha": 1.0,
    }))
    .expect("a note")
}

fn chart() -> Chart {
    let mut chart = Chart::new("main", Rational::from(120));
    let line = serde_json::from_str(
        r#"{"id": 1,
                "layers": [{"move_x": [{"start": 2, "end": 3, "from": 0.0, "to": 1.0, "easing": {"curve": "linear"}}]}],
                "extended": {"color": [{"start": 1, "end": 1, "from": [0, 0, 0], "to": [9, 9, 9],
                    "easing": {"curve": "linear"}}]},
                "notes": []}"#,
    )
    .expect("a line");
    chart.lines = Some(urg_urc::line::LinePlayfield {
        lines: vec![line],
        ..urg_urc::line::LinePlayfield::default()
    });
    let lines = chart.lines.as_mut().expect("lines");
    lines.lines[0].notes = vec![
        note(2, "tap", 1, 1, false),
        note(3, "hold", 2, 4, true),
        note(4, "flick", 3, 3, false),
        note(5, "hold", 5, 7, false),
    ];
    chart
}

#[test]
fn notes_and_events_come_in_order_of_beat() {
    let tags: Vec<(f64, String)> = moments(&chart())
        .into_iter()
        .map(|moment| (moment.beat, moment.tag))
        .collect();
    let expected = [
        (1.0, "note.tap"),
        (1.0, "event.color"),
        (2.0, "fake.hold"),
        (2.0, "event.move_x"),
        (3.0, "note.flick"),
        (5.0, "note.hold"),
        (7.0, "note_end.hold"),
    ];
    let expected: Vec<(f64, String)> = expected.iter().map(|(beat, tag)| (*beat, (*tag).to_owned())).collect();
    assert_eq!(tags, expected);
}

#[test]
fn a_cue_on_notes_skips_fakes_and_events() {
    let clap = Cue::new(
        "clap",
        Trigger::Tags {
            tags: vec!["note".into()],
        },
    );
    let plays = schedule(&[clap], &moments(&chart()), 0.0, 10.0).expect("a valid cue");
    let beats: Vec<f64> = plays.iter().map(|play| play.beat).collect();
    assert_eq!(beats, [1.0, 3.0, 5.0]);
}

#[test]
fn ring_notes_are_tagged_by_kind() {
    let mut chart = Chart::new("main", Rational::from(120));
    chart.ring =
        Some(serde_json::from_str(r#"{"notes": [{"id": 1, "beat": 2, "type": "tap", "key": 3}]}"#).expect("a ring"));
    let tags: Vec<String> = moments(&chart).into_iter().map(|moment| moment.tag).collect();
    assert_eq!(tags, ["note.tap"]);
}

#[test]
fn a_ring_mine_is_tagged_apart_so_a_cue_on_notes_skips_it() {
    let mut chart = Chart::new("main", Rational::from(120));
    chart.ring = Some(
        serde_json::from_str(
            r#"{"notes": [{"id": 1, "beat": 2, "type": "tap", "key": 3},
                {"id": 2, "beat": 3, "type": "tap", "key": 4, "modifiers": {"is_mine": true}}]}"#,
        )
        .expect("a ring"),
    );
    let tags: Vec<String> = moments(&chart).into_iter().map(|moment| moment.tag).collect();
    assert_eq!(tags, ["note.tap", "mine.tap"]);
    let clap = Cue::new(
        "clap",
        Trigger::Tags {
            tags: vec!["note".into()],
        },
    );
    let plays = schedule(&[clap], &moments(&chart), 0.0, 10.0).expect("a valid cue");
    assert_eq!(plays.iter().map(|play| play.beat).collect::<Vec<_>>(), [2.0]);
}

#[test]
fn every_kind_of_ring_note_has_its_tag() {
    use urg_format_simai::Simai;
    use urg_urc::ChartFormat;

    // The last note is not Simai the reader understands, so it is kept as written.
    let simai = b"&first=0\n&inote_5=(120){4}1,2h[4:1],B1,C1h[4:1],1-5[4:1],9z9,E\n";
    let document = Simai.import(simai).expect("the chart reads").document;
    let tags: Vec<String> = moments(&document.charts[0])
        .into_iter()
        .map(|moment| moment.tag)
        .collect();
    assert_eq!(
        tags,
        [
            "note.tap",
            "note.hold",
            "note.touch",
            "note.touch_hold",
            "note.slide",
            "note.raw"
        ]
    );
}
