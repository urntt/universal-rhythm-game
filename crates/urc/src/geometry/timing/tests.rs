use super::*;
use crate::ring::SlideShape;
use proptest::prelude::*;
use urg_core::{Span, TempoChange};

fn key(n: u8) -> Key {
    Key::new(n).unwrap()
}

fn beats(n: i64) -> Span {
    Span::Beats(Rational::from_integer(n))
}

fn track(a: i64, b: i64) -> SlideTrack {
    SlideTrack {
        segments: [5, 1]
            .map(|n| SlideSegment {
                shape: SlideShape::Straight,
                end: key(n),
                via: None,
            })
            .into(),
        wait: beats(1),
        duration: SlideDuration::PerSegment(vec![beats(a), beats(b)]),
        modifiers: Default::default(),
    }
}

fn prepare(track: &SlideTrack) -> SlideTiming {
    let tempo = TempoMap::constant(Rational::from_integer(120)).unwrap();
    SlideTiming::new(key(1), &track.segments, track, Rational::ZERO, &tempo).unwrap()
}

#[test]
fn a_tempo_change_inside_the_first_leg_changes_the_relative_times() {
    let tempo = TempoMap::new(vec![
        TempoChange {
            beat: Rational::ZERO,
            bpm: Rational::from_integer(120),
        },
        TempoChange {
            beat: Rational::from_integer(2),
            bpm: Rational::from_integer(60),
        },
    ])
    .unwrap();
    let track = track(2, 1);
    let schedule = SlideTiming::new(key(1), &track.segments, &track, Rational::ZERO, &tempo).unwrap();
    // After waiting one beat, the first leg takes 1.5 seconds, the second takes one.
    assert_eq!(schedule.time_at(0.5), 0.6);
    assert_eq!(schedule.distance_at(0.6), 0.5);
    assert_eq!(schedule.distance_at(-1.0), 0.0);
    assert_eq!(schedule.time_at(2.0), 1.0);
}

#[test]
fn one_total_or_a_mismatched_count_keeps_the_whole_path() {
    let tempo = TempoMap::constant(Rational::from_integer(120)).unwrap();
    for duration in [
        SlideDuration::Total(beats(3)),
        SlideDuration::PerSegment(vec![beats(3)]),
    ] {
        let mut track = track(1, 2);
        track.duration = duration;
        assert_eq!(prepare(&track), SlideTiming::default());
        let parts = slide_sections(key(1), &track.segments, &track, Rational::ZERO, &tempo).unwrap();
        assert_eq!(parts.len(), 1);
        assert_eq!(parts[0].end, Rational::from_integer(4));
        assert_eq!(parts[0].path, slide_path(key(1), &track.segments));
    }
}

#[test]
fn instant_and_stationary_sections_do_not_divide_by_zero() {
    let instant = prepare(&track(0, 2));
    assert_eq!(instant.distance_at(0.0), 0.5);
    assert_eq!(instant.time_at(0.25), 0.0);
    assert_eq!(prepare(&track(0, 0)), SlideTiming::default());
    let mut still = track(1, 3);
    still.segments[0].end = key(1);
    still.segments[1].end = key(5);
    assert_eq!(prepare(&still).time_at(0.0), 0.25);
    assert_eq!(prepare(&still).distance_at(0.125), 0.0);
    still.segments[1].end = key(1);
    assert_eq!(prepare(&still), SlideTiming::default());
}

proptest! {
    #[test]
    fn timing_and_distance_are_mutual_inverses(a in 1_i64..1000, b in 1_i64..1000, x in 0.0..=1.0_f64) {
        let timing = prepare(&track(a, b));
        prop_assert!((timing.distance_at(timing.time_at(x)) - x).abs() < 1e-12);
        prop_assert!((timing.time_at(timing.distance_at(x)) - x).abs() < 1e-12);
    }
}
