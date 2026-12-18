//! Selecting the notes in a stretch of the timeline (D254), as a box drawn over the timeline does.
//!
//! [`select`] lists the ring notes and line notes of a chart that fall in an [`Area`]: from one beat up to, but not
//! including, another. [`Reach::Starts`] takes the notes that start there; [`Reach::Overlaps`] also takes holds and
//! slides that started earlier and are still going, as a box over the drawn length of a note picks it. The area can
//! leave out the ring notes and keep to the notes of some judgment lines, so a box drawn over one line's lane picks
//! only that line's notes. The result is a [`Selection`] in beat order, ready for [`crate::clipboard::copy`],
//! [`crate::nudge::move_by`], [`crate::delete::delete`] and the rest, and [`Selection::add`],
//! [`Selection::remove`] and [`Selection::toggle`] combine it with what was selected before.
//!
//! Lines themselves are never picked: a line lasts the whole chart, and a box over a stretch of time means its
//! notes.
//!
//! ```
//! use urg_core::Rational;
//! use urg_editor::area::{Area, select};
//! use urg_urc::ring::{Key, NoteModifiers, RingNote, RingNoteKind, RingPlayfield};
//! use urg_urc::{Chart, ObjectId};
//!
//! let tap = |id, beat| RingNote {
//!     id: ObjectId(id),
//!     beat: Rational::from(beat),
//!     kind: RingNoteKind::Tap { key: Key::new(1).unwrap(), style: Default::default() },
//!     modifiers: NoteModifiers::default(),
//!     extensions: Default::default(),
//! };
//! let mut chart = Chart::new("master", Rational::from(120));
//! chart.ring = Some(RingPlayfield { notes: vec![tap(1, 0), tap(2, 2), tap(3, 4)], ..Default::default() });
//!
//! let selection = select(&chart, &Area::new(Rational::from(1), Rational::from(4)))?;
//! assert_eq!(selection.ring_notes, [ObjectId(2)]);
//! # Ok::<(), urg_editor::area::AreaError>(())
//! ```

use serde::{Deserialize, Serialize};
use thiserror::Error;
use urg_core::{Rational, TempoError, TempoMap};
use urg_urc::ring::{RingNote, RingNoteKind, SlideDuration};
use urg_urc::{Chart, ObjectId};

use crate::clipboard::Selection;

/// Which notes an [`Area`] takes.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Reach {
    /// The notes that start in the area.
    #[default]
    Starts,
    /// Also the notes that started before it and are still going when it begins.
    Overlaps,
}

/// A stretch of the timeline to select from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Area {
    /// The first beat in the area.
    pub from: Rational,
    /// The beat where the area ends, not part of it.
    pub to: Rational,
    /// Which notes to take.
    #[serde(default)]
    pub reach: Reach,
    /// Whether to take ring notes.
    #[serde(default = "yes")]
    pub ring_notes: bool,
    /// The judgment lines whose notes to take, or `None` for every line. An empty list takes no line notes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lines: Option<Vec<ObjectId>>,
}

const fn yes() -> bool {
    true
}

impl Area {
    /// Every note that starts from beat `from` up to beat `to`.
    #[must_use]
    pub const fn new(from: Rational, to: Rational) -> Self {
        Self {
            from,
            to,
            reach: Reach::Starts,
            ring_notes: true,
            lines: None,
        }
    }
}

/// Why the notes in an area could not be listed.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum AreaError {
    /// The area ends before it starts.
    #[error("the area ends at beat {to}, before it starts at beat {from}")]
    Backwards {
        /// Where it starts.
        from: Rational,
        /// Where it ends.
        to: Rational,
    },
    /// The area names a judgment line the chart does not have.
    #[error("the chart has no judgment line {0}")]
    LineNotFound(ObjectId),
    /// The end of a hold or slide does not fit.
    #[error("the end of ring note {note} is out of range: {source}")]
    End {
        /// The note.
        note: ObjectId,
        /// Why.
        source: TempoError,
    },
}

/// The notes of `chart` in `area`, as the module describes.
///
/// # Errors
///
/// [`AreaError::Backwards`] when `area.to` is before `area.from`, [`AreaError::LineNotFound`] for a line the chart
/// does not have, and [`AreaError::End`] when [`Reach::Overlaps`] needs the end of a note that does not fit.
pub fn select(chart: &Chart, area: &Area) -> Result<Selection, AreaError> {
    if area.to < area.from {
        return Err(AreaError::Backwards {
            from: area.from,
            to: area.to,
        });
    }
    let lines: Vec<_> = chart.lines.iter().flat_map(|playfield| &playfield.lines).collect();
    if let Some(wanted) = &area.lines
        && let Some(&missing) = wanted.iter().find(|id| !lines.iter().any(|line| line.id == **id))
    {
        return Err(AreaError::LineNotFound(missing));
    }
    let takes = |start: Rational, end: Rational| {
        start < area.to && (start >= area.from || (area.reach == Reach::Overlaps && end > area.from))
    };
    let mut ring = Vec::new();
    if area.ring_notes {
        for note in chart.ring.iter().flat_map(|ring| &ring.notes) {
            let end = match area.reach {
                Reach::Starts => note.beat,
                Reach::Overlaps => {
                    ring_end(note, &chart.timing.tempo).map_err(|source| AreaError::End { note: note.id, source })?
                }
            };
            if takes(note.beat, end) {
                ring.push((note.beat, note.id));
            }
        }
    }
    let mut line_notes = Vec::new();
    for line in lines {
        if area.lines.as_ref().is_some_and(|wanted| !wanted.contains(&line.id)) {
            continue;
        }
        for note in &line.notes {
            if takes(note.beat, note.end_beat.max(note.beat)) {
                line_notes.push((note.beat, note.id));
            }
        }
    }
    ring.sort();
    line_notes.sort();
    Ok(Selection {
        ring_notes: ring.into_iter().map(|(_, id)| id).collect(),
        lines: Vec::new(),
        line_notes: line_notes.into_iter().map(|(_, id)| id).collect(),
    })
}

/// The beat where a ring note ends: the end of its hold, or of its slowest slide track.
fn ring_end(note: &RingNote, tempo: &TempoMap) -> Result<Rational, TempoError> {
    match &note.kind {
        RingNoteKind::Hold { duration, .. } | RingNoteKind::TouchHold { duration, .. } => {
            Ok(duration.end_beat(note.beat, tempo)?.max(note.beat))
        }
        RingNoteKind::Slide { tracks, .. } => {
            let mut end = note.beat;
            for track in tracks {
                let mut beat = track.wait.end_beat(note.beat, tempo)?;
                match &track.duration {
                    SlideDuration::Total(span) => beat = span.end_beat(beat, tempo)?,
                    SlideDuration::PerSegment(spans) => {
                        for span in spans {
                            beat = span.end_beat(beat, tempo)?;
                        }
                    }
                }
                end = end.max(beat);
            }
            Ok(end)
        }
        _ => Ok(note.beat),
    }
}

#[cfg(test)]
mod tests;
