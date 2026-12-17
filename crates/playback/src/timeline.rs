//! Song seconds, beats, measures and frames.

use urg_core::{Rational, TempoMap};

/// A unit to step the position by.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unit {
    /// Whole seconds from the current position.
    Seconds,
    /// To the next or previous beat line.
    Beats,
    /// To the next or previous measure line.
    Measures,
    /// To the next or previous frame, at the given number of frames per second.
    Frames {
        /// Frames per second, such as 60.
        per_second: u32,
    },
}

/// Where a song position falls in beats and measures.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Location {
    /// The song position in seconds.
    pub seconds: f64,
    /// The beat, counted from beat 0 of the chart.
    pub beat: f64,
    /// The measure, counted from 0 at beat 0. Measures before beat 0 are negative.
    pub measure: i64,
    /// How far into its measure the position is, in beats.
    pub beat_in_measure: f64,
}

/// One tempo of the map, with its start already worked out as a float.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Segment {
    beat: f64,
    seconds: f64,
    seconds_per_beat: f64,
}

/// Converts between song seconds, beats and measures for one chart, and steps a position by a [`Unit`].
///
/// Beat and measure lines are worked out exactly from the tempo map and only then turned into floats, so stepping
/// to a line always lands on the same position however the playhead got near it.
///
/// URC 0.1 does not record a time signature yet, so a measure is four beats unless
/// [`Timeline::with_beats_per_measure`] says otherwise.
#[derive(Debug, Clone, PartialEq)]
pub struct Timeline {
    tempo: TempoMap,
    offset: Rational,
    beats_per_measure: Rational,
    segments: Vec<Segment>,
}

/// How far apart two positions may be and still count as the same line, in seconds. It is well below a frame and
/// well above the rounding of a song-length time.
const SAME_LINE: f64 = 1e-9;

/// The beats in a measure when the chart does not say.
const DEFAULT_BEATS_PER_MEASURE: i64 = 4;

impl Timeline {
    /// A timeline for a chart with this tempo map and offset: the song time, in seconds, of beat 0.
    pub fn new(tempo: TempoMap, offset: Rational) -> Self {
        let mut segments = Vec::with_capacity(tempo.changes().len());
        for change in tempo.changes() {
            let Ok(seconds) = tempo.seconds_at(change.beat) else {
                break;
            };
            segments.push(Segment {
                beat: change.beat.to_f64(),
                seconds: seconds.to_f64(),
                seconds_per_beat: 60.0 / change.bpm.to_f64(),
            });
        }
        Self {
            tempo,
            offset,
            beats_per_measure: Rational::from_integer(DEFAULT_BEATS_PER_MEASURE),
            segments,
        }
    }

    /// The same timeline with `beats` beats in a measure. A count that is not positive is ignored.
    #[must_use]
    pub fn with_beats_per_measure(mut self, beats: Rational) -> Self {
        if beats.is_positive() {
            self.beats_per_measure = beats;
        }
        self
    }

    /// The beats in a measure.
    pub const fn beats_per_measure(&self) -> Rational {
        self.beats_per_measure
    }

    /// The song time, in seconds, of `beat`. Beats too far out to hold exactly are worked out in floats.
    pub fn seconds_at(&self, beat: Rational) -> f64 {
        self.tempo
            .seconds_at(beat)
            .and_then(|seconds| Ok(seconds.checked_add(self.offset)?))
            .map_or_else(|_| self.seconds_at_f64(beat.to_f64()), Rational::to_f64)
    }

    /// The song time, in seconds, of a beat given as a float.
    pub fn seconds_at_f64(&self, beat: f64) -> f64 {
        let index = self
            .segments
            .partition_point(|segment| segment.beat <= beat)
            .saturating_sub(1);
        let segment = self.segments[index];
        self.offset.to_f64() + segment.seconds + (beat - segment.beat) * segment.seconds_per_beat
    }

    /// The beat at a song time in seconds.
    pub fn beat_at(&self, seconds: f64) -> f64 {
        let since_zero = seconds - self.offset.to_f64();
        let index = self
            .segments
            .partition_point(|segment| segment.seconds <= since_zero)
            .saturating_sub(1);
        let segment = self.segments[index];
        segment.beat + (since_zero - segment.seconds) / segment.seconds_per_beat
    }

    /// Where a song time falls in beats and measures.
    pub fn locate(&self, seconds: f64) -> Location {
        let beat = self.beat_at(seconds);
        let per_measure = self.beats_per_measure.to_f64();
        let measure = (beat / per_measure).floor();
        Location {
            seconds,
            beat,
            measure: float_to_index(measure),
            beat_in_measure: beat - measure * per_measure,
        }
    }

    /// The song time of measure line `index`.
    pub fn measure_seconds(&self, index: i64) -> f64 {
        Rational::from_integer(index)
            .checked_mul(self.beats_per_measure)
            .map_or_else(
                |_| self.seconds_at_f64(index as f64 * self.beats_per_measure.to_f64()),
                |beat| self.seconds_at(beat),
            )
    }

    /// Steps `position` by `count` units: forward when `count` is positive and back when it is negative.
    ///
    /// Seconds move by whole seconds. Beats, measures and frames move to the next or previous line, so one step
    /// forward from just before a beat line lands on that line, and a step from exactly on a line goes to the next.
    pub fn step(&self, position: f64, unit: Unit, count: i32) -> f64 {
        match unit {
            Unit::Seconds => position + f64::from(count),
            Unit::Beats => step_grid(position, count, self.beat_at(position).floor(), |index| {
                self.seconds_at(Rational::from_integer(index))
            }),
            Unit::Measures => {
                let estimate = (self.beat_at(position) / self.beats_per_measure.to_f64()).floor();
                step_grid(position, count, estimate, |index| self.measure_seconds(index))
            }
            Unit::Frames { per_second } if per_second > 0 => {
                let rate = f64::from(per_second);
                step_grid(position, count, (position * rate).floor(), |index| index as f64 / rate)
            }
            Unit::Frames { .. } => position,
        }
    }
}

