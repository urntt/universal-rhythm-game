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
//! edited the same way (D251). They are not layered, so their tracks name layer 0 of the drawn layers. So can the
//! line's color and text (D264), through [`split_value`], [`insert_value`] and [`set_value`]: a color is cut where
//! it is, rounded to whole channels, and a text event only where its text holds.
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
use urg_urc::animation::{ColorTrack, TextTrack, Track};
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
    /// The end heights of one piece coincide within rounding error, as when a bounce touches down.
    /// An easing range cannot reliably represent that piece.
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
    /// The text event to split changes letter by letter or counts numbers, so it cannot be cut without changing
    /// the text shown.
    #[error("the text event from beat {start} to {end} changes as it goes and cannot be split")]
    TextChanges {
        /// Where the event starts.
        start: Rational,
        /// Where it ends.
        end: Rational,
    },
    /// The value is not the kind of value the animation holds.
    #[error("the animation holds {expected}")]
    WrongKind {
        /// `numbers`, `colors` or `text`.
        expected: &'static str,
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

/// Makes a keyframe at `beat` in an animation of numbers without changing its value anywhere, and returns the value
/// there; [`split_value`] for any animation. A beat that already is a keyframe changes nothing.
///
/// # Errors
///
/// Returns [`KeyframeError::NotNumber`] when an event does not hold numbers, and the errors of [`split_value`].
pub fn split(events: &mut Vec<Event>, beat: Rational) -> Result<f64, KeyframeError> {
    if let Some(event) = events
        .iter()
        .find(|event| number(&event.from).is_none() || number(&event.to).is_none())
    {
        return Err(KeyframeError::NotNumber {
            start: event.start,
            end: event.end,
        });
    }
    Ok(number(&split_value(events, beat)?).unwrap_or_default())
}

/// Makes a keyframe at `beat` without changing the animation's value anywhere, and returns the value there. A beat
/// that already is a keyframe changes nothing.
///
/// A color event is cut where its color is at `beat`, each channel rounded to a whole number, so the halves may be
/// off by half a step (D264). A text event can only be cut where its text holds, as Phira shows it
/// ([`urg_urc::animation::tween_text`]): when both ends hold the same text, or neither text is empty or starts with
/// the other and neither counts numbers with `%P%`.
///
/// # Errors
///
/// Returns [`KeyframeError::Empty`] for an animation without events, [`KeyframeError::Expression`],
/// [`KeyframeError::LevelPiece`] or [`KeyframeError::TextChanges`] when the event to cut cannot be cut exactly,
/// [`KeyframeError::WrongKind`] when its two ends hold different kinds of value, and [`KeyframeError::Beat`] when
/// the share of the event before `beat` overflows.
pub fn split_value(events: &mut Vec<Event>, beat: Rational) -> Result<EventValue, KeyframeError> {
    events.sort_by_key(|event| event.start);
    if events.is_empty() {
        return Err(KeyframeError::Empty);
    }
    if is_keyframe(events, beat) {
        return value_at(events, beat).ok_or(KeyframeError::Empty);
    }
    let started = events.partition_point(|event| event.start <= beat);
    let Some(index) = started.checked_sub(1) else {
        // Before the first event its start value holds.
        let first = &events[0];
        let held = first.from.clone();
        events.insert(0, constant(beat, first.start, held.clone()));
        return Ok(held);
    };
    let event = &events[index];
    if event.end < beat {
        // In a gap the last value holds until the next event.
        let (end, held) = (event.end, event.to.clone());
        events.insert(index + 1, constant(end, beat, held.clone()));
        return Ok(held);
    }
    if event.easing.expression.is_some() {
        return Err(KeyframeError::Expression {
            start: event.start,
            end: event.end,
        });
    }
    let length = event.end.checked_sub(event.start)?;
    let share = beat.checked_sub(event.start)?.checked_div(length)?.to_f64();
    let eased = event.easing.apply_over(share, length.to_f64());
    let middle = match (&event.from, &event.to) {
        (EventValue::Number(from), EventValue::Number(to)) => EventValue::Number(from + (to - from) * eased),
        (EventValue::Color(from), EventValue::Color(to)) => EventValue::Color(std::array::from_fn(|channel| {
            let (a, b) = (f64::from(from[channel]), f64::from(to[channel]));
            #[expect(
                clippy::cast_possible_truncation,
                clippy::cast_sign_loss,
                reason = "the channel is clamped to 0–255 first"
            )]
            let channel = (a + (b - a) * eased).clamp(0.0, 255.0).round() as u8;
            channel
        })),
        (EventValue::Text(from), EventValue::Text(to)) => {
            if !text_holds(from, to) {
                return Err(KeyframeError::TextChanges {
                    start: event.start,
                    end: event.end,
                });
            }
            EventValue::Text(from.clone())
        }
        _ => {
            return Err(KeyframeError::WrongKind {
                expected: kind_name(&event.from),
            });
        }
    };
    let [low, high] = event.easing.range.unwrap_or([0.0, 1.0]);
    let cut = low + (high - low) * share;
    let exact = event.easing.curve != EasingCurve::Linear || event.easing.bezier.is_some();
    if exact {
        // A range rescales by the difference between its end heights. Before storing a new range,
        // allow for rounding in both the mapped cut and the curve evaluation.
        let curve = Easing {
            range: None,
            ..event.easing.clone()
        };
        let (low_at, cut_at, high_at) = (curve.apply(low), curve.apply(cut), curve.apply(high));
        // For example, (9/11) * (7/9) can miss a bounce landing by one representable step.
        // A slope of 5.5 amplifies that error before the two heights are subtracted.
        const HEIGHT_TOLERANCE: f64 = 16.0 * f64::EPSILON;
        let is_level = |a: f64, b: f64| (a - b).abs() <= HEIGHT_TOLERANCE * a.abs().max(b.abs()).max(1.0);
        if is_level(low_at, cut_at) || is_level(cut_at, high_at) {
            return Err(KeyframeError::LevelPiece(beat));
        }
    }
    let mut before = event.clone();
    let mut after = event.clone();
    before.end = beat;
    before.to = middle.clone();
    after.start = beat;
    after.from = middle.clone();
    if exact {
        before.easing.range = Some([low, cut]);
        after.easing.range = Some([cut, high]);
    }
    events[index] = before;
    events.insert(index + 1, after);
    Ok(middle)
}

