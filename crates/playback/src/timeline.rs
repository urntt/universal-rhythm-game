//! Song seconds, beats, measures and frames.

use urg_core::{Rational, TempoMap};
use urg_urc::Timing;
use urg_urc::geometry::{self, Path};
use urg_urc::meter::{self, Meter};
use urg_urc::ring::{Key, SlideSegment, SlideTrack};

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

/// A stretch of equal measures, with its start and length also kept as floats.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Run {
    start: Rational,
    length: Rational,
    first: i64,
    start_f64: f64,
    length_f64: f64,
}

impl Run {
    fn new(run: meter::BarRun) -> Self {
        Self {
            start: run.start,
            length: run.length,
            first: run.first_bar,
            start_f64: run.start.to_f64(),
            length_f64: run.length.to_f64(),
        }
    }
}

/// Converts between song seconds, beats and measures for one chart, and steps a position by a [`Unit`].
///
/// Beat and measure lines are worked out exactly from the tempo map and only then turned into floats, so stepping
/// to a line always lands on the same position however the playhead got near it.
///
/// Measures follow the chart's time signatures (D231) when the timeline is made with [`Timeline::from_timing`] or
/// [`Timeline::with_meters`], by the rules of [`urg_urc::meter`]. Otherwise, or after
/// [`Timeline::with_beats_per_measure`], every measure has the same number of beats, four unless said otherwise.
#[derive(Debug, Clone, PartialEq)]
pub struct Timeline {
    tempo: TempoMap,
    offset: Rational,
    runs: Vec<Run>,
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
            runs: vec![Self::even(Rational::from_integer(DEFAULT_BEATS_PER_MEASURE))],
            segments,
        }
    }

    /// A timeline for a chart's timing: its tempo map, offset and time signatures.
    pub fn from_timing(timing: &Timing) -> Self {
        Self::new(timing.tempo.clone(), timing.offset).with_meters(&timing.meters)
    }

    /// Measures of the same length from beat 0 in both directions.
    fn even(length: Rational) -> Run {
        Run::new(meter::BarRun {
            start: Rational::ZERO,
            length,
            first_bar: 0,
        })
    }

    /// The same timeline with `beats` beats in every measure, in place of any time signatures. A count that is not
    /// positive is ignored.
    #[must_use]
    pub fn with_beats_per_measure(mut self, beats: Rational) -> Self {
        if beats.is_positive() {
            self.runs = vec![Self::even(beats)];
        }
        self
    }

    /// The same timeline with measures that follow these time signatures. Signatures whose bars cannot be counted
    /// leave the measures as they were.
    #[must_use]
    pub fn with_meters(mut self, meters: &[Meter]) -> Self {
        if let Ok(runs) = meter::runs(meters) {
            self.runs = runs.into_iter().map(Run::new).collect();
        }
        self
    }

    /// The beats in the first measure, which is every measure when the chart has no time signatures.
    pub fn beats_per_measure(&self) -> Rational {
        self.runs[0].length
    }

    /// The run of measures that `beat` falls in.
    fn run_at(&self, beat: f64) -> Run {
        let index = self.runs.partition_point(|run| run.start_f64 <= beat).saturating_sub(1);
        self.runs[index]
    }

    /// The run of measures that measure `index` belongs to.
    fn run_of(&self, index: i64) -> Run {
        let position = self.runs.partition_point(|run| run.first <= index).saturating_sub(1);
        self.runs[position]
    }

    /// Whether an exact beat starts a measure.
    fn is_measure_line(&self, beat: Rational) -> bool {
        let index = self.runs.partition_point(|run| run.start <= beat).saturating_sub(1);
        let run = self.runs[index];
        beat.checked_sub(run.start)
            .and_then(|since| since.checked_div(run.length))
            .is_ok_and(Rational::is_integer)
    }

    /// The song time, in seconds, of `beat`. Beats too far out to hold exactly are worked out in floats.
    pub fn seconds_at(&self, beat: Rational) -> f64 {
        self.tempo
            .seconds_at(beat)
            .and_then(|seconds| Ok(seconds.checked_add(self.offset)?))
            .map_or_else(|_| self.seconds_at_f64(beat.to_f64()), Rational::to_f64)
    }

    /// The absolute start and end of a slide's movement, in song seconds.
    ///
    /// Add the wait, movement and chart offset before rounding each endpoint to a float. This keeps a
    /// release on the next note's beat simultaneous with that note, even after tempo changes. Negative
    /// spans collapse to zero and an unreadable track stays at the head. When only an absolute sum
    /// overflows, fall back to float addition as in [`Self::seconds_at`].
    pub fn slide_times(&self, head: Rational, track: &SlideTrack) -> (f64, f64) {
        let Ok((wait, moving)) = track.seconds(head, &self.tempo) else {
            let at = self.seconds_at(head);
            return (at, at);
        };
        let wait = wait.max(Rational::ZERO);
        let moving = moving.max(Rational::ZERO);
        let start = self
            .tempo
            .seconds_at(head)
            .ok()
            .and_then(|at| at.checked_add(wait).ok());
        let end = start.and_then(|at| at.checked_add(moving).ok());
        let song_time = |seconds: Option<Rational>| {
            seconds
                .and_then(|at| at.checked_add(self.offset).ok())
                .map(Rational::to_f64)
        };
        let start = song_time(start).unwrap_or_else(|| self.seconds_at(head) + wait.to_f64());
        let end = song_time(end).unwrap_or_else(|| start + moving.to_f64());
        (start, end.max(start))
    }

    /// End time in song seconds and path for each timed section of a slide or fan branch.
    ///
    /// The first section starts at the movement start from [`Self::slide_times`]. A malformed timing
    /// falls back to one section so the preview can still follow the available geometry.
    pub fn slide_paths(
        &self,
        key: Key,
        segments: &[SlideSegment],
        track: &SlideTrack,
        head: Rational,
    ) -> Vec<(f64, Path)> {
        let (start, end) = self.slide_times(head, track);
        let Ok(sections) = geometry::slide_sections(key, segments, track, head, &self.tempo) else {
            return vec![(end, geometry::slide_path(key, segments))];
        };
        let mut previous = start;
        let last = sections.len() - 1;
        sections
            .into_iter()
            .enumerate()
            .map(|(index, section)| {
                previous = if index == last {
                    end
                } else {
                    self.seconds_at(section.end).clamp(previous, end)
                };
                (previous, section.path)
            })
            .collect()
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

    /// The active tempo at a song time, including the change at that instant.
    /// The first tempo also applies during the chart's lead-in. Uses the cached
    /// segment boundaries so a heads-up display can query this on every frame.
    pub fn bpm_at(&self, seconds: f64) -> Rational {
        let since_zero = seconds - self.offset.to_f64();
        let index = self
            .segments
            .partition_point(|segment| segment.seconds <= since_zero + SAME_LINE)
            .saturating_sub(1);
        self.tempo.changes()[index].bpm
    }

    // Only an estimate for grid searches. The inverse tempo conversion can land on the
    // previous side of a line, even when seconds came directly from measure_seconds.
    fn estimate(&self, seconds: f64) -> Location {
        let beat = self.beat_at(seconds);
        let run = self.run_at(beat);
        let measures = ((beat - run.start_f64) / run.length_f64).floor();
        Location {
            seconds,
            beat,
            measure: float_to_index(measures).saturating_add(run.first),
            beat_in_measure: beat - run.start_f64 - measures * run.length_f64,
        }
    }

    /// Where a song time falls in beats and measures. An exact line belongs to the
    /// new measure or beat, even when the inverse tempo conversion rounds down.
    pub fn locate(&self, seconds: f64) -> Location {
        let mut place = self.estimate(seconds);
        if !seconds.is_finite() || !place.beat.is_finite() {
            return place;
        }
        // Most frames are far from a boundary. A meter change can cut the bar short
        // and a fractional start can put chart beats between the bar's own beats.
        let nearby = |beat| (self.seconds_at_f64(beat) - seconds).abs() <= SAME_LINE;
        let whole = place.beat.round();
        let following = place.measure.saturating_add(1);
        let estimate = if nearby(self.measure_beat_f64(following)) {
            following
        } else if nearby(place.beat - place.beat_in_measure + place.beat_in_measure.round()) || nearby(whole) {
            place.measure
        } else {
            return place;
        };

        // Classify against the same lines as stepping without snapping to them:
        // even one representable instant earlier is still before the line.
        let next = grid_boundary(estimate, |i| self.measure_seconds(i) <= seconds);
        let Ok(measure) = i64::try_from(next - 1) else {
            return place;
        };
        let Some(start) = self.measure_beat(measure) else {
            return place;
        };
        place.measure = measure;
        place.beat_in_measure = place.beat - start.to_f64();
        let nearest = Rational::from_integer(float_to_index(place.beat_in_measure.round()));
        let lines = [
            start.checked_add(nearest).ok(),
            i64::try_from(next).ok().and_then(|index| self.measure_beat(index)),
            Some(Rational::from_integer(float_to_index(whole))),
        ];
        for line in lines.into_iter().flatten() {
            if !nearby(line.to_f64()) {
                continue;
            }
            let Ok(relative) = line.checked_sub(start) else {
                continue;
            };
            let at = self.seconds_at(line);
            let align = |value: f64, edge: f64| {
                if seconds < at {
                    value.min(edge.next_down())
                } else if seconds > at {
                    value.max(edge)
                } else {
                    edge
                }
            };
            place.beat = align(place.beat, line.to_f64());
            place.beat_in_measure = align(place.beat_in_measure, relative.to_f64());
            if seconds == at {
                break;
            }
        }
        place
    }

    fn measure_beat(&self, index: i64) -> Option<Rational> {
        let run = self.run_of(index);
        let since = i128::from(index) - i128::from(run.first);
        Rational::new(since, 1)
            .and_then(|since| since.checked_mul(run.length))
            .and_then(|beats| run.start.checked_add(beats))
            .ok()
    }

    fn measure_beat_f64(&self, index: i64) -> f64 {
        let run = self.run_of(index);
        let since = i128::from(index) - i128::from(run.first);
        run.start_f64 + since as f64 * run.length_f64
    }

    /// The song time of measure line `index`.
    pub fn measure_seconds(&self, index: i64) -> f64 {
        self.measure_beat(index).map_or_else(
            || self.seconds_at_f64(self.measure_beat_f64(index)),
            |beat| self.seconds_at(beat),
        )
    }

    /// The measure lines around a stretch from `from` to `to`, in song seconds, with `before` more measures in front
    /// and `after` more behind: the last measure line at or before `from`, and the first at or after `to`, at least one
    /// measure later. A practice loop over a stretch of mistakes then starts and ends on the beat, with time to come
    /// in. Ends given the wrong way round are taken in order; ends that are not finite come back as they were.
    /// If the expanded indices do not fit in an `i64`, returns the ordered span without widening it.
    pub fn measures_around(&self, from: f64, to: f64, before: u32, after: u32) -> (f64, f64) {
        if !from.is_finite() || !to.is_finite() {
            return (from, to);
        }
        let (from, to) = if from <= to { (from, to) } else { (to, from) };
        let first = grid_boundary(self.estimate(from).measure, |i| {
            self.measure_seconds(i) <= from + SAME_LINE
        }) - 1;
        let last = grid_boundary(self.estimate(to).measure, |i| self.measure_seconds(i) < to - SAME_LINE);
        // A stretch on a single line still gets the measure after it.
        let start = i64::try_from(first - i128::from(before));
        let end = i64::try_from(last.max(first + 1) + i128::from(after));
        match (start, end) {
            (Ok(a), Ok(b)) => (self.measure_seconds(a), self.measure_seconds(b)),
            _ => (from, to),
        }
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
        let start = from - SAME_LINE;
        let estimate = float_to_index((self.beat_at(start) * per_beat as f64).floor());
        let beat_at = |i| Rational::new(i128::from(i), per_beat);
        let indices = grid_indices(estimate, |i| beat_at(i).is_ok_and(|beat| self.seconds_at(beat) < start));
        let mut clicks = Vec::new();
        for index in indices {
            let Ok(beat) = beat_at(index) else {
                break;
            };
            let at = self.seconds_at(beat);
            if at < from - SAME_LINE {
                continue;
            }
            if at >= to - SAME_LINE {
                break;
            }
            let accent = if !beat.is_integer() {
                Accent::Subdivision
            } else if self.is_measure_line(beat) {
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
        let start = from - SAME_LINE;
        let indices = grid_indices(self.estimate(start).measure, |i| self.measure_seconds(i) < start);
        let mut lines = Vec::new();
        for index in indices {
            let at = self.measure_seconds(index);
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
    /// Lines within one nanosecond count as the same line. If the starting position or target is outside the
    /// addressable grid, the position stays put.
    pub fn step(&self, position: f64, unit: Unit, count: i32) -> f64 {
        match unit {
            Unit::Seconds => position + f64::from(count),
            Unit::Beats => step_grid(position, count, self.beat_at(position).floor(), |index| {
                self.seconds_at(Rational::from_integer(index))
            }),
            Unit::Measures => {
                let estimate = self.estimate(position).measure as f64;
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
    let estimate = float_to_index(estimate);
    if (estimate == i64::MIN && position < line(i64::MIN) - SAME_LINE)
        || (estimate == i64::MAX && position > line(i64::MAX) + SAME_LINE)
    {
        return position;
    }
    // A dense grid can have many lines inside the rounding tolerance. Skip them in the direction of travel.
    let target = if count > 0 {
        grid_boundary(estimate, |i| line(i) <= position + SAME_LINE) + i128::from(count) - 1
    } else {
        grid_boundary(estimate, |i| line(i) < position - SAME_LINE) + i128::from(count)
    };
    i64::try_from(target).map_or(position, line)
}

/// First index outside the monotone prefix, or one past i64::MAX. Keep the sentinel and all index arithmetic in
/// i128. Usually the float estimate lands on the boundary or its predecessor. If many lines round to the same
/// time or the estimate saturates, binary search takes at most 64 extra probes even across the entire grid.
fn grid_boundary(estimate: i64, before: impl Fn(i64) -> bool) -> i128 {
    let (mut low, mut high) = if before(estimate) {
        let next = i128::from(estimate) + 1;
        if estimate == i64::MAX || !before(estimate + 1) {
            return next;
        }
        (next + 1, i128::from(i64::MAX) + 1)
    } else {
        if estimate == i64::MIN || before(estimate - 1) {
            return i128::from(estimate);
        }
        (i128::from(i64::MIN), i128::from(estimate) - 1)
    };
    while low < high {
        let mid = low + (high - low) / 2;
        if before(mid as i64) {
            low = mid + 1;
        } else {
            high = mid;
        }
    }
    low
}

/// Bound the number of candidates visited, even if rounding rejects a candidate after the search.
fn grid_indices(estimate: i64, before: impl Fn(i64) -> bool) -> impl Iterator<Item = i64> {
    i64::try_from(grid_boundary(estimate, before))
        .into_iter()
        .flat_map(|start| start..=i64::MAX)
        .take(MAX_CLICKS)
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
    fn slide_times_cross_tempo_changes_and_collapse_invalid_spans() {
        use urg_core::Span;
        use urg_urc::ring::SlideDuration;

        let timeline = two_tempos();
        let mut track = SlideTrack {
            segments: vec![],
            wait: Span::Beats(r(1)),
            duration: SlideDuration::PerSegment(vec![Span::Beats(r(2)), Span::Seconds(r(1))]),
            modifiers: Default::default(),
        };
        // At beat 3 there is one beat left at 120 BPM, followed by one at 60 BPM and one wall second.
        assert_eq!(timeline.slide_times(r(2), &track), (2.5, 5.0));
        track.wait = Span::Seconds(r(-1));
        track.duration = SlideDuration::Total(Span::Beats(r(-1)));
        assert_eq!(timeline.slide_times(r(2), &track), (2.0, 2.0));
        track.wait = Span::FixedTempo { beats: r(1), bpm: r(0) };
        assert_eq!(timeline.slide_times(r(3), &track), (2.5, 2.5));
        track.wait = Span::ZERO;
        track.duration = SlideDuration::Total(Span::Seconds(Rational::new(i128::MAX, 1).unwrap()));
        assert_eq!(timeline.slide_times(r(2), &track), (2.0, i128::MAX as f64));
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
    fn tempo_display_includes_the_change_and_the_lead_in() {
        let timeline = two_tempos();
        for at in [-10.0, 1.0, 2.999_999] {
            assert_eq!(timeline.bpm_at(at), Rational::from_integer(120));
        }
        for at in [3.0, 3.1, 9.0] {
            assert_eq!(timeline.bpm_at(at), Rational::from_integer(60));
        }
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
    fn stepping_to_a_beat_reports_the_new_bar_and_beat_in_both_directions() {
        let timeline = Timeline::new(TempoMap::constant(r(102)).unwrap(), Rational::new(1, 125).unwrap());
        for beat in -32i64..280 {
            let at = timeline.seconds_at(r(beat));
            for count in [-1, 1] {
                let before = timeline.seconds_at(r(beat - i64::from(count)));
                let step = timeline.step(before, Unit::Beats, count);
                assert_eq!(step, at);
                let location = timeline.locate(step);
                assert_eq!(location.measure, beat.div_euclid(4), "beat {beat}");
                assert_eq!(location.beat_in_measure, beat.rem_euclid(4) as f64, "beat {beat}");
                assert_eq!(location.beat, beat as f64);
            }
            for (time, expected) in [(at.next_down(), beat - 1), (at.next_up(), beat)] {
                let place = timeline.locate(time);
                assert_eq!(place.measure, expected.div_euclid(4), "at {time}");
                assert_eq!(
                    place.beat_in_measure.floor(),
                    expected.rem_euclid(4) as f64,
                    "at {time}"
                );
                assert_eq!(place.beat.floor(), expected as f64, "at {time}");
            }
        }
    }

    #[test]
    fn fractional_meter_changes_cut_the_previous_bar_at_the_exact_time() {
        let change = Rational::new(7, 3).unwrap();
        let timing = Timing {
            offset: Rational::new(-7, 10).unwrap(),
            tempo: TempoMap::new(vec![
                TempoChange {
                    beat: r(0),
                    bpm: r(137),
                },
                TempoChange {
                    beat: change,
                    bpm: r(113),
                },
            ])
            .unwrap(),
            meters: vec![Meter {
                beat: change,
                numerator: 5,
                denominator: 8,
            }],
        };
        let timeline = Timeline::from_timing(&timing);
        for bar in 1..30 {
            let at = timeline.measure_seconds(bar);
            for count in [-1, 1] {
                let before = timeline.measure_seconds(bar - i64::from(count));
                assert_eq!(timeline.step(before, Unit::Measures, count), at);
            }
            let before = timeline.locate(at.next_down());
            assert_eq!(before.measure, bar - 1);
            assert!(before.beat_in_measure < if bar == 1 { change.to_f64() } else { 2.5 });
            let place = timeline.locate(at);
            assert_eq!((place.measure, place.beat_in_measure), (bar, 0.0));
            assert_eq!(timeline.locate(at.next_up()).measure, bar);
            for offset in 1..=2 {
                let beat = meter::beat_at(&timing.meters, bar, r(offset)).unwrap();
                let seconds = timeline.seconds_at(beat);
                let location = timeline.locate(seconds);
                assert_eq!((location.measure, location.beat_in_measure), (bar, offset as f64));
                assert!(timeline.locate(seconds.next_down()).beat_in_measure < offset as f64);
            }
            let step = timeline.step(at, Unit::Beats, 1);
            let beat = timeline.locate(step).beat;
            assert_eq!(beat, place.beat.ceil());
            assert!(timeline.locate(step.next_down()).beat < beat);
        }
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
    fn measures_follow_the_charts_time_signatures() {
        // 120 BPM, so a beat is half a second. Bar 1 is cut short at beat 6, where 3/4 starts.
        let timing = Timing {
            offset: Rational::ZERO,
            tempo: TempoMap::constant(r(120)).unwrap(),
            meters: vec![Meter {
                beat: r(6),
                numerator: 3,
                denominator: 4,
            }],
        };
        let timeline = Timeline::from_timing(&timing);
        assert_eq!(timeline.measure_lines(0.0, 6.0), [0.0, 2.0, 3.0, 4.5]);
        let place = timeline.locate(4.0);
        assert_eq!((place.measure, place.beat_in_measure), (2, 2.0));
        assert_eq!(timeline.locate(-1.0).measure, -1);
        assert_eq!(timeline.step(2.5, Unit::Measures, 1), 3.0);
        assert_eq!(timeline.step(3.0, Unit::Measures, -2), 0.0);
        assert_eq!(timeline.measures_around(3.2, 3.4, 0, 0), (3.0, 4.5));
        let accents: Vec<(Rational, Accent)> = timeline
            .clicks(2.0, 5.0, 1)
            .into_iter()
            .filter(|click| click.accent == Accent::Measure)
            .map(|click| (click.beat, click.accent))
            .collect();
        assert_eq!(
            accents,
            [
                (r(4), Accent::Measure),
                (r(6), Accent::Measure),
                (r(9), Accent::Measure)
            ]
        );
        // Saying how long a measure is replaces the signatures.
        assert_eq!(
            timeline.with_beats_per_measure(r(2)).measure_lines(0.0, 3.0),
            [0.0, 1.0, 2.0]
        );
    }

    #[test]
    fn dense_grids_skip_the_entire_tolerance_in_both_directions() {
        use std::cell::Cell;

        let calls = Cell::new(0);
        let line = |index: i64| {
            calls.set(calls.get() + 1);
            assert!(calls.get() < 150, "walked over individual grid lines");
            index as f64 / 1e12
        };
        assert_eq!(step_grid(0.0, 1, 0.0, line), 1001.0 / 1e12);
        assert_eq!(step_grid(0.0, -1, 0.0, line), -1001.0 / 1e12);
    }

    #[test]
    fn reversed_steps_never_move_forward_at_high_frame_rates() {
        let unit = Unit::Frames { per_second: u32::MAX };
        let timeline = timeline();
        for at in [-1.0, 0.0, 2.0] {
            assert!(timeline.step(at, unit, -1) < at - SAME_LINE);
            assert!(timeline.step(at, unit, 1) > at + SAME_LINE);
        }
    }

    #[test]
    fn steps_past_the_index_limits_stay_put() {
        let timeline = timeline();
        for unit in [Unit::Beats, Unit::Measures, Unit::Frames { per_second: 60 }] {
            for at in [f64::MAX, f64::MIN] {
                for count in [i32::MIN, i32::MAX] {
                    assert_eq!(timeline.step(at, unit, count), at);
                }
            }
        }
    }

    #[test]
    fn loops_outside_the_measure_grid_keep_the_ordered_endpoints() {
        let timeline = timeline();
        assert_eq!(timeline.measures_around(f64::MAX, 0.0, 1, 1), (0.0, f64::MAX));
        assert_eq!(timeline.measures_around(0.0, f64::MIN, 0, 0), (f64::MIN, 0.0));
    }

    #[test]
    fn metronome_spans_beyond_the_index_limits_are_empty() {
        let timeline = timeline();
        for (start, end) in [(1e25, f64::MAX), (f64::MIN, -1e25)] {
            assert!(timeline.clicks(start, end, 8).is_empty());
            assert!(timeline.measure_lines(start, end).is_empty());
        }
    }

    #[test]
    fn far_beats_fall_back_to_floats() {
        let timeline = timeline();
        let far = Rational::new(i128::MAX, 1).unwrap();
        assert!(timeline.seconds_at(far).is_finite());
        assert!(timeline.measure_seconds(i64::MAX).is_finite());
    }

    #[test]
    fn dense_metronome_spans_join_without_gaps_or_duplicates() {
        let timeline = Timeline::new(TempoMap::constant(r(60_000_000_000_000)).unwrap(), Rational::ZERO);
        let mut clicks = timeline.clicks(0.0, SAME_LINE, 1);
        let next = timeline.clicks(SAME_LINE, 2.0 * SAME_LINE, 1);
        assert_eq!(clicks.len(), 1000);
        assert_eq!(clicks[0].beat, r(-1000));
        assert_eq!(next[0].beat, r(0));
        clicks.extend(next);
        assert_eq!(clicks, timeline.clicks(0.0, 2.0 * SAME_LINE, 1));
        let lines = timeline.measure_lines(0.0, 2.0 * SAME_LINE);
        assert_eq!(lines.len(), 500);
        assert!(lines.iter().copied().eq(clicks.iter().step_by(4).map(|click| click.at)));
    }

    #[test]
    fn a_grid_can_have_all_or_none_of_its_lines_before_a_boundary() {
        for estimate in [i64::MIN, -1, 0, 1, i64::MAX] {
            assert_eq!(grid_boundary(estimate, |_| true), i128::from(i64::MAX) + 1);
            assert_eq!(grid_boundary(estimate, |_| false), i128::from(i64::MIN));
            assert!(grid_indices(estimate, |_| true).next().is_none());
            assert!(grid_indices(estimate, |i| i < i64::MAX).eq([i64::MAX]));
        }
    }

    proptest! {
        #[test]
        fn every_estimate_finds_the_same_boundary(estimate in any::<i64>(), target in any::<i64>()) {
            let calls = std::cell::Cell::new(0);
            let first = grid_boundary(estimate, |i| {
                calls.set(calls.get() + 1);
                i < target
            });
            prop_assert_eq!(first, i128::from(target));
            prop_assert!(calls.get() <= 66);
        }

        /// Measures found from floats agree with the exact bar positions of the time signatures.
        #[test]
        fn measures_agree_with_exact_bar_positions(
            parts in prop::collection::vec((1i128..=32, 1u32..=16, 0u32..=4), 0..5),
            quarters in -64i128..512,
        ) {
            let mut start = Rational::ZERO;
            let meters: Vec<Meter> = parts
                .into_iter()
                .map(|(gap, numerator, power)| {
                    start = start.checked_add(Rational::new(gap, 2).unwrap()).unwrap();
                    Meter { beat: start, numerator, denominator: 1 << power }
                })
                .collect();
            let timing = Timing { offset: Rational::ZERO, tempo: TempoMap::constant(r(120)).unwrap(), meters };
            let timeline = Timeline::from_timing(&timing);
            let beat = Rational::new(quarters, 4).unwrap();
            let exact = meter::position(&timing.meters, beat).unwrap();
            let place = timeline.locate(timeline.seconds_at(beat));
            prop_assert_eq!(place.measure, exact.bar);
            prop_assert!((place.beat_in_measure - exact.beat.to_f64()).abs() < 1e-9);
            prop_assert_eq!(timeline.measure_seconds(exact.bar), timeline.seconds_at(beat) - exact.beat.to_f64() / 2.0);
        }

        /// Check the instant on either side of the line independently of the tolerance used by stepping.
        #[test]
        fn fractional_measure_boundaries_do_not_move_between_tempos(
            bpm in 20i64..500,
            next in 20i64..500,
            offset_ms in -30_000i128..30_000,
            count in 1i128..32,
            divisor in 1i128..16,
            bar in -100i64..500,
        ) {
            let tempo = TempoMap::new(vec![
                TempoChange { beat: r(0), bpm: r(bpm) },
                TempoChange { beat: Rational::new(7, 3).unwrap(), bpm: r(next) },
            ]).unwrap();
            let timeline = Timeline::new(tempo, Rational::new(offset_ms, 1000).unwrap())
                .with_beats_per_measure(Rational::new(count, divisor).unwrap());
            let at = timeline.measure_seconds(bar);
            let place = timeline.locate(at);
            prop_assert_eq!((place.measure, place.beat_in_measure), (bar, 0.0));
            prop_assert_eq!(timeline.locate(at.next_down()).measure, bar - 1);
            prop_assert_eq!(timeline.locate(at.next_up()).measure, bar);
        }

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
