//! Selecting notes by what they are (D268), as "select all Breaks" or "select the flicks on this line" does,
//! beside [`crate::area`], which selects by time.
//!
//! A [`Filter`] lists the properties a note must have; a property left as `None` takes every note. Ring notes can
//! be kept to some kinds, to some keys or touch area groups, and to Break, EX or mine notes or the rest. Line notes
//! can be kept to some kinds, some lines, a side, and fake notes or the rest. [`select`] lists the notes of a chart
//! that match, in beat order, and can look only among what is already selected, as "select within" does. The
//! result is a [`Selection`] for every other selection tool.
//!
//! ```
//! use urg_core::Rational;
//! use urg_editor::filter::{Filter, select};
//! use urg_urc::ring::{Key, NoteModifiers, RingNote, RingNoteKind, RingPlayfield};
//! use urg_urc::{Chart, ObjectId};
//!
//! let tap = |id, beat, is_break| RingNote {
//!     id: ObjectId(id),
//!     beat: Rational::from(beat),
//!     kind: RingNoteKind::Tap { key: Key::new(1).unwrap(), style: Default::default() },
//!     modifiers: NoteModifiers { is_break, ..Default::default() },
//!     extensions: Default::default(),
//! };
//! let mut chart = Chart::new("master", Rational::from(120));
//! chart.ring = Some(RingPlayfield { notes: vec![tap(1, 0, false), tap(2, 1, true)], ..Default::default() });
//!
//! let breaks = Filter { is_break: Some(true), ..Filter::default() };
//! assert_eq!(select(&chart, &breaks, None).ring_notes, [ObjectId(2)]);
//! ```

use std::collections::HashSet;

use serde::{Deserialize, Serialize};
use urg_urc::line::{LineNote, LineNoteKind, LineSide};
use urg_urc::ring::{RingNote, RingNoteKind, TouchGroup};
use urg_urc::{Chart, ObjectId};

use crate::clipboard::Selection;

/// The kinds of ring note.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RingKind {
    /// A tap.
    Tap,
    /// A hold.
    Hold,
    /// A slide, with its head.
    Slide,
    /// A touch.
    Touch,
    /// A touch hold.
    TouchHold,
    /// A note kept as source text.
    Raw,
}

impl RingKind {
    /// The kind of `kind`.
    pub fn of(kind: &RingNoteKind) -> Self {
        match kind {
            RingNoteKind::Tap { .. } => Self::Tap,
            RingNoteKind::Hold { .. } => Self::Hold,
            RingNoteKind::Slide { .. } => Self::Slide,
            RingNoteKind::Touch { .. } => Self::Touch,
            RingNoteKind::TouchHold { .. } => Self::TouchHold,
            RingNoteKind::Raw { .. } => Self::Raw,
        }
    }
}

/// The groups of touch areas.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Group {
    /// `A1` to `A8`.
    A,
    /// `B1` to `B8`.
    B,
    /// The center `C`.
    C,
    /// `D1` to `D8`.
    D,
    /// `E1` to `E8`.
    E,
}

impl From<TouchGroup> for Group {
    fn from(group: TouchGroup) -> Self {
        match group {
            TouchGroup::A => Self::A,
            TouchGroup::B => Self::B,
            TouchGroup::C => Self::C,
            TouchGroup::D => Self::D,
            TouchGroup::E => Self::E,
        }
    }
}

/// What a note must be to be selected. `None` takes every note; an empty list takes none.
///
/// Unknown fields are refused, so that a misspelt property does not quietly select every note.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Filter {
    /// The kinds of ring note to take. An empty list leaves out every ring note.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ring_kinds: Option<Vec<RingKind>>,
    /// The keys, 1 to 8, of the taps, holds and slide heads to take.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub keys: Option<Vec<u8>>,
    /// The touch area groups of the touches and touch holds to take.
    ///
    /// With only `keys`, touch notes are left out; with only `groups`, notes on keys are left out; with both, a
    /// note is taken when it is on one of the keys or in one of the groups.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub groups: Option<Vec<Group>>,
    /// Whether to take only Break notes, or only the others.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub is_break: Option<bool>,
    /// Whether to take only EX notes, or only the others.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub is_ex: Option<bool>,
    /// Whether to take only mines, or only the others.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub is_mine: Option<bool>,
    /// The kinds of line note to take. An empty list leaves out every line note.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub line_kinds: Option<Vec<LineNoteKind>>,
    /// The judgment lines whose notes to take.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lines: Option<Vec<ObjectId>>,
    /// The side the line notes to take fall from.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub side: Option<LineSide>,
    /// Whether to take only fake line notes, or only the judged ones.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub is_fake: Option<bool>,
}

