//! Replays of runs: the same timestamped inputs give the same judgments whatever the update mode, and a pause picks
//! held notes up again without scoring anything twice, as VISION's replay tests ask.

use urg_gameplay::replay::{Input, KeyInput, Recorder, Touch, humanize_touches, play, play_touches};
use urg_gameplay::ring::{JudgeMode, Schemes, SlideScheme, TouchScheme};
use urg_gameplay::{falling, ring};
use urg_urc::{Chart, ChartFormat, Document};

const SIMAI: &[u8] = include_bytes!("../samples/simai/features/maidata.txt");
const RPE: &[u8] = include_bytes!("../samples/rpe/features/chart.json");

/// How the host gives inputs to the judge.
#[derive(Debug, Clone, Copy)]
enum Update {
    /// Each input as it comes, with no other updates: VISION's event-driven mode.
    Events,
    /// Updates this many times a second, each one first giving the inputs that came since the last.
    Fixed(f64),
    /// Each input as it comes, and an update just after each of the judge's deadlines in between, as a host in
    /// the event-driven mode does with `next_event`.
    Wakes,
}

/// The updates of the modes VISION names, with fixed rates for common frame rates and a 1 ms rate standing in for
/// the mode without a limit.
const UPDATES: [Update; 7] = [
    Update::Events,
    Update::Wakes,
    Update::Fixed(30.0),
    Update::Fixed(60.0),
    Update::Fixed(144.0),
    Update::Fixed(240.0),
    Update::Fixed(1000.0),
];

/// Presses and releases of keys `first` to `first + keys - 1`, 15 to 270 ms apart, from 0 s to `length` s.
fn inputs(mut seed: u64, first: usize, keys: usize, length: f64) -> Vec<Input> {
    let mut next = || {
        seed = seed
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        seed >> 33
    };
    let mut is_down = vec![false; keys];
    let mut inputs = Vec::new();
    let mut at = 0.0;
    while at < length {
        let key = usize::try_from(next()).expect("a small number") % keys;
        inputs.push(if is_down[key] {
            Input::Release { key: first + key, at }
        } else {
            Input::Press { key: first + key, at }
        });
        is_down[key] = !is_down[key];
        at += f64::from(u32::try_from(15 + next() % 256).expect("a small number")) / 1000.0;
    }
    inputs
}

/// Plays `inputs` into `judge` the way `update` does, then finishes.
fn run<J: KeyInput>(judge: &mut J, inputs: &[Input], update: Update, advance: fn(&mut J, f64), finish: fn(&mut J)) {
    match update {
        Update::Events => play(judge, inputs).expect("the inputs play"),
        Update::Fixed(rate) => {
            let mut given = 0;
            let mut tick = 0_u32;
            while given < inputs.len() {
                tick += 1;
                let now = f64::from(tick) / rate;
                let waiting = inputs[given..].iter().take_while(|input| input.at() <= now).count();
                play(judge, &inputs[given..given + waiting]).expect("the inputs play");
                given += waiting;
                advance(judge, now);
            }
        }
        Update::Wakes => {
            for input in inputs {
                while let Some(at) = judge.next_event().filter(|&at| at < input.at()) {
                    advance(judge, (at + 1e-9).min(input.at()));
                }
                judge.take(input).expect("the input plays");
            }
        }
    }
    finish(judge);
}

fn length(chart: &Chart) -> f64 {
    urg_playback::NoteIndex::new(chart).end().expect("the chart has notes") + 1.0
}

fn simai() -> Document {
    urg_format_simai::Simai
        .import(SIMAI)
        .expect("the sample reads")
        .document
}

fn rpe() -> Document {
    urg_format_rpe::Rpe.import(RPE).expect("the sample reads").document
}

#[test]
fn line_judgments_do_not_depend_on_the_update_mode() {
    let converted = urg_converter::convert(
        &simai(),
        urg_converter::Target::Lines,
        urg_converter::Strategy::BestEffort,
    )
    .expect("the sample converts")
    .0;
    for document in [rpe(), converted] {
        let chart = &document.charts[0];
        for zones in [1, 3] {
            let inputs = inputs(u64::from(zones), 0, usize::from(zones), length(chart));
            let judged: Vec<_> = UPDATES
                .iter()
                .map(|&update| {
                    let mut judge =
                        falling::KeyJudge::with_zones(chart, 1.0, falling::Limits::PHIRA, zones).expect("a judge");
                    run(
                        &mut judge,
                        &inputs,
                        update,
                        falling::KeyJudge::advance,
                        falling::KeyJudge::finish,
                    );
                    assert_eq!(judge.judgments().len(), judge.note_count());
                    judge.judgments().to_vec()
                })
                .collect();
            assert!(judged.iter().all(|judgments| *judgments == judged[0]));
            // Something was hit, so the inputs reached the notes.
            assert!(judged[0].iter().any(|judgment| judgment.grade != falling::Grade::Miss));
        }
    }
}

