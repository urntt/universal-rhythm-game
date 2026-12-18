//! Property tests for the judgment line editing tools: making a keyframe changes no value at any moment, whatever
//! curves the events use (D247), and the beat found for a scrolled distance has that distance (D245).

use proptest::prelude::*;
use urg_core::{Rational, TempoChange, TempoMap};
use urg_editor::keyframes::{KeyframeError, split};
use urg_urc::Extensions;
use urg_urc::animation::Track;
use urg_urc::line::{Easing, EasingCurve, Event, EventLayer, EventValue};
use urg_urc::scroll::Scroll;

use EasingCurve::*;

const CURVES: [EasingCurve; 31] = [
    Linear,
    SineIn,
    SineOut,
    SineInOut,
    QuadIn,
    QuadOut,
    QuadInOut,
    CubicIn,
    CubicOut,
    CubicInOut,
    QuartIn,
    QuartOut,
    QuartInOut,
    QuintIn,
    QuintOut,
    QuintInOut,
    ExpoIn,
    ExpoOut,
    ExpoInOut,
    CircIn,
    CircOut,
    CircInOut,
    BackIn,
    BackOut,
    BackInOut,
    ElasticIn,
    ElasticOut,
    ElasticInOut,
    BounceIn,
    BounceOut,
    BounceInOut,
];

fn quarters(value: i128) -> Rational {
    Rational::new(value, 4).expect("a beat")
}

/// Events that follow one another, each after a gap of 0 to 3 quarters and 1 to 12 quarters long.
fn track_strategy(values: std::ops::Range<i32>) -> impl Strategy<Value = Vec<Event>> {
    proptest::collection::vec((0..4i128, 1..13i128, values.clone(), values, 0..CURVES.len()), 1..6).prop_map(|pieces| {
        let mut at = 0;
        pieces
            .into_iter()
            .map(|(gap, length, from, to, curve)| {
                let start = at + gap;
                at = start + length;
                Event {
                    start: quarters(start),
                    end: quarters(at),
                    from: EventValue::Number(f64::from(from)),
                    to: EventValue::Number(f64::from(to)),
                    easing: Easing {
                        curve: CURVES[curve],
                        ..Easing::LINEAR
                    },
                    extensions: Extensions::new(),
                }
            })
            .collect()
    })
}

/// The values at every sixteenth of a beat up to beat 20.
fn samples(events: &[Event]) -> Vec<f64> {
    let track = Track::new(events);
    (0..=320)
        .map(|sixteenth| {
            track
                .value(Rational::new(sixteenth, 16).expect("a beat"), false)
                .expect("a value")
        })
        .collect()
}

proptest! {
    #[test]
    fn a_new_keyframe_changes_no_value(
        events in track_strategy(-50..50),
        cuts in proptest::collection::vec(0..80i128, 1..4),
    ) {
        let mut edited = events.clone();
        let before = samples(&events);
        for cut in cuts {
            match split(&mut edited, quarters(cut)) {
                // A bounce that touches down exactly at the cut cannot be held by an easing range.
                Err(KeyframeError::LevelPiece(_)) => {}
                other => {
                    other.expect("the events split");
                }
            }
        }
        for (index, (after, before)) in samples(&edited).iter().zip(&before).enumerate() {
            prop_assert!((after - before).abs() < 1e-6, "at sixteenth {index}: {after} is not {before}");
        }
    }

    #[test]
    fn the_beat_for_a_distance_scrolls_that_far(
        speed in track_strategy(0..20),
        faster in prop::option::of((1..60i128, 30..300i64)),
        beat in 0..80i128,
    ) {
        let mut changes = vec![TempoChange { beat: Rational::ZERO, bpm: Rational::from(120) }];
        if let Some((at, bpm)) = faster {
            changes.push(TempoChange { beat: quarters(at), bpm: Rational::from_integer(bpm) });
        }
        let tempo = TempoMap::new(changes).expect("a tempo");
        let layers = [EventLayer { speed, ..EventLayer::default() }];
        let scroll = Scroll::new(&layers, &tempo);
        let distance = scroll.distance(quarters(beat));
        if let Some(found) = scroll.beat_at(distance, Rational::ZERO) {
            let back = scroll.distance(Rational::from_f64_decimal(found).expect("a beat"));
            prop_assert!((back - distance).abs() < 1e-3, "{back} is not {distance}");
            prop_assert!(found <= quarters(beat).to_f64() + 1e-6, "{found} comes after beat {beat}/4");
        } else {
            prop_assert!(distance.abs() < 1e-9, "only a line that never moves misses {distance}");
        }
    }
}
