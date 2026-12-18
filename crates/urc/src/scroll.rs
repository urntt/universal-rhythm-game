//! How far notes travel towards a judgment line, from the line's speed events (D245).
//!
//! A note on a line is drawn above it by the distance the line will scroll between now and the note's beat, so
//! previews, editors and players all need the scrolled distance. Speed is in the units RPE and Phira use: at speed 1
//! a note travels [`SPEED_UNIT`] canvas units per second. The speed at a beat is the sum of the line's layers, each
//! read as [`crate::animation::Track`] reads it; a line without speed events does not scroll. As in
//! [`crate::animation`], `bpm_factor` is ignored, as Phira ignores it. An easing expression sees the song's beat and
//! otherwise the default [`crate::expression::Inputs`], so the distance does not depend on how the player plays.
//!
//! [`Scroll::distance`] gives the distance scrolled from beat 0, and [`Scroll::beat_at`] finds the beat at which
//! the line has scrolled a given distance, for placing a note where the pointer is.
//!
//! ```
//! use urg_core::{Rational, TempoMap};
//! use urg_urc::line::{Easing, EasingCurve, Event, EventLayer, EventValue};
//! use urg_urc::scroll::{SPEED_UNIT, Scroll};
//! use urg_urc::Extensions;
//!
//! // Speed 10 from beat 0 on, at 120 BPM: two beats are one second.
//! let speed = Event {
//!     start: Rational::ZERO,
//!     end: Rational::ZERO,
//!     from: EventValue::Number(10.0),
//!     to: EventValue::Number(10.0),
//!     easing: Easing { curve: EasingCurve::Linear, range: None, bezier: None, expression: None },
//!     extensions: Extensions::new(),
//! };
//! let layer = EventLayer { speed: vec![speed], ..EventLayer::default() };
//! let layers = [layer];
//! let tempo = TempoMap::constant(Rational::from(120)).unwrap();
//! let scroll = Scroll::new(&layers, &tempo);
//! let distance = scroll.distance(Rational::from(2));
//! assert!((distance - 10.0 * SPEED_UNIT).abs() < 1e-9);
//! let beat = scroll.beat_at(distance, Rational::ZERO).unwrap();
//! assert!((beat - 2.0).abs() < 1e-9);
//! ```

use urg_core::{Rational, TempoMap};

use crate::animation::Track;
use crate::expression::Inputs;
use crate::line::{DEFAULT_CANVAS_HEIGHT, Easing, EventLayer};

/// How far a note travels per second at speed 1, in canvas units: Phira's ratio between RPE speed and its screen,
/// on the default canvas, [`DEFAULT_CANVAS_HEIGHT`] units high (from prpr's `SPEED_RATIO`).
pub const SPEED_UNIT: f64 = DEFAULT_CANVAS_HEIGHT / 2.0 * (10.0 / 45.0 / 0.831_75);

/// How far one adaptive step may stray, in seconds at speed 1 per beat of the step: halves are read until the two
/// halves agree with the whole this closely. Curves such as `circ_in` have an endless slope at their ends, where a
/// fixed rule is off by pixels; at this tolerance the distance stays within a thousandth of a unit. The check only
/// works on smooth curves, since a bend near a step's end can fool it, so every sharp bend of an easing curve
/// ([`crate::animation::bends`]) is a knot.
const TOLERANCE: f64 = 1e-10;

/// How many times [`Scroll::piece`] may halve a step. Only steps around a sharp bend go this deep.
const DEPTH: u32 = 30;

/// The three-point Gauss–Legendre nodes on -1..1 with their weights.
const GAUSS: [(f64, f64); 3] = [
    (-0.774_596_669_241_483_4, 5.0 / 9.0),
    (0.0, 8.0 / 9.0),
    (0.774_596_669_241_483_4, 5.0 / 9.0),
];

/// Steps per piece in which [`Scroll::beat_at`] looks for the distance, since the speed can change sign inside a
/// piece and the line then passes a distance twice between two knots.
const SCAN: u32 = 32;

/// How close, relative to the distance and at least in canvas units, a turning point of the distance counts as
/// reaching it in [`Scroll::beat_at`].
const TOUCH: f64 = 1e-9;

/// How many halvings [`Scroll::beat_at`] makes; 60 bring any interval of beats well below `f64` precision.
const BISECTIONS: u32 = 60;