impl Filter {
    /// Whether the filter takes this ring note.
    pub fn takes_ring_note(&self, note: &RingNote) -> bool {
        let kind = RingKind::of(&note.kind);
        let place = match &note.kind {
            RingNoteKind::Tap { key, .. } | RingNoteKind::Hold { key, .. } | RingNoteKind::Slide { key, .. } => {
                Some(self.keys.as_ref().is_some_and(|keys| keys.contains(&key.number())))
            }
            RingNoteKind::Touch { area, .. } | RingNoteKind::TouchHold { area, .. } => Some(
                self.groups
                    .as_ref()
                    .is_some_and(|groups| groups.contains(&Group::from(area.group()))),
            ),
            RingNoteKind::Raw { .. } => None,
        };
        let placed = if self.keys.is_none() && self.groups.is_none() {
            true
        } else {
            // A note kept as text has no known place, so a place filter leaves it out.
            place.unwrap_or(false)
        };
        let modifiers = &note.modifiers;
        self.ring_kinds.as_ref().is_none_or(|kinds| kinds.contains(&kind))
            && placed
            && matches(self.is_break, modifiers.is_break)
            && matches(self.is_ex, modifiers.is_ex)
            && matches(self.is_mine, modifiers.is_mine)
    }

    /// Whether the filter takes this note of the line `line`.
    pub fn takes_line_note(&self, line: ObjectId, note: &LineNote) -> bool {
        self.line_kinds.as_ref().is_none_or(|kinds| kinds.contains(&note.kind))
            && self.lines.as_ref().is_none_or(|lines| lines.contains(&line))
            && self.side.is_none_or(|side| side == note.side)
            && matches(self.is_fake, note.is_fake)
    }

    /// Whether a ring-only property is set, so that line notes are left out.
    fn ring_only(&self) -> bool {
        self.ring_kinds.as_ref().is_some_and(|kinds| !kinds.is_empty())
            || self.keys.is_some()
            || self.groups.is_some()
            || self.is_break.is_some()
            || self.is_ex.is_some()
            || self.is_mine.is_some()
    }

    /// Whether a line-only property is set, so that ring notes are left out.
    fn line_only(&self) -> bool {
        self.line_kinds.as_ref().is_some_and(|kinds| !kinds.is_empty())
            || self.lines.is_some()
            || self.side.is_some()
            || self.is_fake.is_some()
    }
}

fn matches(wanted: Option<bool>, value: bool) -> bool {
    wanted.is_none_or(|wanted| wanted == value)
}

/// The notes of `chart` that `filter` takes, in beat order, ring notes before line notes on the same beat. With
/// `within`, only among the notes it selects; lines in it count as all their notes. Lines are never selected.
///
/// A property of one playfield leaves out the notes of the other: asking for Breaks takes no line notes, and
/// asking for flicks takes no ring notes.
pub fn select(chart: &Chart, filter: &Filter, within: Option<&Selection>) -> Selection {
    let ring_within: Option<HashSet<ObjectId>> = within.map(|within| within.ring_notes.iter().copied().collect());
    let lines_within: Option<HashSet<ObjectId>> = within.map(|within| within.lines.iter().copied().collect());
    let line_notes_within: Option<HashSet<ObjectId>> = within.map(|within| within.line_notes.iter().copied().collect());
    let mut found: Vec<(urg_core::Rational, bool, ObjectId)> = Vec::new();
    if !filter.line_only()
        && let Some(ring) = &chart.ring
    {
        for note in &ring.notes {
            if ring_within.as_ref().is_none_or(|ids| ids.contains(&note.id)) && filter.takes_ring_note(note) {
                found.push((note.beat, false, note.id));
            }
        }
    }
    if !filter.ring_only()
        && let Some(playfield) = &chart.lines
    {
        for line in &playfield.lines {
            let whole = lines_within.as_ref().is_some_and(|ids| ids.contains(&line.id));
            for note in &line.notes {
                let inside = whole || line_notes_within.as_ref().is_none_or(|ids| ids.contains(&note.id));
                if inside && filter.takes_line_note(line.id, note) {
                    found.push((note.beat, true, note.id));
                }
            }
        }
    }
    found.sort_by_key(|&(beat, is_line, _)| (beat, is_line));
    let mut selection = Selection::default();
    for (_, is_line, id) in found {
        if is_line {
            selection.line_notes.push(id);
        } else {
            selection.ring_notes.push(id);
        }
    }
    selection
}

#[cfg(test)]
mod tests;
