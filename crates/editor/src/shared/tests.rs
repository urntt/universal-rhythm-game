use urg_core::{Rational, TempoMap};
use urg_urc::meter::Meter;
use urg_urc::{Chart, Document, Timing};

use super::*;
use crate::retime::{Keep, Retime};
use crate::{Edit, Project};

fn tempo(bpm: i64) -> TempoMap {
    TempoMap::constant(Rational::from(bpm)).expect("a tempo")
}

fn timing(offset: Rational, bpm: i64) -> Timing {
    Timing {
        offset,
        tempo: tempo(bpm),
        meters: Vec::new(),
    }
}

/// Master and Expert share everything, Basic has its own offset, and Remix its own tempo and offset.
fn song() -> Document {
    let mut document = Document::new();
    for (id, offset, bpm) in [
        ("master", 0, 120),
        ("expert", 0, 120),
        ("basic", 1, 120),
        ("remix", 1, 90),
    ] {
        let mut chart = Chart::new(id, Rational::from(bpm));
        chart.timing.offset = Rational::new(offset, 10).expect("a rational");
        let ring = chart.ring.get_or_insert_with(Default::default);
        ring.notes
            .push(serde_json::from_str(r#"{"id": 1, "beat": "8", "type": "tap", "key": 1}"#).expect("a note"));
        document.charts.push(chart);
    }
    document
}

fn bpm(project: &Project, id: &str) -> Rational {
    project.document().chart(id).expect("the chart").timing.tempo.changes()[0].bpm
}

fn first_beat(project: &Project, id: &str) -> Rational {
    let chart = project.document().chart(id).expect("the chart");
    chart.ring.as_ref().expect("a ring").notes[0].beat
}

#[test]
fn a_chart_shares_with_those_that_have_any_property_in_common() {
    let document = song();
    // Every chart has the same (empty) time signatures, so each shares something with all the others.
    assert_eq!(sharing(&document, "master"), ["expert", "basic", "remix"]);
    let mut lone = song();
    lone.charts[3].timing.meters.push(Meter {
        beat: Rational::from(4),
        numerator: 3,
        denominator: 4,
    });
    assert_eq!(sharing(&lone, "remix"), ["basic"]);
    assert!(sharing(&lone, "nope").is_empty());
}

#[test]
fn a_shared_tempo_change_keeps_each_charts_own_offset() {
    let mut project = Project::new(song());
    let edit = Edit::SetTiming {
        chart: "master".into(),
        timing: timing(Rational::ZERO, 150),
        shared: true,
    };
    project.apply("Faster", [edit]).expect("the edit applies");
    let bpms = ["master", "expert", "basic", "remix"].map(|id| bpm(&project, id));
    assert_eq!(bpms, [150, 150, 150, 90].map(Rational::from));
    let basic = project.document().chart("basic").expect("basic");
    assert_eq!(basic.timing.offset, Rational::new(1, 10).expect("a rational"));
    project.undo();
    assert_eq!(bpm(&project, "basic"), Rational::from(120));
}

#[test]
fn time_signatures_reach_every_chart_that_had_the_same_ones() {
    let mut project = Project::new(song());
    let mut waltz = timing(Rational::ZERO, 120);
    waltz.meters.push(Meter {
        beat: Rational::from(4),
        numerator: 3,
        denominator: 4,
    });
    let edit = Edit::SetTiming {
        chart: "master".into(),
        timing: waltz,
        shared: true,
    };
    project.apply("Waltz", [edit]).expect("the edit applies");
    // Remix shares nothing else, but it had the same signatures (none), so it takes the new ones too.
    assert!(
        project
            .document()
            .charts
            .iter()
            .all(|chart| chart.timing.meters.len() == 1)
    );
    assert_eq!(bpm(&project, "remix"), Rational::from(90));
}

#[test]
fn a_shared_retime_moves_each_chart_by_the_same_rule() {
    let mut project = Project::new(song());
    let edit = Edit::Retime {
        chart: "master".into(),
        timing: timing(Rational::ZERO, 150),
        rule: Retime {
            keep: Keep::Seconds,
            snap: None,
        },
        shared: true,
    };
    project.apply("Faster, same times", [edit]).expect("the edit applies");
    // Beat 8 at 120 BPM is 4 seconds after beat 0, which is beat 10 at 150 BPM, whatever the offset.
    let beats = ["master", "expert", "basic"].map(|id| first_beat(&project, id));
    assert_eq!(beats, [10, 10, 10].map(Rational::from));
    assert_eq!(first_beat(&project, "remix"), Rational::from(8));
    assert_eq!(project.history().count(), 1);
    project.undo();
    assert_eq!(first_beat(&project, "basic"), Rational::from(8));
}

#[test]
fn an_unshared_change_reaches_only_its_chart() {
    let mut project = Project::new(song());
    let edit = Edit::SetTiming {
        chart: "master".into(),
        timing: timing(Rational::ZERO, 150),
        shared: false,
    };
    project.apply("Faster", [edit]).expect("the edit applies");
    assert_eq!(bpm(&project, "expert"), Rational::from(120));
}

#[test]
fn a_shared_shift_shifts_every_chart_before_replacing_any() {
    let mut document = song();
    // Expert has a note in the beats to be taken out, and the others do not: all of them still shift.
    let ring = document.charts[1].ring.as_mut().expect("a ring");
    ring.notes
        .push(serde_json::from_str(r#"{"id": 2, "beat": "5", "type": "tap", "key": 2}"#).expect("a note"));
    let mut project = Project::new(document);
    let edit = Edit::ShiftBeats {
        chart: "master".into(),
        at: Rational::from(4),
        beats: Rational::from(-2),
        shared: true,
    };
    project.apply("Delete half a bar", [edit]).expect("the edit applies");
    let expert = project.document().chart("expert").expect("expert");
    assert_eq!(expert.ring.as_ref().expect("a ring").notes.len(), 1);
    assert_eq!(first_beat(&project, "basic"), Rational::from(6));
}

/// A judgment line with a name, a drawing order and a parent; `serde_json` fills in the defaults.
fn named_line(id: u64, name: &str, z_order: i32, parent: Option<u64>) -> serde_json::Value {
    serde_json::json!({ "id": id, "name": name, "z_order": z_order, "parent": parent })
}

/// Master: the chorus line 1, empty lines 2 and 3 and line 4 under the chorus. Expert copies the chorus (5, with a
/// note) and its child (10) and has three empty lines; Basic's chorus (9) is drawn higher and has a child (13);
/// Remix has two empty lines.
fn lined_song() -> Document {
    let charts = [
        (
            "master",
            vec![
                named_line(1, "chorus", 0, None),
                named_line(2, "", 0, None),
                named_line(3, "", 0, None),
                named_line(4, "child", 0, Some(1)),
            ],
        ),
        (
            "expert",
            vec![
                named_line(5, "chorus", 0, None),
                named_line(6, "", 0, None),
                named_line(7, "", 0, None),
                named_line(8, "", 0, None),
                named_line(10, "child", 0, Some(5)),
            ],
        ),
        (
            "basic",
            vec![named_line(9, "chorus", 2, None), named_line(13, "child", 0, Some(9))],
        ),
        ("remix", vec![named_line(11, "", 0, None), named_line(12, "", 0, None)]),
    ];
    let mut document = Document::new();
    for (id, lines) in charts {
        let mut chart = Chart::new(id, Rational::from(120));
        chart.lines = Some(
            serde_json::from_value(serde_json::json!({
                "canvas_width": 1350.0,
                "canvas_height": 900.0,
                "lines": lines,
            }))
            .expect("a line playfield"),
        );
        document.charts.push(chart);
    }
    let expert = document.charts[1].lines.as_mut().expect("lines");
    expert.lines[0].notes.push(urg_urc::line::LineNote {
        tint: None,
        hit_effect_tint: None,
        id: urg_urc::ObjectId(20),
        kind: urg_urc::line::LineNoteKind::Tap,
        beat: Rational::from(4),
        end_beat: Rational::from(4),
        position_x: 0.0,
        side: urg_urc::line::LineSide::Above,
        is_fake: false,
        speed: 1.0,
        size: 1.0,
        judge_area: 1.0,
        y_offset: 0.0,
        visible_time: 999.0,
        alpha: 255.0,
        hitsound: None,
        extensions: urg_urc::Extensions::new(),
    });
    document
}

fn shared_with(document: &Document, chart: &str, id: u64) -> Vec<(String, u64)> {
    line_sharing(document, chart, urg_urc::ObjectId(id))
        .into_iter()
        .map(|(chart, id)| (chart, id.0))
        .collect()
}

#[test]
fn lines_alike_in_look_and_animation_share_and_alike_lines_pair_in_order() {
    let document = lined_song();
    assert_eq!(shared_with(&document, "master", 1), [("expert".to_owned(), 5)]);
    // Expert has three empty lines to Master's two, so only Remix pairs them.
    assert_eq!(shared_with(&document, "master", 2), [("remix".to_owned(), 11)]);
    assert_eq!(shared_with(&document, "master", 3), [("remix".to_owned(), 12)]);
    assert!(shared_with(&document, "expert", 6).is_empty());
    assert!(shared_with(&document, "master", 99).is_empty());
    assert!(shared_with(&document, "nowhere", 1).is_empty());
}

#[test]
fn a_child_line_shares_only_where_its_parent_shares_too() {
    let document = lined_song();
    assert_eq!(shared_with(&document, "master", 4), [("expert".to_owned(), 10)]);
    assert_eq!(shared_with(&document, "basic", 13), Vec::<(String, u64)>::new());
}

#[test]
fn a_shared_line_update_reaches_each_sharing_line_and_leaves_their_notes() {
    let mut project = Project::new(lined_song());
    let before = project.document().clone();
    let mut chorus = project.document().charts[0].lines.as_ref().expect("lines").lines[0].clone();
    chorus.z_order = 3;
    chorus.name = "drop".into();
    let edit = Edit::UpdateSharedLine {
        chart: "master".into(),
        line: chorus,
    };
    project.apply("Raise the chorus", [edit]).expect("the edit applies");
    let line = |chart: usize, index: usize| {
        project.document().charts[chart].lines.as_ref().expect("lines").lines[index].clone()
    };
    let expert = line(1, 0);
    assert_eq!((expert.id.0, expert.z_order, expert.name.as_str()), (5, 3, "drop"));
    assert_eq!(expert.notes.len(), 1);
    assert_eq!(line(2, 0).z_order, 2);
    // The children still share, because their parents changed together.
    assert_eq!(
        shared_with(project.document(), "master", 4),
        [("expert".to_owned(), 10)]
    );
    project.undo();
    assert_eq!(*project.document(), before);
}

#[test]
fn a_shared_update_of_a_line_that_shares_with_none_changes_only_it() {
    let mut project = Project::new(lined_song());
    let mut line = project.document().charts[1].lines.as_ref().expect("lines").lines[1].clone();
    line.z_order = 1;
    project
        .apply(
            "Raise",
            [Edit::UpdateSharedLine {
                chart: "expert".into(),
                line,
            }],
        )
        .expect("the edit applies");
    let z_orders: Vec<i32> = project.document().charts[1]
        .lines
        .as_ref()
        .expect("lines")
        .lines
        .iter()
        .map(|line| line.z_order)
        .collect();
    assert_eq!(z_orders, [0, 1, 0, 0, 0]);
    let missing = serde_json::from_value(serde_json::json!({"id": 99})).expect("a line");
    let result = project.apply(
        "Missing",
        [Edit::UpdateSharedLine {
            chart: "expert".into(),
            line: missing,
        }],
    );
    assert!(matches!(result, Err(crate::EditError::LineNotFound { .. })));
}
