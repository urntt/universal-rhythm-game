//! Turning expression easings into plain linear events, for formats that can't hold expressions (D220).

use std::borrow::Cow;

use urg_core::{Diagnostic, Rational};

use crate::document::Chart;
use crate::expression::Inputs;
use crate::line::{Easing, Event, EventValue, JudgeLine};

/// How many linear steps [`bake_expressions`] writes for each beat of an expression event, as many as a 1/16 note
/// grid has.
pub const BAKE_STEPS_PER_BEAT: u32 = 16;

/// The most steps one event is cut into, so a very long event stays a reasonable size.
const MAX_STEPS: u32 = 4096;

/// Returns `chart` with every event whose easing has an expression replaced by linear events that follow it,
/// `steps_per_beat` steps to a beat, and how many events were replaced. Line writers for formats without
/// expressions call this first. The chart is borrowed unchanged when it has no expressions.
///
/// The steps keep what players read from the events: a later event that starts while one is running still takes
/// over, and the values before the first event and after the last stay the same. An expression on a text event,
/// which has nothing to ease, is dropped.
///
/// # Examples
///
/// ```
/// use urg_core::Rational;
/// use urg_urc::Chart;
/// use urg_urc::animation::{bake_expressions, number_at};
/// use urg_urc::line::LinePlayfield;
///
/// let mut chart = Chart::new("main", Rational::from(120));
/// let line = serde_json::from_str(
///     r#"{"id": 1, "extended": {"scale_x": [{"start": 0, "end": 1, "from": 0.0, "to": 1.0,
///         "easing": {"curve": "linear", "expression": "p * p"}}]}}"#,
/// )
/// .unwrap();
/// chart.lines = Some(LinePlayfield { lines: vec![line], ..LinePlayfield::default() });
/// let (baked, count) = bake_expressions(&chart, 4);
/// assert_eq!(count, 1);
/// let events = &baked.lines.as_ref().unwrap().lines[0].extended.scale_x;
/// assert_eq!(events.len(), 4);
/// assert_eq!(number_at(events, Rational::new(1, 2).unwrap()), Some(0.25));
/// ```
pub fn bake_expressions(chart: &Chart, steps_per_beat: u32) -> (Cow<'_, Chart>, usize) {
    let has_any = chart.lines.as_ref().is_some_and(|playfield| {
        playfield
            .lines
            .iter()
            .flat_map(JudgeLine::events)
            .any(|event| event.easing.expression.is_some())
    });
    if !has_any {
        return (Cow::Borrowed(chart), 0);
    }
    let mut chart = chart.clone();
    let mut count = 0;
    for line in chart.lines.iter_mut().flat_map(|playfield| playfield.lines.iter_mut()) {
        for layer in line.layers.iter_mut().chain(line.judge_layers.iter_mut().flatten()) {
            for events in [
                &mut layer.move_x,
                &mut layer.move_y,
                &mut layer.rotate,
                &mut layer.alpha,
                &mut layer.speed,
            ] {
                count += bake_track(events, steps_per_beat);
            }
        }
        let extended = &mut line.extended;
        for events in [
            &mut extended.scale_x,
            &mut extended.scale_y,
            &mut extended.color,
            &mut extended.text,
            &mut extended.incline,
        ] {
            count += bake_track(events, steps_per_beat);
        }
    }
    (Cow::Owned(chart), count)
}

/// The warning a writer adds when [`bake_expressions`] replaced `count` events: code `{prefix}.export.expression`,
/// naming the format as `format`.
pub fn expression_loss(prefix: &str, format: &str, count: usize) -> Diagnostic {
    Diagnostic::warning(
        format!("{prefix}.export.expression"),
        format!(
            "{count} animation event(s) were shaped by math expressions, which {format} can't hold; they were written \
             as short linear steps"
        ),
    )
}

/// Returns how many of `chart`'s events have an expression that reacts to play (see
/// [`Expression::is_reactive`](crate::expression::Expression::is_reactive)). [`bake_expressions`] writes them as
/// they would look with nothing hit and the music silent.
pub fn reactive_events(chart: &Chart) -> usize {
    chart
        .lines
        .iter()
        .flat_map(|playfield| &playfield.lines)
        .flat_map(JudgeLine::events)
        .filter(|event| {
            event
                .easing
                .expression
                .as_ref()
                .is_some_and(|expression| expression.is_reactive())
        })
        .count()
}

/// The warning a writer adds when `count` events react to play ([`reactive_events`]): code
/// `{prefix}.export.reactive`, naming the format as `format`.
pub fn reactive_loss(prefix: &str, format: &str, count: usize) -> Diagnostic {
    Diagnostic::warning(
        format!("{prefix}.export.reactive"),
        format!(
            "{count} animation event(s) follow the combo, hits, misses or the music, which {format} can't; they were \
             written as they look with nothing hit and the music silent"
        ),
    )
}

