//! Keyframes on a judgment line's animations: adding, changing, moving and removing the points where a value
//! changes (D247).
//!
//! VISION's falling tools include keyframes and easing curves. An animation is a list of [`Event`]s, each moving a
//! value from `from` at `start` to `to` at `end`; a keyframe is a beat where an event starts or ends. These
//! functions edit one property of one layer, such as `move_x`, and keep every value they do not mean to change:
//!
//! - [`split`] makes a keyframe at a beat without changing any value. Inside an eased event the two halves keep the
//!   curve exactly, through [`urg_urc::line::Easing::range`]; in a gap the value held there becomes a constant event.
//! - [`insert`] makes a keyframe and gives it a value; on an empty animation it adds one event that holds the value.
//! - [`set`] changes the value at a keyframe, both where the event before it ends and where the event after it
//!   starts.
//! - [`move_to`] moves a keyframe between its neighbours.
//! - [`remove`] takes a keyframe out: the events on both sides become one, eased linearly, and a keyframe at either
//!   end of the animation takes its event with it.
//! - [`ease`] changes the easing of the event that starts at a keyframe, keeping the values at both of its ends
//!   (D249).
//!
//! Besides the five properties of each event layer, the line's horizontal and vertical scale and its incline can be
//! edited the same way (D251). They are not layered, so their tracks name layer 0 of the drawn layers.
//!
//! Events are kept sorted by start. Animations whose events overlap are edited at every event that starts or ends at
//! the beat, as RPE stores them, though the later event decides the value where they overlap.
//!
//! ```
//! use urg_core::Rational;
//! use urg_editor::keyframes::{insert, keyframes, set};
//! use urg_urc::animation::Track;
//!
//! let mut events = Vec::new();
//! insert(&mut events, Rational::ZERO, 0.0).unwrap();
//! insert(&mut events, Rational::from(4), 100.0).unwrap();
//! // Splitting the hold at beat 2 and raising it makes a peak.
//! insert(&mut events, Rational::from(2), 0.0).unwrap();
//! set(&mut events, Rational::from(2), 50.0).unwrap();
//! assert_eq!(keyframes(&events), [Rational::ZERO, Rational::from(2), Rational::from(4)]);
//! assert_eq!(Track::new(&events).value(Rational::from(2), false), Some(50.0));
//! ```

use serde::Deserialize;
use urg_core::{Rational, RationalError};
use urg_urc::Extensions;
use urg_urc::animation::Track;
use urg_urc::document::Chart;
use urg_urc::id::ObjectId;
use urg_urc::line::{Easing, EasingCurve, Event, EventLayer, EventValue, ExtendedEvents, JudgeLine};

/// Why a keyframe edit cannot be made.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum KeyframeError {
    /// No event starts or ends at the beat.
    #[error("no keyframe at beat {0}")]
    NoKeyframe(Rational),
    /// The animation has no events, so there is no value to keep.
    #[error("the animation has no keyframes to split")]
    Empty,
    /// The event to split moves its value with an expression, which cannot be cut in two exactly.
    #[error("the event from beat {start} to {end} is eased by an expression and cannot be split")]
    Expression {
        /// Where the event starts.
        start: Rational,
        /// Where it ends.
        end: Rational,
    },
    /// Cutting the event at `beat` leaves a piece whose curve starts and ends at the same height, as a bounce curve
    /// does where it touches down, and an easing range cannot hold such a piece.
    #[error("cutting at beat {0} leaves a piece of the curve that starts and ends level")]
    LevelPiece(Rational),
    /// The event to split does not hold numbers.
    #[error("the event from beat {start} to {end} does not hold numbers")]
    NotNumber {
        /// Where the event starts.
        start: Rational,
        /// Where it ends.
        end: Rational,
    },
    /// No event that lasts starts at the beat, so there is no easing to change there.
    #[error("no event starts at beat {0}")]
    NothingStarts(Rational),
    /// Moving the keyframe would make an event end before it starts.
    #[error("beat {0} is past a neighbouring keyframe")]
    PastNeighbour(Rational),
    /// A beat could not be computed.
    #[error(transparent)]
    Beat(#[from] RationalError),
    /// The chart has no judgment line with this ID.
    #[error("no judgment line {0}")]
    LineNotFound(u64),
    /// The property is one of the line's extended animations, which have no layers, but the track names a judge
    /// layer or a layer other than 0.
    #[error("the {} animation has no layers: name layer 0 of the drawn layers", .0.name())]
    NotLayered(Property),
    /// The line has no event layer at this index.
    #[error("the line has no {kind} layer {index}")]
    LayerNotFound {
        /// `drawn` or `judge`.
        kind: &'static str,
        /// The index asked for.
        index: usize,
    },
}

