use super::*;
use urg_urc::ChartFormat;

/// A chart at 120 BPM with beat 0 at 0 s, so a note at `hundredths` of a beat is at `hundredths / 200` seconds,
/// on one line at the center of the 1350 by 900 canvas with the RPE events `events`. Each note is a kind (1 Tap,
/// 2 Hold, 3 Flick, 4 Drag), its time and end time in hundredths of a beat, and its position along the line.
fn chart(events: &str, notes: &[(u8, u32, u32, f64)]) -> Chart {
    let notes: Vec<String> = notes
        .iter()
        .map(|&(kind, beat, end, x)| {
            format!(
                r#"{{"type": {kind}, "startTime": [0, {beat}, 100], "endTime": [0, {end}, 100], "positionX": {x},
                "above": 1, "isFake": 0, "speed": 1, "size": 1, "yOffset": 0, "visibleTime": 999, "alpha": 255}}"#
            )
        })
        .collect();
    let json = format!(
        r#"{{"META": {{"RPEVersion": 150, "offset": 0}}, "BPMList": [{{"bpm": 120, "startTime": [0, 0, 1]}}],
        "judgeLineList": [{{"notes": [{}], "eventLayers": [{{{events}}}]}}]}}"#,
        notes.join(",")
    );
    urg_format_rpe::Rpe
        .import(json.as_bytes())
        .expect("the chart reads")
        .document
        .charts
        .remove(0)
}

fn grades(judge: &TouchJudge) -> Vec<(Grade, f64)> {
    judge
        .judgments()
        .iter()
        .map(|judgment| (judgment.grade, (judgment.at * 1000.0).round() / 1000.0))
        .collect()
}

fn tap(judge: &mut TouchJudge, id: u64, at: f64, x: f64, y: f64) {
    judge.touch_down(id, at, x, y).unwrap();
    judge.touch_up(id, at + 0.01).unwrap();
}

#[test]
fn touches_play_notes_along_their_line_whatever_the_height() {
    let chart = chart("", &[(1, 200, 200, 300.0), (1, 400, 400, -300.0)]);
    let mut judge = TouchJudge::new(&chart, 1.0).unwrap();
    // High above the line, but at the note's place along it.
    tap(&mut judge, 1, 1.0, 300.0, 400.0);
    // At the other side of the line from the second note.
    tap(&mut judge, 2, 2.0, 300.0, 0.0);
    judge.finish();
    assert_eq!(grades(&judge), [(Grade::Perfect, 1.0), (Grade::Miss, 2.22)]);
}

#[test]
fn the_area_scale_widens_how_far_a_touch_reaches() {
    let chart = chart("", &[(1, 200, 200, 0.0)]);
    // 240 of the 1350 units across is beyond the reach of a note of area 1, and within that of area 2.
    let play = |judge: TouchJudge| {
        let mut judge = judge;
        tap(&mut judge, 1, 1.0, 240.0, 0.0);
        judge.finish();
        grades(&judge)[0].0
    };
    assert_eq!(play(TouchJudge::new(&chart, 1.0).unwrap()), Grade::Miss);
    let wide = TouchJudge::new(&chart, 1.0).unwrap().with_area_scale(2.0);
    assert!((wide.area_scale() - 2.0).abs() < 1e-12);
    assert_eq!(play(wide), Grade::Perfect);
    for scale in [0.0, -1.0, f64::NAN, f64::INFINITY] {
        let judge = TouchJudge::new(&chart, 1.0).unwrap().with_area_scale(scale);
        assert!((judge.area_scale() - 1.0).abs() < 1e-12);
        assert_eq!(play(judge), Grade::Miss);
    }
}

