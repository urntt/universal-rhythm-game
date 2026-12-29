//! Encode the show time of a note using a hidden line in formats without a note visibility field (D745).

use std::borrow::Cow;

use urg_core::{Diagnostic, Location, Rational};

use crate::line::{Easing, Event, EventLayer, EventValue, JudgeLine, LineNote};
use crate::{Chart, Timing};

/// A view of one line for an indexed writer. Split lines refer back to the original for diagnostic locations.
/// They must not be inserted in a URC document as separate lines with the same ID.
pub struct ExportLine<'a> {
    /// The authored line, including the original ID.
    pub source: &'a JudgeLine,
    /// The part of the motion needed to draw these notes.
    pub layers: Cow<'a, [EventLayer]>,
    /// Notes sharing one visibility interval, or the entire line for an unchanged export.
    pub notes: &'a [LineNote],
}

impl ExportLine<'_> {
    /// Whether this line's opacity already encodes the show time of its note.
    pub fn has_appearance(&self) -> bool {
        matches!(self.layers, Cow::Owned(_))
    }
}

/// Gives notes on invisible helper lines individual show times in formats that can hide only an entire
/// line. The target must use indices for drawing order, ignore parent links and hide *all* notes at
/// line opacity −1. A hidden helper becomes visible to the player only through its notes at opacity 0.
///
/// Only simple, nonoverlapping windows qualify. Unsupported lines keep the usual writer fallback and
/// diagnostics. Reserve one index per input line first, so splitting can never exceed the reader's line
/// limit. Writers dropping fake notes leave any line containing them intact.
pub fn appearance_lines<'a>(
    chart: &'a Chart,
    prefix: &str,
    max_lines: usize,
    keeps_fakes: bool,
) -> (Vec<ExportLine<'a>>, Option<Diagnostic>) {
    let Some(field) = &chart.lines else {
        return (Vec::new(), None);
    };
    let mut slots = max_lines.saturating_sub(field.lines.len());
    let mut lines = Vec::with_capacity(field.lines.len());
    let mut first = None;
    let mut count = 0;
    for line in &field.lines {
        if line.notes.len().saturating_sub(1) <= slots
            && (keeps_fakes || line.notes.iter().all(|note| !note.is_fake))
            && let Some(projected) = split(line, &chart.timing)
        {
            first.get_or_insert(line.id);
            count += projected.len();
            slots -= projected.len() - 1;
            lines.extend(projected);
        } else {
            lines.push(ExportLine {
                source: line,
                layers: Cow::Borrowed(&line.layers),
                notes: &line.notes,
            });
        }
    }
    let notice = first.map(|id| {
        Diagnostic::info(
            format!("{prefix}.export.appearance"),
            format!("used invisible lines to preserve the appearance time of {count} note(s)"),
        )
        .at(Location::Object {
            chart: chart.id.clone(),
            object: id.0,
        })
    });
    (lines, notice)
}

fn split<'a>(line: &'a JudgeLine, timing: &Timing) -> Option<Vec<ExportLine<'a>>> {
    let [layer] = line.layers.as_slice() else {
        return None;
    };
    if line.notes.is_empty()
        || line.bpm_factor != 1.0
        || line.attach_ui.is_some()
        || line.texture.is_some()
        || line.parent.is_some()
        || line.judge_layers.is_some()
        || line.extended != Default::default()
        || !line.controls.is_empty()
        || !line.extensions.is_empty()
        || layer.alpha.is_empty()
        || layer.events().any(|event| {
            !matches!(event.from, EventValue::Number(number) if number.is_finite())
                || !matches!(event.to, EventValue::Number(number) if number.is_finite())
                || event.end < event.start
                || !event.extensions.is_empty()
                || event.easing.expression.is_some()
        })
        || layer
            .alpha
            .iter()
            .any(|event| event.from != EventValue::Number(0.0) || event.to != EventValue::Number(0.0))
        || [&layer.move_x, &layer.move_y, &layer.rotate, &layer.speed]
            .iter()
            .any(|keys| !keys.is_sorted_by_key(|event| event.start))
    {
        return None;
    }
    let tempo = &timing.tempo;
    let origin = tempo
        .beat_at(timing.offset.max(Rational::ZERO).checked_neg().ok()?)
        .ok()?;
    let mut starts = Vec::with_capacity(line.notes.len());
    let mut previous = None;
    for note in &line.notes {
        if !(0.0..999_999.0).contains(&note.visible_time) || note.end_beat < note.beat || note.beat < origin {
            return None;
        }
        let lead = Rational::from_f64_decimal(note.visible_time).ok()?;
        let seconds = tempo.seconds_at(note.beat).ok()?.checked_sub(lead).ok()?;
        let start = tempo.beat_at(seconds).ok()?.max(origin);
        if previous.is_some_and(|end| end >= start) {
            return None;
        }
        starts.push(start);
        previous = Some(note.end_beat);
    }

    let mut split = Vec::with_capacity(starts.len());
    for (index, &start) in starts.iter().enumerate() {
        let stop = starts.get(index + 1).copied();
        let layer = EventLayer {
            move_x: motion(&layer.move_x, start, stop),
            move_y: motion(&layer.move_y, start, stop),
            rotate: motion(&layer.rotate, start, stop),
            speed: motion(&layer.speed, start, stop),
            alpha: appearance(origin, start),
        };
        split.push(ExportLine {
            source: line,
            layers: Cow::Owned(vec![layer]),
            notes: &line.notes[index..=index],
        });
    }
    Some(split)
}

// Keep the active event, including its original easing, and the changes before reuse. Copying
// the whole line for each touch would take quadratic space on long charts.
fn motion(keys: &[Event], start: Rational, stop: Option<Rational>) -> Vec<Event> {
    if keys.is_empty() {
        return Vec::new();
    }
    let first = keys.partition_point(|event| event.start <= start).saturating_sub(1);
    let last = stop.map_or(keys.len(), |until| keys.partition_point(|event| event.start < until));
    keys[first..last.max(first + 1)].to_vec()
}

fn appearance(origin: Rational, start: Rational) -> Vec<Event> {
    // PEC divides negative alpha by 255 on export. −1 is also understood by RPE and official
    // JSON, unlike PhiEditor's beat-based negative opacity codes.
    let hold = |at, value| Event {
        start: at,
        end: at,
        from: EventValue::Number(value),
        to: EventValue::Number(value),
        easing: Easing::LINEAR,
        extensions: Default::default(),
    };
    let mut alpha = Vec::with_capacity(2);
    if start > origin {
        alpha.push(hold(origin, -255.0));
    }
    alpha.push(hold(start, 0.0));
    alpha
}
