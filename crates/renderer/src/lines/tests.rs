use super::*;
use urg_urc::ChartFormat;
use urg_urc::scroll::SPEED_UNIT;

/// A chart at 120 BPM with beat 0 at 0 s, so beat `b` is at `b / 2` seconds, on a 1350 by 900 canvas, with one line
/// per entry of `lines`: the line's RPE fields after its notes, and its notes as RPE note objects without braces.
fn chart(lines: &[(&str, &[&str])]) -> Chart {
    let lines: Vec<String> = lines
        .iter()
        .map(|(fields, notes)| {
            let notes: Vec<String> = notes.iter().map(|note| format!("{{{}}}", note_json(note))).collect();
            format!(r#"{{"notes": [{}]{}}}"#, notes.join(","), fields)
        })
        .collect();
    let json = format!(
        r#"{{"META": {{"RPEVersion": 150, "offset": 0}}, "BPMList": [{{"bpm": 120, "startTime": [0, 0, 1]}}],
        "judgeLineList": [{}]}}"#,
        lines.join(",")
    );
    urg_format_rpe::Rpe
        .import(json.as_bytes())
        .expect("the chart reads")
        .document
        .charts
        .remove(0)
}

/// An RPE note: the default fields, overridden by the fields `extra`.
fn note_json(extra: &str) -> String {
    let defaults = [
        ("type", "1"),
        ("startTime", "[4, 0, 1]"),
        ("endTime", "[4, 0, 1]"),
        ("positionX", "0"),
        ("above", "1"),
        ("isFake", "0"),
        ("speed", "1"),
        ("size", "1"),
        ("yOffset", "0"),
        ("visibleTime", "999"),
        ("alpha", "255"),
    ];
    let mut fields: Vec<String> = defaults
        .iter()
        .filter(|(key, _)| !extra.contains(&format!(r#""{key}""#)))
        .map(|(key, value)| format!(r#""{key}": {value}"#))
        .collect();
    if !extra.is_empty() {
        fields.push(extra.to_owned());
    }
    fields.join(", ")
}

/// A line at speed 10 from beat 0 on, opaque, covering what is below it unless `fields` say otherwise.
fn line(fields: &str) -> String {
    let speed = r#""speedEvents": [{"start": 10.0, "end": 10.0, "startTime": [0, 0, 1], "endTime": [0, 0, 1]}]"#;
    let alpha = r#""alphaEvents": [{"start": 255, "end": 255, "startTime": [0, 0, 1], "endTime": [0, 0, 1]}]"#;
    format!(r#", "isCover": 1, "eventLayers": [{{{speed}, {alpha}}}]{fields}"#)
}

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-6 * a.abs().max(b.abs()).max(1.0)
}

#[test]
fn preview_uses_distance_instead_of_a_time_window_and_keeps_crossing_holds() {
    let fields = line(r#", "isCover": 0"#);
    let chart = chart(&[(
        &fields,
        &[
            r#""startTime": [100, 0, 1], "speed": 0"#,
            r#""startTime": [100, 0, 1]"#,
            r#""type": 2, "startTime": [2, 0, 1], "endTime": [20, 0, 1], "yOffset": -4000"#,
        ],
    )]);
    let scene = LineScene::new(&chart).unwrap();
    let all = scene.auto_frame(0.0);
    assert_eq!(all.notes.len(), 3);
    let preview = scene.preview_frame(0.0, crate::Preview::default());
    assert_eq!(preview.notes.len(), 2);
    assert!(preview.notes.iter().any(|note| note.above == 0.0));
    let hold = preview.notes.iter().find(|note| note.hold.is_some()).unwrap();
    assert!(hold.y < -1000.0);
    assert!(hold.hold.as_ref().unwrap().top_y > 1000.0);
}

#[test]
fn preview_scroll_scales_both_hold_ends_but_preserves_the_hit_offset() {
    let fields = line("");
    let chart = chart(&[(&fields, &[r#""type": 2, "endTime": [5, 0, 1], "yOffset": 12"#])]);
    let scene = LineScene::new(&chart).unwrap();
    let slow = crate::Preview {
        scroll_rate: 0.5,
        ..Default::default()
    };
    let before = scene.preview_frame(1.875, slow);
    let note = &before.notes[0];
    assert!(close(note.above, 12.0 + 0.125 * 5.0 * SPEED_UNIT));
    assert!(close(note.hold.as_ref().unwrap().top, 12.0 + 0.625 * 5.0 * SPEED_UNIT));
    let held = scene.preview_frame(2.125, slow);
    assert!(close(held.notes[0].above, 12.0));
    assert_eq!(held.lines, scene.auto_frame(2.125).lines);
    assert!(scene.preview_frame(2.5, slow).notes.is_empty());
    for invalid in [f64::NAN, 0.0, -1.0, f64::INFINITY] {
        let settings = crate::Preview {
            scroll_rate: invalid,
            ..Default::default()
        };
        assert_eq!(scene.preview_frame(2.25, settings), scene.auto_frame(2.25));
    }
}

#[test]
fn notes_come_down_to_the_line_as_it_scrolls() {
    let fields = line("");
    let chart = chart(&[(
        &fields,
        &[r#""positionX": 100"#, r#""speed": 2, "startTime": [6, 0, 1]"#],
    )]);
    let scene = LineScene::new(&chart).unwrap();
    let frame = scene.frame(1.0, |_| Played::Waiting);
    assert_eq!(frame.lines.len(), 1);
    assert_eq!(frame.notes.len(), 2);
    let [first, second] = &frame.notes[..] else {
        unreachable!()
    };
    // One second to go at speed 10, and two at twice that.
    assert!(close(first.above, 10.0 * SPEED_UNIT), "{first:?}");
    assert!(close(second.above, 2.0 * 2.0 * 10.0 * SPEED_UNIT), "{second:?}");
    assert!(close(first.along, 100.0));
    assert!(close(first.x, 100.0) && close(first.y, 10.0 * SPEED_UNIT));
    assert!(close(first.width, NOTE_WIDTH * 1350.0));
    assert!(close(first.opacity, 1.0));
    assert!(!first.is_mirrored && first.hold.is_none());
    // At its time a note is on the line.
    let frame = scene.frame(2.0, |_| Played::Waiting);
    assert!(close(frame.notes[0].above, 0.0));
}

#[test]
fn a_frame_depends_only_on_its_moment() {
    let fields = line(concat!(
        r#", "extended": {"inclineEvents": [{"start": 0.0, "end": 60.0, "startTime": [0, 0, 1], "#,
        r#""endTime": [8, 0, 1]}]}"#,
    ));
    let moving = r#", "eventLayers": [{"moveXEvents": [{"start": -300.0, "end": 300.0, "startTime": [0, 0, 1],
        "endTime": [8, 0, 1]}], "rotateEvents": [{"start": 0.0, "end": 90.0, "startTime": [0, 0, 1],
        "endTime": [8, 0, 1]}]}]"#;
    let fields = format!("{fields}{moving}");
    let notes = [
        r#""positionX": -200"#,
        r#""type": 2, "startTime": [5, 0, 1], "endTime": [7, 0, 1]"#,
        r#""type": 4, "above": 2, "startTime": [6, 0, 1]"#,
    ];
    let chart = chart(&[(&fields, &notes)]);
    let scene = LineScene::new(&chart).unwrap();
    let times: Vec<f64> = (0..240).map(|frame| f64::from(frame) / 60.0).collect();
    let played_on: Vec<Frame> = times.iter().map(|&at| scene.auto_frame(at)).collect();
    // Seeking backwards and forwards gives the same frames as playing on.
    for (index, &at) in times.iter().enumerate().rev().step_by(7) {
        assert_eq!(LineScene::new(&chart).unwrap().auto_frame(at), played_on[index]);
        assert_eq!(scene.auto_frame(at), played_on[index]);
    }
}

#[test]
fn notes_below_the_line_are_mirrored_and_turn_with_it() {
    let fields = line(
        r#", "eventLayers": [{"rotateEvents": [
            {"start": 90.0, "end": 90.0, "startTime": [0, 0, 1], "endTime": [0, 0, 1]}],
        "speedEvents": [{"start": 10.0, "end": 10.0, "startTime": [0, 0, 1], "endTime": [0, 0, 1]}]}]"#,
    );
    let chart = chart(&[(&fields, &[r#""above": 2, "positionX": 50"#])]);
    let frame = LineScene::new(&chart).unwrap().frame(1.0, |_| Played::Waiting);
    let note = &frame.notes[0];
    assert!(note.is_mirrored);
    assert!(close(note.above, -10.0 * SPEED_UNIT));
    assert!(close(note.rotation, 90.0));
    // A clockwise quarter turn points the line's x axis down and its up to the right; below is to the left.
    assert!(close(note.x, -10.0 * SPEED_UNIT) && close(note.y, -50.0), "{note:?}");
}

#[test]
fn covering_lines_hide_what_is_below_and_fade_what_was_not_played() {
    // The line scrolls forwards for the first beat and back for the second, so the notes start out below it.
    let back = r#", "eventLayers": [{"speedEvents": [{"start": 10.0, "end": 10.0, "startTime": [0, 0, 1],
        "endTime": [1, 0, 1]}, {"start": -10.0, "end": -10.0, "startTime": [1, 0, 1], "endTime": [2, 0, 1]},
        {"start": 10.0, "end": 10.0, "startTime": [2, 0, 1], "endTime": [2, 0, 1]}]}]"#;
    let covering = line(back);
    let open = line(&format!(r#", "isCover": 0{back}"#));
    let notes: &[&str] = &[r#""startTime": [2, 0, 1]"#, r#""isFake": 1, "startTime": [2, 0, 1]"#];
    let chart = chart(&[(&covering, notes), (&open, notes)]);
    let scene = LineScene::new(&chart).unwrap();
    let lines_of = |frame: &Frame| frame.notes.iter().map(|note| note.line).collect::<Vec<_>>();
    // The distance to the notes at 0 s is from beat 0 to beat 2: forward one beat and back one, so nothing.
    let start = scene.frame(0.0, |_| Played::Waiting);
    assert_eq!(lines_of(&start), [0, 0, 1, 1]);
    // Halfway through the first beat the line has gone past the notes, so they are below it.
    let below = scene.frame(0.25, |_| Played::Waiting);
    assert_eq!(lines_of(&below), [1, 1]);
    assert_eq!(scene.preview_frame(0.25, crate::Preview::default()), below);
    assert!(below.notes.iter().all(|note| note.above < 0.0));
    // After their time the real note fades out over 0.16 s and the fake one is gone; the open line keeps both.
    let late = scene.frame(1.08, |_| Played::Waiting);
    assert_eq!(lines_of(&late), [0, 1, 1]);
    assert!(close(late.notes[0].opacity, 0.5));
    assert!(late.notes[1..].iter().all(|note| close(note.opacity, 1.0)));
    assert_eq!(lines_of(&scene.frame(1.2, |_| Played::Waiting)), [1, 1]);
    // Played notes are not drawn on either line.
    assert!(scene.frame(0.0, |_| Played::Hit).notes.is_empty());
    // Auto play judges the real notes only. The fake on the open line can still be seen after its time.
    assert_eq!(lines_of(&scene.auto_frame(1.0)), [1]);
    assert_eq!(lines_of(&scene.auto_frame(1.2)), [1]);
}

#[test]
fn holds_are_drawn_from_the_line_once_they_start_until_they_end() {
    let fields = line("");
    let chart = chart(&[(&fields, &[r#""type": 2, "startTime": [2, 0, 1], "endTime": [4, 0, 1]"#])]);
    let scene = LineScene::new(&chart).unwrap();
    let before = scene.frame(0.5, |_| Played::Waiting);
    let hold = before.notes[0].hold.unwrap();
    assert!(close(before.notes[0].above, 0.5 * 10.0 * SPEED_UNIT));
    assert!(close(hold.top, 1.5 * 10.0 * SPEED_UNIT) && hold.has_head);
    let held = scene.frame(1.5, |_| Played::Holding);
    let hold = held.notes[0].hold.unwrap();
    assert!(close(held.notes[0].above, 0.0) && !hold.has_head);
    assert!(close(hold.top, 0.5 * 10.0 * SPEED_UNIT));
    assert!(close(hold.top_y, hold.top) && close(hold.top_x, 0.0));
    let missed = scene.frame(1.5, |_| Played::Missed);
    assert!(close(missed.notes[0].opacity, 0.5));
    // A Hold is drawn whatever happened until its end, and not after.
    assert_eq!(scene.frame(1.99, |_| Played::Hit).notes.len(), 1);
    assert!(scene.frame(2.0, |_| Played::Holding).notes.is_empty());
}

#[test]
fn notes_appear_their_visible_time_before_their_time() {
    let fields = line("");
    let chart = chart(&[(&fields, &[r#""visibleTime": 0.5, "alpha": 128"#])]);
    let scene = LineScene::new(&chart).unwrap();
    assert!(scene.frame(1.4, |_| Played::Waiting).notes.is_empty());
    let shown = scene.frame(1.5, |_| Played::Waiting);
    assert!(close(shown.notes[0].opacity, 128.0 / 255.0));
}

#[test]
fn control_curves_change_notes_by_their_distance() {
    let controls = concat!(
        r#", "alphaControl": [{"x": 0.0, "alpha": 1.0, "easing": 1}, {"x": 900.0, "alpha": 0.0, "easing": 1}],"#,
        r#""posControl": [{"x": 0.0, "pos": 1.0, "easing": 1}, {"x": 900.0, "pos": 3.0, "easing": 1}],"#,
        r#""sizeControl": [{"x": 0.0, "size": 2.0, "easing": 1}],"#,
        r#""yControl": [{"x": 0.0, "y": 0.5, "easing": 1}]"#,
    );
    let fields = line(controls);
    let chart = chart(&[(&fields, &[r#""positionX": 100"#])]);
    let scene = LineScene::new(&chart).unwrap();
    // The line has 450 canvas units to scroll to the note when the time left is 450 / (10 × SPEED_UNIT) seconds.
    let at = 2.0 - 450.0 / (10.0 * SPEED_UNIT);
    let frame = scene.frame(at, |_| Played::Waiting);
    let note = &frame.notes[0];
    assert!(close(note.opacity, 0.5), "{note:?}");
    assert!(close(note.along, 200.0));
    assert!(close(note.width, 2.0 * NOTE_WIDTH * 1350.0));
    assert!(close(note.above, 225.0));
    assert!(close(control(&[], 5.0), 1.0));
}

#[test]
fn inclined_lines_draw_far_notes_closer_to_their_center() {
    let fields = line(
        r#", "extended": {"inclineEvents": [{"start": 30.0, "end": 30.0, "startTime": [0, 0, 1],
        "endTime": [0, 0, 1]}]}"#,
    );
    let chart = chart(&[(
        &fields,
        &[
            r#""positionX": 100"#,
            r#""type": 2, "positionX": 100, "endTime": [5, 0, 1]"#,
        ],
    )]);
    let frame = LineScene::new(&chart)
        .unwrap()
        .frame(2.0 - 36.0 / (10.0 * SPEED_UNIT), |_| Played::Waiting);
    let hold = frame.notes.iter().find(|note| note.hold.is_some()).unwrap();
    let tap = frame.notes.iter().find(|note| note.hold.is_none()).unwrap();
    // 36 units up a line tilted by 30 degrees: 1 - 0.5 × 36 / 360.
    assert!(close(tap.along, 95.0), "{tap:?}");
    assert!(close(hold.along, 100.0));
}

#[test]
fn lines_below_zero_opacity_draw_no_notes_and_notes_stack_by_kind() {
    let hidden = r#", "eventLayers": [{"alphaEvents": [{"start": -1, "end": -1, "startTime": [0, 0, 1],
        "endTime": [0, 0, 1]}]}]"#;
    let shown = line(r#", "zOrder": -1"#);
    let notes: &[&str] = &[
        r#""type": 3"#,
        r#""type": 1"#,
        r#""type": 4"#,
        r#""type": 2, "endTime": [5, 0, 1]"#,
    ];
    let chart = chart(&[(&line(hidden), notes), (&shown, notes), (&line(""), notes)]);
    let frame = LineScene::new(&chart).unwrap().frame(1.0, |_| Played::Waiting);
    // Lines by z order: the second line is drawn first.
    let lines: Vec<usize> = frame.lines.iter().map(|line| line.line).collect();
    assert_eq!(lines, [1, 0, 2]);
    let order: Vec<(LineNoteKind, usize)> = frame.notes.iter().map(|note| (note.kind, note.line)).collect();
    use LineNoteKind::{Drag, Flick, Hold, Tap};
    assert_eq!(
        order,
        [
            (Hold, 1),
            (Hold, 2),
            (Drag, 1),
            (Drag, 2),
            (Tap, 1),
            (Tap, 2),
            (Flick, 1),
            (Flick, 2)
        ]
    );
}

#[test]
fn an_rpe_line_without_opacity_is_invisible_but_its_notes_are_visible() {
    let bare = r#", "eventLayers": [{"speedEvents": [{"start": 10.0, "end": 10.0, "startTime": [0, 0, 1],
        "endTime": [0, 0, 1]}]}]"#;
    let faded = r#", "eventLayers": [{"alphaEvents": [{"start": 51, "end": 51, "startTime": [0, 0, 1],
        "endTime": [0, 0, 1]}]}]"#;
    let hidden = r#", "eventLayers": [{"alphaEvents": [{"start": -1, "end": -1, "startTime": [0, 0, 1],
        "endTime": [0, 0, 1]}]}]"#;
    let chart = chart(&[(bare, &[""]), (faded, &[]), (hidden, &[])]);
    let frame = LineScene::new(&chart).unwrap().auto_frame(1.0);
    let opacities: Vec<f64> = frame.lines.iter().map(|line| line.opacity).collect();
    assert_eq!(opacities, [0.0, 0.2, 0.0]);
    assert_eq!(frame.notes.len(), 1);
    assert_eq!((frame.notes[0].line, frame.notes[0].opacity), (0, 1.0));
    assert_eq!(frame.lines[0].look.alpha, 0.0, "the look still sums no events to 0");
}

#[test]
fn lines_that_carry_part_of_the_screen_are_drawn_without_their_notes() {
    let attached = line(r#", "attachUI": "score""#);
    let chart = chart(&[(&line(""), &[""]), (&attached, &[""])]);
    let frame = LineScene::new(&chart).unwrap().auto_frame(1.0);
    let lines: Vec<usize> = frame.lines.iter().map(|line| line.line).collect();
    assert_eq!(lines, [0]);
    let notes: Vec<usize> = frame.notes.iter().map(|note| note.line).collect();
    assert_eq!(notes, [0]);
}

#[test]
fn a_carried_part_of_the_screen_takes_the_last_lines_pose_scale_opacity_and_color() {
    let moved = r#", "eventLayers": [{"moveXEvents": [{"start": 100, "end": 100, "startTime": [0, 0, 1],
        "endTime": [0, 0, 1]}], "moveYEvents": [{"start": -50, "end": -50, "startTime": [0, 0, 1],
        "endTime": [0, 0, 1]}], "rotateEvents": [{"start": 30, "end": 30, "startTime": [0, 0, 1],
        "endTime": [0, 0, 1]}], "alphaEvents": [{"start": 0, "end": 255, "startTime": [0, 0, 1],
        "endTime": [4, 0, 1]}]}], "extended": {"scaleXEvents": [{"start": 2, "end": 2, "startTime": [0, 0, 1],
        "endTime": [0, 0, 1]}], "colorEvents": [{"start": [255, 0, 0], "end": [255, 0, 0], "startTime": [0, 0, 1],
        "endTime": [0, 0, 1]}]}, "attachUI": "combonumber""#;
    let bare = r#", "attachUI": "score""#;
    let earlier = r#", "attachUI": "combonumber""#;
    let chart = chart(&[(earlier, &[]), (moved, &[]), (bare, &[]), (&line(""), &[""])]);
    let scene = LineScene::new(&chart).unwrap();
    let parts = scene.attached_ui(1.0);
    assert_eq!(parts.len(), 2);
    let count = parts
        .iter()
        .find(|part| part.element == UiElement::ComboNumber)
        .unwrap();
    assert_eq!(count.line, 1, "the last line that carries a part wins");
    assert!(
        close(count.pose.x, 100.0) && close(count.pose.y, -50.0),
        "{:?}",
        count.pose
    );
    assert!(close(count.pose.rotation, 30.0));
    assert_eq!(count.scale, [2.0, 1.0]);
    assert!(
        close(count.opacity, 0.5),
        "halfway through its fade in: {}",
        count.opacity
    );
    assert_eq!(count.color, [255, 0, 0]);
    let score = parts.iter().find(|part| part.element == UiElement::Score).unwrap();
    assert_eq!(
        (score.opacity, score.color),
        (0.0, [255; 3]),
        "no opacity events hide it, as Phira reads RPE"
    );
    assert!(
        LineScene::new(&chart)
            .unwrap()
            .auto_frame(1.0)
            .lines
            .iter()
            .all(|line| line.line == 3)
    );
}