#[test]
fn a_turned_line_carries_touches_into_its_frame() {
    let turned = r#""rotateEvents": [{"start": 90.0, "end": 90.0, "startTime": [0, 0, 1], "endTime": [1, 0, 1]}]"#;
    let chart = chart(turned, &[(1, 200, 200, 300.0), (1, 400, 400, 300.0)]);
    let mut judge = TouchJudge::new(&chart, 1.0).unwrap();
    // Turned a quarter clockwise, the line runs down the screen.
    tap(&mut judge, 1, 1.0, 0.0, -300.0);
    tap(&mut judge, 2, 2.0, 300.0, 0.0);
    judge.finish();
    assert_eq!(grades(&judge), [(Grade::Perfect, 1.0), (Grade::Miss, 2.22)]);
}

#[test]
fn a_moved_line_moves_where_its_notes_are_touched() {
    let moved = r#""moveXEvents": [{"start": 600.0, "end": 600.0, "startTime": [0, 0, 1], "endTime": [1, 0, 1]}]"#;
    let chart = chart(moved, &[(4, 200, 200, 0.0), (4, 400, 400, 0.0)]);
    let mut judge = TouchJudge::new(&chart, 1.0).unwrap();
    tap(&mut judge, 1, 1.0, 600.0, 0.0);
    tap(&mut judge, 2, 2.0, 0.0, 0.0);
    judge.finish();
    assert_eq!(grades(&judge), [(Grade::Perfect, 1.0), (Grade::Miss, 2.22)]);
}

#[test]
fn late_touches_count_seventy_milliseconds_earlier() {
    let chart = chart(
        "",
        &[
            (1, 200, 200, 0.0),
            (1, 400, 400, 0.0),
            (1, 600, 600, 0.0),
            (1, 800, 800, 0.0),
        ],
    );
    let mut judge = TouchJudge::new(&chart, 1.0).unwrap();
    tap(&mut judge, 1, 1.14, 0.0, 0.0);
    tap(&mut judge, 1, 1.85, 0.0, 0.0);
    tap(&mut judge, 1, 2.8, 0.0, 0.0);
    tap(&mut judge, 1, 4.2, 0.0, 0.0);
    judge.finish();
    assert_eq!(
        grades(&judge),
        [
            (Grade::Perfect, 1.14),
            (Grade::Good, 1.85),
            (Grade::Bad, 2.8),
            (Grade::Good, 4.2)
        ]
    );
    // The offsets are where the touches really were.
    let offsets: Vec<f64> = judge
        .judgments()
        .iter()
        .map(|judgment| (judgment.offset.unwrap() * 1000.0).round() / 1000.0)
        .collect();
    assert_eq!(offsets, [0.14, -0.15, -0.2, 0.2]);
    assert_eq!(judge.press_offsets().len(), 4);
}

#[test]
fn a_touch_that_picks_a_drag_plays_nothing_but_catches_it() {
    // The Tap is further along the line and later, so the Drag wins despite counting a Good window further away.
    let chart = chart("", &[(4, 200, 200, 0.0), (1, 220, 220, 150.0)]);
    let mut judge = TouchJudge::new(&chart, 1.0).unwrap();
    tap(&mut judge, 1, 1.0, 0.0, 0.0);
    judge.finish();
    assert_eq!(grades(&judge), [(Grade::Perfect, 1.0), (Grade::Miss, 1.32)]);
    assert!(judge.press_offsets().is_empty());
}

#[test]
fn a_held_touch_catches_drags_as_they_come() {
    let chart = chart("", &[(4, 200, 200, 0.0), (4, 400, 400, 500.0)]);
    let mut judge = TouchJudge::new(&chart, 1.0).unwrap();
    judge.touch_down(1, 0.0, 0.0, 300.0).unwrap();
    judge.finish();
    assert_eq!(grades(&judge), [(Grade::Perfect, 1.0), (Grade::Miss, 2.22)]);
    assert_eq!(judge.touches_down(), 1);
}