/// The distance a judgment line has scrolled, for one line and one tempo map.
///
/// It keeps its own copy of the speed events and the tempo, with their beats as floats, so it can be kept apart from
/// the chart, such as by a renderer that a web page holds on to, and reads them without converting beats on every
/// step of the integration (D296).
#[derive(Debug, Clone)]
pub struct Scroll {
    /// Each layer's numeric speed events, sorted by start.
    tracks: Vec<Vec<Speed>>,
    /// The beats where the speed curve or the tempo may change, sorted, with the distance scrolled at each.
    knots: Vec<(f64, f64)>,
    /// The beat of each tempo change, sorted, with the seconds per beat from it on.
    tempo: Vec<(f64, f64)>,
}

/// A speed event, with its beats as floats.
#[derive(Debug, Clone)]
struct Speed {
    start: f64,
    end: f64,
    from: f64,
    to: f64,
    easing: Easing,
}

impl Scroll {
    /// Reads the speed events of `layers` under `tempo`.
    pub fn new(layers: &[EventLayer], tempo: &TempoMap) -> Self {
        let tracks: Vec<Vec<Speed>> = layers
            .iter()
            .map(|layer| {
                Track::new(&layer.speed)
                    .events()
                    .iter()
                    .map(|&(event, from, to)| Speed {
                        start: event.start.to_f64(),
                        end: event.end.to_f64(),
                        from,
                        to,
                        easing: event.easing.clone(),
                    })
                    .collect()
            })
            .collect();
        let tempo: Vec<(f64, f64)> = tempo
            .changes()
            .iter()
            .map(|change| (change.beat.to_f64(), 60.0 / change.bpm.to_f64()))
            .collect();
        let mut beats: Vec<f64> = vec![0.0];
        for track in &tracks {
            for event in track {
                let (start, end) = (event.start, event.end);
                beats.extend([start, end]);
                // Integration needs a smooth curve between knots, so the curve's sharp bends are knots too.
                beats.extend(
                    event
                        .easing
                        .bends()
                        .into_iter()
                        .map(|share| start + (end - start) * share),
                );
            }
        }
        beats.extend(tempo.iter().map(|&(beat, _)| beat));
        beats.retain(|beat| beat.is_finite());
        beats.sort_by(f64::total_cmp);
        beats.dedup();
        let mut scroll = Self {
            tracks,
            knots: Vec::with_capacity(beats.len()),
            tempo,
        };
        // Distances count from beat 0, which is always a knot.
        let origin = beats.iter().position(|&beat| beat == 0.0).unwrap_or(0);
        let mut knots = vec![(0.0, 0.0); beats.len()];
        for index in origin + 1..beats.len() {
            let (from, to) = (beats[index - 1], beats[index]);
            knots[index] = (to, knots[index - 1].1 + scroll.piece(from, to));
        }
        for index in (0..origin).rev() {
            let (from, to) = (beats[index], beats[index + 1]);
            knots[index] = (from, knots[index + 1].1 - scroll.piece(from, to));
        }
        scroll.knots = knots;
        scroll
    }

    /// The speed at `beat`: the sum of the layers' values, 0 when there are none.
    pub fn speed(&self, beat: f64) -> f64 {
        self.tracks.iter().filter_map(|track| value(track, beat)).sum()
    }

    /// The canvas units scrolled from beat 0 to `beat`, negative before beat 0.
    pub fn distance(&self, beat: Rational) -> f64 {
        self.distance_f64(beat.to_f64())
    }

    /// The beat after `from` at which the line has scrolled `distance` canvas units from beat 0, or `None` when it
    /// never gets there, such as when the speed is 0 from then on or `distance` is not a finite number. Where the
    /// speed is negative for a while, the line can pass the same distance more than once, and the first time after
    /// `from` counts.
    pub fn beat_at(&self, distance: f64, from: Rational) -> Option<f64> {
        if !distance.is_finite() {
            return None;
        }
        let from = from.to_f64();
        let start = self.distance_f64(from);
        if (distance - start).abs() < f64::EPSILON {
            return Some(from);
        }
        let reached = |value: f64| (value - distance) * (start - distance) <= 0.0;
        let mut low = from;
        for &(knot, _) in self.knots.iter().filter(|(beat, _)| *beat > from) {
            let step = (knot - low) / f64::from(SCAN);
            for index in 1..=SCAN {
                let high = if index == SCAN {
                    knot
                } else {
                    low + step * f64::from(index)
                };
                let before = high - step;
                if reached(self.distance_f64(high)) {
                    return Some(self.bisect(before, high, distance));
                }
                // Where the speed changes sign inside the step, the distance turns back there, and may reach
                // `distance` and leave it again between two scanned beats, or only just touch it.
                if let Some(turn) = self.turn(before, high) {
                    let turned = self.distance_f64(turn);
                    if reached(turned) {
                        return Some(self.bisect(before, turn, distance));
                    }
                    if (turned - distance).abs() <= TOUCH * distance.abs().max(1.0) {
                        return Some(turn);
                    }
                }
            }
            low = knot;
        }
        // After the last knot the speed and the tempo stay the same.
        let speed = self.speed(low) * self.seconds_per_beat(low) * SPEED_UNIT;
        let left = distance - self.distance_f64(low);
        if speed == 0.0 || left / speed < 0.0 {
            return None;
        }
        Some(low + left / speed)
    }