/// Moves `count` lines from `position` on a grid of increasing times, starting the search at the line `estimate`.
fn step_grid(position: f64, count: i32, estimate: f64, line: impl Fn(i64) -> f64) -> f64 {
    if count == 0 || !position.is_finite() {
        return position;
    }
    let mut index = float_to_index(estimate);
    // The estimate comes from floats and may be a line off either way; settle on the last line at or before the
    // position.
    while line(index) > position + SAME_LINE {
        index -= 1;
    }
    while line(index + 1) <= position + SAME_LINE {
        index += 1;
    }
    // Back from between two lines, the first step is to the line just passed.
    let between = line(index) < position - SAME_LINE;
    let target = index + i64::from(count) + i64::from(count < 0 && between);
    line(target)
}

/// Converts a whole float to a line index, saturating far outside the range.
fn float_to_index(value: f64) -> i64 {
    if value.is_nan() { 0 } else { value as i64 }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;
    use urg_core::TempoChange;

    fn r(value: i64) -> Rational {
        Rational::from_integer(value)
    }

    /// 120 BPM for 8 beats, then 180 BPM, with beat 0 at 1.5 s.
    fn timeline() -> Timeline {
        let tempo = TempoMap::new(vec![
            TempoChange {
                beat: r(0),
                bpm: r(120),
            },
            TempoChange {
                beat: r(8),
                bpm: r(180),
            },
        ])
        .unwrap();
        Timeline::new(tempo, Rational::new(3, 2).unwrap())
    }

    #[test]
    fn seconds_and_beats_convert_both_ways_across_tempo_changes() {
        let timeline = timeline();
        assert_eq!(timeline.seconds_at(r(0)), 1.5);
        assert_eq!(timeline.seconds_at(r(8)), 5.5);
        assert_eq!(timeline.seconds_at(r(11)), 6.5);
        assert_eq!(timeline.seconds_at(r(-2)), 0.5);
        assert_eq!(timeline.beat_at(6.5), 11.0);
        assert_eq!(timeline.beat_at(0.5), -2.0);
        assert_eq!(timeline.seconds_at_f64(9.5), 6.0);
        let location = timeline.locate(6.5);
        assert_eq!((location.measure, location.beat_in_measure), (2, 3.0));
        assert_eq!(timeline.locate(0.5).measure, -1);
        assert_eq!(timeline.measure_seconds(3), timeline.seconds_at(r(12)));
    }

    #[test]
    fn steps_land_on_the_next_or_previous_line() {
        let timeline = timeline();
        assert_eq!(timeline.step(2.0, Unit::Seconds, -3), -1.0);
        assert_eq!(timeline.step(1.6, Unit::Beats, 1), 2.0);
        assert_eq!(timeline.step(2.0, Unit::Beats, 1), 2.5);
        assert_eq!(timeline.step(2.0, Unit::Beats, -1), 1.5);
        assert_eq!(timeline.step(2.1, Unit::Beats, -1), 2.0);
        assert_eq!(timeline.step(5.5, Unit::Beats, 2), 5.5 + 2.0 / 3.0);
        assert_eq!(timeline.step(1.5, Unit::Measures, 1), 3.5);
        assert_eq!(timeline.step(3.6, Unit::Measures, -1), 3.5);
        assert_eq!(timeline.step(3.6, Unit::Measures, -2), 1.5);
        assert_eq!(timeline.step(1.0, Unit::Frames { per_second: 60 }, 1), 61.0 / 60.0);
        assert_eq!(timeline.step(1.0, Unit::Frames { per_second: 0 }, 1), 1.0);
        assert_eq!(timeline.step(1.0, Unit::Beats, 0), 1.0);
        assert!(timeline.step(f64::NAN, Unit::Beats, 1).is_nan());
        let waltz = timeline.with_beats_per_measure(r(3));
        assert_eq!(waltz.beats_per_measure(), r(3));
        assert_eq!(waltz.step(1.5, Unit::Measures, 1), 3.0);
        assert_eq!(waltz.clone().with_beats_per_measure(r(0)).beats_per_measure(), r(3));
    }

    #[test]
    fn far_beats_fall_back_to_floats() {
        let timeline = timeline();
        let far = Rational::new(i128::MAX, 1).unwrap();
        assert!(timeline.seconds_at(far).is_finite());
        assert!(timeline.measure_seconds(i64::MAX).is_finite());
    }

    proptest! {
        /// One step forward and one back come back to the line, and every step moves the right way.
        #[test]
        fn steps_go_forward_and_back_to_the_same_line(position in -10.0f64..60.0, per_second in 1u32..240) {
            let timeline = timeline();
            for unit in [Unit::Beats, Unit::Measures, Unit::Frames { per_second }] {
                let next = timeline.step(position, unit, 1);
                prop_assert!(next > position, "{unit:?} from {position} went to {next}");
                let back = timeline.step(next, unit, -1);
                prop_assert!(back < next && back <= position + SAME_LINE);
                prop_assert_eq!(timeline.step(back, unit, 1), next);
                prop_assert_eq!(timeline.step(position, unit, 2), timeline.step(next, unit, 1));
            }
            let beat = timeline.beat_at(position);
            prop_assert!((timeline.seconds_at_f64(beat) - position).abs() < 1e-9);
        }
    }
}