#[test]
fn ring_judgments_do_not_depend_on_the_update_mode() {
    let document = simai();
    let chart = &document.charts[0];
    let inputs = inputs(8, 1, 8, length(chart));
    for mode in [JudgeMode::Modern, JudgeMode::Classic] {
        for schemes in [
            Schemes::AUTO,
            Schemes {
                touch: TouchScheme::Keys,
                slide: SlideScheme::Keys,
                ..Schemes::AUTO
            },
        ] {
            let judged: Vec<_> = UPDATES
                .iter()
                .map(|&update| {
                    let mut judge = ring::KeyJudge::with_mode(chart, 1.0, schemes, mode).expect("a judge");
                    run(
                        &mut judge,
                        &inputs,
                        update,
                        ring::KeyJudge::advance,
                        ring::KeyJudge::finish,
                    );
                    assert_eq!(judge.judgments().len(), judge.part_count());
                    judge.judgments().to_vec()
                })
                .collect();
            assert!(judged.iter().all(|judgments| *judgments == judged[0]));
        }
    }
}

/// VISION's pause example: a Hold from 8 s to 12 s, paused at 10 s and rewound 3 s, with a Tap at 9 s judged before
/// the pause. While the song replays from 7 s the player taps again and takes the Hold up again from 8 s, but the
/// judge sees none of it; at 10 s it is told which keys are down.
#[test]
fn a_held_note_picked_up_at_the_pause_point_scores_as_if_play_had_not_stopped() {
    let text = "&first=0\n&inote_5=(60){4},,,,,,,,1h[1:1],2,,,,E\n";
    let document = urg_format_simai::Simai
        .import(text.as_bytes())
        .expect("the chart reads")
        .document;
    let chart = &document.charts[0];
    let ring_judge = || ring::KeyJudge::new(chart, 1.0, Schemes::AUTO).expect("a judge");
    let before = [
        Input::Press { key: 1, at: 8.0 },
        Input::Press { key: 2, at: 9.0 },
        Input::Release { key: 2, at: 9.1 },
    ];
    let after = [Input::Release { key: 1, at: 12.0 }];
    let unpaused = {
        let mut judge = ring_judge();
        play(&mut judge, &before).expect("the inputs play");
        play(&mut judge, &after).expect("the inputs play");
        judge.finish();
        judge
    };
    let paused = |held: Vec<usize>| {
        let mut run = Recorder::new(ring_judge());
        play(&mut run, &before).expect("the inputs play");
        run.resume(10.0, held).expect("play picks up");
        play(&mut run, &after).expect("the inputs play");
        run.with_judge(ring::KeyJudge::finish);
        run.into_parts()
    };
    let (caught, inputs) = paused(vec![1]);
    assert_eq!(caught.judgments(), unpaused.judgments());
    assert_eq!(caught.judgments().len(), 2);
    // The replay, pause included, gives the run again.
    let mut replayed = ring_judge();
    play(&mut replayed, &inputs).expect("the replay plays");
    replayed.finish();
    assert_eq!(replayed.judgments(), caught.judgments());
    // Not holding the key at the pause point lets go of the Hold; the Tap stays judged once.
    let (dropped, _) = paused(Vec::new());
    assert_eq!(dropped.judgments().len(), 2);
    let hold = |judge: &ring::KeyJudge| {
        judge
            .judgments()
            .iter()
            .find(|judgment| judgment.at > 9.5)
            .map(|j| j.grade)
    };
    assert_ne!(hold(&dropped), hold(&unpaused));
    assert_eq!(dropped.judgments()[0], unpaused.judgments()[0]);
}

