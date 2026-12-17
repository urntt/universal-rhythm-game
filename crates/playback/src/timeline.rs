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

/// How loud a metronome click is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Accent {
    /// The first beat of a measure.
    Measure,
    /// Any other whole beat.
    Beat,
    /// A click between two beats.
    Subdivision,
}

/// A metronome click.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Click {
    /// The song time, in seconds.
    pub at: f64,
    /// The beat, counted from beat 0 of the chart.
    pub beat: Rational,
    /// How loud it is.
    pub accent: Accent,
}

/// A tempo change as the progress bar marks it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TempoMark {
    /// The song time, in seconds.
    pub at: f64,
    /// The beat the change is on.
    pub beat: Rational,
    /// The beats per minute from here on.
    pub bpm: Rational,
}

/// The most clicks one call gives, so that a long span with many clicks to a beat stays bounded.
pub const MAX_CLICKS: usize = 100_000;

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

    /// The measure lines around a stretch from `from` to `to`, in song seconds, with `before` more measures in
    /// front and `after` more behind: the last measure line at or before `from`, and the first at or after `to`,
    /// at least one measure later. A practice loop over a stretch of mistakes then starts and ends on the beat, with time to come in. Ends given
    /// the wrong way round are taken in order; ends that are not finite come back as they were.
    pub fn measures_around(&self, from: f64, to: f64, before: u32, after: u32) -> (f64, f64) {
        if !from.is_finite() || !to.is_finite() {
            return (from, to);
        }
        let (from, to) = if from <= to { (from, to) } else { (to, from) };
        let mut first = self.locate(from).measure;
        // The float location may be a line off either way.
        while self.measure_seconds(first) > from + SAME_LINE {
            first -= 1;
        }
        while self.measure_seconds(first + 1) <= from + SAME_LINE {
            first += 1;
        }
        let mut last = self.locate(to).measure;
        while self.measure_seconds(last) < to - SAME_LINE {
            last += 1;
        }
        while self.measure_seconds(last - 1) >= to - SAME_LINE {
            last -= 1;
        }
        // A stretch on a single line still gets the measure after it.
        last = last.max(first + 1);
        (
            self.measure_seconds(first.saturating_sub(i64::from(before))),
            self.measure_seconds(last.saturating_add(i64::from(after))),
        )
    }

    /// The metronome clicks from `from` up to but not including `to`, in song seconds, with `per_beat` clicks to a
    /// beat (1 when 0 is given): each measure line is accented, each other beat is a plain click and the clicks
    /// between beats are subdivisions. Clicks fall on exact fractions of a beat, so they stay with the tempo through
    /// tempo changes. At most [`MAX_CLICKS`] are given; a span that is not finite gives none.
    pub fn clicks(&self, from: f64, to: f64, per_beat: u32) -> Vec<Click> {
        if !from.is_finite() || !to.is_finite() || to <= from {
            return Vec::new();
        }
        let per_beat = i128::from(per_beat.max(1));
        let step = |beat: f64| beat * per_beat as f64;
        // The float estimate may be a click off; the exact times below settle it.
        let mut index = float_to_index(step(self.beat_at(from)).floor()) - 1;
        let mut clicks = Vec::new();
        while clicks.len() < MAX_CLICKS {
            let Ok(beat) = Rational::new(i128::from(index), per_beat) else {
                break;
            };
            let at = self.seconds_at(beat);
            index += 1;
            if at < from - SAME_LINE {
                continue;
            }
            if at >= to - SAME_LINE {
                break;
            }
            let accent = if !beat.is_integer() {
                Accent::Subdivision
            } else if beat.checked_div(self.beats_per_measure).is_ok_and(Rational::is_integer) {
                Accent::Measure
            } else {
                Accent::Beat
            };
            clicks.push(Click { at, beat, accent });
        }
        clicks
    }

    /// The tempo changes from `from` up to but not including `to`, in song seconds, for marking BPM changes on the
    /// progress bar. The first tempo of the chart counts as a change at beat 0. A span that is not finite gives none.
    pub fn tempo_marks(&self, from: f64, to: f64) -> Vec<TempoMark> {
        if !from.is_finite() || !to.is_finite() {
            return Vec::new();
        }
        self.tempo
            .changes()
            .iter()
            .map(|change| TempoMark {
                at: self.seconds_at(change.beat),
                beat: change.beat,
                bpm: change.bpm,
            })
            .filter(|mark| mark.at >= from - SAME_LINE && mark.at < to - SAME_LINE)
            .collect()
    }

    /// The measure lines from `from` up to but not including `to`, in song seconds, for drawing them on the progress
    /// bar or the editor timeline. At most [`MAX_CLICKS`] are given; a span that is not finite gives none.
    pub fn measure_lines(&self, from: f64, to: f64) -> Vec<f64> {
        if !from.is_finite() || !to.is_finite() || to <= from {
            return Vec::new();
        }
        let mut index = self.locate(from).measure;
        // The float location may be a line off either way.
        while index > i64::MIN && self.measure_seconds(index) >= from - SAME_LINE {
            index -= 1;
        }
        let mut lines = Vec::new();
        while lines.len() < MAX_CLICKS && index < i64::MAX {
            let at = self.measure_seconds(index);
            index += 1;
            if at < from - SAME_LINE {
                continue;
            }
            if at >= to - SAME_LINE {
                break;
            }
            lines.push(at);
        }
        lines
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

    fn two_tempos() -> Timeline {
        let tempo = TempoMap::new(vec![
            TempoChange {
                beat: Rational::ZERO,
                bpm: Rational::from_integer(120),
            },
            TempoChange {
                beat: Rational::from_integer(4),
                bpm: Rational::from_integer(60),
            },
        ])
        .unwrap();
        Timeline::new(tempo, Rational::from_integer(1))
    }

    #[test]
    fn tempo_marks_fall_in_the_span() {
        let timeline = two_tempos();
        let marks = timeline.tempo_marks(0.0, 10.0);
        assert_eq!(marks.iter().map(|mark| mark.at).collect::<Vec<_>>(), [1.0, 3.0]);
        assert_eq!(marks[1].bpm, Rational::from_integer(60));
        assert_eq!(timeline.tempo_marks(1.0, 3.0).len(), 1);
        assert!(timeline.tempo_marks(f64::NAN, 3.0).is_empty());
    }

    #[test]
    fn measure_lines_follow_the_tempo() {
        let timeline = two_tempos();
        // Measure 0 at 1 s lasts 2 s at 120 BPM, then measures last 4 s at 60 BPM.
        assert_eq!(timeline.measure_lines(0.5, 12.0), [1.0, 3.0, 7.0, 11.0]);
        assert_eq!(timeline.measure_lines(3.0, 7.0), [3.0]);
        assert_eq!(timeline.measure_lines(-3.5, 1.0), [-3.0, -1.0]);
        assert!(timeline.measure_lines(5.0, 5.0).is_empty());
    }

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
    fn stretches_widen_to_the_measure_lines_around_them() {
        // Measure lines at 1.5 s, 3.5 s, 5.5 s and then every 4/3 s.
        let timeline = timeline();
        assert_eq!(timeline.measures_around(2.0, 3.0, 0, 0), (1.5, 3.5));
        assert_eq!(timeline.measures_around(3.5, 5.5, 0, 0), (3.5, 5.5));
        assert_eq!(timeline.measures_around(3.5, 3.5, 0, 0), (3.5, 5.5));
        assert_eq!(timeline.measures_around(3.0, 2.0, 1, 1), (-0.5, 5.5));
        assert_eq!(timeline.measures_around(5.6, 5.7, 0, 1), (5.5, 5.5 + 8.0 / 3.0));
        assert!(timeline.measures_around(f64::NAN, 3.0, 0, 0).0.is_nan());
        let waltz = timeline.with_beats_per_measure(r(3));
        assert_eq!(waltz.measures_around(2.0, 2.0, 0, 0), (1.5, 3.0));
    }

    #[test]
    fn clicks_follow_the_beats_across_tempo_changes() {
        let timeline = timeline();
        // From beat -1 (1.0 s) to just past beat 9 (5.5 s + 1/3 s).
        let clicks = timeline.clicks(1.0, 5.9, 1);
        let beats: Vec<Rational> = clicks.iter().map(|click| click.beat).collect();
        assert_eq!(beats, (-1..=9).map(r).collect::<Vec<_>>());
        assert_eq!(clicks[0].at, 1.0);
        assert_eq!(clicks[10].at, 5.5 + 1.0 / 3.0);
        let accents: Vec<Accent> = clicks.iter().map(|click| click.accent).collect();
        assert_eq!(
            accents[..6],
            [
                Accent::Beat,
                Accent::Measure,
                Accent::Beat,
                Accent::Beat,
                Accent::Beat,
                Accent::Measure
            ]
        );
        assert_eq!(accents[9], Accent::Measure);
        // The end is left out, the start is kept.
        assert_eq!(timeline.clicks(1.5, 2.5, 1).len(), 2);
        let halves = timeline.clone().with_beats_per_measure(r(3)).clicks(1.5, 3.0, 2);
        let accents: Vec<Accent> = halves.iter().map(|click| click.accent).collect();
        assert_eq!(
            accents,
            [
                Accent::Measure,
                Accent::Subdivision,
                Accent::Beat,
                Accent::Subdivision,
                Accent::Beat,
                Accent::Subdivision
            ]
        );
        assert_eq!(halves[1].beat, Rational::new(1, 2).unwrap());
        assert_eq!(halves[1].at, 1.75);
        assert_eq!(timeline.clicks(1.0, 5.9, 0), clicks);
        assert!(timeline.clicks(3.0, 3.0, 1).is_empty());
        assert!(timeline.clicks(f64::NEG_INFINITY, 3.0, 1).is_empty());
        assert_eq!(timeline.clicks(0.0, 1e9, 4).len(), MAX_CLICKS);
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
        /// Clicks are in order, inside the span, and as many as the beat lines in it.
        #[test]
        fn clicks_stay_inside_their_span(from in -10.0f64..30.0, length in 0.0f64..10.0, per_beat in 1u32..6) {
            let timeline = timeline();
            let clicks = timeline.clicks(from, from + length, per_beat);
            for pair in clicks.windows(2) {
                prop_assert!(pair[0].at < pair[1].at);
            }
            for click in &clicks {
                prop_assert!(click.at >= from - SAME_LINE && click.at < from + length);
            }
            let count = |at: f64| (timeline.beat_at(at) * f64::from(per_beat)).floor();
            let expected = count(from + length) - (count(from) - 1.0);
            prop_assert!((clicks.len() as f64 - expected).abs() <= 1.0, "{} clicks, {expected} lines", clicks.len());
        }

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
