//! Where auto play's simulated fingers are on the ring at any moment, for the touch trajectories of VISION's auto
//! demo.
//!
//! Each finger belongs to one note: it rests on a key or touch area for a moment when a tap, slide head or touch is
//! hit, stays there for the length of a hold, and follows a slide's path while the slide moves. Positions depend on
//! nothing but the time asked about, so seeking to the middle of a slide shows the finger where playing up to it
//! would.

use urg_core::TempoMap;
use urg_urc::geometry::{self, Path, Point};
use urg_urc::ring::{RingNote, RingNoteKind, SlideHead, TouchArea};
use urg_urc::{Chart, ObjectId};

use crate::Timeline;

/// How long a finger stays on a tap, slide head or touch, in song seconds.
pub const PRESS_SECONDS: f64 = 0.1;

/// How close in song seconds two single notes on the same side must be for [`AutoFingers::hands`] to play them
/// with alternating hands.
pub const ALTERNATE_SECONDS: f64 = 0.2;

/// A hand, for the fingering hints of [`AutoFingers::hands`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Hand {
    /// The left hand.
    Left,
    /// The right hand.
    Right,
}

impl Hand {
    const fn other(self) -> Self {
        match self {
            Self::Left => Self::Right,
            Self::Right => Self::Left,
        }
    }

    const fn index(self) -> usize {
        match self {
            Self::Left => 0,
            Self::Right => 1,
        }
    }
}

/// Which hand plays one finger's stroke, from [`AutoFingers::hands`].
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize)]
pub struct HandHint {
    /// The note.
    pub note: ObjectId,
    /// For a slide, the source track index shared by all branches of a fan;
    /// `None` for every other note and for a slide's head.
    pub track: Option<usize>,
    /// When the stroke starts, in song seconds.
    pub start: f64,
    /// The hand suggested.
    pub hand: Hand,
}

