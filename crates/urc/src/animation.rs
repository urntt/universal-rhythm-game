//! Evaluating line animations: where a judgment line is, and how it is turned, at a given beat.
//!
//! Players differ in details, so this module follows Phira, the most widely used RPE player:
//!
//! - Before an animation's first event its value is that event's `from`. Between events it keeps the previous
//!   event's `to`, and after the last event the last `to`. A property with no events is 0.
//! - The values of all layers add up.
//! - A child line sits at its parent's position plus its own position turned by the parent's rotation, or plus its
//!   own position unturned when its `offset_axes` is `screen`. It only adds the parent's rotation to its own when
//!   `rotate_with_parent` is set.
//! - `bpm_factor` is ignored, as Phira ignores it.
//!
//! Easing curves use the usual definitions: each `*_out` curve is `1 - in(1 - t)`, and each `*_in_out` curve runs
//! `in` over the first half and `out` over the second.

use std::borrow::Borrow;
use std::collections::BTreeMap;
use std::sync::Arc;

use urg_core::{Diagnostic, Rational};

use crate::document::Chart;
use crate::expression::{Inputs, Variables};
use crate::id::ObjectId;
use crate::line::{Easing, EasingCurve, Event, EventLayer, EventValue, JudgeLine, LinePlayfield, OffsetAxes};

mod appearance;
mod bake;
mod intro;
mod look;

pub use appearance::{ExportLine, appearance_lines};
pub use bake::{BAKE_STEPS_PER_BEAT, bake_expressions, expression_loss, reactive_events, reactive_loss};
pub use intro::{IntroPolicy, line_intro};
pub use look::{ColorTrack, LineLook, TextTrack, look, look_with, tween_text};

/// Returns how many of `chart`'s lines follow a parent along the screen's axes ([`OffsetAxes::Screen`]). Formats
/// that always turn a child's offset with its parent can't hold them.
pub fn screen_offset_lines(chart: &Chart) -> usize {
    chart
        .lines
        .iter()
        .flat_map(|playfield| &playfield.lines)
        .filter(|line| line.parent.is_some() && line.offset_axes == OffsetAxes::Screen)
        .count()
}

/// The warning a writer adds when `count` lines follow their parent along the screen's axes
/// ([`screen_offset_lines`]): code `{prefix}.export.offset_axes`, naming the format as `format`.
pub fn screen_offset_loss(prefix: &str, format: &str, count: usize) -> Diagnostic {
    Diagnostic::warning(
        format!("{prefix}.export.offset_axes"),
        format!(
            "{count} line(s) keep their offset from the parent line along the screen's axes, which {format} can't; \
             their offset now turns as the parent turns"
        ),
    )
}

/// Returns how many of `chart`'s lines are judged somewhere other than where they are drawn (they have
/// `judge_layers`). Formats with one motion per line can't hold them.
pub fn judge_motion_lines(chart: &Chart) -> usize {
    chart
        .lines
        .iter()
        .flat_map(|playfield| &playfield.lines)
        .filter(|line| line.judge_layers.is_some())
        .count()
}

/// The warning a writer adds when `count` lines move differently for judgment ([`judge_motion_lines`]): code
/// `{prefix}.export.judge_motion`, naming the format as `format`.
pub fn judge_motion_loss(prefix: &str, format: &str, count: usize) -> Diagnostic {
    Diagnostic::warning(
        format!("{prefix}.export.judge_motion"),
        format!(
            "{count} line(s) are judged somewhere other than where they are drawn, which {format} can't hold; they \
             were written as drawn, so notes are judged there"
        ),
    )
}

/// How deep a chain of parent lines is followed. Deeper chains, and cycles, stop here.
const MAX_PARENT_DEPTH: usize = 64;

fn bounce_out(t: f64) -> f64 {
    const N: f64 = 7.5625;
    const D: f64 = 2.75;
    if t < 1.0 / D {
        N * t * t
    } else if t < 2.0 / D {
        let t = t - 1.5 / D;
        N * t * t + 0.75
    } else if t < 2.5 / D {
        let t = t - 2.25 / D;
        N * t * t + 0.9375
    } else {
        let t = t - 2.625 / D;
        N * t * t + 0.984_375
    }
}

/// The `*_in` form of a curve family.
fn ease_in(family: EasingCurve, t: f64) -> f64 {
    use std::f64::consts::PI;
    match family {
        EasingCurve::SineIn => 1.0 - (t * PI / 2.0).cos(),
        EasingCurve::QuadIn => t.powi(2),
        EasingCurve::CubicIn => t.powi(3),
        EasingCurve::QuartIn => t.powi(4),
        EasingCurve::QuintIn => t.powi(5),
        EasingCurve::ExpoIn => {
            if t <= 0.0 {
                0.0
            } else {
                2f64.powf(10.0 * t - 10.0)
            }
        }
        EasingCurve::CircIn => 1.0 - (1.0 - t * t).max(0.0).sqrt(),
        EasingCurve::BackIn => {
            const C1: f64 = 1.701_58;
            (C1 + 1.0) * t.powi(3) - C1 * t.powi(2)
        }
        EasingCurve::ElasticIn => {
            if t <= 0.0 || t >= 1.0 {
                t
            } else {
                let c4 = 2.0 * PI / 3.0;
                -(2f64.powf(10.0 * t - 10.0)) * ((t * 10.0 - 10.75) * c4).sin()
            }
        }
        EasingCurve::BounceIn => 1.0 - bounce_out(1.0 - t),
        _ => t,
    }
}

