//! Where auto play's simulated fingers are on the ring at any moment, for the touch trajectories of VISION's auto
//! demo.
//!
//! Each finger belongs to one note: it rests on a key or touch area for a moment when a tap, slide head or touch is
//! hit, stays there for the length of a hold, and follows a slide's path while the slide moves. Positions depend on
//! nothing but the time asked about, so seeking to the middle of a slide shows the finger where playing up to it
//! would.

use urg_core::{Rational, TempoMap};
use urg_urc::geometry::{self, Path, Point};
use urg_urc::ring::{Key, RingNote, RingNoteKind, SlideDuration, SlideHead, SlideTrack};
use urg_urc::{Chart, ObjectId};

use crate::Timeline;

/// How long a finger stays on a tap, slide head or touch, in song seconds.
pub const PRESS_SECONDS: f64 = 0.1;

/// One simulated finger.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Finger {
    /// The note the finger plays.
    pub note: ObjectId,
    /// For a slide, the index of the path the finger follows; `None` for every other note and for a slide's head.
    pub track: Option<usize>,
    /// Where the finger is on the ring, in the coordinates of [`urg_urc::geometry`].
    pub point: Point,
}

/// How a finger moves while it is down.
#[derive(Debug, Clone, PartialEq)]
enum Motion {
    /// It stays at one point.
    Still(Point),
    /// It moves along each path in turn, at an even speed within each, reaching the end of a path at the time beside
    /// it.
    Along(Vec<(f64, Path)>),
}

/// The time one finger is down and how it moves.
#[derive(Debug, Clone, PartialEq)]
struct Stroke {
    note: ObjectId,
    track: Option<usize>,
    start: f64,
    end: f64,
    /// Whether the note needs the finger only at its start, as a tap, slide head or touch does; the finger then stays
    /// down a moment only to be seen.
    is_instant: bool,
    motion: Motion,
}

impl Stroke {
    fn point(&self, seconds: f64) -> Point {
        match &self.motion {
            Motion::Still(point) => *point,
            Motion::Along(paths) => {
                let mut from = self.start;
                for (until, path) in paths {
                    if seconds <= *until {
                        let length = until - from;
                        let fraction = if length > 0.0 { (seconds - from) / length } else { 1.0 };
                        return path.point_at(fraction);
                    }
                    from = *until;
                }
                paths.last().map_or(Point::CENTER, |(_, path)| path.point_at(1.0))
            }
        }
    }
}

/// The simulated fingers of auto play on a chart's ring playfield.
///
/// Mines are left alone, slides with a hidden head get no finger at their start, and notes kept as source text are
/// skipped. Charts without a ring playfield have no fingers.
///
/// # Examples
///
/// ```
/// use urg_format_simai::Simai;
/// use urg_playback::AutoFingers;
/// use urg_urc::ChartFormat;
///
/// // A slide from key 1 to key 5 at 120 BPM: the head at 0 s, a wait of one beat, then one beat of movement.
/// let document = Simai.import(b"&first=0\n&inote_5=(120){4}1-5[4:1],E\n")?.document;
/// let fingers = AutoFingers::new(&document.charts[0]);
/// assert_eq!(fingers.at(0.0).len(), 1);
/// // Halfway through the movement the finger passes the center.
/// let middle = fingers.at(0.75)[0].point;
/// assert!(middle.x.abs() < 1e-9 && middle.y.abs() < 1e-9);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Debug, Clone, PartialEq)]
pub struct AutoFingers {
    /// Sorted by start, then by end.
    strokes: Vec<Stroke>,
    /// The latest end among `strokes[..=i]`.
    reach: Vec<f64>,
}

impl AutoFingers {
    /// Works out the fingers of every note of `chart`'s ring playfield.
    pub fn new(chart: &Chart) -> Self {
        let timeline = Timeline::new(chart.timing.tempo.clone(), chart.timing.offset);
        let tempo = &chart.timing.tempo;
        let mut strokes = Vec::new();
        if let Some(ring) = &chart.ring {
            for note in ring.notes.iter().filter(|note| !note.modifiers.is_mine) {
                push_strokes(note, &timeline, tempo, &mut strokes);
            }
        }
        strokes.sort_by(|a, b| a.start.total_cmp(&b.start).then(a.end.total_cmp(&b.end)));
        let mut reach = Vec::with_capacity(strokes.len());
        let mut latest = f64::NEG_INFINITY;
        for stroke in &strokes {
            latest = latest.max(stroke.end);
            reach.push(latest);
        }
        Self { strokes, reach }
    }

    /// The fingers that are down at `seconds`, in the order their notes start. A finger is down from the start of
    /// its stroke to its end, both included.
    pub fn at(&self, seconds: f64) -> Vec<Finger> {
        let last = self.strokes.partition_point(|stroke| stroke.start <= seconds);
        let mut fingers = Vec::new();
        for index in (0..last).rev() {
            if self.reach[index] < seconds {
                break;
            }
            let stroke = &self.strokes[index];
            if stroke.end >= seconds {
                fingers.push(Finger {
                    note: stroke.note,
                    track: stroke.track,
                    point: stroke.point(seconds),
                });
            }
        }
        fingers.reverse();
        fingers
    }

    /// When the last finger lifts, or `None` when there are no fingers.
    pub fn end(&self) -> Option<f64> {
        self.reach.last().copied()
    }

