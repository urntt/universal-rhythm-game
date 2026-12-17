use super::*;
use crate::animation::{Track, number_at};
use crate::expression::Expression;

fn beat(value: i64) -> Rational {
    Rational::from(value)
}

fn event(start: i64, end: i64, from: f64, to: f64, expression: Option<&str>) -> Event {
    Event {
        start: beat(start),
        end: beat(end),
        from: EventValue::Number(from),
        to: EventValue::Number(to),
        easing: Easing {
            expression: expression.map(Expression::parse),
            ..Easing::LINEAR
        },
        extensions: Default::default(),
    }
}

/// The values of `before` and `after` agree at many beats, and just before them. Exactly at an event's end, an
/// instant before reads the event's `to` even when its easing ends elsewhere, which steps can't copy, so that one
/// reading is left out.
fn same_values(before: &[Event], after: &[Event], until: i64) {
    let (old, new) = (Track::new(before), Track::new(after));
    for step in -8..=until * 8 {
        let at = Rational::new(i128::from(step), 8).unwrap();
        let at_an_end = before.iter().any(|event| event.end == at);
        for is_before in [false, true].into_iter().filter(|is_before| !(*is_before && at_an_end)) {
            let (a, b) = (old.value(at, is_before).unwrap(), new.value(at, is_before).unwrap());
            assert!((a - b).abs() < 1e-9, "at {at} (before: {is_before}): {a} became {b}");
        }
    }
}

#[test]
fn steps_follow_the_expression_on_their_grid() {
    let original = vec![event(0, 2, 0.0, 10.0, Some("p * p"))];
    let mut events = original.clone();
    assert_eq!(bake_track(&mut events, 8), 1);
    assert_eq!(events.len(), 16);
    assert!(events.iter().all(|event| event.easing == Easing::LINEAR));
    same_values(&original, &events, 3);
}

#[test]
fn a_later_event_still_takes_over() {
    let original = vec![
        event(0, 4, 0.0, 10.0, Some("sin(p * tau)")),
        event(2, 3, 5.0, 6.0, None),
    ];
    let mut events = original.clone();
    bake_track(&mut events, 8);
    // Steps after beat 2 are left out, so the later event decides from there.
    assert!(events.iter().all(|event| event.start <= beat(2)));
    same_values(&original, &events, 5);
}

#[test]
fn values_before_and_after_stay_the_same() {
    // The expression starts at 1 and ends at 0, away from `from` and `to`.
    let original = vec![event(1, 2, 0.0, 10.0, Some("1 - p"))];
    let mut events = original.clone();
    bake_track(&mut events, 8);
    assert_eq!(events.first().unwrap().end, beat(1), "a hold keeps the value before");
    assert_eq!(events.last().unwrap().start, beat(2), "a hold keeps the value after");
    same_values(&original, &events, 3);
}

#[test]
fn an_overruled_event_keeps_only_its_start_value() {
    let original = vec![event(0, 2, 3.0, 10.0, Some("p")), event(0, 1, 5.0, 6.0, None)];
    let mut events = original.clone();
    bake_track(&mut events, 8);
    assert_eq!(events.len(), 2);
    same_values(&original, &events, 3);
}

#[test]
fn an_event_that_ends_where_the_next_starts_needs_no_hold() {
    let original = vec![event(0, 1, 0.0, 10.0, Some("1 - p")), event(1, 2, 3.0, 4.0, None)];
    let mut events = original.clone();
    bake_track(&mut events, 8);
    // Eight steps, a hold for the value before, and the later event.
    assert_eq!(events.len(), 10);
    same_values(&original, &events, 3);
}

#[test]
fn a_moment_long_event_just_loses_its_expression() {
    let mut events = vec![event(1, 1, 0.0, 10.0, Some("p"))];
    assert_eq!(bake_track(&mut events, 8), 1);
    assert_eq!(events, vec![event(1, 1, 0.0, 10.0, None)]);
}

#[test]
fn colors_are_baked_and_text_drops_its_expression() {
    let color = Event {
        from: EventValue::Color([0, 0, 0]),
        to: EventValue::Color([200, 100, 0]),
        ..event(0, 1, 0.0, 0.0, Some("p"))
    };
    let mut events = vec![color];
    bake_track(&mut events, 8);
    assert_eq!(events.len(), 8);
    assert_eq!(events[4].from, EventValue::Color([100, 50, 0]));
    let text = Event {
        from: EventValue::Text("a".into()),
        to: EventValue::Text("b".into()),
        ..event(0, 1, 0.0, 0.0, Some("p"))
    };
    let mut events = vec![text.clone()];
    assert_eq!(bake_track(&mut events, 2), 1);
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].easing.expression, None);
    assert_eq!(events[0].from, text.from);
}

#[test]
fn long_events_have_at_most_the_step_limit() {
    let mut events = vec![event(0, 100_000, 0.0, 1.0, Some("p"))];
    bake_track(&mut events, BAKE_STEPS_PER_BEAT);
    assert_eq!(events.len(), MAX_STEPS as usize);
    assert_eq!(number_at(&events, beat(50_000)), Some(0.5));
}

#[test]
fn charts_without_expressions_are_borrowed() {
    let chart = Chart::new("main", beat(120));
    assert!(matches!(bake_expressions(&chart, 4), (Cow::Borrowed(_), 0)));
}
