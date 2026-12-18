//! Timing shared between the difficulties of a song (D235).
//!
//! VISION's cross-difficulty rules have every difficulty share the timing (the offset, the tempo map and the time
//! signatures) unless the author overrides some of it for one difficulty. URC keeps a copy of the timing in each
//! chart, so sharing is worked out per property: a chart shares a property with another when the two values are the
//! same. A chart with its own offset still shares the tempo map with the others, and a change to the tempo reaches
//! it while its offset stays its own.
//!
//! [`follow`] gives a chart's timing after a shared change, and [`sharing`] lists the charts a change would reach.
//! [`shifting`] lists the charts a shared insert or delete of beats reaches.
//! [`Edit::SetTiming`](crate::Edit::SetTiming) and [`Edit::Retime`](crate::Edit::Retime) with `shared` set apply the
//! change to all of them in one step.
//!
//! ```
//! use urg_core::{Rational, TempoMap};
//! use urg_editor::shared::follow;
//! use urg_urc::Timing;
//!
//! let tempo = |bpm: i64| TempoMap::constant(Rational::from(bpm)).unwrap();
//! let master = Timing { offset: Rational::ZERO, tempo: tempo(120), meters: vec![] };
//! // Expert overrides the offset only.
//! let expert = Timing { offset: Rational::new(1, 10).unwrap(), ..master.clone() };
//! let faster = Timing { tempo: tempo(150), ..master.clone() };
//! let followed = follow(&master, &faster, &expert);
//! assert_eq!(followed.offset, Rational::new(1, 10).unwrap());
//! assert_eq!(followed.tempo, tempo(150));
//! ```

use urg_urc::{Document, Timing};

/// The timing `other` has after a chart whose timing was `old` changes to `new`: each property `other` shared with
/// `old` takes the new value, and each one it overrode stays as it was.
pub fn follow(old: &Timing, new: &Timing, other: &Timing) -> Timing {
    Timing {
        offset: if other.offset == old.offset {
            new.offset
        } else {
            other.offset
        },
        tempo: if other.tempo == old.tempo {
            new.tempo.clone()
        } else {
            other.tempo.clone()
        },
        meters: if other.meters == old.meters {
            new.meters.clone()
        } else {
            other.meters.clone()
        },
    }
}

/// The IDs of the other charts that share at least one timing property with `chart`, in document order. A chart
/// that is not in the document shares with none.
pub fn sharing(document: &Document, chart: &str) -> Vec<String> {
    let Some(timing) = document.chart(chart).map(|chart| &chart.timing) else {
        return Vec::new();
    };
    document
        .charts
        .iter()
        .filter(|other| other.id != chart)
        .filter(|other| {
            other.timing.offset == timing.offset
                || other.timing.tempo == timing.tempo
                || other.timing.meters == timing.meters
        })
        .map(|other| other.id.clone())
        .collect()
}

/// The IDs of the other charts that a shared [`Edit::ShiftBeats`](crate::Edit::ShiftBeats) reaches, in document
/// order: those with the same tempo map as `chart` (D242). Only there does a beat fall at the same time in every
/// chart, so inserting or deleting a bar keeps them in step; a chart with its own offset still counts, because
/// the shift moves beats and leaves the offset alone. A chart that is not in the document reaches none.
pub fn shifting(document: &Document, chart: &str) -> Vec<String> {
    let Some(tempo) = document.chart(chart).map(|chart| &chart.timing.tempo) else {
        return Vec::new();
    };
    document
        .charts
        .iter()
        .filter(|other| other.id != chart && other.timing.tempo == *tempo)
        .map(|other| other.id.clone())
        .collect()
}

#[cfg(test)]
mod tests;