#[test]
fn a_flick_needs_a_fast_move() {
    let chart = chart("", &[(3, 200, 200, 0.0), (3, 400, 400, 0.0)]);
    let mut judge = TouchJudge::new(&chart, 1.0).unwrap();
    // The touch picks the Flick and plays nothing; the first move only sets the way the touch goes.
    judge.touch_down(1, 0.9, 0.0, 0.0).unwrap();
    judge.touch_move(1, 0.95, 10.0, 0.0).unwrap();
    judge.touch_move(1, 0.96, 100.0, 0.0).unwrap();
    judge.touch_up(1, 0.97).unwrap();
    // Too slow: 20 canvas units in a tenth of a second.
    judge.touch_down(2, 1.9, 0.0, 0.0).unwrap();
    judge.touch_move(2, 2.0, 10.0, 0.0).unwrap();
    judge.touch_move(2, 2.1, 20.0, 0.0).unwrap();
    judge.touch_up(2, 2.15).unwrap();
    judge.finish();
    assert_eq!(grades(&judge), [(Grade::Perfect, 1.0), (Grade::Miss, 2.22)]);
}

#[test]
fn a_hold_breaks_when_no_touch_stays_near() {
    let chart = chart("", &[(2, 200, 400, 0.0), (2, 600, 800, 0.0), (2, 1000, 1200, 0.0)]);
    let mut judge = TouchJudge::new(&chart, 1.0).unwrap();
    // Lifted for longer than the tolerance.
    judge.touch_down(1, 1.0, 0.0, 0.0).unwrap();
    judge.touch_up(1, 1.3).unwrap();
    judge.advance(1.4);
    // Slid away along the line, then lifted only in the last Bad window.
    judge.touch_down(2, 2.9, 0.0, 0.0).unwrap();
    judge.touch_move(2, 3.2, 20.0, 0.0).unwrap();
    judge.touch_up(2, 3.9).unwrap();
    // Lifted and put back within the tolerance.
    judge.touch_down(3, 5.0, 0.0, 0.0).unwrap();
    judge.touch_up(3, 5.5).unwrap();
    judge.touch_down(4, 5.53, 0.0, 0.0).unwrap();
    judge.advance(5.6);
    judge.touch_move(4, 5.7, 400.0, 0.0).unwrap();
    judge.advance(5.8);
    judge.finish();
    assert_eq!(
        grades(&judge),
        [(Grade::Miss, 1.35), (Grade::Good, 4.0), (Grade::Miss, 5.75)]
    );
}

#[test]
fn inputs_must_be_finite_and_in_time_order() {
    let chart = chart("", &[(1, 200, 200, 0.0)]);
    let mut judge = TouchJudge::new(&chart, 1.0).unwrap();
    judge.touch_down(1, 1.0, 0.0, 0.0).unwrap();
    assert!(matches!(judge.touch_up(1, 0.5), Err(JudgeError::InputInThePast { .. })));
    assert!(matches!(
        judge.touch_move(1, 1.1, f64::NAN, 0.0),
        Err(JudgeError::NotFinite(_))
    ));
    assert!(matches!(judge.touch_up(1, f64::NAN), Err(JudgeError::NotFinite(_))));
    assert!(matches!(
        judge.touch_down(2, f64::INFINITY, 0.0, 0.0),
        Err(JudgeError::NotFinite(_))
    ));
    assert_eq!(judge.touches_down(), 1);
    assert!(matches!(TouchJudge::new(&chart, 0.0), Err(JudgeError::InvalidRate(_))));
    assert_eq!(judge.note_count(), 1);
    assert_eq!(judge.score().max_combo(), 1);
}

#[test]
fn windows_are_in_real_seconds() {
    let chart = chart("", &[(1, 200, 200, 0.0), (1, 400, 400, 0.0)]);
    let mut judge = TouchJudge::new(&chart, 0.5).unwrap();
    // At half speed, 30 ms of song time is 60 ms of real time, a Perfect, and 70 ms is 140 ms, a Good.
    tap(&mut judge, 1, 0.97, 0.0, 0.0);
    tap(&mut judge, 1, 1.93, 0.0, 0.0);
    assert_eq!(grades(&judge), [(Grade::Perfect, 0.97), (Grade::Good, 1.93)]);
}

