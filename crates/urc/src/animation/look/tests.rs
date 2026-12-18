use urg_core::Rational;

use super::*;
use crate::extension::Extensions;
use crate::line::{Easing, EasingCurve, EventLayer};

fn event(start: i64, end: i64, from: EventValue, to: EventValue) -> Event {
    Event {
        start: Rational::from(start),
        end: Rational::from(end),
        from,
        to,
        easing: Easing {
            curve: EasingCurve::Linear,
            range: None,
            bezier: None,
            expression: None,
        },
        extensions: Extensions::new(),
    }
}

fn number(start: i64, end: i64, from: f64, to: f64) -> Event {
    event(start, end, EventValue::Number(from), EventValue::Number(to))
}

fn text(start: i64, end: i64, from: &str, to: &str) -> Event {
    event(
        start,
        end,
        EventValue::Text(from.to_owned()),
        EventValue::Text(to.to_owned()),
    )
}

fn plain() -> JudgeLine {
    serde_json::from_value(serde_json::json!({ "id": 1 })).expect("a line")
}

#[test]
fn a_line_without_events_has_the_plain_look() {
    let look = look(&plain(), Rational::ONE);
    assert_eq!(
        look,
        LineLook {
            alpha: 0.0,
            scale_x: 1.0,
            scale_y: 1.0,
            color: None,
            text: None,
            incline: 0.0,
        }
    );
    assert_eq!(look.opacity(), 0.0);
}

#[test]
fn every_part_of_the_look_follows_its_events() {
    let mut line = plain();
    line.layers = vec![
        EventLayer {
            alpha: vec![number(0, 4, 0.0, 200.0)],
            ..Default::default()
        },
        EventLayer {
            alpha: vec![number(0, 1, 100.0, 100.0)],
            ..Default::default()
        },
    ];
    line.extended.scale_x = vec![number(0, 2, 1.0, 3.0)];
    line.extended.scale_y = vec![number(2, 3, 0.5, 0.5)];
    line.extended.color = vec![
        event(0, 2, EventValue::Color([0, 0, 0]), EventValue::Color([255, 100, 0])),
        // Not a color: left out.
        number(0, 1, 1.0, 1.0),
    ];
    line.extended.text = vec![text(3, 3, "go", "go!"), text(0, 2, "3", "2")];
    line.extended.incline = vec![number(0, 4, 0.0, 40.0)];
    let look = look(&line, Rational::ONE);
    assert_eq!(look.alpha, 150.0);
    assert_eq!(look.scale_x, 2.0);
    // Before its only event, the event's start value.
    assert_eq!(look.scale_y, 0.5);
    assert_eq!(look.color, Some([128, 50, 0]));
    assert_eq!(look.text.as_deref(), Some("3"));
    assert_eq!(look.incline, 10.0);
    // Before a first event that starts later, the defaults.
    let mut late = plain();
    late.extended.color = vec![event(2, 3, EventValue::Color([1, 2, 3]), EventValue::Color([1, 2, 3]))];
    late.extended.text = vec![text(2, 3, "a", "b")];
    late.extended.incline = vec![number(2, 3, 30.0, 30.0)];
    late.extended.scale_x = vec![number(2, 3, 4.0, 4.0)];
    let early = super::look(&late, Rational::ONE);
    assert_eq!(early.color, Some([255, 255, 255]));
    assert_eq!(early.text.as_deref(), Some(""));
    assert_eq!((early.incline, early.scale_x), (0.0, 4.0));
    let later = super::look(&line, Rational::from(3));
    assert_eq!(later.text.as_deref(), Some("go!"));
    assert_eq!(later.color, Some([255, 100, 0]));
    assert_eq!(super::look(&line, Rational::from(2)).text.as_deref(), Some("2"));
}

#[test]
fn opacity_is_kept_as_summed_and_clamped_when_drawn() {
    let mut line = plain();
    line.layers = vec![EventLayer {
        alpha: vec![number(0, 1, -50.0, -50.0)],
        ..Default::default()
    }];
    let look = look(&line, Rational::ZERO);
    assert_eq!(look.alpha, -50.0);
    assert_eq!(look.opacity(), 0.0);
}
