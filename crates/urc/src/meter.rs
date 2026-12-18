//! Time signatures and bar positions (D230).
//!
//! VISION's time system lets a chart pin things to a bar, such as "the show starts on beat 3 of bar 8". A chart's
//! [`Timing::meters`](crate::Timing::meters) lists its time signatures, each from a beat on. Beats are the beats of
//! the tempo map, which count quarter notes, so a bar of `n/d` is `4n/d` beats long: 3 beats for 3/4 and for 6/8.
//!
//! - Bars are counted from 0 at beat 0. Before the first signature the chart is in 4/4, and beats before 0 count
//!   back in the first bar length.
//! - A signature always starts a new bar on its beat, even when the bar before it is not full, as Simai and most
//!   editors do.
//! - Signatures at or before beat 0 at the start of the list set the first bar length. Signatures that are not after
//!   the one before them are skipped, and an invalid one still starts a bar but counts as 4/4. Validation reports
//!   each of these, and signatures before beat 0, as `urc.invalid_meter`.
//!
//! People count bars and beats from 1; [`BarPosition`] counts both from 0, so "bar 8, beat 3" is bar 7 at beat 2.
//!
//! ```
//! use urg_core::Rational;
//! use urg_urc::meter::{Meter, beat_at, position};
//!
//! // Four bars of 4/4, then 3/4.
//! let meters = [Meter { beat: Rational::from(16), numerator: 3, denominator: 4 }];
//! let place = position(&meters, Rational::from(20)).unwrap();
//! assert_eq!((place.bar, place.beat, place.length), (5, Rational::from(1), Rational::from(3)));
//! assert_eq!(beat_at(&meters, 5, Rational::from(1)).unwrap(), Rational::from(20));
//! ```

use serde::{Deserialize, Serialize};
use urg_core::{Diagnostic, Rational, RationalError};

use crate::document::Chart;

/// The most bar lines [`bar_lines`] lists at once.
pub const MAX_BAR_LINES: usize = 100_000;

/// The largest numerator and denominator a signature may have.
pub const MAX_METER_PART: u32 = 64;

/// A time signature, from one beat on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct Meter {
    /// The beat it starts on, which also starts a bar.
    pub beat: Rational,
    /// Beats in a bar, counted in `denominator` notes: 3 in 3/4.
    pub numerator: u32,
    /// The note value of one counted beat, a power of two: 4 in 3/4.
    pub denominator: u32,
}

impl Meter {
    /// Common time, 4/4, which a chart is in before its first signature.
    pub const COMMON: Self = Self {
        beat: Rational::ZERO,
        numerator: 4,
        denominator: 4,
    };

    /// Whether the numerator is from 1 to [`MAX_METER_PART`] and the denominator is a power of two up to it.
    pub fn is_valid(&self) -> bool {
        (1..=MAX_METER_PART).contains(&self.numerator)
            && self.denominator.is_power_of_two()
            && self.denominator <= MAX_METER_PART
    }

    /// How many beats of the tempo map, which count quarter notes, a bar lasts: `4 × numerator / denominator`.
    /// An invalid signature counts as 4/4.
    pub fn bar_length(&self) -> Rational {
        if !self.is_valid() {
            return Rational::from(4);
        }
        // Both parts are at most 64, so this never fails.
        Rational::new(4 * i128::from(self.numerator), i128::from(self.denominator)).unwrap_or(Rational::from(4))
    }
}

/// Where a beat falls in its bar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BarPosition {
    /// The bar, counted from 0 at beat 0; negative before it.
    pub bar: i64,
    /// Beats since the bar started, from 0 up to `length`.
    pub beat: Rational,
    /// How many beats the bar lasts. The last bar before a signature that does not fall on a bar line is cut short
    /// there, and its length says so.
    pub length: Rational,
}

/// One stretch of equal bars, from one signature to the next.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BarRun {
    /// The beat the first bar starts on. The first run starts at beat 0 and also covers the beats before it.
    pub start: Rational,
    /// How many beats each bar lasts.
    pub length: Rational,
    /// The number of the first bar.
    pub first_bar: i64,
}