/// Returns the eased progress of `curve` at `t`, where `t` is clamped to 0–1.
///
/// Every curve gives exactly 0 at 0 and exactly 1 at 1. The formulas reach them only up to rounding (an out curve at
/// 0 is `1 − (1 − cos(π / 2))`, about 1e-16), which an event's start value would gain each time it is written and read
/// back (D387).
pub fn ease(curve: EasingCurve, t: f64) -> f64 {
    use EasingCurve as C;
    if t <= 0.0 {
        return 0.0;
    }
    if t >= 1.0 {
        return 1.0;
    }
    let (family, shape) = match curve {
        C::Linear => return t,
        C::SineIn | C::SineOut | C::SineInOut => (C::SineIn, curve),
        C::QuadIn | C::QuadOut | C::QuadInOut => (C::QuadIn, curve),
        C::CubicIn | C::CubicOut | C::CubicInOut => (C::CubicIn, curve),
        C::QuartIn | C::QuartOut | C::QuartInOut => (C::QuartIn, curve),
        C::QuintIn | C::QuintOut | C::QuintInOut => (C::QuintIn, curve),
        C::ExpoIn | C::ExpoOut | C::ExpoInOut => (C::ExpoIn, curve),
        C::CircIn | C::CircOut | C::CircInOut => (C::CircIn, curve),
        C::BackIn | C::BackOut | C::BackInOut => (C::BackIn, curve),
        C::ElasticIn | C::ElasticOut | C::ElasticInOut => (C::ElasticIn, curve),
        C::BounceIn | C::BounceOut | C::BounceInOut => (C::BounceIn, curve),
    };
    let is_out = matches!(
        shape,
        C::SineOut
            | C::QuadOut
            | C::CubicOut
            | C::QuartOut
            | C::QuintOut
            | C::ExpoOut
            | C::CircOut
            | C::BackOut
            | C::ElasticOut
            | C::BounceOut
    );
    if shape == family {
        ease_in(family, t)
    } else if is_out {
        1.0 - ease_in(family, 1.0 - t)
    } else if t < 0.5 {
        ease_in(family, 2.0 * t) / 2.0
    } else {
        1.0 - ease_in(family, 2.0 - 2.0 * t) / 2.0
    }
}

/// The progress values strictly between 0 and 1 where `curve` bends sharply, its slope jumping (D245): the middle of
/// every in-out curve and the bounces of the bounce curves. Elsewhere the curves are smooth, which numerical
/// integration relies on.
pub fn bends(curve: EasingCurve) -> Vec<f64> {
    use EasingCurve as C;
    const D: f64 = 2.75;
    // Where `bounce_out` starts a new bounce; the bounce curves are built from it.
    let bounces = [1.0 / D, 2.0 / D, 2.5 / D];
    let base: Vec<f64> = match curve {
        C::BounceIn | C::BounceOut | C::BounceInOut => bounces.iter().map(|bounce| 1.0 - bounce).collect(),
        _ => Vec::new(),
    };
    let mut bends: Vec<f64> = match curve {
        C::SineInOut
        | C::QuadInOut
        | C::CubicInOut
        | C::QuartInOut
        | C::QuintInOut
        | C::ExpoInOut
        | C::CircInOut
        | C::BackInOut
        | C::ElasticInOut
        | C::BounceInOut => base
            .iter()
            .map(|bend| bend / 2.0)
            .chain([0.5])
            .chain(base.iter().map(|bend| 1.0 - bend / 2.0))
            .collect(),
        C::BounceOut => base.iter().map(|bend| 1.0 - bend).collect(),
        _ => base,
    };
    bends.sort_by(f64::total_cmp);
    bends
}

/// Evaluates a cubic Bézier easing with control points `(x1, y1)` and `(x2, y2)` at input `x`.
///
/// The curve starts at 0 and ends at 1 exactly, as in Phira and CSS. A control point whose x leaves 0–1 would let x
/// turn back, so that one input has several outputs, some of them far off; its x is held to 0–1 instead, which keeps
/// the curve a function of its input, as CSS requires of `cubic-bezier` (D386).
fn bezier(points: [f64; 4], x: f64) -> f64 {
    if x <= 0.0 {
        return 0.0;
    }
    if x >= 1.0 {
        return 1.0;
    }
    let [x1, y1, x2, y2] = points;
    let (x1, x2) = (x1.clamp(0.0, 1.0), x2.clamp(0.0, 1.0));
    let coordinate = |p1: f64, p2: f64, s: f64| {
        let r = 1.0 - s;
        3.0 * r * r * s * p1 + 3.0 * r * s * s * p2 + s * s * s
    };
    // The x coordinate of a valid easing curve grows with the parameter, so bisection finds it.
    let (mut low, mut high) = (0.0, 1.0);
    for _ in 0..64 {
        let middle = f64::midpoint(low, high);
        if coordinate(x1, x2, middle) < x {
            low = middle;
        } else {
            high = middle;
        }
    }
    coordinate(y1, y2, f64::midpoint(low, high))
}

impl Easing {
    /// Returns the eased progress at `t`, where `t` is clamped to 0–1, for an event one beat long. Use
    /// [`Easing::apply_over`] when the event's length is known, since an [`Easing::expression`] can depend on it.
    pub fn apply(&self, t: f64) -> f64 {
        self.apply_over(t, 1.0)
    }

    /// The shares of an event, strictly between 0 and 1, where this easing bends sharply ([`bends`]), after its
    /// [`Easing::range`]. A Bézier curve is smooth and an expression unknown, so both give none.
    pub fn bends(&self) -> Vec<f64> {
        if self.bezier.is_some() || self.expression.is_some() {
            return Vec::new();
        }
        let [low, high] = self.range.unwrap_or([0.0, 1.0]);
        if (high - low).abs() <= f64::EPSILON {
            return Vec::new();
        }
        let mut shares: Vec<f64> = bends(self.curve)
            .into_iter()
            .map(|bend| (bend - low) / (high - low))
            .filter(|share| *share > 0.0 && *share < 1.0)
            .collect();
        shares.sort_by(f64::total_cmp);
        shares
    }

    /// Returns the eased progress at `t`, where `t` is clamped to 0–1, for an event `length` beats long, with the
    /// default [`Inputs`]. Use [`Easing::apply_with`] when the song's beat and the state of play are known.
    pub fn apply_over(&self, t: f64, length: f64) -> f64 {
        self.apply_with(t, length, Inputs::default())
    }

    /// Returns the eased progress at `t`, where `t` is clamped to 0–1, for an event `length` beats long, while the
    /// song and the game are as `inputs` says. Only an [`Easing::expression`] reads `inputs`.
    pub fn apply_with(&self, t: f64, length: f64, inputs: Inputs) -> f64 {
        let t = t.clamp(0.0, 1.0);
        if let Some(value) = self.expression.as_ref().and_then(|expression| {
            expression.eval(Variables {
                p: t,
                t: t * length,
                d: length,
                inputs,
            })
        }) {
            return value;
        }
        // The ends are exact (D387), also with a range, where `low + (high - low) * t` need not give `high` back.
        if t <= 0.0 {
            return 0.0;
        }
        if t >= 1.0 {
            return 1.0;
        }
        let curve = |x: f64| match self.bezier {
            Some(points) => bezier(points, x),
            None => ease(self.curve, x),
        };
        match self.range {
            Some([low, high]) if (high - low).abs() > f64::EPSILON => {
                let (from, to) = (curve(low), curve(high));
                if (to - from).abs() <= f64::EPSILON {
                    t
                } else {
                    (curve(low + (high - low) * t) - from) / (to - from)
                }
            }
            _ => curve(t),
        }
    }
}