/// The beats where an event starts or ends, in order and each once.
pub fn keyframes(events: &[Event]) -> Vec<Rational> {
    let mut beats: Vec<Rational> = events.iter().flat_map(|event| [event.start, event.end]).collect();
    beats.sort();
    beats.dedup();
    beats
}

/// Makes a keyframe at `beat` without changing the animation's value anywhere, and returns the value there. A beat
/// that already is a keyframe changes nothing.
///
/// # Errors
///
/// Returns [`KeyframeError::Empty`] for an animation without events, [`KeyframeError::Expression`],
/// [`KeyframeError::LevelPiece`] or [`KeyframeError::NotNumber`] when the event to cut cannot be cut exactly, and
/// [`KeyframeError::Beat`] when the share of the event before `beat` overflows.
pub fn split(events: &mut Vec<Event>, beat: Rational) -> Result<f64, KeyframeError> {
    events.sort_by_key(|event| event.start);
    if events.is_empty() {
        return Err(KeyframeError::Empty);
    }
    if is_keyframe(events, beat) {
        return Ok(value(events, beat));
    }
    let started = events.partition_point(|event| event.start <= beat);
    let Some(index) = started.checked_sub(1) else {
        // Before the first event its start value holds.
        let first = &events[0];
        let held = number(&first.from).ok_or(KeyframeError::NotNumber {
            start: first.start,
            end: first.end,
        })?;
        events.insert(0, constant(beat, first.start, held));
        return Ok(held);
    };
    let event = &events[index];
    let (Some(from), Some(to)) = (number(&event.from), number(&event.to)) else {
        return Err(KeyframeError::NotNumber {
            start: event.start,
            end: event.end,
        });
    };
    if event.end < beat {
        // In a gap the last value holds until the next event.
        let end = event.end;
        events.insert(index + 1, constant(end, beat, to));
        return Ok(to);
    }
    if event.easing.expression.is_some() {
        return Err(KeyframeError::Expression {
            start: event.start,
            end: event.end,
        });
    }
    let length = event.end.checked_sub(event.start)?;
    let share = beat.checked_sub(event.start)?.checked_div(length)?.to_f64();
    let middle = from + (to - from) * event.easing.apply_over(share, length.to_f64());
    let [low, high] = event.easing.range.unwrap_or([0.0, 1.0]);
    let cut = low + (high - low) * share;
    let exact = event.easing.curve != EasingCurve::Linear || event.easing.bezier.is_some();
    if exact {
        // An easing range scales the curve between its ends, which needs the ends at different heights, the same
        // test `Easing::apply_with` makes.
        let curve = Easing {
            range: None,
            ..event.easing.clone()
        };
        let (low_at, cut_at, high_at) = (curve.apply(low), curve.apply(cut), curve.apply(high));
        if (cut_at - low_at).abs() <= f64::EPSILON || (high_at - cut_at).abs() <= f64::EPSILON {
            return Err(KeyframeError::LevelPiece(beat));
        }
    }
    let mut before = event.clone();
    let mut after = event.clone();
    before.end = beat;
    before.to = EventValue::Number(middle);
    after.start = beat;
    after.from = EventValue::Number(middle);
    if exact {
        before.easing.range = Some([low, cut]);
        after.easing.range = Some([cut, high]);
    }
    events[index] = before;
    events.insert(index + 1, after);
    Ok(middle)
}

