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