/// Whether Phira shows `from` all the way through a text event to `to`, so the event can be cut anywhere.
fn text_holds(from: &str, to: &str) -> bool {
    const MARKER: &str = "%P%";
    // The same text at both ends shows unchanged all the way, whatever it holds.
    from == to
        || !from.is_empty()
            && !to.is_empty()
            && !from.contains(MARKER)
            && !to.contains(MARKER)
            && !to.starts_with(from)
            && !from.starts_with(to)
}

/// Makes a keyframe at `beat` with `value`: on an empty animation, one event that holds `value`; otherwise
/// [`split`] and then [`set`].
///
/// # Errors
///
/// Returns the errors of [`split`], other than [`KeyframeError::Empty`].
pub fn insert(events: &mut Vec<Event>, beat: Rational, value: f64) -> Result<(), KeyframeError> {
    insert_value(events, beat, EventValue::Number(value))
}

/// [`insert`] for a value of any kind, such as a color or a text.
///
/// # Errors
///
/// Returns [`KeyframeError::WrongKind`] when the animation holds another kind of value, and the errors of
/// [`split_value`], other than [`KeyframeError::Empty`].
pub fn insert_value(events: &mut Vec<Event>, beat: Rational, value: EventValue) -> Result<(), KeyframeError> {
    if events.is_empty() {
        events.push(constant(beat, beat, value));
        return Ok(());
    }
    same_kind(events, &value)?;
    split_value(events, beat)?;
    set_value(events, beat, value)
}

/// Sets the value at the keyframe at `beat`: every event ending there ends at `value` and every event starting there
/// starts at it.
///
/// # Errors
///
/// Returns [`KeyframeError::NoKeyframe`] when no event starts or ends at `beat`.
pub fn set(events: &mut [Event], beat: Rational, value: f64) -> Result<(), KeyframeError> {
    set_value(events, beat, EventValue::Number(value))
}

/// [`set`] for a value of any kind, such as a color or a text.
///
/// # Errors
///
/// Returns [`KeyframeError::NoKeyframe`] when no event starts or ends at `beat` and [`KeyframeError::WrongKind`]
/// when the animation holds another kind of value.
pub fn set_value(events: &mut [Event], beat: Rational, value: EventValue) -> Result<(), KeyframeError> {
    if !is_keyframe(events, beat) {
        return Err(KeyframeError::NoKeyframe(beat));
    }
    same_kind(events, &value)?;
    for event in events.iter_mut() {
        if event.end == beat {
            event.to = value.clone();
        }
        if event.start == beat {
            event.from = value.clone();
        }
    }
    Ok(())
}