#[test]
fn visual_mods_veil_notes_by_their_distance_resize_them_and_hide_lines() {
    let fields = line("");
    let chart = chart(&[(&fields, &[""])]);
    let reach = VEIL_REACH * 900.0;
    // The song time at which the note is `share` of the veil's reach above the line.
    let when = |share: f64| 2.0 - share * reach / (10.0 * SPEED_UNIT);
    let hidden = LineScene::new(&chart).unwrap().with_visuals(Visuals {
        veils: vec![urg_playback::Veil::HIDDEN],
        ..Visuals::default()
    });
    // Hidden covers the last 40% of the approach.
    assert_eq!(hidden.frame(when(0.5), |_| Played::Waiting).notes.len(), 1);
    assert!(hidden.frame(when(0.3), |_| Played::Waiting).notes.is_empty());
    let sudden = LineScene::new(&chart).unwrap().with_visuals(Visuals {
        veils: vec![urg_playback::Veil::SUDDEN],
        ..Visuals::default()
    });
    // Sudden covers the first 40%, and everything farther than the reach.
    assert!(sudden.frame(when(1.5), |_| Played::Waiting).notes.is_empty());
    assert!(sudden.frame(when(0.7), |_| Played::Waiting).notes.is_empty());
    assert_eq!(sudden.frame(when(0.5), |_| Played::Waiting).notes.len(), 1);
    let big = LineScene::new(&chart).unwrap().with_visuals(Visuals {
        note_size: 2.0,
        hides_lines: true,
        ..Visuals::default()
    });
    let frame = big.frame(1.0, |_| Played::Waiting);
    assert!(close(frame.notes[0].width, 2.0 * NOTE_WIDTH * 1350.0));
    assert!(close(frame.notes[0].opacity, 1.0));
    assert_eq!(frame.lines.len(), 1);
    assert!(close(frame.lines[0].opacity, 0.0));
    // Without mods the frame is as before.
    let plain = LineScene::new(&chart).unwrap();
    assert!(close(plain.frame(1.0, |_| Played::Waiting).lines[0].opacity, 1.0));
    assert_eq!(plain.visuals(), &Visuals::default());
}

