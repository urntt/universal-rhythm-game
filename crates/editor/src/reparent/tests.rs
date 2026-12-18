use urg_core::Rational;
use urg_urc::Extensions;
use urg_urc::animation::{LinePose, Poser};
use urg_urc::id::ObjectId;
use urg_urc::line::{Easing, Event, EventLayer, EventValue, JudgeLine, LinePlayfield, OffsetAxes};

use super::{ReparentError, reparent};

fn ramp(start: i32, end: i32, from: f64, to: f64) -> Event {
    Event {
        start: Rational::from(start),
        end: Rational::from(end),
        from: EventValue::Number(from),
        to: EventValue::Number(to),
        easing: Easing::LINEAR,
        extensions: Extensions::new(),
    }
}

fn line(id: u64, x: Vec<Event>, y: Vec<Event>, rotate: Vec<Event>) -> JudgeLine {
    let mut line: JudgeLine = serde_json::from_value(serde_json::json!({ "id": id })).expect("a line");
    line.layers = vec![EventLayer {
        move_x: x,
        move_y: y,
        rotate,
        ..EventLayer::default()
    }];
    line
}

fn playfield(lines: Vec<JudgeLine>) -> LinePlayfield {
    LinePlayfield {
        lines,
        ..LinePlayfield::default()
    }
}

fn pose(playfield: &LinePlayfield, index: usize, beat: i32) -> LinePose {
    Poser::new(playfield).pose(index, Rational::from(beat))
}

fn near(a: LinePose, b: LinePose) {
    assert!(
        (a.x - b.x).abs() < 1e-9 && (a.y - b.y).abs() < 1e-9 && (a.rotation - b.rotation).abs() < 1e-9,
        "{a:?} is not {b:?}"
    );
}

/// A turning parent that moves right, and a line that moves up on its own.
fn scene() -> LinePlayfield {
    playfield(vec![
        line(1, vec![ramp(0, 8, 0.0, 400.0)], Vec::new(), vec![ramp(0, 8, 0.0, 90.0)]),
        line(2, Vec::new(), vec![ramp(0, 8, -200.0, 200.0)], Vec::new()),
    ])
}

fn replace(playfield: &LinePlayfield, line: JudgeLine) -> LinePlayfield {
    let mut lines = playfield.lines.clone();
    let index = lines.iter().position(|other| other.id == line.id).expect("the line");
    lines[index] = line;
    LinePlayfield {
        lines,
        ..playfield.clone()
    }
}

#[test]
fn a_new_parent_keeps_the_line_in_place_at_the_beat() {
    for (rotate, axes) in [
        (false, OffsetAxes::Parent),
        (true, OffsetAxes::Parent),
        (true, OffsetAxes::Screen),
    ] {
        let mut scene = scene();
        scene.lines[1].rotate_with_parent = rotate;
        scene.lines[1].offset_axes = axes;
        let child = reparent(&scene, ObjectId(2), Some(ObjectId(1)), Rational::from(4)).expect("reparents");
        assert_eq!(child.parent, Some(ObjectId(1)));
        let after = replace(&scene, child);
        near(pose(&after, 1, 4), pose(&scene, 1, 4));
        // Elsewhere it follows the parent: four beats later the parent has moved 200 to the right.
        assert!(pose(&after, 1, 8).x != pose(&scene, 1, 8).x);
    }
}

#[test]
fn leaving_a_parent_keeps_the_line_in_place_at_the_beat() {
    let mut scene = scene();
    scene.lines[1].parent = Some(ObjectId(1));
    scene.lines[1].rotate_with_parent = true;
    let free = reparent(&scene, ObjectId(2), None, Rational::from(2)).expect("reparents");
    assert_eq!(free.parent, None);
    let after = replace(&scene, free);
    near(pose(&after, 1, 2), pose(&scene, 1, 2));
}

#[test]
fn judge_layers_keep_where_the_line_is_judged() {
    let mut scene = scene();
    scene.lines[1].judge_layers = Some(vec![EventLayer {
        move_x: vec![ramp(0, 8, 50.0, -50.0)],
        ..EventLayer::default()
    }]);
    let child = reparent(&scene, ObjectId(2), Some(ObjectId(1)), Rational::from(6)).expect("reparents");
    let after = replace(&scene, child);
    let judged = |playfield: &LinePlayfield| Poser::new(playfield).judge_pose(1, Rational::from(6));
    near(judged(&after), judged(&scene));
}

#[test]
fn a_line_cannot_follow_itself_or_its_children() {
    let mut scene = scene();
    scene.lines[1].parent = Some(ObjectId(1));
    let cycle = Err(ReparentError::Cycle { line: 1, parent: 2 });
    assert_eq!(reparent(&scene, ObjectId(1), Some(ObjectId(2)), Rational::ZERO), cycle);
    assert!(matches!(
        reparent(&scene, ObjectId(1), Some(ObjectId(1)), Rational::ZERO),
        Err(ReparentError::Cycle { .. })
    ));
    assert_eq!(
        reparent(&scene, ObjectId(9), None, Rational::ZERO),
        Err(ReparentError::LineNotFound(9))
    );
}
