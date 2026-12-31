//! Temporary line charts for writers whose playback clock cannot run before zero.

use std::borrow::Cow;

use urg_core::{Diagnostic, Location, Rational, TempoError, TempoMap, tempo::seconds_to_beats};

use crate::line::{EventLayer, ExtendedEvents};
use crate::{Chart, FormatError};

/// The time restriction a writer has to observe when exporting a converted ring chart.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IntroPolicy {
    /// Events before beat zero would be dropped or clamped to zero.
    NonnegativeEvents,
    /// Playback holds the clock at zero before the offset, so even beat-zero hits could trigger early.
    FrozenClock,
}

/// Gives an animation or a beat-zero note room to play in the music before the original offset (D743, D744).
///
/// Only converted charts with both playfields are eligible. The temporary line-only chart is for the
/// writer, never for editing or embedding as an original. When moving events would require rewriting
/// an independent clock, the original grid is kept with a diagnostic. The prefix identifies the writer.
///
/// # Errors
///
/// Returns [`FormatError::Overflow`] if the exact time translation does not fit.
pub fn line_intro<'a>(
    chart: &'a Chart,
    prefix: &str,
    policy: IntroPolicy,
) -> Result<(Cow<'a, Chart>, Option<Diagnostic>), FormatError> {
    let unchanged = (Cow::Borrowed(chart), None);
    let Some(field) = &chart.lines else {
        return Ok(unchanged);
    };
    if !chart.timing.offset.is_positive() {
        return Ok(unchanged);
    }
    let mut opening = None;
    if policy == IntroPolicy::FrozenClock {
        opening = field
            .lines
            .iter()
            .flat_map(|line| &line.notes)
            .find(|note| !note.is_fake && note.beat.is_zero())
            .map(|note| note.id);
    }
    if opening.is_none() && chart.ring.is_some() {
        opening = field
            .lines
            .iter()
            .find(|line| line.events().any(|event| event.start.is_negative()))
            .map(|line| line.id);
    }
    let Some(first) = opening else {
        return Ok(unchanged);
    };
    let location = Location::Object {
        chart: chart.id.clone(),
        object: first.0,
    };
    // Keep native line charts intact. Mixed projects may also contain expressions evaluated
    // against the absolute beat, per-line clocks, unkeyed GIF loops or RPE data keyed by beat.
    if chart.ring.is_none()
        || chart
            .extensions
            .object("rpe")
            .is_some_and(|data| data.contains_key("tempo"))
        || field.lines.iter().any(|line| {
            line.bpm_factor != 1.0
                || line.extended.gif.is_some()
                || line.events().any(|event| event.easing.expression.is_some())
        })
    {
        let warning = Diagnostic::warning(
            format!("{prefix}.export.early_start"),
            "original beat grid kept. Check for early judgments or missing motion at the start in the player",
        )
        .at(location);
        return Ok((Cow::Borrowed(chart), Some(warning)));
    }
    let mut copy = chart.clone();
    copy.ring = None;
    let delay = delay_lines(&mut copy).map_err(|error| FormatError::Overflow(format!("{prefix} lead-in: {error}")))?;
    let info = Diagnostic::info(
        format!("{prefix}.export.lead_in"),
        format!(
            "moved the beat origin earlier by {delay} s for the intro. \
             Note and animation times in the music are unchanged before encoding"
        ),
    )
    .at(location);
    Ok((Cow::Owned(copy), Some(info)))
}

fn delay_lines(chart: &mut Chart) -> Result<Rational, TempoError> {
    // Use whole milliseconds to place the origin at or just before the start of the
    // music, keeping the PBC timestamp grid and the fractional part of RPE's offset.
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
            paint,
        } = &mut line.extended;
        let extended = [scale_x, scale_y, color, text, incline]
            .into_iter()
            .chain(gif)
            .chain(paint);
        for event in basic.chain(extended).flatten() {
            event.start = event.start.checked_add(beats)?;
            event.end = event.end.checked_add(beats)?;
        }
    }
    Ok(delay)
}