#[test]
fn a_line_hold_picked_up_at_the_pause_point_scores_as_if_play_had_not_stopped() {
    // A Hold from 8 s to 12 s and a Tap at 9 s on one line at 120 BPM.
    let note = |kind: u8, start: u32, end: u32| {
        format!(
            r#"{{"type": {kind}, "startTime": [{start}, 0, 1], "endTime": [{end}, 0, 1], "positionX": 0,
            "above": 1, "isFake": 0, "speed": 1, "size": 1, "yOffset": 0, "visibleTime": 999, "alpha": 255}}"#
        )
    };
    let text = format!(
        r#"{{"META": {{"RPEVersion": 150, "offset": 0}}, "BPMList": [{{"bpm": 120, "startTime": [0, 0, 1]}}],
        "judgeLineList": [{{"notes": [{}, {}], "eventLayers": []}}]}}"#,
        note(2, 16, 24),
        note(1, 18, 18)
    );
    let document = urg_format_rpe::Rpe
        .import(text.as_bytes())
        .expect("the chart reads")
        .document;
    let chart = &document.charts[0];
    let line_judge = || falling::KeyJudge::new(chart, 1.0).expect("a judge");
    // One key holds the Hold while another taps.
    let before = [
        Input::Press { key: 0, at: 8.0 },
        Input::Press { key: 0, at: 9.0 },
        Input::Release { key: 0, at: 9.1 },
    ];
    let after = [Input::Release { key: 0, at: 12.0 }];
    let judged = |held: Option<Vec<usize>>| {
        let mut judge = line_judge();
        play(&mut judge, &before).expect("the inputs play");
        if let Some(held) = held {
            KeyInput::resume(&mut judge, 10.0, &held).expect("play picks up");
        }
        play(&mut judge, &after).expect("the inputs play");
        judge.finish();
        judge
    };
    let unpaused = judged(None);
    let caught = judged(Some(vec![0]));
    assert_eq!(caught.judgments(), unpaused.judgments());
    assert!(
        caught
            .judgments()
            .iter()
            .all(|judgment| judgment.grade == falling::Grade::Perfect)
    );
    let dropped = judged(Some(Vec::new()));
    assert_eq!(dropped.judgments().len(), 2);
    assert!(
        dropped
            .judgments()
            .iter()
            .any(|judgment| judgment.grade == falling::Grade::Miss)
    );
}

/// VISION's auto play on the sample charts: the auto inputs of a judge play every note Perfect, in the full-screen
/// mode, in zones, and with the keys of the source of a converted chart, at every rate.
#[test]
fn auto_play_hits_every_line_note_perfect() {
    let (converted, report) = urg_converter::convert(
        &simai(),
        urg_converter::Target::Lines,
        urg_converter::Strategy::BestEffort,
    )
    .expect("the sample converts");
    let keys = report.source_keys(&converted.charts[0]);
    for document in [rpe(), converted.clone()] {
        let chart = &document.charts[0];
        for rate in [0.5, 1.0, 2.0] {
            let mut judges = vec![
                falling::KeyJudge::new(chart, rate).expect("a judge"),
                falling::KeyJudge::with_zones(chart, rate, falling::Limits::PHIRA, 4).expect("a judge"),
            ];
            if chart.ring.is_some() {
                judges.push(
                    falling::KeyJudge::with_custom_zones(chart, rate, falling::Limits::PHIRA, 8, |_, note| {
                        keys.get(&note.id).copied().flatten()
                    })
                    .expect("a judge"),
                );
            }
            for mut judge in judges {
                let inputs = judge.auto_inputs();
                play(&mut judge, &inputs).expect("the auto inputs play");
                judge.finish();
                assert_eq!(judge.judgments().len(), judge.note_count());
                let misses: Vec<_> = judge
                    .judgments()
                    .iter()
                    .filter(|judgment| judgment.grade != falling::Grade::Perfect)
                    .collect();
                assert!(misses.is_empty(), "{misses:?} at rate {rate}");
            }
        }
    }
}

