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
