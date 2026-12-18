//! Moving the selected notes and judgment lines in time, and snapping the selected notes to the beat grid (D252).
//!
//! Both turn a [`Selection`] into [`Edit`]s for [`Project::apply`](crate::Project::apply), so each is one undoable
//! step:
//!
//! - [`move_by`] moves everything selected by the same number of beats, as dragging a selection along the timeline
//!   or the nudge keys do. A selected line moves with its animations and all its notes, so its motion keeps the same
//!   timing against them. Hold and slide lengths stay as they are.
//! - [`quantize`] moves each selected note to the nearest line of a [`Grid`], counted from the start of each bar
//!   under the chart's time signatures as [`Grid::snap_in_bars`] does. The notes of a selected line are snapped too,
//!   but not its animations. A line note's end snaps on its own and never comes before its start. Only notes that
//!   move become edits.
//!
//! ```
//! use urg_core::Rational;
//! use urg_editor::clipboard::Selection;
//! use urg_editor::nudge::{move_by, quantize};
//! use urg_editor::snap::Grid;
//! use urg_editor::{Edit, Project};
//! use urg_urc::ring::{Key, NoteModifiers, RingNote, RingNoteKind};
//! use urg_urc::{Chart, Document, ObjectId};
//!
//! let mut document = Document::new();
//! document.charts.push(Chart::new("master", Rational::from(120)));
//! let mut project = Project::new(document);
//! let tap = RingNote {
//!     id: ObjectId(0),
//!     beat: "9/10".parse()?,
//!     kind: RingNoteKind::Tap { key: Key::new(1)?, style: Default::default() },
//!     modifiers: NoteModifiers::default(),
//!     extensions: Default::default(),
//! };
//! let ids = project.apply("Add a tap", [Edit::AddRingNote { chart: "master".into(), note: tap }])?;
//! let selection = Selection { ring_notes: ids.clone(), ..Default::default() };
//! let chart = project.document().chart("master").unwrap();
//! project.apply("Snap", quantize(chart, &selection, Grid::new(4)?)?)?;
//! assert_eq!(project.ring_note("master", ids[0]).unwrap().beat, Rational::ONE);
//! let chart = project.document().chart("master").unwrap();
//! project.apply("Later", move_by(chart, &selection, "1/2".parse()?)?)?;
//! assert_eq!(project.ring_note("master", ids[0]).unwrap().beat, "3/2".parse()?);
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```

use std::collections::BTreeSet;

use thiserror::Error;
use urg_core::{Rational, RationalError};
use urg_urc::line::{JudgeLine, LineNote};
use urg_urc::meter::Meter;
use urg_urc::ring::RingNote;
use urg_urc::{Chart, ObjectId};

use crate::Edit;
use crate::clipboard::Selection;
use crate::snap::{Grid, SnapError};

/// Why the selection cannot be moved or snapped.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum NudgeError {
    /// A selected ring note is not in the chart.
    #[error("no ring note {0} in the chart")]
    RingNoteNotFound(ObjectId),
    /// A selected line is not in the chart.
    #[error("no judgment line {0} in the chart")]
    LineNotFound(ObjectId),
    /// A selected line note is not in the chart.
    #[error("no line note {0} in the chart")]
    LineNoteNotFound(ObjectId),
    /// The move would put a note or a line's animation before beat 0.
    #[error("the move would put something before the first beat")]
    BeforeStart,
    /// A beat does not fit after the move.
    #[error("a beat is out of range after the move: {0}")]
    Beat(#[from] RationalError),
    /// A beat could not be snapped.
    #[error(transparent)]
    Snap(#[from] SnapError),
}

/// The selected objects of a chart, found by ID.
struct Picked<'a> {
    ring_notes: Vec<&'a RingNote>,
    lines: Vec<&'a JudgeLine>,
    /// Line notes selected on their own, not on a selected line.
    line_notes: Vec<&'a LineNote>,
}

fn pick<'a>(chart: &'a Chart, selection: &Selection) -> Result<Picked<'a>, NudgeError> {
    let ring_notes = chart
        .ring
        .as_ref()
        .map(|ring| ring.notes.as_slice())
        .unwrap_or_default();
    let lines = chart
        .lines
        .as_ref()
        .map(|lines| lines.lines.as_slice())
        .unwrap_or_default();
    let mut picked = Picked {
        ring_notes: Vec::new(),
        lines: Vec::new(),
        line_notes: Vec::new(),
    };
    let mut seen = BTreeSet::new();
    for id in &selection.ring_notes {
        let note = ring_notes
            .iter()
            .find(|note| note.id == *id)
            .ok_or(NudgeError::RingNoteNotFound(*id))?;
        if seen.insert(*id) {
            picked.ring_notes.push(note);
        }
    }
    let mut seen = BTreeSet::new();
    for id in &selection.lines {
        let line = lines
            .iter()
            .find(|line| line.id == *id)
            .ok_or(NudgeError::LineNotFound(*id))?;
        if seen.insert(*id) {
            picked.lines.push(line);
        }
    }
    let mut seen = BTreeSet::new();
    for id in &selection.line_notes {
        let (line, note) = lines
            .iter()
            .find_map(|line| line.notes.iter().find(|note| note.id == *id).map(|note| (line, note)))
            .ok_or(NudgeError::LineNoteNotFound(*id))?;
        if !selection.lines.contains(&line.id) && seen.insert(*id) {
            picked.line_notes.push(note);
        }
    }
    Ok(picked)
}

/// The edits that move every selected object of `chart` by `offset` beats, later for a positive offset.
///
/// # Errors
///
/// [`NudgeError::RingNoteNotFound`], [`NudgeError::LineNotFound`] or [`NudgeError::LineNoteNotFound`] for a
/// selected ID the chart does not have, [`NudgeError::BeforeStart`] when something would come before beat 0, and
/// [`NudgeError::Beat`] when a beat does not fit.
pub fn move_by(chart: &Chart, selection: &Selection, offset: Rational) -> Result<Vec<Edit>, NudgeError> {
    let picked = pick(chart, selection)?;
    let shift = |beat: Rational| -> Result<Rational, NudgeError> {
        let moved = beat.checked_add(offset)?;
        if moved < Rational::ZERO {
            return Err(NudgeError::BeforeStart);
        }
        Ok(moved)
    };
    let mut edits = Vec::new();
    if offset == Rational::ZERO {
        return Ok(edits);
    }
    for note in picked.ring_notes {
        let mut note = note.clone();
        note.beat = shift(note.beat)?;
        edits.push(Edit::UpdateRingNote {
            chart: chart.id.clone(),
            note,
        });
    }
    for line in picked.lines {
        let mut line = line.clone();
        for note in &mut line.notes {
            note.beat = shift(note.beat)?;
            note.end_beat = shift(note.end_beat)?;
            edits.push(Edit::UpdateLineNote {
                chart: chart.id.clone(),
                note: note.clone(),
            });
        }
        for event in crate::clipboard::events_mut(&mut line) {
            event.start = shift(event.start)?;
            event.end = shift(event.end)?;
        }
        edits.push(Edit::UpdateLine {
            chart: chart.id.clone(),
            line,
        });
    }
    for note in picked.line_notes {
        let mut note = note.clone();
        note.beat = shift(note.beat)?;
        note.end_beat = shift(note.end_beat)?;
        edits.push(Edit::UpdateLineNote {
            chart: chart.id.clone(),
            note,
        });
    }
    Ok(edits)
}

/// The edits that snap every selected note of `chart` to `grid`, counted from the start of each bar.
///
/// # Errors
///
/// [`NudgeError::RingNoteNotFound`], [`NudgeError::LineNotFound`] or [`NudgeError::LineNoteNotFound`] for a
/// selected ID the chart does not have, and [`NudgeError::Snap`] when a beat is too large to snap.
pub fn quantize(chart: &Chart, selection: &Selection, grid: Grid) -> Result<Vec<Edit>, NudgeError> {
    let picked = pick(chart, selection)?;
    let meters = &chart.timing.meters;
    let mut edits = Vec::new();
    for note in picked.ring_notes {
        let beat = grid.snap_in_bars(meters, note.beat)?;
        if beat != note.beat {
            let mut note = note.clone();
            note.beat = beat;
            edits.push(Edit::UpdateRingNote {
                chart: chart.id.clone(),
                note,
            });
        }
    }
    let line_notes = picked
        .lines
        .iter()
        .flat_map(|line| &line.notes)
        .chain(picked.line_notes);
    for note in line_notes {
        if let Some(note) = snap_line_note(note, grid, meters)? {
            edits.push(Edit::UpdateLineNote {
                chart: chart.id.clone(),
                note,
            });
        }
    }
    Ok(edits)
}

/// The note with its start and end snapped, or `None` when neither moves.
fn snap_line_note(note: &LineNote, grid: Grid, meters: &[Meter]) -> Result<Option<LineNote>, NudgeError> {
    let beat = grid.snap_in_bars(meters, note.beat)?;
    let end_beat = grid.snap_in_bars(meters, note.end_beat)?.max(beat);
    if beat == note.beat && end_beat == note.end_beat {
        return Ok(None);
    }
    Ok(Some(LineNote {
        beat,
        end_beat,
        ..note.clone()
    }))
}

#[cfg(test)]
mod tests;
