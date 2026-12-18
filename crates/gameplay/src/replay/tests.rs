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

/// Checks that each key's inputs never let go of a key that is not down and that the list is in time order.
fn assert_well_formed(inputs: &[Input]) {
    let mut down = std::collections::BTreeMap::<usize, i64>::new();
    for pair in inputs.windows(2) {
        assert!(pair[0].at() <= pair[1].at(), "{inputs:?}");
    }
    for input in inputs {
        match input {
            Input::Press { key, .. } => *down.entry(*key).or_default() += 1,
            Input::Release { key, .. } => {
                let count = down.entry(*key).or_default();
                *count -= 1;
                assert!(*count >= 0, "key {key} let go while up");
            }
            Input::Resume { .. } => {}
        }
    }
}

#[test]
fn humanized_auto_play_still_clears_the_chart_with_some_grades_lost() {
    let document = urg_format_simai::Simai
        .import(b"&first=1\n&inote_5=(120){8}1,2,3,4,5,6,7,8,1h[4:1],5,4/6,E\n")
        .expect("the chart reads")
        .document;
    let chart = &document.charts[0];
    let auto = ring::KeyJudge::new(chart, 1.0, Schemes::AUTO).unwrap();
    let inputs = auto.auto_inputs();
    assert_eq!(humanize(&inputs, 3, 0.0), inputs);
    assert_eq!(humanize(&inputs, 3, f64::NAN), inputs);
    let mut lost_any = false;
    for seed in 0..20 {
        let human = humanize(&inputs, seed, 0.02);
        assert_eq!(human, humanize(&inputs, seed, 0.02));
        assert_eq!(human.len(), inputs.len());
        assert_well_formed(&human);
        let mut judge = ring::KeyJudge::new(chart, 1.0, Schemes::AUTO).unwrap();
        play(&mut judge, &human).unwrap();
        judge.finish();
        let grades: Vec<_> = judge.judgments().iter().map(|judgment| judgment.grade).collect();
        assert!(
            grades.iter().all(|&grade| grade != ring::Grade::Miss),
            "seed {seed}: {grades:?}"
        );
        lost_any |= grades.iter().any(|&grade| grade != ring::Grade::CriticalPerfect);
    }
    assert!(lost_any);
}

#[test]
fn humanize_keeps_inputs_between_their_resumes() {
    let inputs = [
        Input::Press { key: 0, at: 1.0 },
        Input::Release { key: 0, at: 1.0 },
        Input::Resume { at: 1.0, held: vec![] },
        Input::Press { key: 0, at: 1.0 },
        Input::Press { key: 0, at: 1.5 },
        Input::Release { key: 0, at: 2.0 },
        Input::Release { key: 0, at: 2.5 },
    ];
    for seed in 0..50 {
        let human = humanize(&inputs, seed, 0.2);
        assert_well_formed(&human);
        let resume = human
            .iter()
            .position(|input| matches!(input, Input::Resume { .. }))
            .unwrap();
        assert_eq!(resume, 2, "seed {seed}: {human:?}");
        assert!(human[..2].iter().all(|input| input.at() <= 1.0));
        assert!(human[3..].iter().all(|input| input.at() >= 1.0));
    }
}

#[test]
fn humanized_falling_auto_play_still_hits_every_note() {
    let document = lines();
    let chart = &document.charts[0];
    let auto = falling::KeyJudge::new(chart, 1.0).unwrap();
    let human = humanize(&auto.auto_inputs(), 5, 0.01);
    assert_well_formed(&human);
    let mut judge = falling::KeyJudge::new(chart, 1.0).unwrap();
    play(&mut judge, &human).unwrap();
    judge.finish();
    assert!(
        judge
            .judgments()
            .iter()
            .all(|judgment| judgment.grade != falling::Grade::Miss)
    );
}

#[test]
fn a_touch_judge_and_a_recorder_take_key_replays_and_settle_time() {
    let document = ring_chart();
    let chart = &document.charts[0];
    let inputs = [
        Input::Press { key: 1, at: 1.0 },
        Input::Release { key: 1, at: 1.05 },
        Input::Resume { at: 1.4, held: vec![2] },
        Input::Release { key: 2, at: 2.0 },
    ];
    let mut touch = ring::TouchJudge::new(chart, 1.0).expect("a judge");
    play(&mut touch, &inputs).expect("the replay plays");
    let mut keys = ring::KeyJudge::new(chart, 1.0, Schemes::AUTO).expect("a judge");
    play(&mut keys, &inputs).expect("the replay plays");
    assert_eq!(touch.judgments(), keys.judgments());
    assert_eq!(KeyInput::next_event(&touch), keys.next_event());

    // Settling the time judges what is left: the Hold let go of and the Tap on key 3, missed once its window has
    // passed, whichever judge is asked.
    let mut recorded = Recorder::new(ring::TouchJudge::new(chart, 1.0).expect("a judge"));
    play(&mut recorded, &inputs).expect("the replay plays");
    let next = KeyInput::next_event(&recorded).expect("the Tap is still to come");
    assert_eq!(Some(next), KeyInput::next_event(&touch));
    KeyInput::advance_to(&mut recorded, 10.0);
    KeyInput::advance_to(&mut touch, 10.0);
    let judgments = recorded.judge().judgments();
    assert_eq!(judgments.len(), 3);
    assert_eq!(judgments[2].grade, ring::Grade::Miss);
    assert_eq!(recorded.judge().judgments(), touch.judgments());
    assert_eq!(KeyInput::next_event(&touch), None);
}

#[test]
fn falling_auto_play_holds_its_key_past_notes_far_from_zero() {
    // At 2e22 seconds a fraction of a second is lost to rounding, so the key must still go up after the Drag.
    let text = r#"{"META": {"RPEVersion": 150, "offset": 0}, "BPMList": [{"bpm": 120, "startTime": [0, 0, 1]}],
        "judgeLineList": [{"notes": [{"type": 4, "startTime": [4, 0, 1], "endTime": [4, 0, 1],
        "positionX": 0, "above": 1, "isFake": 0, "speed": 1, "size": 1, "yOffset": 0, "visibleTime": 999,
        "alpha": 255}, {"type": 4, "startTime": [4e22, 0, 1], "endTime": [4e22, 0, 1],
        "positionX": 0, "above": 1, "isFake": 0, "speed": 1, "size": 1, "yOffset": 0, "visibleTime": 999,
        "alpha": 255}], "eventLayers": []}]}"#;
    let document = urg_format_rpe::Rpe
        .import(text.as_bytes())
        .expect("the chart reads")
        .document;
    let chart = &document.charts[0];
    let mut judge = falling::KeyJudge::new(chart, 1.0).unwrap();
    let inputs = judge.auto_inputs();
    play(&mut judge, &inputs).unwrap();
    judge.finish();
    let grades: Vec<_> = judge.judgments().iter().map(|judgment| judgment.grade).collect();
    assert_eq!(grades, [falling::Grade::Perfect; 2]);
}