fn number(value: &EventValue) -> Option<f64> {
    match value {
        EventValue::Number(number) => Some(*number),
        _ => None,
    }
}

/// Returns the value of one animation at `beat`, or `None` when it has no numeric events.
pub fn number_at(events: &[Event], beat: Rational) -> Option<f64> {
    Track::new(events).value(beat, false)
}

/// The numeric events of one animation sorted by start, for reading many values from the same events.
///
/// Values follow [`number_at`]: the latest event that has started decides the value.
///
/// # Examples
///
/// ```
/// use urg_core::Rational;
/// use urg_urc::Extensions;
/// use urg_urc::animation::Track;
/// use urg_urc::line::{Easing, EasingCurve, Event, EventValue};
///
/// let events = [Event {
///     start: Rational::ZERO,
///     end: Rational::from_integer(2),
///     from: EventValue::Number(0.0),
///     to: EventValue::Number(10.0),
///     easing: Easing { curve: EasingCurve::Linear, range: None, bezier: None, expression: None },
///     extensions: Extensions::new(),
/// }];
/// let track = Track::new(&events);
/// assert_eq!(track.value(Rational::ONE, false), Some(5.0));
/// // Just before beat 2 the event has nearly finished; at beat 2 it has.
/// assert_eq!(track.value(Rational::from_integer(2), true), Some(10.0));
/// ```
#[derive(Debug, Clone)]
pub struct Track<'a> {
    events: Vec<(&'a Event, f64, f64)>,
}

impl<'a> Track<'a> {
    /// Collects the events with numeric values, sorted by start.
    pub fn new(events: &'a [Event]) -> Self {
        let mut events: Vec<(&Event, f64, f64)> = events
            .iter()
            .filter_map(|event| Some((event, number(&event.from)?, number(&event.to)?)))
            .collect();
        events.sort_by_key(|(event, _, _)| event.start);
        Self { events }
    }

    /// The numeric events, sorted by start, each with its `from` and `to` values.
    pub fn events(&self) -> &[(&'a Event, f64, f64)] {
        &self.events
    }

    /// The event deciding the value at `beat`: the last one starting at or before it (strictly before it when
    /// `before` is set), or the first event when none has started.
    pub fn current(&self, beat: Rational, before: bool) -> Option<&(&'a Event, f64, f64)> {
        current(&self.events, beat, before)
    }

    /// The value at `beat`, or, when `before` is set, the value an instant before it, so that an event starting
    /// exactly at `beat` does not count yet. `None` when there are no numeric events.
    pub fn value(&self, beat: Rational, before: bool) -> Option<f64> {
        self.value_with(beat, before, Inputs::default())
    }

    /// The value at `beat` as [`Track::value`] gives it, while the game is as `inputs` says. The song's beat in
    /// `inputs` is replaced with `beat`.
    pub fn value_with(&self, beat: Rational, before: bool, inputs: Inputs) -> Option<f64> {
        value_with(&self.events, beat, before, inputs)
    }
}

/// The event of `events`, sorted by start, that decides the value at `beat`, as [`Track::current`] picks it.
fn current<E: Borrow<Event>>(events: &[(E, f64, f64)], beat: Rational, before: bool) -> Option<&(E, f64, f64)> {
    let started = events.partition_point(|(event, _, _)| {
        if before {
            event.borrow().start < beat
        } else {
            event.borrow().start <= beat
        }
    });
    match started {
        0 => events.first(),
        index => events.get(index - 1),
    }
}

/// The value of `events`, sorted by start, at `beat`, as [`Track::value_with`] gives it.
fn value_with<E: Borrow<Event>>(events: &[(E, f64, f64)], beat: Rational, before: bool, inputs: Inputs) -> Option<f64> {
    let (event, from, to) = current(events, beat, before)?;
    let (event, from, to) = (event.borrow(), *from, *to);
    // An event that has not started gives its start value; with `before`, one starting at `beat` has not.
    if beat < event.start || (before && beat == event.start) {
        return Some(from);
    }
    if beat >= event.end {
        return Some(to);
    }
    let length = event.end.checked_sub(event.start).ok();
    let progress = beat
        .checked_sub(event.start)
        .ok()
        .and_then(|elapsed| length.and_then(|length| elapsed.checked_div(length).ok()))
        .map_or(1.0, Rational::to_f64);
    let length = length.map_or(1.0, Rational::to_f64);
    let inputs = Inputs {
        beat: beat.to_f64(),
        ..inputs
    };
    Some(from + (to - from) * event.easing.apply_with(progress, length, inputs))
}

// Even with equal endpoints an expression may evaluate to a non-number, so it still needs checking.
fn interpolates(event: &Event, from: f64, to: f64) -> bool {
    from != to || event.easing.expression.is_some()
}

/// The first beat after `beat` at which the value of `events`, sorted by start, may differ from its value at `beat`:
/// `beat` itself while an event is changing the value there, and `None` when the value never changes again. The
/// value is the same at every beat from `beat` up to, but not including, the beat returned.
fn still_until<E: Borrow<Event>>(events: &[(E, f64, f64)], beat: Rational) -> Option<Rational> {
    let started = events.partition_point(|(event, _, _)| event.borrow().start <= beat);
    let (value, next) = match started {
        0 => (events.first()?.1, 0),
        index => {
            let (event, from, to) = &events[index - 1];
            let event = event.borrow();
            if beat < event.end {
                if interpolates(event, *from, *to) {
                    return Some(beat);
                }
                (*from, index)
            } else {
                (*to, index)
            }
        }
    };
    // Exactly equal values: an event from and to the value held keeps it, whatever its easing.
    #[expect(
        clippy::float_cmp,
        reason = "an event that keeps the value has exactly the value at both ends"
    )]
    let changes = |&&(ref event, from, to): &&(E, f64, f64)| {
        from != value || to != value || event.borrow().easing.expression.is_some()
    };
    events[next..]
        .iter()
        .find(changes)
        .map(|(event, _, _)| event.borrow().start)
}

