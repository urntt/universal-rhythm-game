//! Copying selected notes and judgment lines from one chart and pasting them into another (D172), as VISION's
//! reuse across difficulties describes it.
//!
//! [`copy`] takes the selected ring notes, judgment lines and line notes out of a chart into a [`Clip`]. A selected
//! line comes with its animations and all its notes; a line note copied on its own lands on a line the charter picks
//! when pasting. [`paste`] turns a clip into [`Edit`]s for [`Project::apply`](crate::Project::apply), so the paste is
//! one undoable step. Pasted notes and lines get fresh IDs and are edited on their own from then on: nothing links
//! them back to what they were copied from.
//!
//! Beats can move by an offset, which shifts note beats, hold ends and every animation event of a copied line
//! alike. [`Clip::start`] is the earliest beat in the clip, so pasting at the cursor uses `cursor - clip.start` as
//! the offset. A copied line keeps no parent: the parent's ID belongs to the source chart, so
//! [`Clip::unparented`] lists the lines that had one, for the editor to say so.
//!
//! ```
//! use urg_core::Rational;
//! use urg_editor::clipboard::{Selection, copy, paste};
//! use urg_editor::{Edit, Project};
//! use urg_urc::ring::{Key, NoteModifiers, RingNote, RingNoteKind};
//! use urg_urc::{Chart, Document, ObjectId};
//!
//! let mut document = Document::new();
//! document.charts.push(Chart::new("master", Rational::from(120)));
//! document.charts.push(Chart::new("expert", Rational::from(120)));
//! let mut project = Project::new(document);
//! let tap = RingNote {
//!     id: ObjectId(0),
//!     beat: Rational::from(4),
//!     kind: RingNoteKind::Tap { key: Key::new(1)?, style: Default::default() },
//!     modifiers: NoteModifiers::default(),
//!     extensions: Default::default(),
//! };
//! let ids = project.apply("Add a tap", [Edit::AddRingNote { chart: "master".into(), note: tap }])?;
//!
//! let selection = Selection { ring_notes: ids, ..Default::default() };
//! let clip = copy(project.document().chart("master").unwrap(), &selection)?;
//! let edits = paste(&clip, "expert", None, Rational::from(2))?;
//! let pasted = project.apply("Paste", edits)?;
//! assert_eq!(project.ring_note("expert", pasted[0]).map(|note| note.beat), Some(Rational::from(6)));
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```

use serde::{Deserialize, Serialize};
use thiserror::Error;
use urg_core::{Rational, RationalError};
use urg_urc::line::{Event, JudgeLine, LineNote};
use urg_urc::ring::RingNote;
use urg_urc::{Chart, ObjectId};

use crate::Edit;

/// What to copy, by object ID.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Selection {
    /// Ring notes.
    pub ring_notes: Vec<ObjectId>,
    /// Judgment lines, each with its animations and notes.
    pub lines: Vec<ObjectId>,
    /// Line notes copied on their own. Notes on a selected line come with it already.
    pub line_notes: Vec<ObjectId>,
}

impl Selection {
    /// Whether nothing is selected.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.ring_notes.is_empty() && self.lines.is_empty() && self.line_notes.is_empty()
    }

    /// Adds what `other` selects, after what is already selected, as a click with Shift does.
    pub fn add(&mut self, other: &Self) {
        self.combine(other, |_| true);
    }

    /// Takes out what `other` selects.
    pub fn remove(&mut self, other: &Self) {
        self.combine(other, |_| false);
    }

    /// Takes out what `other` selects that is already selected and adds the rest, as a click with Ctrl or ⌘ does.
    pub fn toggle(&mut self, other: &Self) {
        self.combine(other, |is_selected| !is_selected);
    }

    /// Sets each ID of `other` to `keep(whether it is selected now)`, keeping the order of the rest.
    fn combine(&mut self, other: &Self, keep: impl Fn(bool) -> bool) {
        for (mine, theirs) in [
            (&mut self.ring_notes, &other.ring_notes),
            (&mut self.lines, &other.lines),
            (&mut self.line_notes, &other.line_notes),
        ] {
            let mut added = Vec::new();
            let mut dropped = Vec::new();
            for &id in theirs {
                let is_selected = mine.contains(&id);
                match (is_selected, keep(is_selected)) {
                    (false, true) if !added.contains(&id) => added.push(id),
                    (true, false) => dropped.push(id),
                    _ => {}
                }
            }
            mine.retain(|id| !dropped.contains(id));
            mine.extend(added);
        }
    }
}

/// What was copied.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Clip {
    /// The ring notes, in beat order.
    pub ring_notes: Vec<RingNote>,
    /// The judgment lines, in the order of the source chart, without their parents.
    pub lines: Vec<JudgeLine>,
    /// The line notes copied on their own, in beat order.
    pub line_notes: Vec<LineNote>,
    /// The earliest beat in the clip, of a note or a line's animation, or 0 for an empty clip.
    pub start: Rational,
    /// The IDs in the source chart of the copied lines that had a parent there, which they no longer have.
    pub unparented: Vec<ObjectId>,
}

/// Why copying or pasting failed.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum ClipError {
    /// A selected ring note is not in the chart.
    #[error("no ring note {0} in the chart")]
    RingNoteNotFound(ObjectId),
    /// A selected line is not in the chart.
    #[error("no judgment line {0} in the chart")]
    LineNotFound(ObjectId),
    /// A selected line note is not in the chart.
    #[error("no line note {0} in the chart")]
    LineNoteNotFound(ObjectId),
    /// The clip has line notes copied on their own, but no line was given to paste them on.
    #[error("pick a judgment line to paste the line notes on")]
    NoTargetLine,
    /// The offset would move something before beat 0.
    #[error("the paste would start before the first beat")]
    BeforeStart,
    /// A beat does not fit after the offset.
    #[error("a beat is out of range after the offset: {0}")]
    Beat(#[from] RationalError),
}

/// Copies the selection out of `chart`, as the module describes.
///
/// # Errors
///
/// [`ClipError::RingNoteNotFound`], [`ClipError::LineNotFound`] or [`ClipError::LineNoteNotFound`] for a selected ID
/// the chart does not have.
pub fn copy(chart: &Chart, selection: &Selection) -> Result<Clip, ClipError> {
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
    let mut clip = Clip::default();
    for id in &selection.ring_notes {
        let note = ring_notes.iter().find(|note| note.id == *id);
        clip.ring_notes
            .push(note.ok_or(ClipError::RingNoteNotFound(*id))?.clone());
    }
    for line in lines {
        if !selection.lines.contains(&line.id) {
            continue;
        }
        let mut line = line.clone();
        if line.parent.take().is_some() {
            clip.unparented.push(line.id);
            line.rotate_with_parent = false;
            line.offset_axes = Default::default();
        }
        clip.lines.push(line);
    }
    if let Some(missing) = selection
        .lines
        .iter()
        .find(|id| !lines.iter().any(|line| line.id == **id))
    {
        return Err(ClipError::LineNotFound(*missing));
    }
    for id in &selection.line_notes {
        let (line, note) = lines
            .iter()
            .find_map(|line| line.notes.iter().find(|note| note.id == *id).map(|note| (line, note)))
            .ok_or(ClipError::LineNoteNotFound(*id))?;
        if !selection.lines.contains(&line.id) {
            clip.line_notes.push(note.clone());
        }
    }
    // Sorting by ID as well puts a note selected twice next to itself, so that it is copied once (D339).
    clip.ring_notes.sort_by_key(|note| (note.beat, note.id));
    clip.ring_notes.dedup_by_key(|note| note.id);
    clip.line_notes.sort_by_key(|note| (note.beat, note.id));
    clip.line_notes.dedup_by_key(|note| note.id);
    clip.start = clip
        .ring_notes
        .iter()
        .map(|note| note.beat)
        .chain(clip.line_notes.iter().map(|note| note.beat))
        .chain(clip.lines.iter().flat_map(line_beats))
        .min()
        .unwrap_or(Rational::ZERO);
    Ok(clip)
}

/// The edits that paste `clip` into the chart `chart`, with every beat moved by `offset`. Line notes copied on their
/// own go on `line`, a line of that chart; lines are added at the end of its line playfield.
///
/// # Errors
///
/// [`ClipError::NoTargetLine`] for line notes with no `line`, [`ClipError::BeforeStart`] when the offset moves
/// something before beat 0, and [`ClipError::Beat`] when a beat does not fit. The edits themselves can still fail
/// when applied, for example when the chart has no line playfield for the lines.
pub fn paste(clip: &Clip, chart: &str, line: Option<ObjectId>, offset: Rational) -> Result<Vec<Edit>, ClipError> {
    if clip.start.checked_add(offset)? < Rational::ZERO {
        return Err(ClipError::BeforeStart);
    }
    let mut edits = Vec::new();
    for note in &clip.ring_notes {
        let mut note = note.clone();
        note.beat = note.beat.checked_add(offset)?;
        edits.push(Edit::AddRingNote {
            chart: chart.to_owned(),
            note,
        });
    }
    for copied in &clip.lines {
        let mut copied = copied.clone();
        for note in &mut copied.notes {
            shift_note(note, offset)?;
        }
        for event in events_mut(&mut copied) {
            event.start = event.start.checked_add(offset)?;
            event.end = event.end.checked_add(offset)?;
        }
        edits.push(Edit::AddLine {
            chart: chart.to_owned(),
            line: copied,
        });
    }
    if !clip.line_notes.is_empty() {
        let line = line.ok_or(ClipError::NoTargetLine)?;
        for note in &clip.line_notes {
            let mut note = note.clone();
            shift_note(&mut note, offset)?;
            edits.push(Edit::AddLineNote {
                chart: chart.to_owned(),
                line,
                note,
            });
        }
    }
    Ok(edits)
}

fn shift_note(note: &mut LineNote, offset: Rational) -> Result<(), RationalError> {
    note.beat = note.beat.checked_add(offset)?;
    note.end_beat = note.end_beat.checked_add(offset)?;
    Ok(())
}

fn line_beats(line: &JudgeLine) -> impl Iterator<Item = Rational> + '_ {
    line.notes
        .iter()
        .map(|note| note.beat)
        .chain(line.events().map(|event| event.start))
}

/// Every animation event of `line`, in its drawn and judge layers and its extended animations.
pub(crate) fn events_mut(line: &mut JudgeLine) -> impl Iterator<Item = &mut Event> {
    let extended = &mut line.extended;
    line.layers
        .iter_mut()
        .chain(line.judge_layers.iter_mut().flatten())
        .flat_map(|layer| {
            layer
                .move_x
                .iter_mut()
                .chain(&mut layer.move_y)
                .chain(&mut layer.rotate)
                .chain(&mut layer.alpha)
                .chain(&mut layer.speed)
        })
        .chain(
            extended
                .scale_x
                .iter_mut()
                .chain(&mut extended.scale_y)
                .chain(&mut extended.color)
                .chain(&mut extended.text)
                .chain(&mut extended.incline)
                .chain(extended.gif.iter_mut().flatten()),
        )
}

#[cfg(test)]
mod tests {
    use urg_urc::line::{Easing, EventLayer, EventValue, ExtendedEvents, LineNoteKind, LinePlayfield, LineSide};
    use urg_urc::ring::{Key, NoteModifiers, RingNoteKind, RingPlayfield};

    use super::*;

    fn tap(id: u64, beat: i64) -> RingNote {
        RingNote {
            id: ObjectId(id),
            beat: Rational::from(beat),
            kind: RingNoteKind::Tap {
                key: Key::new(1).unwrap(),
                style: Default::default(),
            },
            modifiers: NoteModifiers::default(),
            extensions: Default::default(),
        }
    }

    fn line_note(id: u64, beat: i64) -> LineNote {
        LineNote {
            tint: None,
            hit_effect_tint: None,
            id: ObjectId(id),
            kind: LineNoteKind::Hold,
            beat: Rational::from(beat),
            end_beat: Rational::from(beat + 1),
            position_x: 0.0,
            side: LineSide::default(),
            is_fake: false,
            speed: 1.0,
            size: 1.0,
            judge_area: 1.0,
            y_offset: 0.0,
            visible_time: 999.0,
            alpha: 255.0,
            hitsound: None,
            extensions: Default::default(),
        }
    }

    fn line(id: u64, parent: Option<u64>, notes: Vec<LineNote>) -> JudgeLine {
        JudgeLine {
            attach_ui: None,
            id: ObjectId(id),
            name: String::new(),
            texture: None,
            parent: parent.map(ObjectId),
            rotate_with_parent: parent.is_some(),
            offset_axes: Default::default(),
            z_order: 0,
            is_cover: true,
            bpm_factor: 1.0,
            layers: vec![EventLayer {
                rotate: vec![Event {
                    start: Rational::from(2),
                    end: Rational::from(3),
                    from: EventValue::Number(0.0),
                    to: EventValue::Number(90.0),
                    easing: Easing::LINEAR,
                    extensions: Default::default(),
                }],
                ..Default::default()
            }],
            judge_layers: None,
            extended: ExtendedEvents::default(),
            controls: Default::default(),
            notes,
            extensions: Default::default(),
        }
    }

    fn chart() -> Chart {
        let mut chart = Chart::new("master", Rational::from(120));
        chart.ring = Some(RingPlayfield {
            notes: vec![tap(1, 3), tap(2, 5)],
            ..Default::default()
        });
        chart.lines = Some(LinePlayfield {
            lines: vec![
                line(10, None, vec![line_note(11, 4)]),
                line(20, Some(10), vec![line_note(21, 6)]),
            ],
            ..Default::default()
        });
        chart
    }

    #[test]
    fn lines_come_with_their_notes_and_lose_their_parent() {
        let selection = Selection {
            lines: vec![ObjectId(20)],
            line_notes: vec![ObjectId(11), ObjectId(21)],
            ..Default::default()
        };
        let clip = copy(&chart(), &selection).unwrap();
        assert_eq!(clip.lines.len(), 1);
        assert_eq!((clip.lines[0].parent, clip.lines[0].rotate_with_parent), (None, false));
        assert_eq!(clip.unparented, [ObjectId(20)]);
        assert_eq!(
            clip.line_notes.iter().map(|note| note.id).collect::<Vec<_>>(),
            [ObjectId(11)]
        );
        assert_eq!(clip.start, Rational::from(2));
    }

    #[test]
    fn a_note_selected_twice_is_copied_once() {
        // Taps 1 and 3 share a beat, so a sort by beat alone keeps tap 3 between the two picks of tap 1.
        let mut chart = chart();
        chart.ring.as_mut().unwrap().notes.push(tap(3, 3));
        chart.lines.as_mut().unwrap().lines[0].notes.push(line_note(12, 4));
        let ids = |ids: &[u64]| ids.iter().copied().map(ObjectId).collect::<Vec<_>>();
        let selection = Selection {
            ring_notes: ids(&[1, 3, 1]),
            lines: Vec::new(),
            line_notes: ids(&[11, 12, 11]),
        };
        let clip = copy(&chart, &selection).unwrap();
        let ring: Vec<ObjectId> = clip.ring_notes.iter().map(|note| note.id).collect();
        let line: Vec<ObjectId> = clip.line_notes.iter().map(|note| note.id).collect();
        assert_eq!((ring, line), (ids(&[1, 3]), ids(&[11, 12])));
    }

    #[test]
    fn pasting_moves_every_beat() {
        let selection = Selection {
            ring_notes: vec![ObjectId(2), ObjectId(1)],
            lines: vec![ObjectId(20)],
            line_notes: vec![ObjectId(11)],
        };
        let clip = copy(&chart(), &selection).unwrap();
        assert_eq!(clip.ring_notes[0].id, ObjectId(1));
        let edits = paste(&clip, "expert", Some(ObjectId(7)), Rational::from(-2)).unwrap();
        assert_eq!(edits.len(), 4);
        let Edit::AddRingNote { note, .. } = &edits[0] else {
            panic!()
        };
        assert_eq!(note.beat, Rational::from(1));
        let Edit::AddLine { line, .. } = &edits[2] else {
            panic!()
        };
        assert_eq!(line.layers[0].rotate[0].start, Rational::from(0));
        assert_eq!(line.notes[0].end_beat, Rational::from(5));
        let Edit::AddLineNote { line, note, .. } = &edits[3] else {
            panic!()
        };
        assert_eq!(
            (*line, note.beat, note.end_beat),
            (ObjectId(7), Rational::from(2), Rational::from(3))
        );
    }

    #[test]
    fn bad_selections_and_pastes() {
        let missing = |selection: Selection| copy(&chart(), &selection).unwrap_err();
        let ids = |ids: &[u64]| ids.iter().copied().map(ObjectId).collect::<Vec<_>>();
        let ring_notes = Selection {
            ring_notes: ids(&[9]),
            ..Default::default()
        };
        assert_eq!(missing(ring_notes), ClipError::RingNoteNotFound(ObjectId(9)));
        let lines = Selection {
            lines: ids(&[9]),
            ..Default::default()
        };
        assert_eq!(missing(lines), ClipError::LineNotFound(ObjectId(9)));
        let line_notes = Selection {
            line_notes: ids(&[9]),
            ..Default::default()
        };
        assert_eq!(missing(line_notes), ClipError::LineNoteNotFound(ObjectId(9)));
        let clip = copy(
            &chart(),
            &Selection {
                line_notes: ids(&[11]),
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(
            paste(&clip, "master", None, Rational::ZERO),
            Err(ClipError::NoTargetLine)
        );
        assert_eq!(
            paste(&clip, "master", None, Rational::from(-5)),
            Err(ClipError::BeforeStart)
        );
        assert!(
            paste(&Clip::default(), "master", None, Rational::ZERO)
                .unwrap()
                .is_empty()
        );
    }
}
