//! Plan the triples together so that rounding a single key cannot reorder the rest of the chart.

use std::collections::HashMap;

use serde_json::Value;
use urg_core::{Rational, TempoMap};
use urg_urc::FormatError;
use urg_urc::line::{EventLayer, LinePlayfield};

use super::{ROUNDING_STEPS, beat_to_triple, fit_beat};

const FINE_STEPS: i128 = u32::MAX as i128;

/// An index on a beat grid, including negative pickups. The whole part is known to fit i32.
pub(super) fn nearest(beat: Rational, steps: i128) -> Option<i128> {
    let fraction = beat.fract();
    let whole = beat.floor().checked_mul(steps)?;
    if let Ok(scaled) = fraction.checked_mul(Rational::new(steps, 1).ok()?) {
        return Some(whole + scaled.floor() + i128::from(scaled.fract() >= Rational::HALF));
    }
    // A large denominator can make the intermediate product overflow. Compare with the
    // half-steps directly so a nearby key never moves to the wrong side of the rounding boundary.
    let (mut low, mut high) = (0, steps);
    while low < high {
        let mid = (low + high) / 2;
        if fraction < Rational::new(2 * mid + 1, 2 * steps).ok()? {
            high = mid;
        } else {
            low = mid + 1;
        }
    }
    Some(whole + low)
}

/// Phira's Triple::beats adds the whole part after converting the fraction to f64.
fn phira(beat: Rational) -> f64 {
    beat.floor() as f64 + beat.fract().to_f64()
}

fn before(a: Rational, b: Rational) -> bool {
    a < b && phira(a) < phira(b)
}

fn crowded(beat: Rational) -> FormatError {
    FormatError::Overflow(format!("RPE cannot keep distinct times in order near beat {beat}"))
}

/// The nearest fine-grid neighbor strictly before or after an anchor in both readers.
fn grid_neighbor(anchor: Rational, after: bool) -> Result<Rational, FormatError> {
    let scaled = anchor
        .checked_mul(Rational::from(u32::MAX))
        .map_err(|_| crowded(anchor))?;
    let candidate = |distance: i128| {
        let step = if after {
            scaled.floor() + distance
        } else {
            scaled.ceil() - distance
        };
        Rational::new(step, FINE_STEPS).map_err(|_| crowded(anchor))
    };
    let ordered = |beat| {
        if after {
            before(anchor, beat)
        } else {
            before(beat, anchor)
        }
    };
    let first = candidate(1)?;
    if ordered(first) {
        return Ok(first);
    }
    // At very large beat numbers several adjacent fractions can become the same f64. A full
    // beat always advances Phira's clock within i32, so search that interval for the first change.
    let (mut low, mut high) = (2, FINE_STEPS);
    while low < high {
        let mid = (low + high) / 2;
        if ordered(candidate(mid)?) {
            high = mid;
        } else {
            low = mid + 1;
        }
    }
    candidate(low)
}

/// The adjacent Farey fraction when the fixed grid leaves no room between two exact keys.
fn fraction_neighbor(anchor: Rational, after: bool) -> Result<Rational, FormatError> {
    // For p/q in lowest terms, a neighbor r/s has qr - ps = ±1. The largest such s within the
    // denominator limit minimizes the gap 1/(qs). Euclid supplies x with px = 1 modulo q.
    let part = anchor.fract();
    let (p, q) = (part.numer(), part.denom());
    let (mut a, mut b) = (q, p);
    let (mut x, mut y) = (0, 1);
    while b != 0 {
        (x, y) = (y, x - (a / b) * y);
        (a, b) = (b, a % b);
    }
    let sign = if after { 1 } else { -1 };
    let s = FINE_STEPS - (FINE_STEPS + sign * x).rem_euclid(q);
    let r = (p * s + sign) / q;
    // Whole parts are bounded by i32, and the fraction fields by u32. All products fit i128.
    let candidate = Rational::new(anchor.floor() * s + r, s).map_err(|_| crowded(anchor))?;
    if (after && !before(anchor, candidate)) || (!after && !before(candidate, anchor)) {
        return grid_neighbor(anchor, after);
    }
    Ok(candidate)
}

/// Only beats that need rounding have entries here. Simultaneous notes, events and tempos share one entry.
#[derive(Default)]
pub(super) struct Triples {
    replacements: HashMap<Rational, Rational>,
    pub(super) rounded: usize,
}

