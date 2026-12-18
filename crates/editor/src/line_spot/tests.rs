use urg_core::{Rational, TempoMap};
use urg_urc::Extensions;
use urg_urc::animation::LinePose;
use urg_urc::line::{Easing, EasingCurve, Event, EventLayer, EventValue, LineSide};
use urg_urc::scroll::{SPEED_UNIT, Scroll};

use super::{nearest_line, spot_beat, spot_on};

fn pose(x: f64, y: f64, rotation: f64) -> LinePose {
    LinePose { x, y, rotation }
}

#[test]
fn a_turned_line_measures_along_and_across_itself() {
    // Turned a quarter clockwise, the line runs downwards and its top faces right.
    let spot = spot_on(0, pose(0.0, 0.0, 90.0), 30.0, -80.0);
    assert!((spot.position_x - 80.0).abs() < 1e-9);
    assert_eq!(spot.side, LineSide::Above);
    assert!((spot.height - 30.0).abs() < 1e-9);
    let left = spot_on(0, pose(0.0, 0.0, 90.0), -30.0, 0.0);
    assert_eq!(left.side, LineSide::Below);
}

#[test]
fn the_nearest_line_wins_and_ties_go_to_the_first() {
    let poses = [pose(0.0, 0.0, 0.0), pose(0.0, 100.0, 0.0), pose(0.0, -100.0, 0.0)];
    assert_eq!(nearest_line(&poses, 0.0, 70.0).map(|spot| spot.line), Some(1));
    assert_eq!(nearest_line(&poses, 0.0, -50.0).map(|spot| spot.line), Some(0));
    assert_eq!(nearest_line(&[], 0.0, 0.0), None);
}

#[test]
fn the_height_becomes_the_beat_the_line_scrolls_to() {
    let speed = Event {
        start: Rational::ZERO,
        end: Rational::ZERO,
        from: EventValue::Number(1.0),
        to: EventValue::Number(1.0),
        easing: Easing {
            curve: EasingCurve::Linear,
            range: None,
            bezier: None,
            expression: None,
        },
        extensions: Extensions::new(),
    };
    let layers = [EventLayer {
        speed: vec![speed],
        ..EventLayer::default()
    }];
    let tempo = TempoMap::constant(Rational::from(60)).expect("a tempo");
    let scroll = Scroll::new(&layers, &tempo);
    // At 60 BPM and speed 1 a beat scrolls one speed unit; two units above the line at beat 3 is beat 5.
    let spot = spot_on(0, LinePose::default(), 0.0, 2.0 * SPEED_UNIT);
    let beat = spot_beat(&scroll, &spot, Rational::from(3)).expect("the line gets there");
    assert!((beat - 5.0).abs() < 1e-6);
    let still = [EventLayer::default()];
    assert_eq!(spot_beat(&Scroll::new(&still, &tempo), &spot, Rational::ZERO), None);
}
