//! Inserting beats into a chart and taking them out (D239), as "insert bar" and "delete bar" in an editor do.
//!
//! [`shift`] moves everything from a beat on by a number of beats. With a positive number the beats are inserted
//! there: notes and animations from that beat on move later, and holds, slides and events that run across it get
//! longer. With a negative number the beats from that beat on are taken out: the notes that start in them are
//! removed, everything after them moves earlier, and what runs into or across them gets shorter.
//!
//! Tempo changes, time signatures and speed changes are settings rather than objects, so they follow a slightly
//! different rule. When beats are inserted, a change at exactly the insertion point stays there, so the inserted
//! beats take the tempo, time signature and speed in effect from that point, like the bar that was there. When
//! beats are taken out, the changes inside them collapse onto the point where they start, and of those only the
//! last of each kind is kept, so that what follows the removed beats keeps the tempo, time signature and speed it
//! had. The offset does not change.
//!
//! Lengths in seconds or at a fixed tempo keep their length in time, as with [`crate::retime`].
//!
//! ```
//! use urg_core::Rational;
//! use urg_editor::shift::shift;
//! use urg_urc::Chart;
//!
//! let mut chart = Chart::new("master", Rational::from(120));
//! let ring = chart.ring.get_or_insert_with(Default::default);
//! ring.notes.push(serde_json::from_str(r#"{"id": 1, "beat": "4", "type": "tap", "key": 1}"#).unwrap());
//! ring.notes.push(serde_json::from_str(r#"{"id": 2, "beat": "8", "type": "tap", "key": 2}"#).unwrap());
//! // Take out the bar from beat 4 to beat 8: the first tap goes, the second moves to beat 4.
//! let shifted = shift(&chart, Rational::from(4), Rational::from(-4)).unwrap();
//! let notes = &shifted.chart.ring.unwrap().notes;
//! assert_eq!(notes.len(), 1);
//! assert_eq!(notes[0].beat, Rational::from(4));
//! assert_eq!(shifted.removed_ring_notes[0].0, 1);
//! ```

use thiserror::Error;
use urg_core::{Rational, TempoChange, TempoError, TempoMap};
use urg_urc::{Chart, ObjectId, Timing};

use crate::retime::{Map, Mover, RetimeError, move_chart};