/// Makes a keyframe at `beat` with `value`: on an empty animation, one event that holds `value`; otherwise
/// [`split`] and then [`set`].
///
/// # Errors
///
/// Returns the errors of [`split`], other than [`KeyframeError::Empty`].
pub fn insert(events: &mut Vec<Event>, beat: Rational, value: f64) -> Result<(), KeyframeError> {
    if events.is_empty() {
        events.push(constant(beat, beat, value));
        return Ok(());
    }
    split(events, beat)?;
    set(events, beat, value)
}

/// Sets the value at the keyframe at `beat`: every event ending there ends at `value` and every event starting there
/// starts at it.
///
/// # Errors
///
/// Returns [`KeyframeError::NoKeyframe`] when no event starts or ends at `beat`.
pub fn set(events: &mut [Event], beat: Rational, value: f64) -> Result<(), KeyframeError> {
    if !is_keyframe(events, beat) {
        return Err(KeyframeError::NoKeyframe(beat));
    }
    for event in events.iter_mut() {
        if event.end == beat {
            event.to = EventValue::Number(value);
        }
        if event.start == beat {
            event.from = EventValue::Number(value);
        }
    }
    Ok(())
}

/// Moves the keyframe at `beat` to `to`: events ending there end at `to`, events starting there start at it, and
/// events that start and end there move whole.
///
/// # Errors
///
/// Returns [`KeyframeError::NoKeyframe`] when no event starts or ends at `beat` and [`KeyframeError::PastNeighbour`]
/// when an event would end before it starts.
pub fn move_to(events: &mut [Event], beat: Rational, to: Rational) -> Result<(), KeyframeError> {
    if !is_keyframe(events, beat) {
        return Err(KeyframeError::NoKeyframe(beat));
    }
    let blocked = events.iter().any(|event| {
        let instant = event.start == beat && event.end == beat;
        !instant && ((event.end == beat && to < event.start) || (event.start == beat && to > event.end))
    });
    if blocked {
        return Err(KeyframeError::PastNeighbour(to));
    }
    for event in events.iter_mut() {
        if event.end == beat {
            event.end = to;
        }
        if event.start == beat {
            event.start = to;
        }
    }
    events.sort_by_key(|event| event.start);
    Ok(())
}

/// Gives the events that start at `beat` and last past it the easing `easing`. Their values at both ends stay, so
/// only the way the value moves between the keyframe and the next one changes.
///
/// # Errors
///
/// Returns [`KeyframeError::NothingStarts`] when no event starts at `beat` and ends later, as at the last keyframe
/// of an animation.
pub fn ease(events: &mut [Event], beat: Rational, easing: &Easing) -> Result<(), KeyframeError> {
    let mut found = false;
    for event in events
        .iter_mut()
        .filter(|event| event.start == beat && event.end > beat)
    {
        event.easing = easing.clone();
        found = true;
    }
    if found {
        Ok(())
    } else {
        Err(KeyframeError::NothingStarts(beat))
    }
}

/// Removes the keyframe at `beat`. Events that start and end there go. The last event ending there and the first
/// starting there become one event from the first's start to the second's end, eased linearly; when only one of the
/// two exists, the keyframe is an end of the animation and that event goes.
///
/// # Errors
///
/// Returns [`KeyframeError::NoKeyframe`] when no event starts or ends at `beat`.
pub fn remove(events: &mut Vec<Event>, beat: Rational) -> Result<(), KeyframeError> {
    if !is_keyframe(events, beat) {
        return Err(KeyframeError::NoKeyframe(beat));
    }
    events.retain(|event| event.start != beat || event.end != beat);
    events.sort_by_key(|event| event.start);
    let ending = events.iter().rposition(|event| event.end == beat);
    let starting = events.iter().position(|event| event.start == beat);
    match (ending, starting) {
        (Some(ending), Some(starting)) => {
            let next = events.remove(starting);
            let ending = if starting < ending { ending - 1 } else { ending };
            let merged = &mut events[ending];
            merged.end = next.end;
            merged.to = next.to;
            merged.easing = linear();
        }
        (Some(index), None) | (None, Some(index)) => {
            events.remove(index);
        }
        (None, None) => {}
    }
    events.sort_by_key(|event| event.start);
    Ok(())
}