/// One simulated finger.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Finger {
    /// The note the finger plays.
    pub note: ObjectId,
    /// For a slide, the source track index shared by all branches of a fan;
    /// `None` for every other note and for a slide's head.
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
                // The last joint at an instant wins, including zero-duration sections at this very beat.
                let index = paths.partition_point(|(until, _)| *until <= seconds);
                if let Some((until, path)) = paths.get(index) {
                    let from = index.checked_sub(1).map_or(self.start, |previous| paths[previous].0);
                    path.point_at((seconds - from) / (until - from))
                } else {
                    paths.last().map_or(Point::CENTER, |(_, path)| path.point_at(1.0))
                }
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
        let timeline = Timeline::from_timing(&chart.timing);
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
        self.active(seconds)
            .map(|stroke| Finger {
                note: stroke.note,
                track: stroke.track,
                point: stroke.point(seconds),
            })
            .collect()
    }

    /// Fingers holding a key or Touch, or following a path, with the time since the press in song seconds.
    /// A sustained gesture ends just before its release effect. A Tap's short visual trail is never a Hold.
    pub fn sustained(&self, seconds: f64) -> impl Iterator<Item = (Finger, f64)> {
        self.active(seconds)
            .filter(move |stroke| !stroke.is_instant && seconds < stroke.end)
            .map(move |stroke| {
                (
                    Finger {
                        note: stroke.note,
                        track: stroke.track,
                        point: stroke.point(seconds),
                    },
                    seconds - stroke.start,
                )
            })
    }

    fn active(&self, seconds: f64) -> impl Iterator<Item = &Stroke> {
        let last = self.strokes.partition_point(|stroke| stroke.start <= seconds);
        let first = self.reach[..last].partition_point(|end| *end < seconds);
        self.strokes[first..last]
            .iter()
            .filter(move |stroke| stroke.end >= seconds)
    }

    /// Visits the intervals when a simulated finger's center rests in a ring area.
    ///
    /// Calls `visit(area, start, end)` in stroke order, in song seconds. Intervals of separate
    /// fingers can overlap. The probe step is in ring radii. Even a very long custom path gets
    /// at most 1,024 steps per section, so neither tempo nor a long hold multiplies the work.
    pub fn visit_areas(&self, step: f64, mut visit: impl FnMut(TouchArea, f64, f64)) {
        const MAX_STEPS: u32 = 1024;
        for stroke in &self.strokes {
            let mut entered = stroke.start;
            let mut area = geometry::touch_area_at(stroke.point(entered));
            if let Motion::Along(paths) = &stroke.motion {
                let mut start = stroke.start;
                for (end, path) in paths {
                    if *end <= start {
                        continue;
                    }
                    let steps = if step.is_finite() && step > 0.0 {
                        ((path.length() / step).ceil() as u32).clamp(1, MAX_STEPS)
                    } else {
                        MAX_STEPS
                    };
                    for (fraction, point) in path.samples(steps) {
                        let next = geometry::touch_area_at(point);
                        if area != next {
                            let at = if fraction == 1.0 {
                                *end
                            } else {
                                start + (*end - start) * fraction
                            };
                            visit(area, entered, at);
                            area = next;
                            entered = at;
                        }
                    }
                    start = *end;
                }
            }
            visit(area, entered, stroke.end);
        }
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
    /// path gets a finger apart from the head's, or three fingers if it ends in a fan.
    /// A stretch runs from the time the count first goes over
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

    /// A fingering hint for each stroke, in the order the strokes start (D284), for VISION's fingering hints in
    /// practice.
    ///
    /// Notes on the right half of the ring go to the right hand and those on the left half to the left, and notes
    /// in the middle to the hand that was free longer. Notes hit together are split from left to right, so two notes
    /// on the same side still take a hand each. A single note within [`ALTERNATE_SECONDS`] of the single note before
    /// it, on the side of the hand that played that one, goes to the other hand, so a stream on one side alternates.
    /// A hand that is holding a hold or following a slide path gives a new note to the other hand when that one is
    /// free, and a slide path stays with the hand that hit its head while that hand is free. This is a hint of how
    /// most players would play, not the only way: a hand with two free fingers can also play two notes at once.
    pub fn hands(&self) -> Vec<HandHint> {
        // For each hand: until when it holds a note, and when its last stroke started.
        let mut free_at = [f64::NEG_INFINITY; 2];
        let mut last_at = [f64::NEG_INFINITY; 2];
        let mut heads: Vec<(ObjectId, Hand)> = Vec::new();
        let mut previous: Option<(Hand, f64)> = None;
        let mut hints = Vec::with_capacity(self.strokes.len());
        let mut index = 0;
        while index < self.strokes.len() {
            let start = self.strokes[index].start;
            let mut group: Vec<usize> = (index..self.strokes.len())
                .take_while(|at| (self.strokes[*at].start - start).abs() < SAME_TIME)
                .collect();
            index += group.len();
            group.sort_by(|a, b| {
                let x = |stroke: usize| self.strokes[stroke].point(start).x;
                x(*a).total_cmp(&x(*b))
            });
            let count = group.len();
            for (rank, stroke) in group.into_iter().enumerate() {
                let stroke = &self.strokes[stroke];
                let is_free = |hand: Hand, free_at: &[f64; 2]| free_at[hand.index()] <= start + SAME_TIME;
                let head = stroke.track.and_then(|_| {
                    heads
                        .iter()
                        .find(|(note, _)| *note == stroke.note)
                        .map(|(_, hand)| *hand)
                });
                let mut hand = match head {
                    Some(hand) if is_free(hand, &free_at) => hand,
                    _ if count > 1 && rank * 2 + 1 != count => {
                        if rank * 2 < count {
                            Hand::Left
                        } else {
                            Hand::Right
                        }
                    }
                    _ => {
                        let x = stroke.point(start).x;
                        let is_right = if x.abs() > SAME_TIME {
                            x > 0.0
                        } else {
                            last_at[1] < last_at[0]
                        };
                        let side = if is_right { Hand::Right } else { Hand::Left };
                        match previous {
                            Some((before, at))
                                if count == 1
                                    && before == side
                                    && start - at < ALTERNATE_SECONDS
                                    && is_free(side.other(), &free_at) =>
                            {
                                side.other()
                            }
                            _ => side,
                        }
                    }
                };
                if !is_free(hand, &free_at) && is_free(hand.other(), &free_at) {
                    hand = hand.other();
                }
                last_at[hand.index()] = start;
                if !stroke.is_instant {
                    free_at[hand.index()] = free_at[hand.index()].max(stroke.end);
                }
                if stroke.track.is_none() {
                    heads.push((stroke.note, hand));
                }
                previous = (count == 1).then_some((hand, start));
                hints.push(HandHint {
                    note: stroke.note,
                    track: stroke.track,
                    start,
                    hand,
                });
            }
        }
        hints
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

/// How close two times or positions must be to count as the same.
const SAME_TIME: f64 = 1e-9;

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
                let (start, _) = timeline.slide_times(note.beat, track);
                for line in geometry::slide_contact_lines(&track.segments) {
                    let paths = timeline.slide_paths(*key, &line, track, note.beat);
                    strokes.push(Stroke {
                        note: note.id,
                        track: Some(index),
                        start,
                        end: paths.last().map_or(start, |(end, _)| *end),
                        is_instant: false,
                        motion: Motion::Along(paths),
                    });
                }
            }
        }
        RingNoteKind::Raw { .. } => {}
    }
}

#[cfg(test)]
mod tests;