/// A [`Track`] that keeps its own copy of the events, so that a [`Poser`] does not borrow the playfield it poses.
#[derive(Debug, Clone)]
struct OwnedTrack {
    events: Vec<(Event, f64, f64)>,
}

impl OwnedTrack {
    fn new(events: &[Event]) -> Self {
        let events = Track::new(events)
            .events
            .into_iter()
            .map(|(event, from, to)| (event.clone(), from, to))
            .collect();
        Self { events }
    }
}

/// The value of one property summed over a line's event layers, from tracks built once per line.
fn layered(tracks: &[OwnedTrack], beat: Rational, inputs: Inputs) -> f64 {
    tracks
        .iter()
        .filter_map(|track| value_with(&track.events, beat, false, inputs))
        .sum()
}

/// One set of position and rotation tracks, one of each per event layer.
#[derive(Debug, Clone)]
struct MotionTracks {
    move_x: Vec<OwnedTrack>,
    move_y: Vec<OwnedTrack>,
    rotate: Vec<OwnedTrack>,
}

impl MotionTracks {
    fn new(layers: &[EventLayer]) -> Self {
        let tracks =
            |pick: fn(&EventLayer) -> &[Event]| layers.iter().map(|layer| OwnedTrack::new(pick(layer))).collect();
        Self {
            move_x: tracks(|layer| &layer.move_x),
            move_y: tracks(|layer| &layer.move_y),
            rotate: tracks(|layer| &layer.rotate),
        }
    }

    fn pose(&self, beat: Rational, inputs: Inputs) -> LinePose {
        LinePose {
            x: layered(&self.move_x, beat, inputs),
            y: layered(&self.move_y, beat, inputs),
            rotation: layered(&self.rotate, beat, inputs),
        }
    }

    fn tracks(&self) -> impl Iterator<Item = &OwnedTrack> {
        [&self.move_x, &self.move_y, &self.rotate].into_iter().flatten()
    }
}

/// One line's tracks: where it is drawn, and where it is judged when that differs, with how it follows its parent.
#[derive(Debug, Clone)]
struct LineTracks {
    drawn: MotionTracks,
    judged: Option<MotionTracks>,
    /// The index of the parent line, when it has one that exists.
    parent: Option<usize>,
    offset_axes: OffsetAxes,
    rotate_with_parent: bool,
}

impl LineTracks {
    fn new(line: &JudgeLine, by_id: &BTreeMap<ObjectId, usize>) -> Self {
        Self {
            drawn: MotionTracks::new(&line.layers),
            judged: line.judge_layers.as_deref().map(MotionTracks::new),
            parent: line.parent.and_then(|id| by_id.get(&id).copied()),
            offset_axes: line.offset_axes,
            rotate_with_parent: line.rotate_with_parent,
        }
    }
}

/// Where a line is and how it is turned.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct LinePose {
    /// The horizontal position of the line's center, in canvas units.
    pub x: f64,
    /// The vertical position of the line's center, in canvas units.
    pub y: f64,
    /// The rotation in degrees, clockwise.
    pub rotation: f64,
}

impl LinePose {
    /// Turns a vector by this pose's rotation (clockwise, with `y` up).
    fn turn(self, x: f64, y: f64) -> (f64, f64) {
        let (sin, cos) = self.rotation.to_radians().sin_cos();
        (x * cos + y * sin, -x * sin + y * cos)
    }

    /// Returns where a point at `position_x` along the line is on the canvas.
    pub fn point_along(self, position_x: f64) -> (f64, f64) {
        self.point(position_x, 0.0)
    }

    /// Returns where the point `along` the line from its center and `above` it, negative below, is on the canvas:
    /// the inverse of [`LinePose::local`].
    pub fn point(self, along: f64, above: f64) -> (f64, f64) {
        let (dx, dy) = self.turn(along, above);
        (self.x + dx, self.y + dy)
    }

    /// Returns where the canvas point `x`, `y` is relative to the line (D246): how far along the line from its
    /// center, and how far above it, negative below. The inverse of [`LinePose::point_along`] for points on the line.
    pub fn local(self, x: f64, y: f64) -> (f64, f64) {
        let (dx, dy) = (x - self.x, y - self.y);
        let (sin, cos) = self.rotation.to_radians().sin_cos();
        // `turn` is a rotation, so turning back is its transpose.
        (dx * cos - dy * sin, dx * sin + dy * cos)
    }
}

/// Computes line poses, following parent lines.
///
/// The events of every line are sorted once, when the poser is made, so posing many notes does not sort them again
/// for each note. The poser keeps its own copy of the motion events, so it can outlive the playfield, as a judge that
/// keeps it does (D287).
#[derive(Debug, Clone)]
pub struct Poser {
    tracks: Arc<[LineTracks]>,
    vertical: f64,
}

impl Poser {
    /// Prepares to pose the lines of a playfield.
    pub fn new(lines: &LinePlayfield) -> Self {
        let by_id: BTreeMap<ObjectId, usize> = lines
            .lines
            .iter()
            .enumerate()
            .map(|(index, line)| (line.id, index))
            .collect();
        let tracks = lines.lines.iter().map(|line| LineTracks::new(line, &by_id)).collect();
        Self { tracks, vertical: 1.0 }
    }

    /// Scale local vertical translations before parent rotation, including separate judgment motion.
    /// This is an absolute factor from the chart coordinates. An invalid factor leaves the pose unchanged.
    #[must_use]
    pub fn with_vertical_scale(mut self, factor: f64) -> Self {
        if factor.is_finite() && factor > 0.0 {
            self.vertical = factor;
        }
        self
    }

    /// The current local vertical scale, one for the original canvas.
    pub fn vertical_scale(&self) -> f64 {
        self.vertical
    }

    /// Returns the pose of the line at `index` at `beat`, or the default pose if there is no such line.
    pub fn pose(&self, index: usize, beat: Rational) -> LinePose {
        self.pose_with(index, beat, Inputs::default())
    }

    /// Returns the pose of the line at `index` at `beat` while the game is as `inputs` says, for lines whose easing
    /// reacts to play.
    pub fn pose_with(&self, index: usize, beat: Rational, inputs: Inputs) -> LinePose {
        self.pose_at_depth(index, beat, inputs, false, 0)
    }