/// One animated property of a judgment line's event layer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Property {
    /// [`EventLayer::move_x`].
    MoveX,
    /// [`EventLayer::move_y`].
    MoveY,
    /// [`EventLayer::rotate`].
    Rotate,
    /// [`EventLayer::alpha`].
    Alpha,
    /// [`EventLayer::speed`].
    Speed,
    /// [`ExtendedEvents::scale_x`], which has no layers.
    ScaleX,
    /// [`ExtendedEvents::scale_y`], which has no layers.
    ScaleY,
    /// [`ExtendedEvents::incline`], which has no layers.
    Incline,
}

impl Property {
    /// The events of this property in `layer`, or `None` for an extended property, which lives on the line.
    pub fn of(self, layer: &EventLayer) -> Option<&[Event]> {
        match self {
            Self::MoveX => Some(&layer.move_x),
            Self::MoveY => Some(&layer.move_y),
            Self::Rotate => Some(&layer.rotate),
            Self::Alpha => Some(&layer.alpha),
            Self::Speed => Some(&layer.speed),
            Self::ScaleX | Self::ScaleY | Self::Incline => None,
        }
    }

    /// The events of this extended property in `extended`, or `None` for a property of the event layers.
    pub fn of_extended(self, extended: &ExtendedEvents) -> Option<&[Event]> {
        match self {
            Self::ScaleX => Some(&extended.scale_x),
            Self::ScaleY => Some(&extended.scale_y),
            Self::Incline => Some(&extended.incline),
            Self::MoveX | Self::MoveY | Self::Rotate | Self::Alpha | Self::Speed => None,
        }
    }

    /// The property's name, as JSON writes it.
    pub fn name(self) -> &'static str {
        match self {
            Self::MoveX => "move_x",
            Self::MoveY => "move_y",
            Self::Rotate => "rotate",
            Self::Alpha => "alpha",
            Self::Speed => "speed",
            Self::ScaleX => "scale_x",
            Self::ScaleY => "scale_y",
            Self::Incline => "incline",
        }
    }

    /// Whether the property is one of the line's extended animations rather than a property of its event layers.
    pub fn is_extended(self) -> bool {
        self.of_extended(&ExtendedEvents::default()).is_some()
    }

    /// The events this property names on `line`, through [`TrackRef`]'s layer.
    fn events(self, line: &mut JudgeLine, track: TrackRef) -> Result<&mut Vec<Event>, KeyframeError> {
        if self.is_extended() && (track.judge || track.layer != 0) {
            return Err(KeyframeError::NotLayered(self));
        }
        Ok(match self {
            Self::ScaleX => &mut line.extended.scale_x,
            Self::ScaleY => &mut line.extended.scale_y,
            Self::Incline => &mut line.extended.incline,
            Self::MoveX => &mut layer_mut(line, track)?.move_x,
            Self::MoveY => &mut layer_mut(line, track)?.move_y,
            Self::Rotate => &mut layer_mut(line, track)?.rotate,
            Self::Alpha => &mut layer_mut(line, track)?.alpha,
            Self::Speed => &mut layer_mut(line, track)?.speed,
        })
    }
}

fn layer_mut(line: &mut JudgeLine, track: TrackRef) -> Result<&mut EventLayer, KeyframeError> {
    let layers = if track.judge {
        line.judge_layers.as_mut().map_or(&mut [][..], |layers| &mut layers[..])
    } else {
        &mut line.layers[..]
    };
    layers.get_mut(track.layer).ok_or(KeyframeError::LayerNotFound {
        kind: layer_kind(track),
        index: track.layer,
    })
}

/// Which animation of which line a keyframe edit changes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TrackRef {
    /// The line's ID.
    pub line: ObjectId,
    /// The index of the event layer.
    #[serde(default)]
    pub layer: usize,
    /// Whether the layer is one of the line's judge layers (D227) rather than the drawn ones.
    #[serde(default)]
    pub judge: bool,
    /// The property.
    pub property: Property,
}