#[test]
fn judgments_do_not_depend_on_how_often_the_host_advances() {
    // The line sweeps across the screen over four seconds, past touches held still.
    let sweep = r#""moveXEvents": [{"start": -600.0, "end": 600.0, "startTime": [0, 0, 1], "endTime": [8, 0, 1],
        "easingType": 1}]"#;
    let notes = [
        (4, 150, 150, 0.0),
        (4, 400, 400, 0.0),
        (2, 500, 700, 0.0),
        (4, 720, 720, 0.0),
    ];
    let chart = chart(sweep, &notes);
    let play = |frames: Option<f64>| {
        let mut judge = TouchJudge::new(&chart, 1.0).unwrap();
        let mut inputs = [(0.1, 1, -150.0), (1.7, 2, 0.0), (2.6, 3, 50.0), (3.2, 4, 300.0)]
            .into_iter()
            .peekable();
        let mut now = 0.0;
        while let Some(step) = frames
            && now < 5.0
        {
            while let Some(&(at, id, x)) = inputs.peek()
                && at <= now
            {
                judge.touch_down(id, at, x, 0.0).unwrap();
                inputs.next();
            }
            judge.advance(now);
            now += step;
        }
        for (at, id, x) in inputs {
            judge.touch_down(id, at, x, 0.0).unwrap();
        }
        judge.finish();
        grades(&judge)
    };
    let alone = play(None);
    assert!(alone.iter().any(|(grade, _)| *grade == Grade::Perfect));
    for step in [1.0 / 30.0, 1.0 / 60.0, 1.0 / 144.0, 0.37] {
        assert_eq!(play(Some(step)), alone, "advancing every {step} s");
    }
}

/// A line that moves across the canvas and turns a full circle over the first eight beats, with every kind of note
/// on it, some at the same time.
fn busy_chart() -> Chart {
    let events = concat!(
        r#""moveXEvents": [{"start": -400.0, "end": 400.0, "startTime": [0, 0, 1], "endTime": [8, 0, 1]}],"#,
        r#""rotateEvents": [{"start": 0.0, "end": 360.0, "startTime": [0, 0, 1], "endTime": [8, 0, 1]}]"#,
    );
    let notes = [
        (1, 100, 100, 0.0),
        (1, 100, 100, 400.0),
        (4, 150, 150, -200.0),
        (4, 175, 175, -200.0),
        (2, 200, 400, 100.0),
        (3, 250, 250, -300.0),
        (1, 300, 300, 300.0),
        (3, 450, 450, 0.0),
        (4, 450, 450, 500.0),
        (2, 500, 700, -100.0),
        (1, 600, 600, 200.0),
    ];
    chart(events, &notes)
}

#[test]
fn auto_touches_play_every_note_perfect() {
    let chart = busy_chart();
    for rate in [1.0, 0.5, 1.5] {
        let auto = TouchJudge::new(&chart, rate)
            .unwrap()
            .auto_touches()
            .expect("complete replay");
        let mut judge = TouchJudge::new(&chart, rate).unwrap();
        crate::replay::play_touches(&mut judge, &auto).unwrap();
        judge.finish();
        assert_eq!(judge.judgments().len(), judge.note_count());
        let grades: Vec<Grade> = judge.judgments().iter().map(|judgment| judgment.grade).collect();
        assert!(
            grades.iter().all(|&grade| grade == Grade::Perfect),
            "rate {rate}: {grades:?}"
        );
        assert_eq!(judge.touches_down(), 0);
        assert!(judge.press_offsets().iter().all(|offset| offset.abs() < 1e-9));
    }
}

