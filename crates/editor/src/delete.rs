//! Deleting the selected notes and judgment lines in one step (D253).
//!
//! [`delete`] turns a [`Selection`] into [`Edit`]s for [`Project::apply`](crate::Project::apply). A line goes with
//! its notes. Lines are removed after the lines that follow them, since a line that another line follows cannot be
//! removed. A line followed by a line that is not selected needs a choice, [`Followers`]:
//!
//! - [`Followers::Refuse`] deletes nothing and names the follower, so the editor can ask.
//! - [`Followers::Remove`] deletes the followers too, through any number of parents.
//! - [`Followers::Release`] keeps them: each follower takes the nearest ancestor that stays as its new parent, or
//!   none, and keeps its place at a beat, as [`crate::reparent::reparent`] does.
//!
//! ```
//! use urg_core::Rational;
//! use urg_editor::clipboard::Selection;
//! use urg_editor::delete::{Followers, delete};
//! use urg_editor::{Edit, Project};
//! use urg_urc::ring::{Key, NoteModifiers, RingNote, RingNoteKind};
//! use urg_urc::{Chart, Document, ObjectId};
//!
//! let mut document = Document::new();
//! document.charts.push(Chart::new("master", Rational::from(120)));
//! let mut project = Project::new(document);
//! let tap = RingNote {
//!     id: ObjectId(0),
//!     beat: Rational::ONE,
//!     kind: RingNoteKind::Tap { key: Key::new(1)?, style: Default::default() },
//!     modifiers: NoteModifiers::default(),
//!     extensions: Default::default(),
//! };
//! let ids = project.apply("Add a tap", [Edit::AddRingNote { chart: "master".into(), note: tap }])?;
//! let selection = Selection { ring_notes: ids.clone(), ..Default::default() };
//! let chart = project.document().chart("master").unwrap();
//! project.apply("Delete", delete(chart, &selection, Followers::Refuse)?)?;
//! assert!(project.ring_note("master", ids[0]).is_none());
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```

use std::collections::BTreeSet;

use serde::Deserialize;
use thiserror::Error;
use urg_core::Rational;
use urg_urc::line::JudgeLine;
use urg_urc::{Chart, ObjectId};

use crate::Edit;
use crate::clipboard::Selection;
use crate::reparent::{ReparentError, reparent};

/// What to do with lines that follow a deleted line but are not selected.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(tag = "followers", rename_all = "snake_case", deny_unknown_fields)]
pub enum Followers {
    /// Delete nothing and return [`DeleteError::Followed`].
    Refuse,
    /// Delete them too.
    Remove,
    /// Keep them, following the nearest ancestor that stays, and in place at `keep_at`.
    Release {
        /// The beat at which each kept follower stays where it was.
        keep_at: Rational,
    },
}

/// Why the selection cannot be deleted.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum DeleteError {
    /// A selected ring note is not in the chart.
    #[error("no ring note {0} in the chart")]
    RingNoteNotFound(ObjectId),
    /// A selected line is not in the chart.
    #[error("no judgment line {0} in the chart")]
    LineNotFound(ObjectId),
    /// A selected line note is not in the chart.
    #[error("no line note {0} in the chart")]
    LineNoteNotFound(ObjectId),
    /// A selected line is followed by a line that is not selected, and [`Followers::Refuse`] was asked for.
    #[error("judgment line {line} is followed by line {follower}, which is not selected")]
    Followed {
        /// The selected line.
        line: ObjectId,
        /// A line that follows it.
        follower: ObjectId,
    },
    /// A kept follower could not take its new parent.
    #[error(transparent)]
    Reparent(#[from] ReparentError),
}

/// The edits that delete the selection from `chart`, as the module describes.
///
/// # Errors
///
/// [`DeleteError::RingNoteNotFound`], [`DeleteError::LineNotFound`] or [`DeleteError::LineNoteNotFound`] for a
/// selected ID the chart does not have, and [`DeleteError::Followed`] for a followed line under
/// [`Followers::Refuse`].
pub fn delete(chart: &Chart, selection: &Selection, followers: Followers) -> Result<Vec<Edit>, DeleteError> {
    let ring_notes = chart
        .ring
        .as_ref()
        .map(|ring| ring.notes.as_slice())
        .unwrap_or_default();
    let playfield = chart.lines.as_ref();
    let lines = playfield.map(|lines| lines.lines.as_slice()).unwrap_or_default();
    for id in &selection.ring_notes {
        if !ring_notes.iter().any(|note| note.id == *id) {
            return Err(DeleteError::RingNoteNotFound(*id));
        }
    }
    let mut removed: BTreeSet<ObjectId> = BTreeSet::new();
    for id in &selection.lines {
        if !lines.iter().any(|line| line.id == *id) {
            return Err(DeleteError::LineNotFound(*id));
        }
        removed.insert(*id);
    }
    let mut note_owners = Vec::new();
    for id in &selection.line_notes {
        let line = lines
            .iter()
            .find(|line| line.notes.iter().any(|note| note.id == *id))
            .ok_or(DeleteError::LineNoteNotFound(*id))?;
        note_owners.push(line.id);
    }

    let mut released = Vec::new();
    match followers {
        Followers::Refuse => {
            let followed = lines
                .iter()
                .filter(|line| follows_removed(line, &removed))
                .find_map(|line| line.parent.map(|parent| (parent, line.id)));
            if let Some((line, follower)) = followed {
                return Err(DeleteError::Followed { line, follower });
            }
        }
        Followers::Remove => loop {
            let more: Vec<ObjectId> = lines
                .iter()
                .filter(|line| follows_removed(line, &removed))
                .map(|line| line.id)
                .collect();
            if more.is_empty() {
                break;
            }
            removed.extend(more);
        },
        Followers::Release { keep_at } => {
            if let Some(playfield) = playfield {
                for line in lines.iter().filter(|line| follows_removed(line, &removed)) {
                    let parent = kept_ancestor(lines, line, &removed);
                    released.push(reparent(playfield, line.id, parent, keep_at)?);
                }
            }
        }
    }

    let mut edits: Vec<Edit> = released
        .into_iter()
        .map(|line| Edit::UpdateLine {
            chart: chart.id.clone(),
            line,
        })
        .collect();
    for line in removal_order(lines, &removed) {
        edits.push(Edit::RemoveLine {
            chart: chart.id.clone(),
            id: line,
        });
    }
    let mut seen = BTreeSet::new();
    for (id, owner) in selection.line_notes.iter().zip(note_owners) {
        if !removed.contains(&owner) && seen.insert(*id) {
            edits.push(Edit::RemoveLineNote {
                chart: chart.id.clone(),
                id: *id,
            });
        }
    }
    let mut seen = BTreeSet::new();
    for id in &selection.ring_notes {
        if seen.insert(*id) {
            edits.push(Edit::RemoveRingNote {
                chart: chart.id.clone(),
                id: *id,
            });
        }
    }
    Ok(edits)
}

/// Whether `line` is kept but follows a removed line.
fn follows_removed(line: &JudgeLine, removed: &BTreeSet<ObjectId>) -> bool {
    !removed.contains(&line.id) && line.parent.is_some_and(|parent| removed.contains(&parent))
}

/// The nearest ancestor of `line` that is not removed, if any.
fn kept_ancestor(lines: &[JudgeLine], line: &JudgeLine, removed: &BTreeSet<ObjectId>) -> Option<ObjectId> {
    let mut parent = line.parent;
    // A parent chain longer than the number of lines has a loop, which the chart should not have.
    for _ in 0..=lines.len() {
        let id = parent?;
        if !removed.contains(&id) {
            return Some(id);
        }
        parent = lines.iter().find(|other| other.id == id).and_then(|other| other.parent);
    }
    None
}

/// The removed lines with every line before the line it follows.
fn removal_order(lines: &[JudgeLine], removed: &BTreeSet<ObjectId>) -> Vec<ObjectId> {
    let depth = |line: &JudgeLine| {
        let mut depth = 0;
        let mut parent = line.parent;
        while let Some(id) = parent
            && depth <= lines.len()
        {
            depth += 1;
            parent = lines.iter().find(|other| other.id == id).and_then(|other| other.parent);
        }
        depth
    };
    let mut order: Vec<(usize, ObjectId)> = lines
        .iter()
        .filter(|line| removed.contains(&line.id))
        .map(|line| (depth(line), line.id))
        .collect();
    order.sort_by_key(|(depth, _)| std::cmp::Reverse(*depth));
    order.into_iter().map(|(_, id)| id).collect()
}

#[cfg(test)]
mod tests;