/// VISION's auto play on the ring sample: the auto inputs play every part that keys can play Critical Perfect,
/// under both rule sets, with each scheme of buttons and Touches, and with slide paths held or played for the
/// player, at every rate. The one exception is a Hold whose key another note needs before the Hold ends, as key 5
/// of the sample is needed by `1/5` during `5h[2:1]`.
#[test]
fn auto_play_hits_every_ring_part_critical_perfect() {
    use urg_urc::ring::RingNoteKind;
    let document = simai();
    let chart = &document.charts[0];
    let ring_notes = &chart.ring.as_ref().expect("a ring chart").notes;
    let spans = urg_playback::NoteIndex::new(chart);
    let key_of = |id| {
        ring_notes
            .iter()
            .find(|note| note.id == id)
            .and_then(|note| match note.kind {
                RingNoteKind::Tap { key, .. } | RingNoteKind::Hold { key, .. } | RingNoteKind::Slide { key, .. } => {
                    Some(key)
                }
                _ => None,
            })
    };
    let crowded: Vec<_> = spans
        .spans()
        .iter()
        .filter(|hold| {
            let is_hold = ring_notes
                .iter()
                .any(|note| note.id == hold.id && matches!(note.kind, RingNoteKind::Hold { .. }));
            is_hold
                && key_of(hold.id).is_some_and(|key| {
                    spans.spans().iter().any(|other| {
                        other.id != hold.id
                            && key_of(other.id) == Some(key)
                            && other.start > hold.start
                            && other.start < hold.end
                    })
                })
        })
        .map(|hold| hold.id)
        .collect();
    assert_eq!(crowded.len(), 1);
    for mode in [JudgeMode::Modern, JudgeMode::Classic] {
        for buttons in [ring::ButtonScheme::Keys, ring::ButtonScheme::AnyKey] {
            for touch in [TouchScheme::Auto, TouchScheme::AnyKey, TouchScheme::Keys] {
                for slide in [SlideScheme::Auto, SlideScheme::HoldAnyKey] {
                    for rate in [0.5, 1.0, 2.0] {
                        let schemes = Schemes { buttons, touch, slide };
                        let mut judge = ring::KeyJudge::with_mode(chart, rate, schemes, mode).expect("a judge");
                        let inputs = judge.auto_inputs();
                        play(&mut judge, &inputs).expect("the auto inputs play");
                        judge.finish();
                        assert_eq!(judge.judgments().len(), judge.part_count());
                        let others: Vec<_> = judge
                            .judgments()
                            .iter()
                            .filter(|judgment| judgment.grade != ring::Grade::CriticalPerfect)
                            .collect();
                        assert!(
                            others.iter().all(|judgment| crowded.contains(&judgment.id)),
                            "{others:#?} with {schemes:?}, {mode:?} at {rate}"
                        );
                    }
                }
            }
        }
    }
}

/// Waking just after each deadline the judge names settles everything that finishing does, with no input at all:
/// the event-driven mode needs no other updates to show every Miss on time.
#[test]
fn waking_at_each_deadline_settles_what_finishing_does() {
    fn wake_through<J: KeyInput>(judge: &mut J) -> usize {
        let mut wakes = 0;
        while let Some(at) = judge.next_event() {
            judge.advance_to(at + 1e-9);
            wakes += 1;
            assert!(
                judge.next_event().is_none_or(|next| next >= at),
                "deadlines only move forward"
            );
        }
        wakes
    }

    let document = rpe();
    let chart = &document.charts[0];
    let mut woken = falling::KeyJudge::new(chart, 1.0).expect("the chart can be judged");
    let mut finished = woken.clone();
    assert!(wake_through(&mut woken) > 0);
    finished.finish();
    assert_eq!(woken.judgments(), finished.judgments());
    assert!(!woken.judgments().is_empty());

    let document = simai();
    let chart = &document.charts[0];
    let mut woken = ring::KeyJudge::with_mode(chart, 1.0, Schemes::AUTO, JudgeMode::Modern).expect("a judge");
    let mut finished = woken.clone();
    assert!(wake_through(&mut woken) > 0);
    finished.finish();
    assert_eq!(woken.judgments(), finished.judgments());
}

const PEC: &[u8] = include_bytes!("../samples/pec/features/chart.pec");
const PGR: &[u8] = include_bytes!("../samples/pgr/features/chart.json");
const PBC: &[u8] = include_bytes!("../samples/pbc/features/chart.pbc");

/// Every judgment-line sample, and the ring sample converted to judgment lines.
fn line_documents() -> Vec<Document> {
    let read = |format: &dyn ChartFormat, bytes: &[u8]| format.import(bytes).expect("the sample reads").document;
    let converted = urg_converter::convert(
        &simai(),
        urg_converter::Target::Lines,
        urg_converter::Strategy::BestEffort,
    )
    .expect("the sample converts")
    .0;
    vec![
        rpe(),
        read(&urg_format_pec::Pec, PEC),
        read(&urg_format_pgr::Pgr, PGR),
        read(&urg_format_pbc::Pbc, PBC),
        converted,
    ]
}