/// Returns the stretches of equal bars that `meters` makes, in order, for callers that look up many positions.
/// There is always at least one.
///
/// # Errors
///
/// Returns [`RationalError::Overflow`] when a bar number does not fit.
pub fn runs(meters: &[Meter]) -> Result<Vec<BarRun>, RationalError> {
    let first = meters
        .iter()
        .take_while(|meter| meter.beat <= Rational::ZERO)
        .last()
        .copied()
        .unwrap_or(Meter::COMMON);
    let mut segments = vec![BarRun {
        start: Rational::ZERO,
        length: first.bar_length(),
        first_bar: 0,
    }];
    for meter in meters.iter().filter(|meter| meter.beat > Rational::ZERO) {
        let last = *segments.last().unwrap_or(&segments[0]);
        if meter.beat <= last.start {
            continue;
        }
        let bars = meter.beat.checked_sub(last.start)?.checked_div(last.length)?.ceil();
        let bars = i64::try_from(bars).map_err(|_| RationalError::Overflow)?;
        segments.push(BarRun {
            start: meter.beat,
            length: meter.bar_length(),
            first_bar: last.first_bar.checked_add(bars).ok_or(RationalError::Overflow)?,
        });
    }
    Ok(segments)
}

/// Returns where `beat` falls in its bar under `meters`.
///
/// # Errors
///
/// Returns [`RationalError::Overflow`] when the bar number or the beat does not fit.
pub fn position(meters: &[Meter], beat: Rational) -> Result<BarPosition, RationalError> {
    let segments = runs(meters)?;
    let index = segments.iter().rposition(|segment| segment.start <= beat).unwrap_or(0);
    let segment = segments[index];
    let since = beat.checked_sub(segment.start)?;
    let bars = since.checked_div(segment.length)?.floor();
    let start = Rational::new(bars, 1)?.checked_mul(segment.length)?;
    let within = since.checked_sub(start)?;
    let bars = i64::try_from(bars).map_err(|_| RationalError::Overflow)?;
    let bar = segment.first_bar.checked_add(bars).ok_or(RationalError::Overflow)?;
    let mut length = segment.length;
    if let Some(next) = segments.get(index + 1)
        && next.first_bar == bar + 1
    {
        length = length.min(next.start.checked_sub(segment.start.checked_add(start)?)?);
    }
    Ok(BarPosition {
        bar,
        beat: within,
        length,
    })
}

/// Returns the beat that lies `beat` beats into `bar` under `meters`. `beat` may run past the end of the bar.
///
/// # Errors
///
/// Returns [`RationalError::Overflow`] when the result does not fit.
pub fn beat_at(meters: &[Meter], bar: i64, beat: Rational) -> Result<Rational, RationalError> {
    let segments = runs(meters)?;
    let segment = segments
        .iter()
        .rev()
        .find(|segment| segment.first_bar <= bar)
        .unwrap_or(&segments[0]);
    let bars = Rational::new(i128::from(bar) - i128::from(segment.first_bar), 1)?;
    segment
        .start
        .checked_add(bars.checked_mul(segment.length)?)?
        .checked_add(beat)
}

/// Returns the beats where bars start from `from` up to and including `to`, at most [`MAX_BAR_LINES`], for
/// drawing bar lines.
///
/// # Errors
///
/// Returns [`RationalError::Overflow`] when a beat does not fit.
pub fn bar_lines(meters: &[Meter], from: Rational, to: Rational) -> Result<Vec<Rational>, RationalError> {
    let mut lines = Vec::new();
    let start = position(meters, from)?;
    let mut bar = if start.beat.is_zero() { start.bar } else { start.bar + 1 };
    while lines.len() < MAX_BAR_LINES {
        let beat = beat_at(meters, bar, Rational::ZERO)?;
        if beat > to {
            break;
        }
        lines.push(beat);
        bar = bar.checked_add(1).ok_or(RationalError::Overflow)?;
    }
    Ok(lines)
}

/// Returns the warning a writer for a format without time signatures gives when `chart` has some (D237), with
/// the code `{prefix}.export.meters`, or `None` when it has none or only 4/4 from the start. Only bar lines are lost;
/// no note moves.
pub fn loss(prefix: &str, format: &str, chart: &Chart) -> Option<Diagnostic> {
    let meters = &chart.timing.meters;
    if meters.is_empty() || meters.as_slice() == [Meter::COMMON] {
        return None;
    }
    Some(Diagnostic::warning(
        format!("{prefix}.export.meters"),
        format!(
            "{format} has no time signatures, so the {} of chart `{}` are left out; only bar lines change",
            if meters.len() == 1 {
                "time signature"
            } else {
                "time signatures"
            },
            chart.id
        ),
    ))
}

/// Returns the indexes of `meters` that are invalid or not after the signature before them, for validation.
pub fn problems(meters: &[Meter]) -> Vec<usize> {
    let mut last: Option<Rational> = None;
    meters
        .iter()
        .enumerate()
        .filter_map(|(index, meter)| {
            let out_of_order = last.is_some_and(|last| meter.beat <= last);
            last = Some(last.map_or(meter.beat, |last| last.max(meter.beat)));
            (!meter.is_valid() || out_of_order || meter.beat.is_negative()).then_some(index)
        })
        .collect()
}

#[cfg(test)]
mod tests;
