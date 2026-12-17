use urg_urc::{ChartFormat, Document};

use super::*;
use crate::falling;
use crate::ring::{self, JudgeMode, Schemes};

/// Taps at 0.5 s and 1 s and a Hold from 1.5 s to 2.5 s, at x = -400, 400 and -400 on one still line.
fn lines() -> Document {
    let note = |kind: u8, start: u32, end: u32, x: f64| {
        format!(
            r#"{{"type": {kind}, "startTime": [{start}, 0, 1], "endTime": [{end}, 0, 1], "positionX": {x},
            "above": 1, "isFake": 0, "speed": 1, "size": 1, "yOffset": 0, "visibleTime": 999, "alpha": 255}}"#
        )
    };
    let notes = [note(1, 1, 1, -400.0), note(1, 2, 2, 400.0), note(2, 3, 5, -400.0)].join(",");
    let text = format!(
        r#"{{"META": {{"RPEVersion": 150, "offset": 0}}, "BPMList": [{{"bpm": 120, "startTime": [0, 0, 1]}}],
        "judgeLineList": [{{"notes": [{notes}], "eventLayers": []}}]}}"#
    );
    urg_format_rpe::Rpe
        .import(text.as_bytes())
        .expect("the chart reads")
        .document
}

fn ring_chart() -> Document {
    urg_format_simai::Simai
        .import(b"&first=1\n&inote_5=(120){4}1,2h[4:1],,,3,E\n")
        .expect("the chart reads")
        .document
}

#[test]
fn a_recorder_keeps_the_inputs_the_judge_accepted() {
    let document = lines();
    let judge = falling::KeyJudge::with_zones(&document.charts[0], 1.0, falling::Limits::PHIRA, 2).expect("a judge");
    let mut run = Recorder::new(judge);
    run.press(0, 0.5).expect("a press");
    assert!(matches!(run.press(0, 0.4), Err(JudgeError::InputInThePast { .. })));
    assert!(matches!(
        run.release(2, 0.6),
        Err(JudgeError::InvalidZone { zone: 2, zones: 2 })
    ));
    run.release(0, 0.6).expect("a release");
    run.resume(1.0, vec![1, 1]).expect("a resume");
    assert_eq!(run.judge().keys_down(), 2);
    run.with_judge(falling::KeyJudge::finish);
    assert_eq!(
        run.inputs(),
        [
            Input::Press { key: 0, at: 0.5 },
            Input::Release { key: 0, at: 0.6 },
            Input::Resume {
                at: 1.0,
                held: vec![1, 1]
            },
        ]
    );
    assert_eq!(run.inputs()[2].at(), 1.0);
    let json = serde_json::to_string(run.inputs()).expect("JSON");
    assert!(json.starts_with(r#"[{"kind":"press","key":0,"at":0.5}"#));
    let back: Vec<Input> = serde_json::from_str(&json).expect("it reads back");
    assert_eq!(back, run.inputs());
}

#[test]
fn a_replay_gives_the_judgments_of_the_run_however_it_is_played_back() {
    let document = lines();
    let chart = &document.charts[0];
    let zoned = || falling::KeyJudge::with_zones(chart, 1.0, falling::Limits::PHIRA, 2).expect("a judge");
    let mut run = Recorder::new(zoned());
    for input in [
        Input::Press { key: 0, at: 0.48 },
        Input::Release { key: 0, at: 0.55 },
        // The second Tap is on the right, so a key of the left zone misses it.
        Input::Press { key: 0, at: 1.0 },
        Input::Release { key: 0, at: 1.05 },
        Input::Press { key: 0, at: 1.52 },
        Input::Resume { at: 2.0, held: vec![0] },
    ] {
        run.record(input).expect("an input");
    }
    let (mut judge, inputs) = run.into_parts();
    judge.finish();
    let mut again = zoned();
    play(&mut again, &inputs).expect("the replay plays");
    again.finish();
    assert_eq!(again.judgments(), judge.judgments());
    // Played in parts with the judge updated in between, as a host on a fixed update rate does.
    let mut stepped = zoned();
    for (index, input) in inputs.iter().enumerate() {
        stepped.advance(input.at() - 0.01);
        play(&mut stepped, &inputs[index..=index]).expect("an input");
    }
    stepped.finish();
    assert_eq!(stepped.judgments(), judge.judgments());
    let grades: Vec<_> = judge.judgments().iter().map(|judgment| judgment.grade).collect();
    assert_eq!(
        grades,
        [falling::Grade::Perfect, falling::Grade::Miss, falling::Grade::Perfect]
    );
}

#[test]
fn a_ring_run_is_judged_again_under_other_rules() {
    let document = ring_chart();
    let chart = &document.charts[0];
    let inputs = [
        Input::Press { key: 1, at: 1.0 },
        Input::Release { key: 1, at: 1.05 },
        Input::Press { key: 2, at: 1.5 },
        Input::Release { key: 2, at: 2.0 },
        Input::Press { key: 3, at: 3.0 },
    ];
    let judged = |mode| {
        let mut judge = ring::KeyJudge::with_mode(chart, 1.0, Schemes::AUTO, mode).expect("a judge");
        play(&mut judge, &inputs).expect("the replay plays");
        judge.finish();
        judge
    };
    let modern = judged(JudgeMode::Modern);
    let classic = judged(JudgeMode::Classic);
    assert_eq!(modern.judgments().len(), 3);
    assert_eq!(classic.judgments().len(), modern.judgments().len());
    let mut resumed = ring::KeyJudge::new(chart, 1.0, Schemes::AUTO).expect("a judge");
    play(
        &mut resumed,
        &[Input::Resume {
            at: 0.5,
            held: vec![2, 300],
        }],
    )
    .expect_err("there is no key 300");
}

#[test]
fn a_replay_stops_at_the_first_input_the_judge_refuses() {
    let document = ring_chart();
    let mut judge = ring::KeyJudge::new(&document.charts[0], 1.0, Schemes::AUTO).expect("a judge");
    let inputs = [
        Input::Press { key: 1, at: 1.0 },
        Input::Press { key: 9, at: 1.1 },
        Input::Press { key: 2, at: 1.5 },
    ];
    let error = play(&mut judge, &inputs).expect_err("key 9 is refused");
    assert_eq!(error.index, 1);
    assert_eq!(error.source, JudgeError::InvalidKey(9));
    assert_eq!(
        error.to_string(),
        "input 1 of the replay cannot be played: there is no key 9; ring keys are numbered 1 to 8"
    );
    let mut recorded = Recorder::new(ring::KeyJudge::new(&document.charts[0], 1.0, Schemes::AUTO).expect("a judge"));
    play(&mut recorded, &inputs[..1]).expect("a press");
    KeyInput::resume(&mut recorded, 1.2, &[1]).expect("a resume");
    recorded.release_key(1, 1.3).expect("a release");
    assert_eq!(recorded.inputs().len(), 3);
}