#[test]
fn negative_line_opacity_reads_as_phieditor_codes_when_asked() {
    // A line at speed 10 that does not cover what is below it, with the opacity `alpha` in URC's units.
    let line = |alpha: f64| {
        let speed = r#""speedEvents": [{"start": 10.0, "end": 10.0, "startTime": [0, 0, 1], "endTime": [0, 0, 1]}]"#;
        format!(
            r#", "isCover": 0, "eventLayers": [{{{speed}, "alphaEvents": [{{"start": {alpha}, "end": {alpha},
            "startTime": [0, 0, 1], "endTime": [0, 0, 1]}}]}}]"#
        )
    };
    let notes = |alpha: f64, codes: bool, at: f64| {
        let fields = line(alpha);
        let chart = chart(&[(&fields, &[""])]);
        let scene = LineScene::new(&chart).unwrap().with_alpha_codes(codes);
        assert_eq!(scene.has_alpha_codes(), codes);
        scene.frame(at, |_| Played::Waiting).notes
    };
    // Without the codes, any negative opacity hides the notes; with them, -1 still does.
    for alpha in [-255.0, -510.0, -100.0, -26_775.0] {
        assert!(notes(alpha, false, 1.0).is_empty(), "{alpha}");
    }
    assert!(notes(-255.0, true, 1.0).is_empty());
    assert!(notes(-300.0, true, 1.0).is_empty());
    // Between -1 and 0, and codes Phira does not know, the notes are drawn.
    assert_eq!(notes(-100.0, true, 1.0).len(), 1);
    assert_eq!(notes(-255.0 * 7.0, true, 1.0).len(), 1);
    // -2 draws them as on a covering line: a note past its time fades out.
    let fading = notes(-510.0, true, 2.0 + FADE_OUT / 2.0);
    assert!(close(fading[0].opacity, 0.5), "{fading:?}");
    // The same note on the same line at opacity 0 is still drawn whole, below the line.
    assert!(close(notes(0.0, true, 2.0 + FADE_OUT / 2.0)[0].opacity, 1.0));
    // -105 shows each note only from half a beat before its beat 4.
    assert!(notes(-105.0 * 255.0, true, 1.0).is_empty());
    assert!(notes(-105.0 * 255.0, true, 1.7).is_empty());
    assert_eq!(notes(-105.0 * 255.0, true, 1.8).len(), 1);
    assert!(
        !LineScene::new(&chart(&[(&line(0.0), &[""])]))
            .unwrap()
            .has_alpha_codes()
    );
}