#[test]
fn humanized_auto_touches_play_like_a_person() {
    let chart = busy_chart();
    let auto = TouchJudge::new(&chart, 1.0)
        .unwrap()
        .auto_touches()
        .expect("complete replay");
    let human = crate::replay::humanize_touches(&auto, 3, 0.03);
    assert_eq!(human.len(), auto.len());
    assert_eq!(crate::replay::humanize_touches(&auto, 3, 0.03), human);
    assert_eq!(crate::replay::humanize_touches(&auto, 3, f64::NAN), auto);
    let mut judge = TouchJudge::new(&chart, 1.0).unwrap();
    crate::replay::play_touches(&mut judge, &human).unwrap();
    judge.finish();
    assert_eq!(judge.judgments().len(), judge.note_count());
    assert!(judge.judgments().iter().all(|judgment| judgment.grade != Grade::Miss));
    let offsets = judge.press_offsets();
    assert!(offsets.iter().any(|offset| offset.abs() > 1e-6), "{offsets:?}");
    assert!(offsets.iter().all(|offset| offset.abs() <= 0.075 + 1e-9), "{offsets:?}");
}

#[test]
fn touches_replay_through_json() {
    let chart = busy_chart();
    let auto = TouchJudge::new(&chart, 1.0)
        .unwrap()
        .auto_touches()
        .expect("complete replay");
    let json = serde_json::to_string(&auto).unwrap();
    assert!(json.starts_with(r#"[{"kind":"down","id":0,"at":0.5,"#), "{json}");
    let read: Vec<crate::replay::Touch> = serde_json::from_str(&json).unwrap();
    assert_eq!(read, auto);
    let mut judge = TouchJudge::new(&chart, 1.0).unwrap();
    let bad = [read[0], crate::replay::Touch::Up { id: 0, at: 0.0 }];
    let error = crate::replay::play_touches(&mut judge, &bad).unwrap_err();
    assert_eq!(error.index, 1);
}

#[test]
fn humanized_strokes_of_one_touch_keep_their_order() {
    use crate::replay::{Touch, humanize_touches};
    let touches = [
        Touch::Down {
            id: 1,
            at: 1.0,
            x: 0.0,
            y: 0.0,
        },
        Touch::Up { id: 1, at: 1.01 },
        Touch::Down {
            id: 1,
            at: 1.02,
            x: 0.0,
            y: 0.0,
        },
        Touch::Move {
            id: 1,
            at: 1.03,
            x: 5.0,
            y: 0.0,
        },
        Touch::Up { id: 1, at: 1.04 },
    ];
    for seed in 0..50 {
        let human = humanize_touches(&touches, seed, 0.05);
        let kinds: Vec<&str> = human
            .iter()
            .map(|touch| match touch {
                Touch::Down { .. } => "down",
                Touch::Move { .. } => "move",
                Touch::Up { .. } => "up",
            })
            .collect();
        assert_eq!(kinds, ["down", "up", "down", "move", "up"], "seed {seed}");
        assert!((human[1].at() - human[0].at() - 0.01).abs() < 1e-9);
        assert!((human[4].at() - human[2].at() - 0.02).abs() < 1e-9);
    }
}

#[test]
fn auto_kinds_are_played_for_the_player_and_touches_pass_them_by() {
    // A Tap and a Hold at the same time and place, and a Drag on its own.
    let chart = chart("", &[(1, 200, 200, 0.0), (2, 200, 300, 0.0), (4, 400, 400, 300.0)]);
    let kinds = AutoKinds {
        tap: true,
        drag: true,
        ..AutoKinds::NONE
    };
    let mut judge = TouchJudge::new(&chart, 1.0).unwrap().with_auto(kinds);
    // The touch passes the Tap by and holds the Hold, then lifts early, so the Hold breaks.
    judge.touch_down(1, 1.03, 0.0, 0.0).unwrap();
    judge.touch_up(1, 1.2).unwrap();
    judge.finish();
    assert_eq!(
        grades(&judge),
        [(Grade::Perfect, 1.0), (Grade::Miss, 1.25), (Grade::Perfect, 2.0)]
    );
    // Auto play touches only what is left, and its own judgments give no Fast/Late samples.
    let auto = TouchJudge::new(&chart, 1.0)
        .unwrap()
        .with_auto(kinds)
        .auto_touches()
        .expect("complete replay");
    assert!(auto.iter().all(|touch| touch.id() == 1), "{auto:?}");
    let mut played = TouchJudge::new(&chart, 1.0).unwrap().with_auto(kinds);
    crate::replay::play_touches(&mut played, &auto).unwrap();
    played.finish();
    assert!(
        played
            .judgments()
            .iter()
            .all(|judgment| judgment.grade == Grade::Perfect)
    );
    assert_eq!(played.press_offsets(), [0.0]);
}

#[test]
fn auto_holds_and_flicks_are_perfect_without_a_touch() {
    let chart = chart("", &[(2, 200, 300, 0.0), (3, 400, 400, 300.0), (1, 500, 500, 0.0)]);
    let kinds = AutoKinds {
        hold: true,
        flick: true,
        ..AutoKinds::NONE
    };
    let mut judge = TouchJudge::new(&chart, 1.0).unwrap().with_auto(kinds);
    judge.finish();
    // The Hold is judged at its end and the Flick at its time; the Tap is left to the player and missed.
    assert_eq!(
        grades(&judge),
        [
            (Grade::Perfect, 1.5),
            (Grade::Perfect, 2.0),
            (Grade::Miss, 2.5 + Limits::PHIRA.bad)
        ]
    );
    assert!(judge.press_offsets().is_empty());
}

#[test]
fn slides_turned_into_drags_are_graded_as_the_source_grades_them() {
    let chart = chart("", &[(4, 200, 200, 0.0), (4, 250, 250, 0.0), (4, 400, 400, 0.0)]);
    let ids: Vec<ObjectId> = chart.lines.as_ref().unwrap().lines[0]
        .notes
        .iter()
        .map(|note| note.id)
        .collect();
    let mut judge = TouchJudge::new(&chart, 1.0).unwrap();
    assert_eq!(judge.slide_grade(&ids), None);
    // Held through the first two points only.
    judge.touch_down(1, 0.9, 0.0, 0.0).unwrap();
    judge.touch_up(1, 1.3).unwrap();
    judge.finish();
    assert_eq!(
        judge.slide_grade(&ids),
        Some(crate::ring::Grade::of_check_points(&[true, true, false]))
    );
    let points = judge.slide_check_points(&ids, 1).unwrap();
    assert_eq!(points.len(), 3);
    assert_eq!(points[2].grade, crate::ring::Grade::Miss);
}

#[test]
fn a_hold_on_a_line_standing_still_costs_nothing_however_long() {
    // Ten million beats is over a month of holding at 120 BPM: checked every 1/240 s, it would never finish.
    let notes = [(2, 100, 1_000_000_000, 0.0), (4, 1_000_000_100, 1_000_000_100, 0.0)];
    let chart = chart(r#""moveXEvents": []"#, &notes);
    let mut judge = TouchJudge::new(&chart, 1.0).unwrap();
    let auto = judge.auto_touches().expect("complete replay");
    assert!(auto.len() < 10, "{auto:?}");
    judge.touch_down(1, 0.5, 0.0, 0.0).unwrap();
    judge.finish();
    let grades: Vec<Grade> = judge.judgments().iter().map(|judgment| judgment.grade).collect();
    // The touch stays, so it holds the Hold to its end and catches the Drag after it.
    assert_eq!(grades, [Grade::Perfect, Grade::Perfect]);
    let mut judge = TouchJudge::new(&chart, 1.0).unwrap();
    crate::replay::play_touches(&mut judge, &auto).unwrap();
    judge.finish();
    assert!(
        judge
            .judgments()
            .iter()
            .all(|judgment| judgment.grade == Grade::Perfect)
    );
}

/// A line that stands still, slides, stands still, turns and stands still again, with notes in each stretch.
fn resting_chart() -> Chart {
    let events = concat!(
        r#""moveXEvents": [{"start": 0.0, "end": 0.0, "startTime": [0, 0, 1], "endTime": [2, 0, 1]},"#,
        r#"{"start": 0.0, "end": 300.0, "startTime": [2, 0, 1], "endTime": [3, 0, 1]},"#,
        r#"{"start": 300.0, "end": 300.0, "startTime": [5, 0, 1], "endTime": [6, 0, 1]}],"#,
        r#""rotateEvents": [{"start": 0.0, "end": 45.0, "startTime": [6, 0, 1], "endTime": [7, 0, 1]}]"#,
    );
    let notes = [
        (1, 50, 50, 0.0),
        (2, 100, 350, 100.0),
        (4, 150, 150, -100.0),
        (4, 200, 200, 100.0),
        (3, 260, 260, 0.0),
        (2, 300, 650, 0.0),
        (4, 400, 400, 150.0),
        (3, 500, 500, -150.0),
        (4, 690, 690, 0.0),
        (2, 700, 900, 50.0),
        (4, 800, 800, -50.0),
        (1, 850, 850, 100.0),
    ];
    chart(events, &notes)
}

#[test]
fn checks_left_out_while_lines_stand_still_change_nothing() {
    use crate::replay::{Touch, humanize_touches};
    let (mut is_imperfect, mut checks, mut dense_checks) = (false, 0, 0);
    for chart in [resting_chart(), busy_chart()] {
        for rate in [1.0, 0.75, 1.25] {
            let auto = TouchJudge::new(&chart, rate)
                .unwrap()
                .auto_touches()
                .expect("complete replay");
            for seed in 0..8 {
                let mut touches = humanize_touches(&auto, seed, 0.08);
                // Touches that wander off the notes, to break Holds and miss Drags.
                let strays: Vec<Touch> = auto
                    .iter()
                    .map(|touch| match *touch {
                        Touch::Down { id, at, x, y } => Touch::Down {
                            id: id + 1000,
                            at,
                            x: -x,
                            y,
                        },
                        Touch::Move { id, at, x, y } => Touch::Move {
                            id: id + 1000,
                            at,
                            x: -x,
                            y,
                        },
                        Touch::Up { id, at } => Touch::Up { id: id + 1000, at },
                    })
                    .collect();
                touches.extend(humanize_touches(&strays, seed + 100, 0.3));
                touches.sort_by(|a, b| a.at().total_cmp(&b.at()));
                let play = |is_dense: bool| {
                    let mut judge = TouchJudge::new(&chart, rate).unwrap();
                    judge.is_dense = is_dense;
                    crate::replay::play_touches(&mut judge, &touches).unwrap();
                    judge.finish();
                    (judge.judgments().to_vec(), judge.checks)
                };
                let (dense, dense_count) = play(true);
                let (sparse, count) = play(false);
                assert_eq!(sparse, dense, "rate {rate}, seed {seed}");
                assert_eq!(dense.len(), chart_notes(&chart));
                is_imperfect |= dense.iter().any(|judgment| judgment.grade != Grade::Perfect);
                checks += count;
                dense_checks += dense_count;
            }
        }
    }
    assert!(is_imperfect);
    // The busy chart's line never rests, so only the resting chart leaves checks out.
    assert!(checks < dense_checks, "{checks} of {dense_checks}");
}

fn chart_notes(chart: &Chart) -> usize {
    TouchJudge::new(chart, 1.0).unwrap().note_count()
}

fn moving_hold() -> Chart {
    let events = r#""moveXEvents": [{"start": 0, "end": 1, "startTime": [0, 0, 1], "endTime": [4, 0, 1]}]"#;
    chart(events, &[(2, 100, 300, 0.0)])
}

#[test]
fn the_check_after_a_touch_always_advances() {
    // At this offset, several checks can round to one song instant even at normal speed.
    let mut chart = moving_hold();
    chart.timing.offset = Rational::from_integer(1_000_000_000_000_000);
    let at = chart.timing.offset.to_f64() + 0.5;
    let mut judge = TouchJudge::new(&chart, 1.0).unwrap();
    judge.touch_down(0, at, 0.0, 0.0).unwrap();
    assert!(judge.next_check() > at);
}

#[test]
fn a_rate_that_zeroes_the_grid_is_rejected() {
    assert!(TouchJudge::new(&moving_hold(), f64::from_bits(1)).is_err());
}

#[test]
fn long_motion_is_checked_before_advancing_the_judge() {
    assert!(matches!(
        TouchJudge::new(&moving_hold(), 1e-10),
        Err(JudgeError::HoldCheckLimit {
            limit: MAX_MOVING_HOLD_CHECKS
        })
    ));

    let still = chart("", &[(2, 100, 300, 0.0)]);
    let mut judge = TouchJudge::new(&still, 1e-10).unwrap();
    judge.touch_down(0, 0.5, 0.0, 0.0).unwrap();
    judge.finish();
    assert_eq!(grades(&judge), [(Grade::Perfect, 1.5)]);
    assert!(judge.checks < 8);
}

#[test]
fn a_long_hold_only_pays_for_motion_that_overlaps_it() {
    let events = concat!(
        r#""moveXEvents": [{"start": 0, "end": 1, "startTime": [0, 0, 1], "endTime": [2, 0, 1]},"#,
        r#"{"start": 1, "end": 2, "startTime": [20000000, 0, 1], "endTime": [40000000, 0, 1]}]"#,
    );
    let chart = chart(events, &[(2, 100, 1_000_000_000, 0.0)]);
    let mut judge = TouchJudge::new(&chart, 1.0).unwrap();
    let auto = judge.auto_touches().unwrap();
    assert!(auto.len() < 40);
    crate::replay::play_touches(&mut judge, &auto).unwrap();
    judge.finish();
    assert_eq!(grades(&judge), [(Grade::Perfect, 5_000_000.0)]);
    assert!(judge.checks < 200);
}

#[test]
fn touch_limits_apply_to_the_whole_replay_including_the_last_lift() {
    let judge = TouchJudge::new(&busy_chart(), 1.0).unwrap();
    let auto = judge.auto_touches().unwrap();
    let limit = auto.len() - 1;
    assert_eq!(judge.generate_touches(limit), Err(JudgeError::AutoTouchLimit { limit }));
    assert_eq!(judge.generate_touches(auto.len()).unwrap(), auto);
    assert_eq!(judge.generate_touches(0), Err(JudgeError::AutoTouchLimit { limit: 0 }));
    let still = chart("", &[(2, 100, 300, 0.0)]);
    let slow = TouchJudge::new(&still, 1e-25).unwrap();
    assert_eq!(slow.auto_touches(), Err(JudgeError::TouchResolution));
}

#[test]
fn the_check_grid_handles_overflow_in_the_quotient() {
    assert_eq!(lattice_at_or_after(123.0, f64::from_bits(1)), 123.0);
}

#[test]
fn tiny_grid_positions_still_resolve_a_fixed_line() {
    let events = r#""moveXEvents": [{"start": 350, "end": 350, "startTime": [0, 0, 1], "endTime": [8, 0, 1]}]"#;
    let chart = chart(events, &[(2, 0, 200, 0.0)]);
    let mut judge = TouchJudge::new(&chart, 1e-200).unwrap();
    let first = judge.window(CHECK_INTERVAL);
    assert_eq!(judge.still_until(0, first), f64::INFINITY);
    assert_eq!(judge.pose(judge.notes[0], first).x, 350.0);
    let auto = judge.auto_touches().unwrap();
    assert!(auto.len() < 10);
    crate::replay::play_touches(&mut judge, &auto).unwrap();
    judge.finish();
    assert_eq!(grades(&judge), [(Grade::Perfect, 1.0)]);
    assert!(judge.checks < 8);
}