/// A keyframe edit, as JSON `{"action": "split", "beat": "3/2"}` and so on.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub enum Action {
    /// [`split`].
    Split {
        /// The beat.
        beat: Rational,
    },
    /// [`insert`].
    Insert {
        /// The beat.
        beat: Rational,
        /// The value.
        value: f64,
    },
    /// [`set`].
    Set {
        /// The beat.
        beat: Rational,
        /// The value.
        value: f64,
    },
    /// [`move_to`].
    Move {
        /// The keyframe's beat.
        beat: Rational,
        /// Where it goes.
        to: Rational,
    },
    /// [`remove`].
    Remove {
        /// The beat.
        beat: Rational,
    },
    /// [`ease`].
    Ease {
        /// The keyframe where the event starts.
        beat: Rational,
        /// The new easing, as in the chart.
        easing: Easing,
    },
}

/// The line in `chart` that `track` names, with `action` applied to the animation, for an
/// [`crate::Edit::UpdateLine`].
///
/// # Errors
///
/// Returns [`KeyframeError::LineNotFound`] and [`KeyframeError::LayerNotFound`] when `track` names a line or layer
/// the chart does not have, and the errors of the action's function.
pub fn edit_line(chart: &Chart, track: TrackRef, action: Action) -> Result<JudgeLine, KeyframeError> {
    let mut line = chart
        .lines
        .as_ref()
        .and_then(|playfield| playfield.lines.iter().find(|line| line.id == track.line))
        .cloned()
        .ok_or(KeyframeError::LineNotFound(track.line.0))?;
    let events = track.property.events(&mut line, track)?;
    match action {
        Action::Split { beat } => split(events, beat).map(drop)?,
        Action::Insert { beat, value } => insert(events, beat, value)?,
        Action::Set { beat, value } => set(events, beat, value)?,
        Action::Move { beat, to } => move_to(events, beat, to)?,
        Action::Remove { beat } => remove(events, beat)?,
        Action::Ease { beat, easing } => ease(events, beat, &easing)?,
    }
    Ok(line)
}

/// The events of the animation that `track` names in `chart`.
///
/// # Errors
///
/// Returns [`KeyframeError::LineNotFound`] and [`KeyframeError::LayerNotFound`] when `track` names a line or layer
/// the chart does not have.
pub fn track_events(chart: &Chart, track: TrackRef) -> Result<&[Event], KeyframeError> {
    let line = chart
        .lines
        .as_ref()
        .and_then(|playfield| playfield.lines.iter().find(|line| line.id == track.line))
        .ok_or(KeyframeError::LineNotFound(track.line.0))?;
    if let Some(events) = track.property.of_extended(&line.extended) {
        if track.judge || track.layer != 0 {
            return Err(KeyframeError::NotLayered(track.property));
        }
        return Ok(events);
    }
    let layers = if track.judge {
        line.judge_layers.as_deref().unwrap_or_default()
    } else {
        &line.layers[..]
    };
    let layer = layers.get(track.layer).ok_or(KeyframeError::LayerNotFound {
        kind: layer_kind(track),
        index: track.layer,
    })?;
    Ok(track.property.of(layer).unwrap_or_default())
}

fn layer_kind(track: TrackRef) -> &'static str {
    if track.judge { "judge" } else { "drawn" }
}

fn is_keyframe(events: &[Event], beat: Rational) -> bool {
    events.iter().any(|event| event.start == beat || event.end == beat)
}

fn value(events: &[Event], beat: Rational) -> f64 {
    Track::new(events).value(beat, false).unwrap_or_default()
}

fn number(value: &EventValue) -> Option<f64> {
    match value {
        EventValue::Number(number) => Some(*number),
        _ => None,
    }
}

fn linear() -> Easing {
    Easing {
        curve: EasingCurve::Linear,
        range: None,
        bezier: None,
        expression: None,
    }
}

fn constant(start: Rational, end: Rational, value: f64) -> Event {
    Event {
        start,
        end,
        from: EventValue::Number(value),
        to: EventValue::Number(value),
        easing: linear(),
        extensions: Extensions::new(),
    }
}

#[cfg(test)]
mod tests;
