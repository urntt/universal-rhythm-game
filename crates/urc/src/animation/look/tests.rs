use std::borrow::Cow;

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
    assert_eq!(look.opacity().to_bits(), 0.0_f64.to_bits());
    assert_eq!(look.alpha.to_bits(), 0.0_f64.to_bits());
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

#[test]
fn text_tweens_as_phira_shows_it() {
    assert_eq!(tween_text("Hello", "", 0.4), "Hel");
    assert_eq!(tween_text("%P%Hi", "", 0.0), "Hi");
    assert_eq!(tween_text("Hello world", "Hello", 0.5), "Hello wo");
    assert_eq!(tween_text("", "", 0.5), "");
    assert_eq!(tween_text("%P%left", "right", 0.5), "left");
    // Characters, not bytes, and never past the whole text.
    assert_eq!(tween_text("", "判定线", 0.34), "判");
    assert_eq!(tween_text("", "判定线", 2.0), "判定线");
    assert_eq!(tween_text("", "判定线", -1.0), "");
    // Numbers go on counting past the ends of the progress only inside it; at or past an end they are the end.
    assert_eq!(tween_text("%P%10", "%P%x", 0.5), "5");
    assert_eq!(tween_text("%P%1", "%P%3", 1.0), "3");
    assert_eq!(tween_text("%P%1", "%P%3", -0.5), "1");
}

#[test]
fn text_events_type_out_and_hold_between_events() {
    let track_events = [text(0, 4, "", "Ready"), text(6, 8, "%P%3", "%P%1")];
    let track = TextTrack::new(&track_events);
    let at = |beat: Rational| track.value(beat).map(Cow::into_owned);
    assert_eq!(at(Rational::ZERO).as_deref(), Some(""));
    assert_eq!(at(Rational::from(2)).as_deref(), Some("Rea"));
    assert_eq!(at(Rational::from(5)).as_deref(), Some("Ready"));
    assert_eq!(at(Rational::from(7)).as_deref(), Some("2"));
    // After the last event its end holds as written, as Phira's last keyframe does.
    assert_eq!(at(Rational::from(9)).as_deref(), Some("%P%1"));

    // Between events the end of the first holds without its markers.
    let counted = [text(0, 1, "%P%0", "%P%5"), text(4, 5, "%P%5", "%P%9")];
    assert_eq!(TextTrack::new(&counted).value(Rational::from(2)).as_deref(), Some("5"));
}

#[test]
fn textures_are_drawn_a_canvas_unit_per_pixel_times_the_scale() {
    let mut line = plain();
    assert_eq!(look(&line, Rational::ZERO).texture_size(200.0, 40.0), (200.0, 40.0));
    line.extended.scale_x = vec![number(0, 2, 1.0, 3.0)];
    line.extended.scale_y = vec![number(0, 2, -0.5, -0.5)];
    assert_eq!(look(&line, Rational::ONE).texture_size(200.0, 40.0), (400.0, -20.0));
}
