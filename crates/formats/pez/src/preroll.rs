//! Keep the opening note of a converted ring chart out of Phira's frozen pre-song clock (D743).

use std::borrow::Cow;

use super::ChartEncoding;
use urg_core::{Diagnostic, Location, Rational, TempoError, TempoMap, tempo::seconds_to_beats};
use urg_urc::line::{Easing, Event, EventLayer, ExtendedEvents};
use urg_urc::{Chart, Document, ExportOptions, FormatError};

/// Project only the selected chart. In particular, keep the source used by the editor and by
/// `urg-source.json` on its own beat grid, even when writing a different origin for Phira.
pub(super) fn project<'a>(
    document: &'a Document,
    chart: &Chart,
    encoding: ChartEncoding,
) -> Result<(Cow<'a, Document>, Option<Diagnostic>), FormatError> {
    let unchanged = (Cow::Borrowed(document), None);
    let Some(field) = &chart.lines else {
        return Ok(unchanged);
    };
    if !chart.timing.offset.is_positive() {
        return Ok(unchanged);
    }
    let Some(first) = field
        .lines
        .iter()
        .flat_map(|line| &line.notes)
        .find(|note| !note.is_fake && note.beat.is_zero())
    else {
        return Ok(unchanged);
    };
    let location = Location::Object {
        chart: chart.id.clone(),
        object: first.id.0,
    };
    // Keep native line charts intact. Mixed projects may also contain expressions evaluated
    // against the absolute beat, per-line clocks, unkeyed GIF loops or RPE data keyed by beat.
    if chart.ring.is_none()
        || chart
            .extensions
            .object(urg_format_rpe::FORMAT_ID)
            .is_some_and(|data| data.contains_key("tempo"))
        || field.lines.iter().any(|line| {
            line.bpm_factor != 1.0
                || line.extended.gif.is_some()
                || line.events().any(|event| event.easing.expression.is_some())
        })
    {
        let warning = Diagnostic::warning(
            "pez.export.early_start",
            "original beat grid kept. Phira may judge beat 0 during the intro. Check the opening note",
        )
        .at(location);
        return Ok((Cow::Borrowed(document), Some(warning)));
    }
    let selection = ExportOptions {
        chart: Some(chart.id.clone()),
    };
    let mut copy = selection.urc_document(document)?;
    let selected = &mut copy.to_mut().charts[0];
    selected.ring = None;
    let delay = delay_lines(selected).map_err(|error| FormatError::Overflow(format!("PEZ lead-in: {error}")))?;
    if encoding == ChartEncoding::Rpe {
        anchor_speed(selected);
    }
    let info = Diagnostic::info(
        "pez.export.lead_in",
        format!(
            "moved the PEZ beat origin earlier by {delay} s to avoid a judgment during the intro; \
             note and animation times in the music are unchanged before encoding"
        ),
    )
    .at(location);
    Ok((copy, Some(info)))
}

// Phira's legacy RPE integrator can extrapolate the initial ramp backwards
// through the new intro. Make the URC starting speed explicit on that interval.
fn anchor_speed(chart: &mut Chart) {
    for line in chart.lines.iter_mut().flat_map(|field| &mut field.lines) {
        for layer in &mut line.layers {
            if let Some(first) = layer.speed.iter().min_by_key(|event| event.start)
                && first.start.is_positive()
            {
                let intro = Event {
                    start: Rational::ZERO,
                    end: first.start,
                    from: first.from.clone(),
                    to: first.from.clone(),
                    easing: Easing::LINEAR,
                    extensions: Default::default(),
                };
                layer.speed.insert(0, intro);
            }
        }
    }
}

fn delay_lines(chart: &mut Chart) -> Result<Rational, TempoError> {
    // Phira computes max(song - offset, 0). Move the origin to or just before song time zero
    // so the first note can approach throughout the intro. Use whole milliseconds so this
    // translation preserves the PBC timestamp grid and the fractional part of RPE's offset.
    let delay = Rational::new(
        chart.timing.offset.checked_mul(Rational::from_integer(1000))?.ceil(),
        1000,
    )?;
    chart.timing.offset = chart.timing.offset.checked_sub(delay)?;
    let mut changes = chart.timing.tempo.changes().to_vec();
    let beats = seconds_to_beats(delay, changes[0].bpm)?;
    // Extend the original first segment, shifting every subsequent boundary by the same beats.
    for change in &mut changes[1..] {
        change.beat = change.beat.checked_add(beats)?;
    }
    chart.timing.tempo = TempoMap::new(changes)?;
    for line in chart.lines.iter_mut().flat_map(|field| &mut field.lines) {
        for note in &mut line.notes {
            note.beat = note.beat.checked_add(beats)?;
            note.end_beat = note.end_beat.checked_add(beats)?;
        }
        let basic = line
            .layers
            .iter_mut()
            .chain(line.judge_layers.iter_mut().flatten())
            .flat_map(|layer| {
                let EventLayer {
                    move_x,
                    move_y,
                    rotate,
                    alpha,
                    speed,
                } = layer;
                [move_x, move_y, rotate, alpha, speed]
            });
        let ExtendedEvents {
            scale_x,
            scale_y,
            color,
            text,
            incline,
            gif,
        } = &mut line.extended;
        let extended = [scale_x, scale_y, color, text, incline].into_iter().chain(gif);
        for event in basic.chain(extended).flatten() {
            event.start = event.start.checked_add(beats)?;
            event.end = event.end.checked_add(beats)?;
        }
    }
    Ok(delay)
}
