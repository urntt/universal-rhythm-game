//! How a judgment line looks at a beat (D261): its opacity, scale, color, text and tilt, which a renderer needs
//! beside the pose. The rules follow Phira, as the module's poses do: between events a value keeps the previous
//! event's `to`, and after the last event the last `to`.
//!
//! - Opacity is the sum of the layers, and 0 with no opacity events, as every other basic animation; a line meant to
//!   be seen has opacity events, as converters and RPE write them. The sum is kept as it is, which can go below 0
//!   or above 255; drawing it clamps it, as [`LineLook::opacity`] does.
//! - Scale is 1 with no events, and before the first event that event's `from`.
//! - Color, text and tilt have a default: no color (the player's own line color), empty text and no tilt with no
//!   events. When the first event starts after beat 0, the value before it is white, empty text and no tilt, as
//!   Phira adds such a start; when it starts at or before beat 0, that event's `from`.
//!
//! A color moves channel by channel along the event's easing. Text does not move: it is the event's `from` until
//! the event ends and its `to` from then on.
//!
//! ```
//! use urg_core::Rational;
//! use urg_urc::Extensions;
//! use urg_urc::animation::{ColorTrack, TextTrack};
//! use urg_urc::line::{Easing, EasingCurve, Event, EventValue};
//!
//! let event = |from, to| Event {
//!     start: Rational::ZERO,
//!     end: Rational::from(2),
//!     from,
//!     to,
//!     easing: Easing { curve: EasingCurve::Linear, range: None, bezier: None, expression: None },
//!     extensions: Extensions::new(),
//! };
//! let colors = [event(EventValue::Color([0, 0, 0]), EventValue::Color([255, 255, 255]))];
//! assert_eq!(ColorTrack::new(&colors).value(Rational::ONE), Some([127.5, 127.5, 127.5]));
//! let texts = [event(EventValue::Text("3".into()), EventValue::Text("2".into()))];
//! assert_eq!(TextTrack::new(&texts).value(Rational::ONE), Some("3"));
//! assert_eq!(TextTrack::new(&texts).value(Rational::from(2)), Some("2"));
//! ```

use serde::Serialize;
use urg_core::Rational;

use super::Track;
use crate::expression::Inputs;
use crate::line::{Event, EventValue, JudgeLine};

/// How a line looks at one beat.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct LineLook {
    /// The opacity summed over the layers, 255 for fully opaque and 0 with no opacity events.
    pub alpha: f64,
    /// The horizontal scale, 1 with no events.
    pub scale_x: f64,
    /// The vertical scale, 1 with no events.
    pub scale_y: f64,
    /// The color, with channels from 0 to 255 rounded to whole numbers, or `None` for the player's own line color.
    pub color: Option<[u8; 3]>,
    /// The text drawn instead of the line, or `None` to draw the line.
    pub text: Option<String>,
    /// The tilt towards the viewer, 0 with no events.
    pub incline: f64,
}

impl LineLook {
    /// The opacity as a share from 0 to 1, as it is drawn.
    pub fn opacity(&self) -> f64 {
        (self.alpha / 255.0).clamp(0.0, 1.0)
    }
}

/// The look of `line` at `beat`, with nothing hit and the music silent.
pub fn look(line: &JudgeLine, beat: Rational) -> LineLook {
    look_with(line, beat, Inputs::default())
}

/// The look of `line` at `beat` while the game is as `inputs` says, for easing expressions that react to play
/// (D223).
pub fn look_with(line: &JudgeLine, beat: Rational, inputs: Inputs) -> LineLook {
    let alphas: Vec<Track<'_>> = line.layers.iter().map(|layer| Track::new(&layer.alpha)).collect();
    let alpha = alphas
        .iter()
        .filter_map(|track| track.value_with(beat, false, inputs))
        .sum();
    let number = |events: &[Event], default: f64| Track::new(events).value_with(beat, false, inputs).unwrap_or(default);
    let incline = Track::new(&line.extended.incline);
    let incline = match incline.events().first() {
        Some((first, _, _)) if before_late_start(first, beat) => 0.0,
        _ => incline.value_with(beat, false, inputs).unwrap_or(0.0),
    };
    let extended = &line.extended;
    LineLook {
        alpha,
        scale_x: number(&extended.scale_x, 1.0),
        scale_y: number(&extended.scale_y, 1.0),
        color: ColorTrack::new(&extended.color).value(beat).map(|color| {
            #[expect(
                clippy::cast_possible_truncation,
                clippy::cast_sign_loss,
                reason = "channels are clamped to 0 to 255"
            )]
            color.map(|channel| channel.round() as u8)
        }),
        text: TextTrack::new(&extended.text).value(beat).map(str::to_owned),
        incline,
    }
}