/// Why beats could not be inserted or taken out.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum ShiftError {
    /// The point is before beat 0, where the tempo map starts.
    #[error("beats can only be inserted or taken out from beat 0 on, not from beat {0}")]
    BeforeStart(Rational),
    /// The number of beats is 0.
    #[error("there are no beats to insert or take out")]
    Nothing,
    /// An object's beat does not fit after the move.
    #[error(transparent)]
    Move(#[from] RetimeError),
    /// The tempo map could not be shifted.
    #[error("the tempo cannot be shifted: {0}")]
    Tempo(#[from] TempoError),
}

/// A chart with beats inserted or taken out, and the notes that were taken out with them.
#[derive(Debug, Clone, PartialEq)]
pub struct Shifted {
    /// The changed chart.
    pub chart: Chart,
    /// The IDs of the ring notes that started in the beats taken out.
    pub removed_ring_notes: Vec<ObjectId>,
    /// The IDs of the line notes that started in the beats taken out.
    pub removed_line_notes: Vec<ObjectId>,
}

/// Returns `chart` with `beats` beats inserted at beat `at`, or taken out from beat `at` on when `beats` is
/// negative. See the [module documentation](self).
///
/// # Errors
///
/// [`ShiftError::BeforeStart`] for a point before beat 0, [`ShiftError::Nothing`] for 0 beats,
/// [`ShiftError::Move`] when a moved beat does not fit, and [`ShiftError::Tempo`] when the tempo map cannot be
/// shifted.
pub fn shift(chart: &Chart, at: Rational, beats: Rational) -> Result<Shifted, ShiftError> {
    if at.is_negative() {
        return Err(ShiftError::BeforeStart(at));
    }
    if beats.is_zero() {
        return Err(ShiftError::Nothing);
    }
    let span = Span::new(at, beats)?;
    let mut moved = chart.clone();
    let mut removed_ring_notes = Vec::new();
    let mut removed_line_notes = Vec::new();
    if let Some(end) = span.end {
        let taken = |beat: Rational| beat >= at && beat < end;
        if let Some(ring) = &mut moved.ring {
            ring.notes.retain(|note| {
                let is_taken = taken(note.beat);
                if is_taken {
                    removed_ring_notes.push(note.id);
                }
                !is_taken
            });
        }
        if let Some(lines) = &mut moved.lines {
            for line in &mut lines.lines {
                line.notes.retain(|note| {
                    let is_taken = taken(note.beat);
                    if is_taken {
                        removed_line_notes.push(note.id);
                    }
                    !is_taken
                });
            }
        }
    }
    let changes = span.settings(chart.timing.tempo.changes(), |change| change.beat, |_, _| true)?;
    let tempo = TempoMap::new(
        changes
            .into_iter()
            .map(|(beat, change)| TempoChange { beat, ..change })
            .collect(),
    )?;
    let meters = span
        .settings(&chart.timing.meters, |meter| meter.beat, |_, _| true)?
        .into_iter()
        .map(|(beat, meter)| urg_urc::meter::Meter { beat, ..meter })
        .collect();
    let timing = Timing {
        offset: chart.timing.offset,
        tempo,
        meters,
    };
    // Speed changes are settings too; they are moved here rather than with the notes.
    let speeds = moved.ring.as_mut().map(|ring| std::mem::take(&mut ring.speed_changes));
    let mover = Mover {
        old: &chart.timing,
        new: &timing,
        map: Map::Shift { at, beats },
    };
    move_chart(&mut moved, &mover)?;
    if let (Some(ring), Some(speeds)) = (&mut moved.ring, speeds) {
        ring.speed_changes = span
            .settings(&speeds, |change| change.beat, |a, b| a.target == b.target)?
            .into_iter()
            .map(|(beat, change)| urg_urc::ring::SpeedChange { beat, ..change })
            .collect();
    }
    moved.timing = timing;
    Ok(Shifted {
        chart: moved,
        removed_ring_notes,
        removed_line_notes,
    })
}

/// Where beats are inserted or taken out.
#[derive(Debug, Clone, Copy)]
struct Span {
    at: Rational,
    beats: Rational,
    /// The end of the beats taken out, or `None` when beats are inserted.
    end: Option<Rational>,
}

impl Span {
    fn new(at: Rational, beats: Rational) -> Result<Self, TempoError> {
        let end = if beats.is_negative() {
            Some(at.checked_sub(beats)?)
        } else {
            None
        };
        Ok(Self { at, beats, end })
    }

    /// Moves the settings `items`, in order of beat, as the module documentation says, and returns each kept one
    /// with its new beat. Of the settings that collapse onto the start of the beats taken out, only the last of
    /// those that `same` says are of one kind is kept.
    fn settings<T: Clone>(
        self,
        items: &[T],
        beat: impl Fn(&T) -> Rational,
        same: impl Fn(&T, &T) -> bool,
    ) -> Result<Vec<(Rational, T)>, TempoError> {
        let mut kept: Vec<(Rational, T, bool)> = Vec::with_capacity(items.len());
        for item in items {
            let old = beat(item);
            let (new, collapsed) = match self.end {
                None if old <= self.at => (old, false),
                None => (old.checked_add(self.beats)?, false),
                Some(_) if old < self.at => (old, false),
                Some(end) if old <= end => (self.at, true),
                Some(_) => (old.checked_add(self.beats)?, false),
            };
            if collapsed {
                kept.retain(|(_, other, was_collapsed)| !(*was_collapsed && same(other, item)));
            }
            kept.push((new, item.clone(), collapsed));
        }
        Ok(kept.into_iter().map(|(beat, item, _)| (beat, item)).collect())
    }
}

#[cfg(test)]
mod tests;
