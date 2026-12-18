use urg_core::{Rational, TempoChange, TempoMap};

use super::{SPEED_UNIT, Scroll};
use crate::Extensions;
use crate::line::{Easing, EasingCurve, Event, EventLayer, EventValue};

fn event(start: i32, end: i32, from: f64, to: f64, curve: EasingCurve) -> Event {
    Event {
        start: Rational::from(start),
        end: Rational::from(end),
        from: EventValue::Number(from),
        to: EventValue::Number(to),
        easing: Easing {
            curve,
            range: None,
            bezier: None,
            expression: None,
        },
        extensions: Extensions::new(),
    }
}

fn layer(speed: Vec<Event>) -> EventLayer {
    EventLayer {
        speed,
        ..EventLayer::default()
    }
}

fn tempo(bpm: i32) -> TempoMap {
    TempoMap::constant(Rational::from(bpm)).expect("a valid tempo")
}

fn close(actual: f64, expected: f64) {
    assert!((actual - expected).abs() < 1e-6, "{actual} is not {expected}");
}

#[test]
fn a_line_without_speed_events_does_not_scroll() {
    let tempo = tempo(120);
    let layers = [EventLayer::default()];
    let scroll = Scroll::new(&layers, &tempo);
    close(scroll.distance(Rational::from(8)), 0.0);
    assert_eq!(scroll.beat_at(10.0, Rational::ZERO), None);
}

#[test]
fn a_constant_speed_scrolls_evenly_and_back_before_beat_zero() {
    let tempo = tempo(60);
    let layers = [layer(vec![event(0, 0, 2.0, 2.0, EasingCurve::Linear)])];
    let scroll = Scroll::new(&layers, &tempo);
    // At 60 BPM a beat is a second.
    close(scroll.distance(Rational::from(3)), 6.0 * SPEED_UNIT);
    close(scroll.distance(Rational::from(-1)), -2.0 * SPEED_UNIT);
}

#[test]
fn a_linear_ramp_scrolls_its_average_speed() {
    let tempo = tempo(60);
    let layers = [layer(vec![event(0, 4, 0.0, 4.0, EasingCurve::Linear)])];
    let scroll = Scroll::new(&layers, &tempo);
    close(scroll.distance(Rational::from(4)), 8.0 * SPEED_UNIT);
    // After the ramp the speed stays at 4.
    close(scroll.distance(Rational::from(5)), 12.0 * SPEED_UNIT);
}

#[test]
fn layers_add_up() {
    let tempo = tempo(60);
    let layers = [
        layer(vec![event(0, 0, 1.0, 1.0, EasingCurve::Linear)]),
        layer(vec![event(0, 0, 3.0, 3.0, EasingCurve::Linear)]),
    ];
    let scroll = Scroll::new(&layers, &tempo);
    close(scroll.speed(2.0), 4.0);
    close(scroll.distance(Rational::from(2)), 8.0 * SPEED_UNIT);
}

#[test]
fn a_faster_tempo_shortens_the_distance_per_beat() {
    let changes = vec![
        TempoChange {
            beat: Rational::ZERO,
            bpm: Rational::from(60),
        },
        TempoChange {
            beat: Rational::from(2),
            bpm: Rational::from(120),
        },
    ];
    let tempo = TempoMap::new(changes).expect("a valid tempo");
    let layers = [layer(vec![event(0, 0, 1.0, 1.0, EasingCurve::Linear)])];
    let scroll = Scroll::new(&layers, &tempo);
    // Two one-second beats, then two half-second beats.
    close(scroll.distance(Rational::from(4)), 3.0 * SPEED_UNIT);
}

#[test]
fn an_eased_event_matches_a_fine_sum() {
    let tempo = tempo(60);
    let layers = [layer(vec![event(0, 2, 1.0, 5.0, EasingCurve::SineInOut)])];
    let scroll = Scroll::new(&layers, &tempo);
    let steps = 200_000;
    let width = 2.0 / f64::from(steps);
    let sum: f64 = (0..steps)
        .map(|step| scroll.speed((f64::from(step) + 0.5) * width) * width)
        .sum();
    close(scroll.distance(Rational::from(2)), sum * SPEED_UNIT);
}

#[test]
fn the_beat_at_a_distance_inverts_it() {
    let tempo = tempo(90);
    let layers = [layer(vec![
        event(0, 4, 1.0, 3.0, EasingCurve::QuadOut),
        event(6, 8, 3.0, -1.0, EasingCurve::Linear),
    ])];
    let scroll = Scroll::new(&layers, &tempo);
    for quarter in 0..40 {
        let beat = Rational::new(quarter, 4).expect("a valid beat");
        let distance = scroll.distance(beat);
        let found = scroll.beat_at(distance, Rational::ZERO).expect("the line gets there");
        close(scroll.distance_f64(found), distance);
    }
}

#[test]
fn a_negative_speed_comes_back_to_a_passed_distance() {
    let tempo = tempo(60);
    let layers = [layer(vec![
        event(0, 0, 1.0, 1.0, EasingCurve::Linear),
        event(2, 2, -1.0, -1.0, EasingCurve::Linear),
    ])];
    let scroll = Scroll::new(&layers, &tempo);
    // Forward to 2 units by beat 2, then back.
    let found = scroll.beat_at(SPEED_UNIT, Rational::from(2)).expect("it comes back");
    close(found, 3.0);
    assert_eq!(scroll.beat_at(3.0 * SPEED_UNIT, Rational::from(2)), None);
}

#[test]
fn a_bend_near_a_piece_end_is_integrated_exactly() {
    // Cubic in-out bends at its middle; a quadrature that misses the bend is off by its share past the last node.
    let tempo = tempo(120);
    let layers = [layer(vec![event(0, 1, 4.0, 0.0, EasingCurve::CubicInOut)])];
    let scroll = Scroll::new(&layers, &tempo);
    // At 120 BPM: speed 4 falling to 0 over half a second, minus the cubic tail 4 (1 - 0.95)^4 after beat 0.95.
    let expected = 2.0 * 0.5 * (0.5 - 0.05_f64.powi(4)) * 2.0 * SPEED_UNIT;
    close(scroll.distance_f64(0.95), expected);
    let found = scroll
        .beat_at(scroll.distance(Rational::from(4)), Rational::ZERO)
        .expect("it gets there");
    assert!(found <= 1.0 + 1e-9 && found > 0.9, "{found}");
}

#[test]
fn a_distance_reached_only_where_the_line_turns_back_is_found() {
    // Elastic in dips below zero before it rises, so the distance falls, turns back at a beat inside a scan step
    // and only touches the distance it had there.
    let tempo = tempo(120);
    let mut elastic = event(0, 3, 0.0, 1.0, EasingCurve::ElasticIn);
    elastic.start = Rational::new(1, 4).expect("a valid beat");
    elastic.end = Rational::new(13, 4).expect("a valid beat");
    let layers = [layer(vec![elastic])];
    let scroll = Scroll::new(&layers, &tempo);
    let distance = scroll.distance(Rational::from(3));
    let found = scroll.beat_at(distance, Rational::ZERO).expect("the line gets there");
    close(scroll.distance_f64(found), distance);
}