/// Bakes one animation's events in place and returns how many had an expression.
fn bake_track(events: &mut Vec<Event>, steps_per_beat: u32) -> usize {
    if events.iter().all(|event| event.easing.expression.is_none()) {
        return 0;
    }
    let starts: Vec<Rational> = events.iter().map(|event| event.start).collect();
    let mut baked = Vec::with_capacity(events.len());
    let mut count = 0;
    for (index, event) in std::mem::take(events).into_iter().enumerate() {
        if event.easing.expression.is_none() {
            baked.push(event);
            continue;
        }
        count += 1;
        let context = Context {
            // An event later in the list with the same start always takes over from this one.
            is_overruled: starts[index + 1..].contains(&event.start),
            // The first event by start, with ties kept in list order as players sort them, gives the value before
            // anything starts.
            is_first: starts
                .iter()
                .enumerate()
                .all(|(other, start)| *start > event.start || (*start == event.start && other >= index)),
            cut: starts
                .iter()
                .copied()
                .filter(|start| *start > event.start)
                .min()
                .map_or(event.end, |next| next.min(event.end)),
            next_at_end: starts.contains(&event.end),
        };
        baked.extend(steps(event, &context, steps_per_beat));
    }
    *events = baked;
    count
}

/// What the other events of an animation mean for one expression event.
struct Context {
    is_overruled: bool,
    is_first: bool,
    /// Where the next event starts, or the event's end when that is sooner.
    cut: Rational,
    /// Whether another event starts exactly where this one ends.
    next_at_end: bool,
}

fn hold(at: Rational, value: EventValue) -> Event {
    Event {
        start: at,
        end: at,
        from: value.clone(),
        to: value,
        easing: Easing::LINEAR,
        extensions: Default::default(),
    }
}

/// The value of `event` at progress `p`, or `None` for a text event. The song's beat follows the event, and the
/// rest of play is as [`Inputs::default`] gives it.
fn value_at(event: &Event, p: f64, length: f64) -> Option<EventValue> {
    let inputs = Inputs {
        beat: event.start.to_f64() + p * length,
        ..Inputs::default()
    };
    let eased = event.easing.apply_with(p, length, inputs);
    match (&event.from, &event.to) {
        (EventValue::Number(from), EventValue::Number(to)) => Some(EventValue::Number(from + (to - from) * eased)),
        (EventValue::Color(from), EventValue::Color(to)) => Some(EventValue::Color(std::array::from_fn(|channel| {
            let (a, b) = (f64::from(from[channel]), f64::from(to[channel]));
            #[expect(
                clippy::cast_possible_truncation,
                clippy::cast_sign_loss,
                reason = "clamped to 0–255"
            )]
            let channel = (a + (b - a) * eased).round().clamp(0.0, 255.0) as u8;
            channel
        }))),
        _ => None,
    }
}

fn steps(mut event: Event, context: &Context, steps_per_beat: u32) -> Vec<Event> {
    if context.is_overruled || event.end <= event.start {
        // Only its start value, or nothing but its start and end values, is ever seen.
        if context.is_overruled {
            event.end = event.start;
            event.to = event.from.clone();
        }
        event.easing = Easing::LINEAR;
        return vec![event];
    }
    let Ok(length) = event.end.checked_sub(event.start) else {
        event.easing.expression = None;
        return vec![event];
    };
    let beats = length.to_f64();
    if value_at(&event, 0.0, beats).is_none() {
        event.easing.expression = None;
        return vec![event];
    }
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "clamped to 1–MAX_STEPS"
    )]
    let count = (beats * f64::from(steps_per_beat))
        .ceil()
        .clamp(1.0, f64::from(MAX_STEPS)) as u32;
    let at = |step: u32| {
        Rational::new(i128::from(step), i128::from(count))
            .and_then(|fraction| length.checked_mul(fraction))
            .and_then(|offset| event.start.checked_add(offset))
    };
    let mut beats_at = Vec::with_capacity(count as usize + 1);
    for step in 0..=count {
        match at(step) {
            Ok(beat) => beats_at.push(beat),
            Err(_) => {
                event.easing.expression = None;
                return vec![event];
            }
        }
    }
    let progress = |step: u32| f64::from(step) / f64::from(count);
    let value = |step: u32| value_at(&event, progress(step), beats).unwrap_or_else(|| event.from.clone());
    let mut out = Vec::new();
    if context.is_first && value(0) != event.from {
        out.push(hold(event.start, event.from.clone()));
    }
    for step in 0..count {
        let start = beats_at[step as usize];
        if step > 0 && start >= context.cut {
            break;
        }
        out.push(Event {
            start,
            end: beats_at[step as usize + 1],
            from: value(step),
            to: value(step + 1),
            easing: Easing::LINEAR,
            extensions: if step == 0 {
                event.extensions.clone()
            } else {
                Default::default()
            },
        });
    }
    if context.cut == event.end && !context.next_at_end && value(count) != event.to {
        out.push(hold(event.end, event.to.clone()));
    }
    out
}

#[cfg(test)]
mod tests;