    /// Returns where the line at `index` is for judgment at `beat`: its `judge_layers` when it has them, otherwise
    /// where it is drawn. A child follows where its parent is judged.
    pub fn judge_pose(&self, index: usize, beat: Rational) -> LinePose {
        self.judge_pose_with(index, beat, Inputs::default())
    }

    /// Returns where the line at `index` is for judgment at `beat` while the game is as `inputs` says.
    pub fn judge_pose_with(&self, index: usize, beat: Rational, inputs: Inputs) -> LinePose {
        self.pose_at_depth(index, beat, inputs, true, 0)
    }

    /// The first beat after `beat` at which the line at `index` may be judged somewhere else than at `beat`, through
    /// its own motion or a parent's (D291): `beat` itself while it is moving, and `None` when it stays where it is.
    /// [`Poser::judge_pose`] gives the same pose at every beat from `beat` up to, but not including, the beat returned,
    /// so a judge can skip checks of touches held still on a line that does not move.
    #[must_use]
    pub fn judge_pose_still_until(&self, index: usize, beat: Rational) -> Option<Rational> {
        self.judge_tracks(index)
            .filter_map(|track| still_until(&track.events, beat))
            .min()
    }

    /// Non-overlapping half-open beat intervals in which the judgment pose may be interpolating. A later event on
    /// the same track takes over even before its predecessor ends. Zero-length jumps are left out because no
    /// intermediate samples are needed. A child includes its parents' motion, using the same tracks as
    /// [`Self::judge_pose_still_until`].
    ///
    /// Sorts the moving events once per call. Cache the result when checking many notes on the same line.
    #[must_use]
    pub fn judge_motion_spans(&self, index: usize) -> Vec<(Rational, Rational)> {
        let mut spans = Vec::new();
        for track in self.judge_tracks(index) {
            for (i, (event, from, to)) in track.events.iter().enumerate() {
                let end = track
                    .events
                    .get(i + 1)
                    .map_or(event.end, |next| next.0.start.min(event.end));
                if event.start < end && interpolates(event, *from, *to) {
                    spans.push((event.start, end));
                }
            }
        }
        spans.sort_unstable();
        let mut merged: Vec<(Rational, Rational)> = Vec::new();
        for (start, end) in spans {
            if let Some(last) = merged.last_mut()
                && start <= last.1
            {
                last.1 = last.1.max(end);
            } else {
                merged.push((start, end));
            }
        }
        merged
    }

    fn judge_tracks(&self, index: usize) -> impl Iterator<Item = &OwnedTrack> {
        std::iter::successors(Some(index), |&i| {
            self.tracks.get(i)?.parent.filter(|&parent| parent != i)
        })
        .take(MAX_PARENT_DEPTH + 1)
        .map_while(|i| self.tracks.get(i))
        .flat_map(|line| line.judged.as_ref().unwrap_or(&line.drawn).tracks())
    }