impl Triples {
    pub(super) fn new(tempo: &TempoMap, playfield: &LinePlayfield) -> Result<Self, FormatError> {
        let times = || {
            let changes = tempo.changes().iter().map(|change| change.beat);
            changes.chain(playfield.lines.iter().flat_map(|line| {
                // Only visual layers are exported. Independent judgment tracks cannot affect the grid.
                let events = line
                    .layers
                    .iter()
                    .flat_map(EventLayer::events)
                    .chain(line.extended.events());
                let notes = line.notes.iter().flat_map(|note| [note.beat, note.end_beat]);
                events.flat_map(|event| [event.start, event.end]).chain(notes)
            }))
        };
        let mut needs_rounding = false;
        for beat in times() {
            if i32::try_from(beat.floor()).is_err() {
                return Err(FormatError::Overflow(format!(
                    "beat {beat} is beyond what an RPE chart can hold"
                )));
            }
            needs_rounding |= beat.denom() > FINE_STEPS;
        }
        let mut triples = Self::default();
        if !needs_rounding {
            return Ok(triples);
        }

        let mut beats: Vec<_> = times().collect();
        beats.sort_unstable();
        beats.dedup();
        let mut i = 0;
        while i < beats.len() {
            if beats[i].denom() <= FINE_STEPS {
                i += 1;
                continue;
            }
            // Exact triples on either side are fixed. Only refine the run between them if the
            // normal 1/1920 rounding would merge keys or move one past its neighbor.
            let start = i;
            let left = start.checked_sub(1).map(|index| beats[index]);
            let mut previous = left;
            let mut refine = false;
            while i < beats.len() && beats[i].denom() > FINE_STEPS {
                let beat = beats[i];
                if let Some((encoded, _)) = fit_beat(beat) {
                    refine |= previous.is_some_and(|prev| !before(prev, encoded));
                    triples.replacements.insert(beat, encoded);
                    previous = Some(encoded);
                } else {
                    refine = true;
                }
                i += 1;
            }
            let right = beats.get(i).copied();
            if refine || previous.zip(right).is_some_and(|(a, b)| !before(a, b)) {
                let run = &beats[start..i];
                triples
                    .refine(run, left, right, grid_neighbor)
                    .or_else(|_| triples.refine(run, left, right, fraction_neighbor))?;
            }
        }
        Ok(triples)
    }

    fn refine(
        &mut self,
        beats: &[Rational],
        left: Option<Rational>,
        right: Option<Rational>,
        neighbor: fn(Rational, bool) -> Result<Rational, FormatError>,
    ) -> Result<(), FormatError> {
        // Spread coincident keys forward first. Work back from the next exact key to make room
        // at the far end without ever changing either exact anchor.
        let mut previous = left;
        for &beat in beats {
            let step = nearest(beat, FINE_STEPS).ok_or_else(|| crowded(beat))?;
            let mut encoded = Rational::new(step, FINE_STEPS).map_err(|_| crowded(beat))?;
            if let Some(prev) = previous
                && !before(prev, encoded)
            {
                encoded = neighbor(prev, true)?;
            }
            self.replacements.insert(beat, encoded);
            previous = Some(encoded);
        }
        let mut next = right.unwrap_or(Rational::from_integer(i64::from(i32::MAX) + 1));
        let tolerance = Rational::new(1, 2 * ROUNDING_STEPS).map_err(|_| crowded(beats[0]))?;
        for &beat in beats.iter().rev() {
            let encoded = self.replacements.get_mut(&beat).ok_or_else(|| crowded(beat))?;
            if !before(*encoded, next) {
                *encoded = neighbor(next, false)?;
            }
            if i32::try_from(encoded.floor()).is_err()
                || left.is_some_and(|prev| !before(prev, *encoded))
                || beat < encoded.checked_sub(tolerance).map_err(|_| crowded(beat))?
                || beat > encoded.checked_add(tolerance).map_err(|_| crowded(beat))?
            {
                return Err(crowded(beat));
            }
            next = *encoded;
        }
        Ok(())
    }

    /// The beat that `write` writes for `beat`, so that a time made from it, such as a beat later, lands on the
    /// same grid.
    pub(super) fn encoded(&self, beat: Rational) -> Rational {
        self.replacements.get(&beat).copied().unwrap_or(beat)
    }

    pub(super) fn write(&mut self, beat: Rational) -> Value {
        if let Some(&encoded) = self.replacements.get(&beat) {
            self.rounded += 1;
            beat_to_triple(encoded)
        } else {
            beat_to_triple(beat)
        }
    }
}