/// Plays `touches` into `judge` the way `update` does, then finishes, as [`run`] does with key inputs.
fn run_touches(judge: &mut falling::TouchJudge, touches: &[Touch], update: Update) {
    match update {
        Update::Events => play_touches(judge, touches).expect("the touches play"),
        Update::Fixed(rate) => {
            let mut given = 0;
            let mut tick = 0_u32;
            while given < touches.len() {
                tick += 1;
                let now = f64::from(tick) / rate;
                let waiting = touches[given..].iter().take_while(|touch| touch.at() <= now).count();
                play_touches(judge, &touches[given..given + waiting]).expect("the touches play");
                given += waiting;
                judge.advance(now);
            }
        }
        Update::Wakes => {
            for touch in touches {
                while let Some(at) = judge.next_event().filter(|&at| at < touch.at()) {
                    judge.advance((at + 1e-9).min(touch.at()));
                }
                judge.take(touch).expect("the touch plays");
            }
        }
    }
    judge.finish();
}

#[test]
fn auto_touches_hit_every_line_note_perfect() {
    for (place, document) in line_documents().iter().enumerate() {
        for chart in &document.charts {
            for rate in [0.5, 1.0, 2.0] {
                let auto = falling::TouchJudge::new(chart, rate)
                    .expect("a judge")
                    .auto_touches()
                    .expect("the sample has a complete replay");
                let mut judge = falling::TouchJudge::new(chart, rate).expect("a judge");
                play_touches(&mut judge, &auto).expect("the auto touches play");
                judge.finish();
                assert_eq!(judge.judgments().len(), judge.note_count());
                let missed: Vec<_> = judge
                    .judgments()
                    .iter()
                    .filter(|judgment| judgment.grade != falling::Grade::Perfect)
                    .collect();
                assert!(missed.is_empty(), "sample {place}, rate {rate}: {missed:?}");
            }
        }
    }
}

#[test]
fn touch_judgments_do_not_depend_on_the_update_mode() {
    let mut is_imperfect = false;
    for (place, document) in line_documents().iter().enumerate() {
        let chart = &document.charts[0];
        // A person's touches, some of them late or early enough to miss, with every stroke made once more off
        // its note, so that touches also land where there is nothing to hit.
        let auto = falling::TouchJudge::new(chart, 1.0)
            .expect("a judge")
            .auto_touches()
            .expect("the sample has a complete replay");
        let mut touches = humanize_touches(&auto, place as u64, 0.1);
        let offset = touches.iter().map(Touch::id).max().map_or(0, |id| id + 1);
        let stray: Vec<Touch> = humanize_touches(&auto, place as u64 + 100, 0.2)
            .into_iter()
            .map(|touch| match touch {
                Touch::Down { id, at, x, y } => Touch::Down {
                    id: id + offset,
                    at,
                    x: -x,
                    y,
                },
                Touch::Move { id, at, x, y } => Touch::Move {
                    id: id + offset,
                    at,
                    x: -x,
                    y,
                },
                Touch::Up { id, at } => Touch::Up { id: id + offset, at },
            })
            .collect();
        touches.extend(stray);
        touches.sort_by(|a, b| a.at().total_cmp(&b.at()));
        let judged: Vec<_> = UPDATES
            .iter()
            .map(|&update| {
                let mut judge = falling::TouchJudge::new(chart, 1.0).expect("a judge");
                run_touches(&mut judge, &touches, update);
                assert_eq!(judge.judgments().len(), judge.note_count());
                judge.judgments().to_vec()
            })
            .collect();
        for (update, judgments) in UPDATES.iter().zip(&judged) {
            assert_eq!(*judgments, judged[0], "sample {place}, {update:?}");
        }
        assert!(judged[0].iter().any(|judgment| judgment.grade != falling::Grade::Miss));
        is_imperfect |= judged[0]
            .iter()
            .any(|judgment| judgment.grade != falling::Grade::Perfect);
    }
    // The touches were off enough somewhere to grade something below Perfect.
    assert!(is_imperfect);
}