/// The events of one color animation sorted by start, for reading many colors from the same events. Events whose
/// values are not both colors are left out.
#[derive(Debug, Clone)]
pub struct ColorTrack<'a> {
    events: Vec<&'a Event>,
}

impl<'a> ColorTrack<'a> {
    /// Collects the color events, sorted by start.
    pub fn new(events: &'a [Event]) -> Self {
        let mut events: Vec<&Event> = events
            .iter()
            .filter(|event| matches!((&event.from, &event.to), (EventValue::Color(_), EventValue::Color(_))))
            .collect();
        events.sort_by_key(|event| event.start);
        Self { events }
    }

    /// Whether there are no color events.
    pub fn is_empty(&self) -> bool {
        self.events.is_empty()
    }

    /// The color events, sorted by start.
    pub fn events(&self) -> &[&'a Event] {
        &self.events
    }

    /// The color at `beat`, with channels from 0 to 255 not rounded, or `None` with no color events. Before a first
    /// event that starts after beat 0, white.
    pub fn value(&self, beat: Rational) -> Option<[f64; 3]> {
        let event = current(&self.events, beat)?;
        if before_late_start(event, beat) {
            return Some([255.0; 3]);
        }
        let (EventValue::Color(from), EventValue::Color(to)) = (&event.from, &event.to) else {
            return None;
        };
        let length = event.end.checked_sub(event.start).ok();
        let progress = if beat <= event.start {
            0.0
        } else if beat >= event.end {
            1.0
        } else {
            beat.checked_sub(event.start)
                .ok()
                .and_then(|elapsed| length.and_then(|length| elapsed.checked_div(length).ok()))
                .map_or(1.0, Rational::to_f64)
        };
        let eased = event.easing.apply_over(progress, length.map_or(1.0, Rational::to_f64));
        let mix = |channel: usize| {
            let (a, b) = (f64::from(from[channel]), f64::from(to[channel]));
            (a + (b - a) * eased).clamp(0.0, 255.0)
        };
        Some([mix(0), mix(1), mix(2)])
    }
}

/// The events of one text animation sorted by start. Events whose values are not both text are left out.
#[derive(Debug, Clone)]
pub struct TextTrack<'a> {
    events: Vec<&'a Event>,
}

impl<'a> TextTrack<'a> {
    /// Collects the text events, sorted by start.
    pub fn new(events: &'a [Event]) -> Self {
        let mut events: Vec<&Event> = events
            .iter()
            .filter(|event| matches!((&event.from, &event.to), (EventValue::Text(_), EventValue::Text(_))))
            .collect();
        events.sort_by_key(|event| event.start);
        Self { events }
    }

    /// The text at `beat`, or `None` with no text events. Before a first event that starts after beat 0, empty.
    pub fn value(&self, beat: Rational) -> Option<&'a str> {
        let event = current(&self.events, beat)?;
        if before_late_start(event, beat) {
            return Some("");
        }
        // An event with no length has changed as soon as it starts.
        let value = if beat >= event.end && beat >= event.start {
            &event.to
        } else {
            &event.from
        };
        match value {
            EventValue::Text(text) => Some(text),
            _ => None,
        }
    }
}

/// Whether `beat` comes before `first`, the first event of an animation, and that event starts after beat 0, so
/// the animation's default holds.
fn before_late_start(first: &Event, beat: Rational) -> bool {
    beat < first.start && first.start > Rational::ZERO
}

/// The event deciding the value at `beat` in `events` sorted by start: the last one starting at or before it, or
/// the first when none has started.
fn current<'a>(events: &[&'a Event], beat: Rational) -> Option<&'a Event> {
    let started = events.partition_point(|event| event.start <= beat);
    events.get(started.saturating_sub(1)).copied()
}

#[cfg(test)]
mod tests;