    /// The beat between `low` and `high`, two beats with no knot strictly between them, where the speed changes
    /// sign, if it has opposite signs just inside the two ends.
    fn turn(&self, low: f64, high: f64) -> Option<f64> {
        let inset = (high - low) * 1e-9;
        let (mut low, mut high) = (low + inset, high - inset);
        let below = self.speed(low) < 0.0;
        if below == (self.speed(high) < 0.0) || self.speed(low) == 0.0 || self.speed(high) == 0.0 {
            return None;
        }
        for _ in 0..BISECTIONS {
            let middle = f64::midpoint(low, high);
            if (self.speed(middle) < 0.0) == below {
                low = middle;
            } else {
                high = middle;
            }
        }
        Some(f64::midpoint(low, high))
    }

    fn bisect(&self, mut low: f64, mut high: f64, distance: f64) -> f64 {
        let below = self.distance_f64(low) < distance;
        for _ in 0..BISECTIONS {
            let middle = f64::midpoint(low, high);
            if (self.distance_f64(middle) < distance) == below {
                low = middle;
            } else {
                high = middle;
            }
        }
        f64::midpoint(low, high)
    }

    /// The canvas units scrolled from beat 0 to `beat`, as [`Scroll::distance`] gives them for a beat that is a
    /// floating-point number, such as the beat of a frame.
    pub fn distance_f64(&self, beat: f64) -> f64 {
        // The last knot at or before `beat`, or the first knot when `beat` comes before all of them.
        let index = self.knots.partition_point(|(knot, _)| *knot <= beat);
        let (knot, scrolled) = match index {
            0 => self.knots[0],
            index => self.knots[index - 1],
        };
        if beat >= knot {
            scrolled + self.piece(knot, beat)
        } else {
            scrolled - self.piece(beat, knot)
        }
    }

    /// The canvas units scrolled from `from` to `to`, two beats with no knot between them, by adaptive quadrature.
    fn piece(&self, from: f64, to: f64) -> f64 {
        if to <= from {
            return 0.0;
        }
        let whole = self.gauss(from, to);
        self.adapt(from, to, whole, DEPTH) * SPEED_UNIT
    }

    /// The integral of the speed over seconds from `from` to `to` by three-point Gauss–Legendre quadrature, which is
    /// exact for constant and linear speeds and never reads the ends, where the speed or the tempo may jump.
    fn gauss(&self, from: f64, to: f64) -> f64 {
        let (middle, half) = (f64::midpoint(from, to), (to - from) / 2.0);
        let total: f64 = GAUSS
            .iter()
            .map(|&(node, weight)| {
                let beat = middle + node * half;
                weight * self.speed(beat) * self.seconds_per_beat(beat)
            })
            .sum();
        total * half
    }

    /// `whole`, the quadrature of `from` to `to`, made finer until its halves agree with it.
    fn adapt(&self, from: f64, to: f64, whole: f64, depth: u32) -> f64 {
        let middle = f64::midpoint(from, to);
        let (left, right) = (self.gauss(from, middle), self.gauss(middle, to));
        if depth == 0 || (left + right - whole).abs() <= TOLERANCE * (to - from) {
            return left + right;
        }
        self.adapt(from, middle, left, depth - 1) + self.adapt(middle, to, right, depth - 1)
    }

    fn seconds_per_beat(&self, beat: f64) -> f64 {
        let index = self.tempo.partition_point(|&(change, _)| change <= beat);
        self.tempo[index.saturating_sub(1)].1
    }
}

/// The value of a layer's speed `events` at `beat`, as [`Track::value`] gives it for a rational beat.
fn value(events: &[Speed], beat: f64) -> Option<f64> {
    let started = events.partition_point(|event| event.start <= beat);
    let event = match started {
        0 => events.first()?,
        index => &events[index - 1],
    };
    let (start, end, from, to) = (event.start, event.end, event.from, event.to);
    if beat < start {
        return Some(from);
    }
    if beat >= end {
        return Some(to);
    }
    let length = end - start;
    let inputs = Inputs {
        beat,
        ..Inputs::default()
    };
    Some(from + (to - from) * event.easing.apply_with((beat - start) / length, length, inputs))
}

#[cfg(test)]
mod tests;