#[test]
fn notes_that_share_their_time_with_any_other_note_are_marked() {
    let fields = line("");
    let chart = chart(&[
        (
            &fields,
            &[
                r#""positionX": 10"#,
                r#""positionX": 20, "startTime": [6, 0, 1], "endTime": [6, 0, 1]"#,
                r#""positionX": 30, "startTime": [8, 0, 1], "endTime": [8, 0, 1]"#,
                r#""positionX": 40, "startTime": [8, 0, 1], "endTime": [8, 0, 1]"#,
            ],
        ),
        (&fields, &[r#""positionX": 50, "isFake": 1"#]),
    ]);
    let scene = LineScene::new(&chart).unwrap();
    let frame = scene.frame(0.0, |_| Played::Waiting);
    let mut marks: Vec<(i64, bool)> = frame
        .notes
        .iter()
        .map(|note| (note.along.round() as i64, note.is_each))
        .collect();
    marks.sort_unstable();
    // Beat 4 is shared across the lines (the fake note counts), beat 8 by a chord on one line, beat 6 by no one.
    assert_eq!(marks, [(10, true), (20, false), (30, true), (40, true), (50, true)]);
}

#[test]
fn skin_lifetimes_change_visibility_but_keep_hold_deadlines_and_real_time() {
    let chart = chart(&[("", &[r#""type": 2, "startTime": [4, 0, 1], "endTime": [4, 9, 10]"#])]);
    let scene = LineScene::new(&chart).unwrap();
    let mut clock = EffectClock::with_history(1.0);
    clock.set_duration(1.0);
    let visible = scene.auto_effects_with_clock(2.5, 1.0, &mut clock);
    assert_eq!(visible.len(), 4);
    assert!(close(visible[0].progress, 0.5));
    assert_eq!(scene.auto_effects_with_clock(2.5, 1.0, &mut clock), visible);
    clock.set_duration(0.1);
    let short = scene.auto_effects_with_clock(2.5, 1.0, &mut clock);
    assert_eq!(short.len(), 1);
    assert_eq!(short[0].phase, EffectPhase::Release);
    assert!(close(short[0].progress, 0.5));
    clock.set_duration(1.0);
    assert_eq!(scene.auto_effects_with_clock(2.5, 1.0, &mut clock), visible);
    clock.set_duration(0.1);
    clock.reset();
    assert_eq!(scene.auto_effects_with_clock(2.5, 1.0, &mut clock), short);
    clock.set_duration(1.0);
    assert_eq!(scene.auto_effects_with_clock(2.5, 1.0, &mut clock), visible);
    clock.reset();
    let fast = scene.auto_effects_with_clock(2.5, 2.0, &mut clock);
    assert!(close(fast[0].progress, 0.25));
    clock.reset();
    assert_eq!(scene.auto_effects_with_clock(2.01, 1.0, &mut clock).len(), 1);
    clock.set_duration(0.02);
    assert!(scene.auto_effects_with_clock(2.10, 1.0, &mut clock).is_empty());
    clock.set_duration(0.75);
    let next = scene.auto_effects_with_clock(2.16, 1.0, &mut clock);
    assert_eq!(next.len(), 2);
    assert_eq!(next[0].phase, EffectPhase::Press);
    assert_eq!(next[1].phase, EffectPhase::Pulse);
    clock.set_duration(f64::NAN);
    assert_eq!(clock.duration(), HIT_EFFECT_DURATION);
}

#[test]
fn changing_skin_lifetime_preserves_actual_stalled_frames_and_their_ages() {
    let chart = chart(&[("", &[r#""type": 2, "startTime": [4, 0, 1], "endTime": [7, 0, 1]"#])]);
    let scene = LineScene::new(&chart).unwrap();
    let mut clock = EffectClock::with_history(1.0);
    clock.set_duration(0.05);
    let _ = scene.auto_effects_with_clock(2.0, 1.0, &mut clock);
    let _ = scene.auto_effects_with_clock(2.07, 1.0, &mut clock);
    let _ = scene.auto_effects_with_clock(2.57, 2.0, &mut clock);
    assert_eq!(scene.auto_effects_with_clock(3.5, 2.0, &mut clock).len(), 1);
    clock.set_duration(1.0);
    let restored = scene.auto_effects_with_clock(3.5, 1.0, &mut clock);
    assert_eq!(restored.len(), 3);
    assert!(close(restored[0].progress, 0.715));
    assert!(close(restored[1].progress, 0.465));
    assert_eq!(restored[2].phase, EffectPhase::Release);
    assert!(scene.auto_effects_with_clock(4.5, 1.0, &mut clock).is_empty());
    assert_eq!(clock.visible().count(), 0);
    // A jump starts a new run, which does not inherit the delays of the preceding one.
    assert_eq!(scene.auto_effects_with_clock(2.35, 1.0, &mut clock).len(), 3);
}

#[test]
fn long_effects_at_four_times_speed_reconstruct_the_latest_hold_pulses() {
    let chart = chart(&[("", &[r#""type": 2, "startTime": [4, 0, 1], "endTime": [200, 0, 1]"#])]);
    let scene = LineScene::new(&chart).unwrap();
    let mut clock = EffectClock::default();
    clock.set_duration(20.0);
    let visible = scene.auto_effects_with_clock(91.0, 4.0, &mut clock);
    assert_eq!(visible.len(), 2133);
    assert!(visible[0].progress > 0.999);
    assert!(visible.last().unwrap().progress < 0.001);
}

#[test]
fn a_hold_replaces_the_last_pulse_with_one_release_and_uses_the_music_rate() {
    let chart = chart(&[("", &[r#""type": 2, "startTime": [4, 0, 1], "endTime": [4, 9, 10]"#])]);
    let scene = LineScene::new(&chart).unwrap();
    // Press at 2, then pulse at 2.15 and 2.30. The 2.45 pulse coincides with release.
    let effects = scene.auto_effects(2.5, 1.0);
    assert_eq!(effects.len(), 3, "{effects:?}");
    assert!(close(effects[0].progress, 0.7) && close(effects[1].progress, 0.4));
    assert!(close(effects[2].progress, 0.1));
    assert_eq!(scene.auto_effects(2.15, 1.0).len(), 1, "the next threshold is strict");
    assert_eq!(scene.auto_effects(2.45, 1.0).len(), 4);
    assert_eq!(scene.auto_effects(2.45, 0.5).len(), 2);
    assert_eq!(scene.auto_effects(2.45, 2.0).len(), 7);
    assert_eq!(scene.auto_effects(2.16, 2.0).len(), 3);
    assert_eq!(scene.auto_effects(2.16, 0.5).len(), 1);
}

#[test]
fn a_live_hold_keeps_the_pending_deadline_and_does_not_catch_up_in_one_update() {
    let moving = r#""moveXEvents": [{"start": 0, "end": 675, "startTime": [0, 0, 1], "endTime": [8, 0, 1]}]"#;
    let fields = format!(r#", "eventLayers": [{{{moving}}}]"#);
    let chart = chart(&[(&fields, &[r#""type": 2, "startTime": [4, 0, 1], "endTime": [6, 0, 1]"#])]);
    let scene = LineScene::new(&chart).unwrap();
    let mut clock = EffectClock::default();
    let mut sample = |at, rate| scene.auto_effects_with_clock(at, rate, &mut clock);
    assert!(sample(1.99, 1.0).is_empty());
    assert!(sample(2.0, 1.0).is_empty());
    let first = sample(2.01, 1.0);
    assert_eq!(first.len(), 1);
    assert_eq!(first[0].phase, EffectPhase::Press);
    assert!(close(first[0].x, 675.0 * 2.01 / 4.0));
    assert_eq!(sample(2.15, 2.0).len(), 1);
    let fast = sample(2.16, 2.0);
    assert_eq!(fast.len(), 2);
    assert_eq!(fast[0].x, first[0].x);
    assert_eq!(fast[1].phase, EffectPhase::Pulse);
    assert!(close(fast[1].x, 675.0 * 2.16 / 4.0));
    assert_eq!(sample(2.23, 2.0).len(), 3);
    let late = sample(2.74, 2.0);
    assert_eq!(late.len(), 4);
    assert_eq!(sample(2.74, 2.0), late, "paused redraw");
    assert_eq!(sample(2.75, 2.0).len(), 5);
    let ended = sample(3.0, 2.0);
    assert_eq!(ended.len(), 6);
    assert_eq!(ended.last().unwrap().phase, EffectPhase::Release);
    assert_eq!(sample(3.01, 2.0).len(), 5, "oldest pulse has expired");
    assert_eq!(sample(2.4, 2.0), scene.auto_effects(2.4, 2.0), "loop");
    clock.reset();
    assert_eq!(
        scene.auto_effects_with_clock(2.7, 1.0, &mut clock),
        scene.auto_effects(2.7, 1.0)
    );
}

#[test]
fn extreme_music_rates_never_repeat_on_the_press_frame() {
    let chart = chart(&[("", &[r#""type": 2, "startTime": [4, 0, 1], "endTime": [6, 0, 1]"#])]);
    let scene = LineScene::new(&chart).unwrap();
    for rate in [f64::EPSILON, f64::from_bits(2), f64::MAX] {
        assert!(scene.auto_effects(2.0, rate).is_empty());
        assert!(scene.auto_effects(2.1, rate).len() <= 1);
    }
}

#[test]
fn hits_leave_effects_where_they_were_made_for_half_a_second() {
    let speed = r#""speedEvents": [{"start": 10.0, "end": 10.0, "startTime": [0, 0, 1], "endTime": [0, 0, 1]}]"#;
    let moving = r#""moveXEvents": [{"start": 0, "end": 675, "startTime": [0, 0, 1], "endTime": [8, 0, 1]}]"#;
    let fields = format!(r#", "eventLayers": [{{{speed}, {moving}}}]"#);
    let chart = chart(&[(
        &fields,
        &[
            r#""positionX": 100, "above": 2, "startTime": [2, 0, 1], "endTime": [2, 0, 1]"#,
            r#""type": 2, "startTime": [4, 0, 1], "endTime": [6, 0, 1]"#,
            r#""isFake": 1, "startTime": [2, 0, 1], "endTime": [2, 0, 1]"#,
        ],
    )]);
    let scene = LineScene::new(&chart).unwrap();
    let notes = scene.frame(0.0, |_| Played::Waiting).notes;
    let id = |kind: LineNoteKind| notes.iter().find(|note| note.kind == kind).unwrap().id;
    let (tap, hold) = (id(LineNoteKind::Tap), id(LineNoteKind::Hold));
    let tapped = Hit {
        note: tap,
        is_perfect: false,
        from: 1.0,
        to: 1.0,
    };
    // The line has moved on by 1.2 s, but the effect stays where the line was at 1 s, a quarter of the way.
    let [effect] = scene.effects(1.2, 1.0, &[tapped])[..] else {
        panic!("one effect");
    };
    assert!(
        close(effect.x, 675.0 / 4.0 + 100.0) && close(effect.y, 0.0),
        "{effect:?}"
    );
    assert!(close(effect.progress, 0.4) && close(effect.rotation, 180.0) && !effect.is_perfect);
    assert!(
        scene.effects(1.5, 1.0, &[tapped]).is_empty(),
        "gone after half a second"
    );
    assert!(
        scene.effects(0.9, 1.0, &[tapped]).is_empty(),
        "not there before the hit"
    );
    // At twice the speed, half a real second is a whole song second.
    assert!(close(scene.effects(1.8, 2.0, &[tapped])[0].progress, 0.8));
    assert!(scene.effects(1.2, 0.0, &[tapped]).is_empty() && scene.effects(f64::NAN, 1.0, &[tapped]).is_empty());
    let unknown = Hit {
        note: ObjectId(u64::MAX),
        ..tapped
    };
    let broken = Hit {
        from: f64::NAN,
        ..tapped
    };
    assert!(scene.effects(1.2, 1.0, &[unknown, broken]).is_empty());
    // A Hold leaves one when it is pressed and every 0.15 s after while it is held.
    let held = Hit {
        note: hold,
        is_perfect: true,
        from: 2.0,
        to: f64::INFINITY,
    };
    let progress = |hit: Hit, at: f64| -> Vec<f64> {
        scene
            .effects(at, 1.0, &[hit])
            .iter()
            .map(|effect| effect.progress)
            .collect()
    };
    let left = progress(held, 2.4);
    assert_eq!(left.len(), 3, "{left:?}");
    assert!(close(left[0], 0.8) && close(left[2], 0.2));
    assert_eq!(progress(Hit { to: 2.2, ..held }, 2.4).len(), 2, "no more once let go");
    assert_eq!(progress(held, 3.0).len(), 3, "the old ones are gone");
    // Auto play hits every note but the fake one at its time, Perfect.
    let auto = scene.auto_effects(1.2, 1.0);
    assert_eq!(auto.len(), 1);
    assert!(auto[0].id == tap && auto[0].is_perfect);
    assert_eq!(scene.auto_effects(2.4, 1.0).len(), 3);
    assert!(scene.auto_effects(3.6, 1.0).is_empty(), "the Hold ended at 3 s");
}

#[test]
fn holds_below_a_covering_line_show_once_their_end_is_above_it_when_asked() {
    // The line scrolls back for two seconds, then forward: the head comes up from below, the end from above.
    let speed = concat!(
        r#""speedEvents": [{"start": -10.0, "end": -10.0, "startTime": [0, 0, 1], "endTime": [4, 0, 1]}, "#,
        r#"{"start": 10.0, "end": 10.0, "startTime": [4, 0, 1], "endTime": [4, 0, 1]}]"#
    );
    let fields = format!(r#", "isCover": 1, "eventLayers": [{{{speed}}}]"#);
    let chart = chart(&[(
        &fields,
        &[r#""type": 2, "startTime": [4, 0, 1], "endTime": [10, 0, 1]"#],
    )]);
    let scene = LineScene::new(&chart).unwrap();
    assert!(!scene.has_partial_hold_cover());
    assert!(
        scene.frame(0.0, |_| Played::Waiting).notes.is_empty(),
        "hidden while its head is below"
    );
    let partial = scene.with_partial_hold_cover(true);
    assert!(partial.has_partial_hold_cover());
    let frame = partial.frame(0.0, |_| Played::Waiting);
    assert_eq!(frame.notes.len(), 1, "drawn once its end is above the line");
}

#[test]
fn lines_and_notes_past_what_a_number_holds_are_left_out() {
    let fields = line("");
    let spinning = format!(
        "{fields}{}",
        r#", "eventLayers": [{"rotateEvents": [{"start": 1e308, "end": -1e308, "startTime": [0, 0, 1],
        "endTime": [8, 0, 1]}]}]"#
    );
    let chart = chart(&[
        (&fields, &[r#""size": 1e308"#, r#""positionX": 100"#]),
        (&spinning, &[""]),
    ]);
    let scene = LineScene::new(&chart).unwrap();
    let frame = scene.auto_frame(1.0);
    assert_eq!(frame.lines.iter().map(|line| line.line).collect::<Vec<_>>(), [0]);
    assert_eq!(frame.notes.len(), 1, "{:?}", frame.notes);
    assert!(close(frame.notes[0].along, 100.0));
    let effects = scene.auto_effects(2.1, 1.0);
    assert!(
        effects.iter().all(|effect| effect.line == 0 && effect.x.is_finite()),
        "{effects:?}"
    );
    assert!(!effects.is_empty());
}

#[test]
fn a_line_too_long_once_scaled_is_left_out_and_a_length_that_is_not_a_number_is_ignored() {
    let fields = line(concat!(
        r#", "extended": {"scaleXEvents": [{"start": 2.0, "end": 2.0, "startTime": [0, 0, 1], "#,
        r#""endTime": [0, 0, 1]}]}"#,
    ));
    let chart = chart(&[(&fields, &[""])]);
    let scene = LineScene::new(&chart).unwrap().with_line_length(f64::NAN);
    let length = chart.lines.as_ref().unwrap().line_length;
    assert_eq!(scene.auto_frame(1.0).lines[0].length, length);
    let frame = scene.with_line_length(f64::MAX).auto_frame(1.0);
    assert!(frame.lines.is_empty() && frame.notes.is_empty(), "{frame:?}");
}

#[test]
fn a_scene_asked_to_marks_where_a_note_away_from_its_line_is_judged_and_leaves_its_effect_there() {
    let fields = line(r#", "isCover": 0"#);
    let chart = chart(&[(
        &fields,
        &[
            r#""type": 4, "positionX": 100, "yOffset": 40"#,
            r#""type": 2, "startTime": [6, 0, 1], "endTime": [8, 0, 1], "yOffset": 40"#,
            r#""startTime": [6, 0, 1]"#,
            r#""type": 1, "positionX": -100, "yOffset": 40, "isFake": 1"#,
        ],
    )]);
    let plain = LineScene::new(&chart).unwrap();
    assert!(plain.auto_frame(1.0).notes.iter().all(|note| note.target.is_none()));
    let marked = LineScene::new(&chart).unwrap().with_offset_targets(true);
    let frame = marked.auto_frame(1.0);
    let drag = frame.notes.iter().find(|note| note.kind == LineNoteKind::Drag).unwrap();
    let target = drag.target.unwrap();
    assert!(target.above > 0.0 && drag.above > target.above);
    assert!(close(target.x, 100.0) && close(target.y, target.above));
    // Only a real Tap, Drag or Flick with an offset is marked, not the fake Tap.
    assert!(
        frame
            .notes
            .iter()
            .filter(|note| note.kind != LineNoteKind::Drag)
            .all(|note| note.target.is_none())
    );
    // At its time the note is where its mark is.
    let at_time = marked.frame(2.0, |_| Played::Waiting);
    let drag = at_time
        .notes
        .iter()
        .find(|note| note.kind == LineNoteKind::Drag)
        .unwrap();
    assert!(close(drag.above, target.above) && close(drag.y, target.y));
    // Its hit effect is left there too, while the plain scene leaves it on the line as Phira does.
    let effect = |scene: &LineScene| {
        let effects = scene.auto_effects(2.1, 1.0);
        effects.into_iter().find(|effect| effect.id == drag.id).unwrap()
    };
    assert!(close(effect(&marked).y, target.y));
    assert!(close(effect(&plain).y, 0.0));
}

#[test]
fn a_brush_that_starts_long_before_the_song_is_sampled_over_a_bounded_stretch() {
    // Beat -2 000 000 000 is about 1.9 million years before the song at 120 BPM.
    let brush = r#", "eventLayers": [{"alphaEvents": [{"start": 255, "end": 255, "startTime": [0, 0, 1],
        "endTime": [0, 0, 1]}]}], "extended": {"paintEvents": [
        {"start": 10, "end": 10, "startTime": [-2000000000, 0, 1], "endTime": [4, 0, 1]}]}"#;
    let started = std::time::Instant::now();
    let scene = LineScene::new(&chart(&[(brush, &[])])).unwrap();
    assert!(started.elapsed().as_secs() < 10, "{:?}", started.elapsed());
    let dots = scene.auto_frame(1.0).lines[0].paint.clone().unwrap();
    // The brush stands still, so its strokes since the bounded start build up into one solid dot.
    assert_eq!(dots.len(), 1);
    assert!(close(dots[0].opacity, 1.0));
}

#[test]
fn a_painting_line_keeps_its_strokes_from_the_last_wipe_the_same_at_any_moment() {
    let brush = r#""extended": {"paintEvents": [
        {"start": 10, "end": 10, "startTime": [0, 0, 1], "endTime": [4, 0, 1]},
        {"start": 0, "end": 0, "startTime": [6, 0, 1], "endTime": [6, 0, 1]},
        {"start": 20, "end": 20, "startTime": [8, 0, 1], "endTime": [8, 0, 1]}]}"#;
    let moving = r#""moveXEvents": [{"start": -300, "end": 300, "startTime": [0, 0, 1], "endTime": [4, 0, 1]}]"#;
    let alpha = |value: u8| {
        format!(
            r#""alphaEvents": [{{"start": {value}, "end": {value}, "startTime": [0, 0, 1], "endTime": [0, 0, 1]}}]"#
        )
    };
    let painting = format!(r#", "eventLayers": [{{{moving}, {}}}], {brush}"#, alpha(255));
    let faint = format!(r#", "eventLayers": [{{{}}}], {brush}"#, alpha(51));
    let textured = format!(
        r#", "Texture": "brush.png", "eventLayers": [{{{}}}], {brush}"#,
        alpha(255)
    );
    let chart = chart(&[(&painting, &[]), (&faint, &[]), (&textured, &[]), (&line(""), &[])]);
    let scene = LineScene::new(&chart).unwrap();
    let dots = |at: f64, line: usize| scene.auto_frame(at).lines[line].paint.clone();
    // One dot each sixtieth of a second from the start, one more between each two, since the line moves 5 units
    // a sample and the brush's radius is 7.0, and the brush's dot now after them.
    let shown = dots(1.0, 0).unwrap();
    let radius = 10.0 * 1350.0 / PAINT_SCREEN_WIDTH;
    assert_eq!(shown.len(), 121);
    assert!(close(shown[0].x, -300.0) && close(shown[1].x, -297.5) && close(shown[120].x, 0.0));
    assert!(
        shown
            .windows(2)
            .all(|pair| pair[1].x - pair[0].x <= radius * 0.5 + 1e-9)
    );
    assert!(close(shown[30].radius[0], radius));
    assert_eq!((shown[0].color, shown[0].opacity), ([255; 3], 1.0));
    let between = dots(1.005, 0).unwrap();
    assert_eq!(
        between.len(),
        122,
        "the dot now is 1.5 units on, close enough to need none between"
    );
    assert!(close(between[121].x, 1.5));
    // The same moment shows the same strokes however it was reached.
    assert_eq!(dots(1.0, 0), Some(shown.clone()));
    // A brush that stays still adds no dots, and a size of 0 wipes the picture until it paints again.
    assert_eq!(dots(2.9, 0).unwrap().len(), 241);
    assert_eq!(dots(3.0, 0), Some(Vec::new()));
    assert_eq!(dots(3.9, 0), Some(Vec::new()));
    let again = dots(4.5, 0).unwrap();
    assert_eq!(again.len(), 1);
    assert!(close(again[0].radius[0], 20.0 * 1350.0 / PAINT_SCREEN_WIDTH) && close(again[0].x, 300.0));
    // A faint brush builds up where it stays: an opacity of 51 paints at 0.51, then 1 − 0.49^n.
    let faint = dots(0.5, 1).unwrap();
    assert_eq!(faint.len(), 1);
    assert!(close(faint[0].opacity, 1.0 - 0.49_f64.powi(31)));
    assert!(close(dots(0.0, 1).unwrap()[0].opacity, 0.51));
    // Phira paints only with a line that has no texture, and other lines have no picture.
    assert_eq!((dots(1.0, 2), dots(1.0, 3)), (None, None));
}

#[test]
fn aspect_ratio_changes_local_travel_and_line_origins_without_squashing_notes() {
    let fields = line(
        r#", "eventLayers": [{
        "moveYEvents": [{"start": 120, "end": 120, "startTime": [0,0,1], "endTime": [0,0,1]}],
        "rotateEvents": [{"start": 90, "end": 90, "startTime": [0,0,1], "endTime": [0,0,1]}],
        "speedEvents": [{"start": 2, "end": 2, "startTime": [0,0,1], "endTime": [0,0,1]}]
    }]"#,
    );
    let notes = [
        r#""positionX": 30, "yOffset": 20"#,
        r#""type": 2, "positionX": -40, "endTime": [5,0,1]"#,
    ];
    let chart = chart(&[(&fields, &notes)]);
    let scene = LineScene::new(&chart).unwrap().with_offset_targets(true);
    let wide = scene.clone().with_aspect_ratio(3.0);
    assert_eq!(scene.canvas_size(), (1350.0, 900.0));
    assert_eq!(wide.canvas_size(), (1350.0, 450.0));
    assert_eq!(
        wide.scroll_distance(0, 1.0),
        scene.scroll_distance(0, 1.0).map(|v| v * 0.5)
    );
    let original = scene.auto_frame(1.5);
    let frame = wide.auto_frame(1.5);
    assert_eq!(frame.notes.len(), 2);
    assert_eq!(frame.lines[0].pose.y, 60.0);
    assert_eq!(frame.lines[0].length, original.lines[0].length);
    for (note, old) in frame.notes.iter().zip(&original.notes) {
        assert!(close(note.x, old.x * 0.5));
        assert!(close(note.y, old.y - 60.0));
        assert_eq!(note.above, old.above * 0.5);
        assert_eq!(note.along, old.along);
        assert_eq!(note.width, old.width);
        assert_eq!(note.height_scale, old.height_scale);
        assert_eq!(note.rotation, 90.0);
        if let Some(hold) = &note.hold {
            let top = old.hold.as_ref().unwrap();
            assert!(close(hold.top_x, top.top_x * 0.5) && close(hold.top_y, top.top_y - 60.0));
        } else {
            let target = note.target.as_ref().unwrap();
            assert!(close(target.x, 10.0) && close(target.y, 30.0));
            let impact = wide.impact(note.id, 2.0).unwrap();
            assert!(close(impact.x, target.x) && close(impact.y, target.y));
            let (_, contact) = wide.contact(note.id, 2.0).unwrap();
            assert!(close(contact.x, 0.0) && close(contact.y, 30.0));
        }
    }
    for ratio in [0.0, -1.0, f64::NAN, f64::INFINITY] {
        assert_eq!(wide.clone().with_aspect_ratio(ratio).auto_frame(1.5), frame);
    }
    assert_eq!(
        wide.with_aspect_ratio(0.8).with_aspect_ratio(1.5).auto_frame(1.5),
        original
    );
}

#[test]
fn projected_paint_and_carried_ui_keep_their_shape_after_repeated_resizes() {
    let motion = r#", "eventLayers": [{
        "moveYEvents": [{"start": 100, "end": 300, "startTime": [0,0,1], "endTime": [4,0,1]}],
        "alphaEvents": [{"start": 255, "end": 255, "startTime": [0,0,1], "endTime": [0,0,1]}]}]"#;
    let paint = r#", "extended": {"paintEvents": [
        {"start": 10, "end": 10, "startTime": [0,0,1], "endTime": [4,0,1]}]}"#;
    let painter = format!("{motion}{paint}");
    let score = format!(r#"{motion}, "attachUI": "score""#);
    let chart = chart(&[(&painter, &[]), (&score, &[])]);
    let scene = LineScene::new(&chart).unwrap();
    let stretched = scene.clone().with_aspect_ratio(0.75);
    for at in [1.0, 0.0, 0.123, 1.5] {
        let original = scene.auto_frame(at);
        let changed = stretched.auto_frame(at);
        let before = original.lines[0].paint.as_ref().unwrap();
        let after = changed.lines[0].paint.as_ref().unwrap();
        for (a, b) in [(before.first(), after.first()), (before.last(), after.last())] {
            let (a, b) = (a.unwrap(), b.unwrap());
            assert!(close(b.y, 2.0 * a.y));
            assert_eq!(b.radius, a.radius);
        }
        let carried = &stretched.attached_ui(at)[0];
        assert!(close(carried.pose.y, scene.attached_ui(at)[0].pose.y * 2.0));
        assert_eq!(stretched.clone().with_aspect_ratio(1.5).auto_frame(at), original);
    }
}