/// The value of the animation at `beat` from there on, read as the kind of value its first event holds: numbers as
/// [`Track`] reads them, colors as [`ColorTrack`] with each channel rounded, and text as [`TextTrack`]. `None` for
/// an animation without events.
pub fn value_at(events: &[Event], beat: Rational) -> Option<EventValue> {
    match &events.first()?.from {
        EventValue::Number(_) => Track::new(events).value(beat, false).map(EventValue::Number),
        EventValue::Color(_) => ColorTrack::new(events).value(beat).map(|color| {
            EventValue::Color(color.map(|channel| {
                #[expect(
                    clippy::cast_possible_truncation,
                    clippy::cast_sign_loss,
                    reason = "channels are already 0–255"
                )]
                let channel = channel.round() as u8;
                channel
            }))
        }),
        EventValue::Text(_) => TextTrack::new(events)
            .value(beat)
            .map(|text| EventValue::Text(text.into_owned())),
    }
}

/// Fails with [`KeyframeError::WrongKind`] when `value` is not the kind of value the events hold.
fn same_kind(events: &[Event], value: &EventValue) -> Result<(), KeyframeError> {
    match events.first() {
        Some(first) if std::mem::discriminant(&first.from) != std::mem::discriminant(value) => {
            Err(KeyframeError::WrongKind {
                expected: kind_name(&first.from),
            })
        }
        _ => Ok(()),
    }
}

/// What kind of value `value` is, for [`KeyframeError::WrongKind`].
fn kind_name(value: &EventValue) -> &'static str {
    match value {
        EventValue::Number(_) => "numbers",
        EventValue::Color(_) => "colors",
        EventValue::Text(_) => "text",
    }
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
    /// [`ExtendedEvents::color`], which has no layers and holds colors (D264).
    Color,
    /// [`ExtendedEvents::text`], which has no layers and holds text (D264).
    Text,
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
            Self::ScaleX | Self::ScaleY | Self::Incline | Self::Color | Self::Text => None,
        }
    }

    /// The events of this extended property in `extended`, or `None` for a property of the event layers.
    pub fn of_extended(self, extended: &ExtendedEvents) -> Option<&[Event]> {
        match self {
            Self::ScaleX => Some(&extended.scale_x),
            Self::ScaleY => Some(&extended.scale_y),
            Self::Incline => Some(&extended.incline),
            Self::Color => Some(&extended.color),
            Self::Text => Some(&extended.text),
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
            Self::Color => "color",
            Self::Text => "text",
        }
    }

    /// What kind of value the property holds: `numbers`, `colors` or `text`.
    pub fn kind(self) -> &'static str {
        match self {
            Self::Color => "colors",
            Self::Text => "text",
            _ => "numbers",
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
            Self::Color => &mut line.extended.color,
            Self::Text => &mut line.extended.text,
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
    /// [`split_value`].
    Split {
        /// The beat.
        beat: Rational,
    },
    /// [`insert_value`].
    Insert {
        /// The beat.
        beat: Rational,
        /// The value: a number, a color as `[r, g, b]` or a text, as the property holds.
        value: EventValue,
    },
    /// [`set_value`].
    Set {
        /// The beat.
        beat: Rational,
        /// The value: a number, a color as `[r, g, b]` or a text, as the property holds.
        value: EventValue,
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
    let property = track.property;
    let events = property.events(&mut line, track)?;
    if let Action::Insert { value, .. } | Action::Set { value, .. } = &action
        && kind_name(value) != property.kind()
    {
        return Err(KeyframeError::WrongKind {
            expected: property.kind(),
        });
    }
    match action {
        Action::Split { beat } => split_value(events, beat).map(drop)?,
        Action::Insert { beat, value } => insert_value(events, beat, value)?,
        Action::Set { beat, value } => set_value(events, beat, value)?,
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

fn constant(start: Rational, end: Rational, value: EventValue) -> Event {
    Event {
        start,
        end,
        from: value.clone(),
        to: value,
        easing: linear(),
        extensions: Extensions::new(),
    }
}

#[cfg(test)]
mod tests;