    fn pose_at_depth(&self, index: usize, beat: Rational, inputs: Inputs, judged: bool, depth: usize) -> LinePose {
        let Some(tracks) = self.tracks.get(index) else {
            return LinePose::default();
        };
        let motion = match &tracks.judged {
            Some(judged_tracks) if judged => judged_tracks,
            _ => &tracks.drawn,
        };
        let mut own = motion.pose(beat, inputs);
        own.y *= self.vertical;
        match tracks.parent {
            Some(parent) if depth < MAX_PARENT_DEPTH && parent != index => {
                let base = self.pose_at_depth(parent, beat, inputs, judged, depth + 1);
                let (x, y) = base.point_along(0.0);
                let (dx, dy) = match tracks.offset_axes {
                    OffsetAxes::Parent => base.turn(own.x, own.y),
                    OffsetAxes::Screen => (own.x, own.y),
                };
                LinePose {
                    x: x + dx,
                    y: y + dy,
                    rotation: own.rotation + if tracks.rotate_with_parent { base.rotation } else { 0.0 },
                }
            }
            _ => own,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::extension::Extensions;
    use crate::line::{EventLayer, ExtendedEvents};

    fn beat(value: i64) -> Rational {
        Rational::from(value)
    }

    fn event(start: i64, end: i64, from: f64, to: f64, curve: EasingCurve) -> Event {
        Event {
            start: beat(start),
            end: beat(end),
            from: EventValue::Number(from),
            to: EventValue::Number(to),
            easing: Easing {
                curve,
                range: None,
                bezier: None,
                expression: None,
            },
            extensions: Extensions::new(),
        }
    }

    fn line(id: u64, layers: Vec<EventLayer>) -> JudgeLine {
        JudgeLine {
            attach_ui: None,
            id: ObjectId(id),
            name: String::new(),
            texture: None,
            parent: None,
            rotate_with_parent: false,
            offset_axes: Default::default(),
            z_order: 0,
            is_cover: true,
            bpm_factor: 1.0,
            layers,
            judge_layers: None,
            extended: ExtendedEvents::default(),
            controls: Default::default(),
            notes: Vec::new(),
            extensions: Extensions::new(),
        }
    }

    #[test]
    fn values_just_before_a_beat_ignore_events_starting_there() {
        let events = [
            event(2, 2, 5.0, 7.0, EasingCurve::Linear),
            event(4, 6, 0.0, 10.0, EasingCurve::Linear),
        ];
        let track = Track::new(&events);
        assert_eq!(track.events().len(), 2);
        // A jump at the very first event: before it the value is its start, at it the end.
        assert_eq!(track.value(beat(2), true), Some(5.0));
        assert_eq!(track.value(beat(2), false), Some(7.0));
        assert_eq!(track.value(beat(1), false), Some(5.0));
        // Just before the second event the first one's end holds.
        assert_eq!(track.value(beat(4), true), Some(7.0));
        assert_eq!(track.value(beat(5), true), Some(5.0));
        assert_eq!(track.value(beat(6), true), Some(10.0));
        assert_eq!(number_at(&events, beat(3)), Some(7.0));
        assert_eq!(Track::new(&[]).value(beat(0), true), None);
    }

    #[test]
    fn every_curve_starts_at_zero_and_ends_at_one() {
        use EasingCurve as C;
        for curve in [
            C::Linear,
            C::SineIn,
            C::SineOut,
            C::SineInOut,
            C::QuadIn,
            C::QuadOut,
            C::QuadInOut,
            C::CubicIn,
            C::CubicOut,
            C::CubicInOut,
            C::QuartIn,
            C::QuartOut,
            C::QuartInOut,
            C::QuintIn,
            C::QuintOut,
            C::QuintInOut,
            C::ExpoIn,
            C::ExpoOut,
            C::ExpoInOut,
            C::CircIn,
            C::CircOut,
            C::CircInOut,
            C::BackIn,
            C::BackOut,
            C::BackInOut,
            C::ElasticIn,
            C::ElasticOut,
            C::ElasticInOut,
            C::BounceIn,
            C::BounceOut,
            C::BounceInOut,
        ] {
            // Exactly, so that an event starts from its `from` and ends at its `to` with nothing added (D387).
            assert_eq!(ease(curve, 0.0), 0.0, "{curve:?}");
            assert_eq!(ease(curve, 1.0), 1.0, "{curve:?}");
        }
        assert!((ease(C::QuadIn, 0.5) - 0.25).abs() < 1e-12);
        assert!((ease(C::QuadOut, 0.5) - 0.75).abs() < 1e-12);
        assert!((ease(C::QuadInOut, 0.25) - 0.125).abs() < 1e-12);
        assert!(ease(C::BackIn, 0.2) < 0.0, "back curves overshoot");
    }

    #[test]
    fn ranges_and_bezier_curves_reshape_the_easing() {
        let half = Easing {
            curve: EasingCurve::QuadIn,
            range: Some([0.5, 1.0]),
            bezier: None,
            expression: None,
        };
        // quad over 0.5..1 rescaled: (0.75² − 0.25) / 0.75 at the middle.
        assert!((half.apply(0.5) - (0.5625 - 0.25) / 0.75).abs() < 1e-12);
        let straight = Easing {
            curve: EasingCurve::Linear,
            range: None,
            bezier: Some([1.0 / 3.0, 1.0 / 3.0, 2.0 / 3.0, 2.0 / 3.0]),
            expression: None,
        };
        assert!((straight.apply(0.3) - 0.3).abs() < 1e-9);
    }

    #[test]
    fn bezier_curves_start_and_end_exactly_even_when_their_x_leaves_the_square() {
        let wild = Easing {
            curve: EasingCurve::Linear,
            range: None,
            bezier: Some([0.1, 0.2, -3.2e8, -3.6e24]),
            expression: None,
        };
        assert_eq!(wild.apply(0.0), 0.0);
        assert_eq!(wild.apply(1.0), 1.0);
        // The x of each control point is held to 0–1, so the curve is the one with x2 = 0 and stays finite.
        let held = Easing {
            bezier: Some([0.1, 0.2, 0.0, -3.6e24]),
            ..wild.clone()
        };
        for step in 1..10 {
            let t = f64::from(step) / 10.0;
            assert_eq!(wild.apply(t), held.apply(t), "at {t}");
            assert!(wild.apply(t).is_finite(), "at {t}");
        }
        let edges = Easing {
            bezier: Some([0.0, 5.0, 1.0, -4.0]),
            ..wild
        };
        assert_eq!(edges.apply(0.0), 0.0);
        assert_eq!(edges.apply(1.0), 1.0);
    }

    #[test]
    fn a_range_far_from_the_curve_still_starts_and_ends_exactly() {
        let far = Easing {
            curve: EasingCurve::SineOut,
            range: Some([-200_066_200.0, 0.8]),
            bezier: None,
            expression: None,
        };
        assert_eq!(far.apply(0.0), 0.0);
        assert_eq!(far.apply(1.0), 1.0);
    }

    #[test]
    fn reactive_easings_follow_the_song_and_the_game() {
        let mut shake = event(0, 8, 0.0, 10.0, EasingCurve::Linear);
        shake.easing.expression = Some(crate::expression::Expression::parse("exp(-hit * 4) + b / 100"));
        let parent = line(
            1,
            vec![EventLayer {
                move_x: vec![shake],
                ..EventLayer::default()
            }],
        );
        let playfield = LinePlayfield {
            lines: vec![parent],
            ..LinePlayfield::default()
        };
        let poser = Poser::new(&playfield);
        // With nothing hit only the song's beat moves it: beat 2 gives 0.02 of the way.
        assert!((poser.pose(0, beat(2)).x - 0.2).abs() < 1e-9);
        let just_hit = Inputs {
            hit: 0.0,
            // The beat is the one posed, whatever the inputs say.
            beat: 99.0,
            ..Inputs::default()
        };
        assert!((poser.pose_with(0, beat(2), just_hit).x - 10.2).abs() < 1e-9);
        let track = Track::new(&playfield.lines[0].layers[0].move_x);
        assert_eq!(track.value(beat(9), false), Some(10.0));
    }

    #[test]
    fn values_hold_before_between_and_after_events() {
        let events = [
            event(2, 4, 10.0, 20.0, EasingCurve::Linear),
            event(6, 8, 0.0, -20.0, EasingCurve::Linear),
        ];
        assert_eq!(number_at(&events, beat(0)), Some(10.0));
        assert_eq!(number_at(&events, beat(3)), Some(15.0));
        assert_eq!(number_at(&events, beat(5)), Some(20.0));
        assert_eq!(number_at(&events, beat(7)), Some(-10.0));
        assert_eq!(number_at(&events, beat(9)), Some(-20.0));
        assert_eq!(number_at(&[], beat(1)), None);
    }

    #[test]
    fn layers_add_up_and_children_follow_their_parent() {
        let parent = line(
            1,
            vec![
                EventLayer {
                    move_x: vec![event(0, 0, 100.0, 100.0, EasingCurve::Linear)],
                    rotate: vec![event(0, 0, 90.0, 90.0, EasingCurve::Linear)],
                    ..EventLayer::default()
                },
                EventLayer {
                    move_x: vec![event(0, 0, 50.0, 50.0, EasingCurve::Linear)],
                    ..EventLayer::default()
                },
            ],
        );
        let mut child = line(
            2,
            vec![EventLayer {
                move_x: vec![event(0, 0, 10.0, 10.0, EasingCurve::Linear)],
                ..EventLayer::default()
            }],
        );
        child.parent = Some(ObjectId(1));
        let mut turning = child.clone();
        turning.id = ObjectId(3);
        turning.rotate_with_parent = true;
        let playfield = LinePlayfield {
            lines: vec![parent, child, turning],
            ..LinePlayfield::default()
        };
        let poser = Poser::new(&playfield);

        let parent = poser.pose(0, beat(1));
        assert!((parent.x - 150.0).abs() < 1e-9);
        // A clockwise quarter turn points the parent's x axis down, so the child sits below it.
        let child = poser.pose(1, beat(1));
        assert!((child.x - 150.0).abs() < 1e-9 && (child.y + 10.0).abs() < 1e-9);
        assert!(child.rotation.abs() < 1e-9);
        let turning = poser.pose(2, beat(1));
        assert!((turning.rotation - 90.0).abs() < 1e-9);
        let (x, y) = turning.point_along(20.0);
        assert!((x - 150.0).abs() < 1e-9 && (y + 30.0).abs() < 1e-9);
    }

    #[test]
    fn stretched_local_translations_turn_with_the_parent_but_screen_offsets_do_not() {
        let step = |value| vec![event(0, 0, value, value, EasingCurve::Linear)];
        let parent = line(
            1,
            vec![EventLayer {
                move_y: step(100.0),
                rotate: step(90.0),
                ..EventLayer::default()
            }],
        );
        let mut child = line(
            2,
            vec![EventLayer {
                move_x: step(10.0),
                move_y: step(20.0),
                ..EventLayer::default()
            }],
        );
        child.parent = Some(ObjectId(1));
        child.judge_layers = Some(vec![EventLayer {
            move_y: step(30.0),
            ..EventLayer::default()
        }]);
        let mut fixed = child.clone();
        fixed.id = ObjectId(3);
        fixed.offset_axes = OffsetAxes::Screen;
        let field = LinePlayfield {
            lines: vec![parent, child, fixed],
            ..LinePlayfield::default()
        };
        let original = Poser::new(&field);
        let scaled = original.clone().with_vertical_scale(0.5);
        let child = scaled.pose(1, beat(1));
        assert!((child.x - 10.0).abs() < 1e-9 && (child.y - 40.0).abs() < 1e-9);
        let judge = scaled.judge_pose(1, beat(1));
        assert!((judge.x - 15.0).abs() < 1e-9 && (judge.y - 50.0).abs() < 1e-9);
        assert_eq!(scaled.pose(2, beat(1)).y, 60.0);
        assert_eq!(scaled.judge_pose(2, beat(1)).y, 65.0);
        assert_eq!(original.pose(2, beat(1)).y, 120.0);
        assert_eq!(scaled.with_vertical_scale(f64::NAN).vertical_scale(), 0.5);
    }

    #[test]
    fn screen_axes_keep_the_offset_however_the_parent_turns() {
        let parent = line(
            1,
            vec![EventLayer {
                move_x: vec![event(0, 0, 100.0, 100.0, EasingCurve::Linear)],
                rotate: vec![event(0, 4, 0.0, 360.0, EasingCurve::Linear)],
                ..EventLayer::default()
            }],
        );
        let mut child = line(
            2,
            vec![EventLayer {
                move_x: vec![event(0, 0, 10.0, 10.0, EasingCurve::Linear)],
                ..EventLayer::default()
            }],
        );
        child.parent = Some(ObjectId(1));
        child.offset_axes = OffsetAxes::Screen;
        let mut turning = child.clone();
        turning.id = ObjectId(3);
        turning.rotate_with_parent = true;
        let mut orphan = child.clone();
        orphan.id = ObjectId(4);
        orphan.parent = None;
        let playfield = LinePlayfield {
            lines: vec![parent, child, turning, orphan],
            ..LinePlayfield::default()
        };
        let poser = Poser::new(&playfield);

        for quarter in 0..4 {
            let child = poser.pose(1, beat(quarter));
            assert!(
                (child.x - 110.0).abs() < 1e-9 && child.y.abs() < 1e-9,
                "{quarter}: {child:?}"
            );
            assert!(child.rotation.abs() < 1e-9);
        }
        // Following the rotation turns the line itself, not where it sits.
        let turning = poser.pose(2, beat(1));
        assert!((turning.x - 110.0).abs() < 1e-9 && turning.y.abs() < 1e-9);
        assert!((turning.rotation - 90.0).abs() < 1e-9);

        let mut chart = Chart::new("lines", beat(120));
        chart.lines = Some(playfield);
        // The orphan has no parent, so its axes don't matter to a writer.
        assert_eq!(screen_offset_lines(&chart), 2);
        let loss = screen_offset_loss("rpe", "RPE", 2);
        assert_eq!(loss.code, "rpe.export.offset_axes");
    }

    #[test]
    fn stillness_ends_where_a_track_next_changes() {
        let events = [
            event(0, 2, 5.0, 5.0, EasingCurve::QuadIn),
            event(4, 6, 5.0, 9.0, EasingCurve::Linear),
            event(8, 8, 9.0, 9.0, EasingCurve::Linear),
            event(10, 10, 9.0, 3.0, EasingCurve::Linear),
        ];
        let track = Track::new(&events);
        let events = track.events();
        assert_eq!(still_until(events, beat(-3)), Some(beat(4)));
        assert_eq!(still_until(events, beat(1)), Some(beat(4)));
        // Moving now, so the line may differ at once.
        assert_eq!(still_until(events, beat(5)), Some(beat(5)));
        // An event that keeps the value is passed over.
        assert_eq!(still_until(events, beat(6)), Some(beat(10)));
        assert_eq!(still_until(events, beat(10)), None);
        assert_eq!(still_until::<&Event>(&[], beat(0)), None);
        // A jump at the very first event: the value before it is its start.
        let jump = [event(3, 3, 1.0, 2.0, EasingCurve::Linear)];
        assert_eq!(still_until(Track::new(&jump).events(), beat(0)), Some(beat(3)));

        let mut parent = line(
            1,
            vec![EventLayer {
                rotate: vec![event(20, 24, 0.0, 90.0, EasingCurve::Linear)],
                ..EventLayer::default()
            }],
        );
        parent.judge_layers = Some(vec![EventLayer {
            move_x: vec![event(30, 30, 0.0, 1.0, EasingCurve::Linear)],
            ..EventLayer::default()
        }]);
        let mut child = line(
            2,
            vec![EventLayer {
                move_y: vec![event(12, 14, 0.0, 10.0, EasingCurve::Linear)],
                ..EventLayer::default()
            }],
        );
        child.parent = Some(ObjectId(1));
        let still = line(3, Vec::new());
        let playfield = LinePlayfield {
            lines: vec![parent, child, still],
            ..LinePlayfield::default()
        };
        let poser = Poser::new(&playfield);
        // The judged parent moves at 30; what is drawn turning at 20 is not judged.
        assert_eq!(poser.judge_pose_still_until(0, beat(0)), Some(beat(30)));
        assert_eq!(poser.judge_pose_still_until(1, beat(0)), Some(beat(12)));
        assert_eq!(poser.judge_pose_still_until(1, beat(15)), Some(beat(30)));
        assert_eq!(poser.judge_pose_still_until(2, beat(0)), None);
        assert_eq!(poser.judge_pose(1, beat(15)), poser.judge_pose(1, beat(29)));
    }

    #[test]
    fn motion_spans_merge_judged_layers_and_respect_track_takeover() {
        let moving = |start, end| event(start, end, 0.0, 1.0, EasingCurve::Linear);
        let mut parent = line(
            1,
            vec![EventLayer {
                rotate: vec![moving(0, 50)],
                ..EventLayer::default()
            }],
        );
        parent.judge_layers = Some(vec![EventLayer {
            move_x: vec![
                moving(2, 12),
                event(4, 14, 1.0, 1.0, EasingCurve::Linear),
                moving(15, 15),
            ],
            ..EventLayer::default()
        }]);
        let mut child = line(
            2,
            vec![EventLayer {
                move_y: vec![moving(1, 3), moving(8, 10)],
                rotate: vec![moving(4, 6), moving(7, 9)],
                ..EventLayer::default()
            }],
        );
        child.parent = Some(ObjectId(1));
        let poser = Poser::new(&LinePlayfield {
            lines: vec![parent, child],
            ..LinePlayfield::default()
        });
        assert_eq!(poser.judge_motion_spans(0), [(beat(2), beat(4))]);
        assert_eq!(poser.judge_motion_spans(1), [(beat(1), beat(6)), (beat(7), beat(10))]);
        assert!(poser.judge_motion_spans(2).is_empty());
        for at in 0..16 {
            let in_motion = (1..6).contains(&at) || (7..10).contains(&at);
            assert_eq!(poser.judge_pose_still_until(1, beat(at)) == Some(beat(at)), in_motion);
        }
    }

    #[test]
    fn judgment_can_move_apart_from_what_is_drawn() {
        let mut spinning = line(
            1,
            vec![EventLayer {
                move_x: vec![event(0, 0, 100.0, 100.0, EasingCurve::Linear)],
                rotate: vec![event(0, 4, 0.0, 360.0, EasingCurve::Linear)],
                ..EventLayer::default()
            }],
        );
        // Judged level and 50 pixels further right, however the drawn line spins.
        spinning.judge_layers = Some(vec![EventLayer {
            move_x: vec![event(0, 0, 150.0, 150.0, EasingCurve::Linear)],
            alpha: vec![event(0, 0, 0.0, 0.0, EasingCurve::Linear)],
            ..EventLayer::default()
        }]);
        let mut child = line(
            2,
            vec![EventLayer {
                move_y: vec![event(0, 0, 10.0, 10.0, EasingCurve::Linear)],
                ..EventLayer::default()
            }],
        );
        child.parent = Some(ObjectId(1));
        let plain = line(3, Vec::new());
        let playfield = LinePlayfield {
            lines: vec![spinning, child, plain],
            ..LinePlayfield::default()
        };
        let poser = Poser::new(&playfield);

        let drawn = poser.pose(0, beat(1));
        assert!((drawn.x - 100.0).abs() < 1e-9 && (drawn.rotation - 90.0).abs() < 1e-9);
        let judged = poser.judge_pose(0, beat(1));
        assert!((judged.x - 150.0).abs() < 1e-9 && judged.y.abs() < 1e-9 && judged.rotation.abs() < 1e-9);
        // A child is drawn by the drawn parent and judged by the judged one.
        let child_drawn = poser.pose(1, beat(1));
        assert!((child_drawn.x - 110.0).abs() < 1e-9 && child_drawn.y.abs() < 1e-9);
        let child_judged = poser.judge_pose(1, beat(1));
        assert!((child_judged.x - 150.0).abs() < 1e-9 && (child_judged.y - 10.0).abs() < 1e-9);
        // Without judgment layers a line is judged where it is drawn.
        assert_eq!(poser.judge_pose(2, beat(1)), poser.pose(2, beat(1)));

        let mut chart = Chart::new("lines", beat(120));
        chart.lines = Some(playfield);
        assert_eq!(judge_motion_lines(&chart), 1);
        assert_eq!(judge_motion_loss("pec", "PEC", 1).code, "pec.export.judge_motion");
        assert_eq!(chart.lines.as_ref().unwrap().lines[0].events().count(), 4);
    }

    #[test]
    fn offset_axes_are_left_out_of_json_unless_they_are_the_screens() {
        let mut child = line(2, Vec::new());
        let json = serde_json::to_value(&child).unwrap();
        assert!(json.get("offset_axes").is_none());
        child.offset_axes = OffsetAxes::Screen;
        let json = serde_json::to_value(&child).unwrap();
        assert_eq!(json["offset_axes"], "screen");
        let back: JudgeLine = serde_json::from_value(json).unwrap();
        assert_eq!(back.offset_axes, OffsetAxes::Screen);
    }

    #[test]
    fn local_points_invert_points_along_the_line() {
        let pose = LinePose {
            x: 30.0,
            y: -40.0,
            rotation: 30.0,
        };
        let (x, y) = pose.point_along(120.0);
        let (along, above) = pose.local(x, y);
        assert!((along - 120.0).abs() < 1e-9 && above.abs() < 1e-9);
        // Straight up from a level line is above it; a line turned half a circle has its top below.
        let level = LinePose::default();
        assert_eq!(level.local(5.0, 10.0), (5.0, 10.0));
        let (along, above) = LinePose {
            rotation: 180.0,
            ..level
        }
        .local(5.0, 10.0);
        assert!((along + 5.0).abs() < 1e-9 && (above + 10.0).abs() < 1e-9);
    }
}