    /// The stretches of the chart that need more than `limit` fingers at once, in time order, to check whether a
    /// chart can be played with that many fingers.
    ///
    /// A tap, slide head or touch needs a finger only at its time, and a hold, touch hold or moving slide path from
    /// its start to its end, both included; the moment a finger is shown resting on a tap does not count. Each slide
    /// path is a finger of its own, apart from the head's. A stretch runs from the time the count first goes over
    /// `limit` to the time it is back at `limit` or below, which are the same for notes hit together.
    pub fn crowded(&self, limit: usize) -> Vec<Crowd> {
        let mut events: Vec<(f64, bool, usize)> = Vec::with_capacity(self.strokes.len() * 2);
        for (index, stroke) in self.strokes.iter().enumerate() {
            let end = if stroke.is_instant { stroke.start } else { stroke.end };
            events.push((stroke.start, true, index));
            events.push((end, false, index));
        }
        // At the same time, fingers go down before others lift, since both ends of a stroke are included.
        events.sort_by(|a, b| a.0.total_cmp(&b.0).then(b.1.cmp(&a.1)));
        let mut active: Vec<usize> = Vec::new();
        let mut crowds = Vec::new();
        let mut open: Option<Crowd> = None;
        for (time, is_start, index) in events {
            if is_start {
                active.push(index);
                if active.len() > limit {
                    let crowd = open.get_or_insert_with(|| Crowd {
                        start: time,
                        end: time,
                        fingers: 0,
                        notes: Vec::new(),
                    });
                    crowd.fingers = crowd.fingers.max(active.len());
                    for stroke in &active {
                        let note = self.strokes[*stroke].note;
                        if !crowd.notes.contains(&note) {
                            crowd.notes.push(note);
                        }
                    }
                }
            } else {
                if let Some(position) = active.iter().position(|stroke| *stroke == index) {
                    active.swap_remove(position);
                }
                if active.len() <= limit
                    && let Some(mut crowd) = open.take()
                {
                    crowd.end = time;
                    crowds.push(crowd);
                }
            }
        }
        crowds
    }

    /// The most fingers the chart needs at once, counted as [`AutoFingers::crowded`] counts them.
    pub fn most(&self) -> usize {
        self.crowded(0).iter().map(|crowd| crowd.fingers).max().unwrap_or(0)
    }
}

/// A stretch of a chart that needs more fingers at once than a limit, from [`AutoFingers::crowded`].
#[derive(Debug, Clone, PartialEq)]
pub struct Crowd {
    /// When the count first goes over the limit, in song seconds.
    pub start: f64,
    /// When it is back at the limit or below.
    pub end: f64,
    /// The most fingers needed at once within the stretch.
    pub fingers: usize,
    /// The notes played within the stretch, in the order their fingers go down.
    pub notes: Vec<ObjectId>,
}

fn push_strokes(note: &RingNote, timeline: &Timeline, tempo: &TempoMap, strokes: &mut Vec<Stroke>) {
    let start = timeline.seconds_at(note.beat);
    let press = |point: Point, end: Option<f64>| Stroke {
        note: note.id,
        track: None,
        start,
        end: end.unwrap_or(start + PRESS_SECONDS).max(start),
        is_instant: end.is_none(),
        motion: Motion::Still(point),
    };
    match &note.kind {
        RingNoteKind::Tap { key, .. } => strokes.push(press(geometry::key_position(*key), None)),
        RingNoteKind::Touch { area, .. } => strokes.push(press(geometry::touch_position(*area), None)),
        RingNoteKind::Hold { key, duration } => {
            let end = duration
                .end_beat(note.beat, tempo)
                .map_or(start, |end| timeline.seconds_at(end));
            strokes.push(press(geometry::key_position(*key), Some(end)));
        }
        RingNoteKind::TouchHold { area, duration, .. } => {
            let end = duration
                .end_beat(note.beat, tempo)
                .map_or(start, |end| timeline.seconds_at(end));
            strokes.push(press(geometry::touch_position(*area), Some(end)));
        }
        RingNoteKind::Slide { key, head, tracks } => {
            if !matches!(head, SlideHead::Hidden { .. }) {
                strokes.push(press(geometry::key_position(*key), None));
            }
            for (index, track) in tracks.iter().enumerate() {
                if let Some(stroke) = slide_stroke(note, *key, index, track, timeline, tempo) {
                    strokes.push(stroke);
                }
            }
        }
        RingNoteKind::Raw { .. } => {}
    }
}

/// The finger that follows one slide path, or `None` when its timing does not fit.
fn slide_stroke(
    note: &RingNote,
    key: Key,
    index: usize,
    track: &SlideTrack,
    timeline: &Timeline,
    tempo: &TempoMap,
) -> Option<Stroke> {
    let moving: Rational = track.wait.end_beat(note.beat, tempo).ok()?;
    let start = timeline.seconds_at(moving);
    let paths = match &track.duration {
        SlideDuration::Total(span) => {
            let end = timeline.seconds_at(span.end_beat(moving, tempo).ok()?);
            vec![(end.max(start), geometry::slide_path(key, &track.segments))]
        }
        SlideDuration::PerSegment(spans) => {
            let mut paths = Vec::with_capacity(spans.len());
            let (mut from, mut at, mut previous) = (key, moving, start);
            for (segment, span) in track.segments.iter().zip(spans) {
                at = span.end_beat(at, tempo).ok()?;
                previous = timeline.seconds_at(at).max(previous);
                paths.push((previous, geometry::slide_path(from, std::slice::from_ref(segment))));
                from = segment.end;
            }
            paths
        }
    };
    let end = paths.last().map_or(start, |(end, _)| *end);
    Some(Stroke {
        note: note.id,
        track: Some(index),
        start,
        end,
        is_instant: false,
        motion: Motion::Along(paths),
    })
}

#[cfg(test)]
mod tests;
