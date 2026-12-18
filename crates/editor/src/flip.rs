//! Mirroring or turning the selected notes and judgment lines (D250), the editing counterpart of the mirror and
//! rotation of a whole chart in `urg_converter::transform`.
//!
//! [`flip`] turns a [`Selection`] into [`Edit`]s for [`Project::apply`](crate::Project::apply), so a flip is one
//! undoable step. Each object moves as `urg_converter::transform::apply` would move it in a whole chart:
//!
//! - Ring notes are mirrored or turned by whole keys about the center of the ring. A raw note, kept as the text of
//!   its source format, cannot be read and stays as it was; [`Flipped::raw_notes`] lists them.
//! - A selected judgment line is mirrored with its animations and notes, and takes every line that follows it, so
//!   the whole family keeps its shape. A line's position and angle are in its parent's frame, so a line whose parent
//!   is not selected is mirrored across that parent.
//! - A line note selected on its own moves on its line: a left and right mirror sends it to the other end of the
//!   line, an up and down mirror to the other side.
//!
//! Lines turn only by half circles, which are both mirrors at once; other turns would push them off a canvas that
//! is wider than it is tall.
//!
//! ```
//! use urg_converter::transform::Transform;
//! use urg_core::Rational;
//! use urg_editor::clipboard::Selection;
//! use urg_editor::flip::flip;
//! use urg_editor::{Edit, Project};
//! use urg_urc::ring::{Key, NoteModifiers, RingNote, RingNoteKind};
//! use urg_urc::{Chart, Document, ObjectId};
//!
//! let mut document = Document::new();
//! document.charts.push(Chart::new("master", Rational::from(120)));
//! let mut project = Project::new(document);
//! let tap = RingNote {
//!     id: ObjectId(0),
//!     beat: Rational::from(4),
//!     kind: RingNoteKind::Tap { key: Key::new(1)?, style: Default::default() },
//!     modifiers: NoteModifiers::default(),
//!     extensions: Default::default(),
//! };
//! let ids = project.apply("Add a tap", [Edit::AddRingNote { chart: "master".into(), note: tap }])?;
//! let selection = Selection { ring_notes: ids.clone(), ..Default::default() };
//! let chart = project.document().chart("master").unwrap();
//! let flipped = flip(chart, &selection, Transform::MirrorLeftRight)?;
//! project.apply("Mirror", flipped.edits)?;
//! let note = project.ring_note("master", ids[0]).unwrap();
//! // Key 1 at the top right becomes key 8 at the top left.
//! assert!(matches!(note.kind, RingNoteKind::Tap { key, .. } if key.number() == 8));
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```

use std::collections::BTreeSet;

use thiserror::Error;
use urg_converter::transform::{Transform, mirror_line, mirror_line_note, transform_ring_note};
use urg_urc::line::JudgeLine;
use urg_urc::{Chart, ObjectId};

use crate::Edit;
use crate::clipboard::Selection;

/// The edits of a flip.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Flipped {
    /// The edits, one per changed note or line, to apply as one step. A note or line that the flip leaves as it
    /// was, such as after a whole turn, gets none.
    pub edits: Vec<Edit>,
    /// The selected ring notes kept as raw text, which stay where they are.
    pub raw_notes: Vec<ObjectId>,
}

/// Why the selection cannot be flipped.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum FlipError {
    /// A selected ring note is not in the chart.
    #[error("no ring note {0} in the chart")]
    RingNoteNotFound(ObjectId),
    /// A selected line is not in the chart.
    #[error("no judgment line {0} in the chart")]
    LineNotFound(ObjectId),
    /// A selected line note is not in the chart.
    #[error("no line note {0} in the chart")]
    LineNoteNotFound(ObjectId),
    /// Lines and line notes turn only by half circles.
    #[error("judgment lines can only turn by half a circle, not by {steps} eighths")]
    LineRotation {
        /// The eighths asked for.
        steps: i32,
    },
}

/// The edits that mirror or turn the selected objects of `chart`, as the module describes.
///
/// # Errors
///
/// [`FlipError::RingNoteNotFound`], [`FlipError::LineNotFound`] or [`FlipError::LineNoteNotFound`] for a selected
/// ID the chart does not have, and [`FlipError::LineRotation`] for a turn of lines or line notes that is not a whole
/// number of half circles.
pub fn flip(chart: &Chart, selection: &Selection, transform: Transform) -> Result<Flipped, FlipError> {
    let mut flipped = Flipped::default();
    let ring_notes = chart
        .ring
        .as_ref()
        .map(|ring| ring.notes.as_slice())
        .unwrap_or_default();
    let mut seen = BTreeSet::new();
    for id in &selection.ring_notes {
        let original = ring_notes
            .iter()
            .find(|note| note.id == *id)
            .ok_or(FlipError::RingNoteNotFound(*id))?;
        if !seen.insert(*id) {
            continue;
        }
        let mut note = original.clone();
        if transform_ring_note(&mut note, transform) {
            // A whole turn, or a mirror of a note on the axis, leaves the note where it was.
            if note != *original {
                flipped.edits.push(Edit::UpdateRingNote {
                    chart: chart.id.clone(),
                    note,
                });
            }
        } else {
            flipped.raw_notes.push(*id);
        }
    }

    let lines = chart
        .lines
        .as_ref()
        .map(|lines| lines.lines.as_slice())
        .unwrap_or_default();
    if let Some(missing) = selection
        .lines
        .iter()
        .find(|id| !lines.iter().any(|line| line.id == **id))
    {
        return Err(FlipError::LineNotFound(*missing));
    }
    let family = family(lines, &selection.lines);
    let mut owners = Vec::new();
    for id in &selection.line_notes {
        let line = lines
            .iter()
            .find(|line| line.notes.iter().any(|note| note.id == *id))
            .ok_or(FlipError::LineNoteNotFound(*id))?;
        owners.push(line.id);
    }
    if family.is_empty() && selection.line_notes.is_empty() {
        return Ok(flipped);
    }
    let mirrors = line_mirrors(transform)?;
    for original in lines.iter().filter(|line| family.contains(&line.id)) {
        let mut line = original.clone();
        for &is_vertical in mirrors {
            mirror_line(&mut line, is_vertical);
        }
        if line == *original {
            continue;
        }
        for (note, before) in line.notes.iter().zip(&original.notes) {
            if note != before {
                flipped.edits.push(Edit::UpdateLineNote {
                    chart: chart.id.clone(),
                    note: note.clone(),
                });
            }
        }
        flipped.edits.push(Edit::UpdateLine {
            chart: chart.id.clone(),
            line,
        });
    }
    let mut seen = BTreeSet::new();
    for (id, owner) in selection.line_notes.iter().zip(owners) {
        if family.contains(&owner) || !seen.insert(*id) {
            continue;
        }
        let mut note = lines
            .iter()
            .flat_map(|line| &line.notes)
            .find(|note| note.id == *id)
            .cloned()
            .ok_or(FlipError::LineNoteNotFound(*id))?;
        let original = note.clone();
        for &is_vertical in mirrors {
            mirror_line_note(&mut note, is_vertical);
        }
        if note != original {
            flipped.edits.push(Edit::UpdateLineNote {
                chart: chart.id.clone(),
                note,
            });
        }
    }
    Ok(flipped)
}

/// The mirrors that make up `transform` for lines: `false` is left and right, `true` up and down.
fn line_mirrors(transform: Transform) -> Result<&'static [bool], FlipError> {
    match transform {
        Transform::MirrorLeftRight => Ok(&[false]),
        Transform::MirrorUpDown => Ok(&[true]),
        Transform::Rotate { steps } => match steps.rem_euclid(8) {
            0 => Ok(&[]),
            4 => Ok(&[false, true]),
            _ => Err(FlipError::LineRotation { steps }),
        },
    }
}

/// The selected lines and every line that follows one of them, through any number of parents.
fn family(lines: &[JudgeLine], selected: &[ObjectId]) -> BTreeSet<ObjectId> {
    let mut family: BTreeSet<ObjectId> = selected.iter().copied().collect();
    loop {
        let before = family.len();
        for line in lines {
            if line.parent.is_some_and(|parent| family.contains(&parent)) {
                family.insert(line.id);
            }
        }
        if family.len() == before {
            return family;
        }
    }
}

#[cfg(test)]
mod tests;
