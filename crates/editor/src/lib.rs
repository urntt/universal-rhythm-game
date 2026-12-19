//! Chart editing for Universal Rhythm Game.
//!
//! A [`Project`] holds one URC [`Document`] and a single undo and redo history for every chart, playfield and
//! shared setting in it. Each call to [`Project::apply`] takes a list of [`Edit`]s and records them as one step:
//! the step is undone and redone as a whole, and if any edit in it fails, none of them is kept.
//!
//! Edits address objects by their stable [`ObjectId`], never by position, so an editor selection or a script stays
//! valid while other notes move around it. New notes and lines get fresh IDs that are not reused within the
//! session, even after an undo; redoing an addition brings the object back with the same ID.
//!
//! ```
//! use urg_core::Rational;
//! use urg_editor::{Edit, Project};
//! use urg_urc::ring::{Key, NoteModifiers, RingNote, RingNoteKind, RingPlayfield};
//! use urg_urc::{Chart, Document, Extensions, ObjectId};
//!
//! let mut document = Document::new();
//! document.charts.push(Chart::new("master", Rational::from(120)));
//! let mut project = Project::new(document);
//!
//! let tap = RingNote {
//!     id: ObjectId(0),
//!     beat: Rational::from(4),
//!     kind: RingNoteKind::Tap { key: Key::new(1)?, style: Default::default() },
//!     modifiers: NoteModifiers::default(),
//!     extensions: Extensions::new(),
//! };
//! let ids = project.apply("Add a tap", [Edit::AddRingNote { chart: "master".into(), note: tap }])?;
//! assert_eq!(project.ring_note("master", ids[0]).map(|note| note.beat), Some(Rational::from(4)));
//!
//! assert_eq!(project.undo().as_deref(), Some("Add a tap"));
//! assert!(project.ring_note("master", ids[0]).is_none());
//! project.redo();
//! assert!(project.ring_note("master", ids[0]).is_some());
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```
//!
//! [`stress`] generates charts for benchmarks, and [`versions`] decides when to autosave, which automatic backups to
//! rotate out and which version to offer for recovery. [`sync`] keeps a note mapped to another playfield in step with
//! its source, one attribute at a time, [`compare`] lists what differs between two versions, [`clipboard`] copies
//! selected notes and lines from one chart into another, [`area`] selects the notes in a stretch of the timeline, and
//! [`overlay`] places the notes of other difficulties over the chart being edited. [`snap`] keeps placed and dragged
//! notes on a grid of beat divisions. [`workbench`] brings back the selection, the cursor and the zoom after a test
//! playback or a test play. [`templates`] keeps animations, effects and presentation sections for reuse, with the
//! parameters their maker lets others choose. [`notes`] builds new kinds of notes from basic interactions, with their
//! constraints and how their stages are scored.
//!
//! The history can be browsed and jumped through with [`Project::go_to`], kept within a number of steps and a size,
//! and saved with [`Project::save_history`] to carry on undoing after the project is closed and opened again
//! ([`Project::with_history`], D177).

pub mod area;
pub mod clipboard;
pub mod compare;
pub mod delete;
pub mod draw;
pub mod filter;
pub mod flip;
pub mod import;
pub mod keyframes;
pub mod line_spot;
mod lookup;
pub mod notes;
pub mod nudge;
pub mod overlay;
pub mod properties;
pub mod reparent;
pub mod retime;
pub mod shared;
pub mod shift;
pub mod snap;
pub mod stress;
pub mod sync;
pub mod templates;
pub mod tempo;
pub mod urt;
pub mod versions;
pub mod workbench;

use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};

use serde::{Deserialize, Serialize};
use thiserror::Error;
use urg_core::Rational;
use urg_urc::line::{JudgeLine, LineNote, LinePlayfield};
use urg_urc::ring::{RingNote, RingPlayfield, SpeedChange};
use urg_urc::{Chart, Document, IdAllocator, Metadata, ObjectId, Resource, Timing};

/// One change to a project, addressed by chart ID and object ID.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(tag = "edit", rename_all = "snake_case")]
pub enum Edit {
    /// Replaces the song metadata shared by every chart.
    SetMetadata(Metadata),
    /// Replaces the offset, tempo and time signatures of a chart.
    SetTiming {
        /// The chart ID.
        chart: String,
        /// The new timing.
        timing: Timing,
        /// Whether the other charts take the change too, for each property they share with this chart (D235). See
        /// [`shared`].
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        shared: bool,
    },
    /// Replaces the offset and tempo of a chart and moves its notes and animations as `rule` says (D229): with
    /// `keep: seconds` they stay where they sound and move to new beats. See [`retime`].
    Retime {
        /// The chart ID.
        chart: String,
        /// The new timing.
        timing: Timing,
        /// What stays the same.
        rule: retime::Retime,
        /// Whether the other charts take the change too, each moved by the same rule, for each property they share
        /// with this chart (D235). See [`shared`].
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        shared: bool,
    },
    /// Inserts `beats` beats into a chart at beat `at`, or takes them out from `at` on when `beats` is negative,
    /// moving everything after them (D239), as "insert bar" and "delete bar" do. See [`shift`].
    ShiftBeats {
        /// The chart ID.
        chart: String,
        /// Where the beats are inserted or start being taken out.
        at: Rational,
        /// How many beats are inserted, or taken out when negative.
        beats: Rational,
        /// Whether the other charts with the same tempo map take the same shift (D242), so that the difficulties
        /// stay in step. Charts with a tempo map of their own are left alone, because their beats fall at other
        /// times. See [`shared::shifting`].
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        shared: bool,
    },
    /// Adds a chart at the end, for example a copy of another difficulty. The object IDs inside it are kept.
    AddChart(Box<Chart>),
    /// Removes a chart and everything in it.
    RemoveChart {
        /// The chart ID.
        chart: String,
    },
    /// Replaces the chart with the same ID by this one, in its place among the charts, for example after its notes
    /// were edited as text (D243). The object IDs inside it are kept, so notes that kept their IDs stay selected.
    ReplaceChart(Box<Chart>),
    /// Moves a chart to `index` among the charts, the order difficulties are listed in (D269), counting from 0 after
    /// it is taken out; an index past the end moves it to the end.
    MoveChart {
        /// The chart ID.
        chart: String,
        /// Where it goes.
        index: usize,
    },
    /// Replaces a chart's name, level, designer, constant, color and the resources it uses. Each resource it names
    /// must exist.
    SetChartInfo {
        /// The chart ID.
        chart: String,
        /// The new values.
        info: ChartInfo,
    },
    /// Adds a resource, or replaces the one with the same ID.
    SetResource(Resource),
    /// Removes a resource. A resource that a chart uses cannot be removed; point the chart elsewhere first.
    RemoveResource {
        /// The resource ID.
        id: String,
    },
    /// Adds a note to the ring playfield, creating the playfield if the chart has none. The note's `id` is ignored
    /// and a fresh one is returned.
    AddRingNote {
        /// The chart ID.
        chart: String,
        /// The note.
        note: RingNote,
    },
    /// Replaces the ring note with the same `id`. A note whose beat changes moves to its new place in beat order.
    UpdateRingNote {
        /// The chart ID.
        chart: String,
        /// The new note.
        note: RingNote,
    },
    /// Removes a ring note.
    RemoveRingNote {
        /// The chart ID.
        chart: String,
        /// The note ID.
        id: ObjectId,
    },
    /// Replaces the visual speed changes of the ring playfield, creating the playfield if the chart has none. The
    /// changes are kept in beat order; changes on the same beat keep the order given.
    SetSpeedChanges {
        /// The chart ID.
        chart: String,
        /// The new speed changes.
        speed_changes: Vec<SpeedChange>,
    },
    /// Adds a judgment line at the end, with its notes. The chart must have a line playfield. The IDs in `line` and
    /// its notes are ignored; the line's fresh ID is returned first, then its notes' in order.
    AddLine {
        /// The chart ID.
        chart: String,
        /// The line.
        line: JudgeLine,
    },
    /// Replaces the properties and animations of the line with the same `id`. The line keeps its own notes and the
    /// notes in `line` are ignored; use the note edits to change them.
    UpdateLine {
        /// The chart ID.
        chart: String,
        /// The new line.
        line: JudgeLine,
    },
    /// Replaces the properties and animations of a line as [`Edit::UpdateLine`] does, and those of every line in
    /// the other charts that shares them (D270, see [`shared::line_sharing`]). Each line keeps its own ID, notes and
    /// parent, so a change of parent reaches only this chart.
    UpdateSharedLine {
        /// The chart ID.
        chart: String,
        /// The new line.
        line: JudgeLine,
    },
    /// Removes a judgment line and its notes. A line that other lines follow as their parent cannot be removed.
    RemoveLine {
        /// The chart ID.
        chart: String,
        /// The line ID.
        id: ObjectId,
    },
    /// Adds a note to a judgment line. The note's `id` is ignored and a fresh one is returned.
    AddLineNote {
        /// The chart ID.
        chart: String,
        /// The line ID.
        line: ObjectId,
        /// The note.
        note: LineNote,
    },
    /// Replaces the line note with the same `id`. The note stays on its line; a note whose beat changes moves to its
    /// new place in beat order.
    UpdateLineNote {
        /// The chart ID.
        chart: String,
        /// The new note.
        note: LineNote,
    },
    /// Removes a line note.
    RemoveLineNote {
        /// The chart ID.
        chart: String,
        /// The note ID.
        id: ObjectId,
    },
}

/// The properties of a chart that [`Edit::SetChartInfo`] replaces: everything but its ID, timing, playfields and
/// extension data.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct ChartInfo {
    /// The difficulty name shown to players.
    #[serde(default)]
    pub name: String,
    /// The level shown to players.
    #[serde(default)]
    pub level: String,
    /// Who made the chart.
    #[serde(default)]
    pub designer: String,
    /// The difficulty constant, such as `14.7` (D269).
    #[serde(default)]
    pub constant: Option<Rational>,
    /// The color the difficulty is shown in (D269).
    #[serde(default)]
    pub color: Option<[u8; 3]>,
    /// The resource ID of the audio.
    #[serde(default)]
    pub music: Option<String>,
    /// The resource ID of the cover image.
    #[serde(default)]
    pub illustration: Option<String>,
    /// The resource ID of a background video.
    #[serde(default)]
    pub video: Option<String>,
}

impl ChartInfo {
    /// The current values of `chart`.
    pub fn of(chart: &Chart) -> Self {
        Self {
            name: chart.name.clone(),
            level: chart.level.clone(),
            designer: chart.designer.clone(),
            constant: chart.constant,
            color: chart.color,
            music: chart.music.clone(),
            illustration: chart.illustration.clone(),
            video: chart.video.clone(),
        }
    }

    /// Writes the values into `chart` and returns the ones it had.
    fn swap_into(self, chart: &mut Chart) -> Self {
        let old = Self::of(chart);
        chart.name = self.name;
        chart.level = self.level;
        chart.designer = self.designer;
        chart.constant = self.constant;
        chart.color = self.color;
        chart.music = self.music;
        chart.illustration = self.illustration;
        chart.video = self.video;
        old
    }
}

impl From<shift::ShiftError> for EditError {
    fn from(error: shift::ShiftError) -> Self {
        Self::Shift(Box::new(error))
    }
}

/// Why an edit could not be applied. When one edit in a step fails, the project is left as it was before the step.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum EditError {
    /// No ID greater than the chart's previous IDs is available.
    #[error("chart `{0}` has exhausted its object IDs")]
    IdsExhausted(String),
    /// The chart's notes and animations could not be moved to the new timing (D229).
    #[error(transparent)]
    Retime(#[from] retime::RetimeError),
    /// Beats could not be inserted or taken out (D239). Boxed to keep the error small.
    #[error(transparent)]
    Shift(Box<shift::ShiftError>),
    /// No chart has the ID.
    #[error("there is no chart \"{0}\"")]
    ChartNotFound(String),
    /// Another chart already has the ID.
    #[error("a chart \"{0}\" already exists")]
    DuplicateChart(String),
    /// The chart has no ring note with the ID.
    #[error("chart \"{chart}\" has no ring note {id}")]
    RingNoteNotFound {
        /// The chart ID.
        chart: String,
        /// The note ID.
        id: ObjectId,
    },
    /// The chart has no judgment line with the ID.
    #[error("chart \"{chart}\" has no judgment line {id}")]
    LineNotFound {
        /// The chart ID.
        chart: String,
        /// The line ID.
        id: ObjectId,
    },
    /// The chart has no note on a judgment line with the ID.
    #[error("chart \"{chart}\" has no line note {id}")]
    LineNoteNotFound {
        /// The chart ID.
        chart: String,
        /// The note ID.
        id: ObjectId,
    },
    /// The chart has no line playfield to add a line to.
    #[error("chart \"{0}\" has no judgment lines")]
    NoLinePlayfield(String),
    /// Other lines follow the line as their parent.
    #[error("line {line} in chart \"{chart}\" is the parent of line {child}")]
    LineHasChildren {
        /// The chart ID.
        chart: String,
        /// The line to remove.
        line: ObjectId,
        /// A line that follows it.
        child: ObjectId,
    },
    /// No resource has the ID.
    #[error("there is no resource \"{0}\"")]
    ResourceNotFound(String),
    /// A chart still uses the resource.
    #[error("chart \"{chart}\" still uses resource \"{resource}\"")]
    ResourceInUse {
        /// The resource ID.
        resource: String,
        /// The chart that uses it.
        chart: String,
    },
    /// The parent would make the line follow itself.
    #[error("line {line} in chart \"{chart}\" would end up following itself")]
    ParentCycle {
        /// The chart ID.
        chart: String,
        /// The line.
        line: ObjectId,
    },
}

/// A primitive change with chart and list positions already resolved. Running one returns its inverse, so undo and
/// redo are the same operation in opposite directions.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Op {
    Metadata(Metadata),
    Resources(Vec<Resource>),
    ChartInfo {
        chart: usize,
        info: ChartInfo,
    },
    Timing {
        chart: usize,
        timing: Timing,
    },
    InsertChart {
        index: usize,
        chart: Box<Chart>,
    },
    RemoveChart {
        index: usize,
    },
    Ring {
        chart: usize,
        ring: Option<RingPlayfield>,
    },
    SpeedChanges {
        chart: usize,
        changes: Vec<SpeedChange>,
    },
    InsertRingNote {
        chart: usize,
        index: usize,
        note: RingNote,
    },
    RemoveRingNote {
        chart: usize,
        index: usize,
    },
    /// Takes the note at `from` out and puts `note` at `to`, its position in the list without the old note. This
    /// is a removal followed by an insertion, but it only shifts the notes in between, so an update that keeps a
    /// note in place or moves it a little costs little in a long list (D340).
    MoveRingNote {
        chart: usize,
        from: usize,
        to: usize,
        note: RingNote,
    },
    InsertLine {
        chart: usize,
        index: usize,
        line: Box<JudgeLine>,
    },
    RemoveLine {
        chart: usize,
        index: usize,
    },
    LineProperties {
        chart: usize,
        index: usize,
        line: Box<JudgeLine>,
    },
    InsertLineNote {
        chart: usize,
        line: usize,
        index: usize,
        note: LineNote,
    },
    RemoveLineNote {
        chart: usize,
        line: usize,
        index: usize,
    },
    /// Like [`Op::MoveRingNote`], within the notes of one line.
    MoveLineNote {
        chart: usize,
        line: usize,
        from: usize,
        to: usize,
        note: LineNote,
    },
    /// Takes the ring notes at `indices`, in ascending order, out of the chart in one pass, so that removing many
    /// notes of a long list does not shift the rest once for each note (D340).
    RemoveRingNotes {
        chart: usize,
        indices: Vec<usize>,
    },
    /// Puts ring notes back, each at its position in the list as it is afterwards, in ascending order. The inverse
    /// of [`Op::RemoveRingNotes`].
    InsertRingNotes {
        chart: usize,
        notes: Vec<(usize, RingNote)>,
    },
    /// Like [`Op::RemoveRingNotes`], for the notes of one line.
    RemoveLineNotes {
        chart: usize,
        line: usize,
        indices: Vec<usize>,
    },
    /// Like [`Op::InsertRingNotes`], for the notes of one line.
    InsertLineNotes {
        chart: usize,
        line: usize,
        notes: Vec<(usize, LineNote)>,
    },
}

/// One undo step: the label it was applied with and the inverse operations, in the order they were run.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct Step {
    label: String,
    inverse: Vec<Op>,
    /// About how many bytes the step takes, as its saved JSON. Worked out again when a history is read.
    #[serde(skip)]
    size: usize,
}

impl Step {
    fn new(label: String, inverse: Vec<Op>) -> Self {
        let mut step = Self {
            label,
            inverse,
            size: 0,
        };
        step.size = serde_json::to_vec(&step).map_or(0, |json| json.len());
        step
    }
}

/// The version of the saved history format. Version 2 added the operations that move a note and that remove or put
/// back many notes at once (D340); a history saved in version 1 is still read, and one saved in a later version is
/// not.
pub const HISTORY_VERSION: u32 = 2;

/// The oldest saved history format that is still read.
const OLDEST_HISTORY_VERSION: u32 = 1;

/// An undo and redo history saved with [`Project::save_history`], to be read back with [`Project::with_history`]
/// after the project is closed. It travels as JSON; what is inside is not meant to be read or changed by hand.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SavedHistory {
    version: u32,
    /// The SHA-256 of the document's JSON when the history was saved.
    document: String,
    undo: Vec<SavedStep>,
    redo: Vec<SavedStep>,
    last_ids: BTreeMap<String, u64>,
}

/// A step as it is saved. Kept apart from [`Step`] so that comparing saved histories ignores the cached size.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct SavedStep {
    label: String,
    inverse: serde_json::Value,
}

/// Why a saved history could not be read back.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum HistoryError {
    /// The history was saved in a version of the format that is not read.
    #[error("the history was saved in format version {0}, which this version does not read")]
    Version(u32),
    /// The document changed after the history was saved, so the steps no longer fit it.
    #[error("the document has changed since the history was saved")]
    DocumentChanged,
    /// A step cannot be undone or redone on the document.
    #[error("step \"{0}\" of the saved history does not fit the document")]
    Invalid(String),
}

/// The SHA-256 of a document's JSON, which [`SavedHistory`] keeps to tell whether it still fits.
fn document_hash(document: &Document) -> String {
    let json = serde_json::to_vec(document).expect("a document always turns into JSON");
    urg_urc::source::sha256_hex(&json)
}

/// Record the IDs already present on import, including charts that are replaced before the first insertion.
fn remember_chart(last_ids: &mut HashMap<String, u64>, chart: &Chart) {
    remember_max(last_ids, &chart.id, chart.max_object_id());
}

fn remember_max(last_ids: &mut HashMap<String, u64>, name: &str, id: Option<ObjectId>) {
    if let Some(ObjectId(id)) = id {
        match last_ids.get_mut(name) {
            Some(previous) => *previous = (*previous).max(id),
            None => {
                last_ids.insert(name.to_owned(), id);
            }
        }
    }
}

// Older histories only recorded a counter after the first insertion. Recover any higher IDs from the operations
// already being checked, without scanning every note on every replayed step. The caller has verified the indices.
fn remember_replayed(last_ids: &mut HashMap<String, u64>, document: &Document, op: &Op) {
    let (index, max) = match op {
        Op::InsertChart { chart, .. } => return remember_chart(last_ids, chart),
        Op::InsertRingNote { chart, note, .. } | Op::MoveRingNote { chart, note, .. } => (*chart, Some(note.id)),
        Op::InsertLineNote { chart, note, .. } | Op::MoveLineNote { chart, note, .. } => (*chart, Some(note.id)),
        Op::InsertRingNotes { chart, notes } => (*chart, notes.iter().map(|(_, note)| note.id).max()),
        Op::InsertLineNotes { chart, notes, .. } => (*chart, notes.iter().map(|(_, note)| note.id).max()),
        Op::InsertLine { chart, line, .. } => (
            *chart,
            Some(line.notes.iter().fold(line.id, |max, note| max.max(note.id))),
        ),
        Op::LineProperties { chart, line, .. } => (*chart, Some(line.id)),
        Op::Ring { chart, ring } => (
            *chart,
            ring.iter().flat_map(|ring| &ring.notes).map(|note| note.id).max(),
        ),
        Op::Metadata(_)
        | Op::Resources(_)
        | Op::ChartInfo { .. }
        | Op::Timing { .. }
        | Op::SpeedChanges { .. }
        | Op::RemoveChart { .. }
        | Op::RemoveRingNote { .. }
        | Op::RemoveRingNotes { .. }
        | Op::RemoveLine { .. }
        | Op::RemoveLineNote { .. }
        | Op::RemoveLineNotes { .. } => return,
    };
    remember_max(last_ids, &document.charts[index].id, max);
}

/// A document being edited, with its undo and redo history.
#[derive(Debug, Clone)]
pub struct Project {
    document: Document,
    undo: Vec<Step>,
    redo: Vec<Step>,
    /// The last object ID handed out in each chart, by chart ID. Kept after undo so that IDs are not reused.
    last_ids: HashMap<String, u64>,
    history_limit: Option<usize>,
    size_limit: Option<usize>,
}

impl Project {
    /// Starts editing a document with an empty history and no limit on its length.
    pub fn new(document: Document) -> Self {
        let mut last_ids = HashMap::new();
        for chart in &document.charts {
            remember_chart(&mut last_ids, chart);
        }
        Self {
            document,
            undo: Vec::new(),
            redo: Vec::new(),
            last_ids,
            history_limit: None,
            size_limit: None,
        }
    }

    /// Starts editing `document` with the history saved from it, so that the steps made before it was closed can be
    /// undone and redone again. The limits on the history are not saved; set them again.
    ///
    /// Each step is checked by undoing and redoing the whole history on a copy of the document first.
    ///
    /// # Errors
    ///
    /// [`HistoryError::Version`] for a format version that is not read, [`HistoryError::DocumentChanged`] when
    /// `document` is not the one the history was saved with, and [`HistoryError::Invalid`] for a step that does not
    /// fit it.
    pub fn with_history(document: Document, saved: SavedHistory) -> Result<Self, HistoryError> {
        if !(OLDEST_HISTORY_VERSION..=HISTORY_VERSION).contains(&saved.version) {
            return Err(HistoryError::Version(saved.version));
        }
        if saved.document != document_hash(&document) {
            return Err(HistoryError::DocumentChanged);
        }
        let read = |steps: Vec<SavedStep>| -> Result<Vec<Step>, HistoryError> {
            steps
                .into_iter()
                .map(|step| match serde_json::from_value(step.inverse) {
                    Ok(inverse) => Ok(Step::new(step.label, inverse)),
                    Err(_) => Err(HistoryError::Invalid(step.label)),
                })
                .collect()
        };
        let mut last_ids = saved.last_ids.into_iter().collect();
        for chart in &document.charts {
            remember_chart(&mut last_ids, chart);
        }
        let undo = read(saved.undo)?;
        let redo = read(saved.redo)?;
        // Walk back to the oldest state and forward to the newest on a copy, so that a step that does not fit fails
        // here instead of in the middle of an undo.
        let mut copy = document.clone();
        let mut redone = Vec::new();
        for step in undo.iter().rev() {
            redone.push(checked_replay(&mut copy, step.clone(), &mut last_ids)?);
        }
        for step in redone.into_iter().rev().chain(redo.iter().rev().cloned()) {
            checked_replay(&mut copy, step, &mut last_ids)?;
        }
        Ok(Self {
            document,
            undo,
            redo,
            last_ids,
            history_limit: None,
            size_limit: None,
        })
    }

    /// The highest object ID seen in this chart, including deleted or undone objects.
    ///
    /// An editor that builds a replacement chart outside the project can continue allocating after this ID.
    /// Returns `None` for a chart ID with no recorded objects.
    pub fn last_object_id(&self, chart: &str) -> Option<ObjectId> {
        self.last_ids.get(chart).copied().map(ObjectId)
    }

    /// Saves the undo and redo history, to be read back with [`Project::with_history`] together with the document as
    /// it is now.
    pub fn save_history(&self) -> SavedHistory {
        let save = |steps: &[Step]| {
            steps
                .iter()
                .map(|step| SavedStep {
                    label: step.label.clone(),
                    inverse: serde_json::to_value(&step.inverse).expect("a step always turns into JSON"),
                })
                .collect()
        };
        SavedHistory {
            version: HISTORY_VERSION,
            document: document_hash(&self.document),
            undo: save(&self.undo),
            redo: save(&self.redo),
            last_ids: self.last_ids.iter().map(|(chart, id)| (chart.clone(), *id)).collect(),
        }
    }

    /// Returns the document as it is now.
    pub fn document(&self) -> &Document {
        &self.document
    }

    /// Ends editing and returns the document.
    pub fn into_document(self) -> Document {
        self.document
    }

    /// Keeps at most `limit` undo steps, dropping the oldest first. `None` keeps every step.
    pub fn set_history_limit(&mut self, limit: Option<usize>) {
        self.history_limit = limit;
        self.trim_history();
    }

    /// Keeps the undo steps within about `bytes` bytes, as saved JSON, dropping the oldest first. The latest step is
    /// always kept, however large, so the last edit can be undone. `None` sets no limit on the size.
    pub fn set_history_size_limit(&mut self, bytes: Option<usize>) {
        self.size_limit = bytes;
        self.trim_history();
    }

    /// About how many bytes the undo steps take, as saved JSON.
    pub fn history_size(&self) -> usize {
        self.undo.iter().map(|step| step.size).sum()
    }

    /// The number of steps that can be undone, which is where the project stands in its history: 0 is the oldest
    /// state kept, and `position + redo steps` the newest.
    pub fn position(&self) -> usize {
        self.undo.len()
    }

    /// Undoes or redoes steps until `position` steps can be undone, as [`Project::position`] counts them, and
    /// returns the position reached. A position past the newest state goes to the newest state.
    pub fn go_to(&mut self, position: usize) -> usize {
        let target = position.min(self.undo.len() + self.redo.len());
        while self.undo.len() > target {
            self.undo();
        }
        while self.undo.len() < target {
            self.redo();
        }
        target
    }

    /// Returns the labels of the steps that can be undone, oldest first.
    pub fn history(&self) -> impl Iterator<Item = &str> {
        self.undo.iter().map(|step| step.label.as_str())
    }

    /// Returns the labels of the steps that can be redone, the next one first.
    pub fn redo_history(&self) -> impl Iterator<Item = &str> {
        self.redo.iter().rev().map(|step| step.label.as_str())
    }

    /// Returns whether there is a step to undo.
    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    /// Returns whether there is a step to redo.
    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    /// Returns the ring note with the ID.
    pub fn ring_note(&self, chart: &str, id: ObjectId) -> Option<&RingNote> {
        self.document
            .chart(chart)?
            .ring
            .as_ref()?
            .notes
            .iter()
            .find(|note| note.id == id)
    }

    /// Returns the judgment line with the ID.
    pub fn line(&self, chart: &str, id: ObjectId) -> Option<&JudgeLine> {
        self.document
            .chart(chart)?
            .lines
            .as_ref()?
            .lines
            .iter()
            .find(|line| line.id == id)
    }

    /// Returns the line note with the ID and the ID of the line it is on.
    pub fn line_note(&self, chart: &str, id: ObjectId) -> Option<(ObjectId, &LineNote)> {
        self.document
            .chart(chart)?
            .lines
            .as_ref()?
            .lines
            .iter()
            .find_map(|line| line.notes.iter().find(|note| note.id == id).map(|note| (line.id, note)))
    }

    /// Applies the edits in order as one undo step and returns the IDs of the notes and lines they created, in the
    /// order they were created.
    ///
    /// Applying a step clears the redo history. A step with no edits, or whose edits leave the project as it was,
    /// records nothing (D337).
    ///
    /// # Errors
    ///
    /// Returns the first edit's error. The project, including its history, is then left as it was.
    pub fn apply(
        &mut self,
        label: impl Into<String>,
        edits: impl IntoIterator<Item = Edit>,
    ) -> Result<Vec<ObjectId>, EditError> {
        let last_ids = self.last_ids.clone();
        let mut inverse = Vec::new();
        let mut created = Vec::new();
        let mut edits = edits.into_iter().peekable();
        while let Some(edit) = edits.next() {
            // Removals of several notes in a row are found and made in one pass over the chart, with the result
            // that many removals one at a time would have (D340).
            let result = match batch_of(&edit) {
                Some((kind, chart)) if edits.peek().is_some_and(|next| batch_of(next) == Some((kind, chart))) => {
                    let chart = chart.to_owned();
                    let mut run = vec![edit];
                    while let Some(next) = edits.next_if(|next| batch_of(next) == Some((kind, &chart))) {
                        run.push(next);
                    }
                    self.plan_batch(kind, chart, run, &mut inverse)
                }
                _ => self.plan(edit, &mut inverse, &mut created),
            };
            if let Err(error) = result {
                for op in inverse.into_iter().rev() {
                    run(&mut self.document, op);
                }
                // Nothing outside the failed step has seen the IDs it handed out, so they can be handed out again.
                self.last_ids = last_ids;
                return Err(error);
            }
        }
        // A step that edits one thing more than once may have put it back as it was (D337).
        if !inverse.is_empty() && !(touches_twice(&inverse) && undoes_to(&self.document, &inverse)) {
            self.undo.push(Step::new(label.into(), inverse));
            self.redo.clear();
            self.trim_history();
        }
        Ok(created)
    }

    /// Undoes the latest step and returns its label, or `None` when there is nothing to undo.
    pub fn undo(&mut self) -> Option<String> {
        let step = self.undo.pop()?;
        let redone = self.replay(step);
        let label = redone.label.clone();
        self.redo.push(redone);
        Some(label)
    }

    /// Redoes the latest undone step and returns its label, or `None` when there is nothing to redo.
    pub fn redo(&mut self) -> Option<String> {
        let step = self.redo.pop()?;
        let undone = self.replay(step);
        let label = undone.label.clone();
        self.undo.push(undone);
        Some(label)
    }

    /// Runs a step's operations backwards and returns the step that reverses it.
    fn replay(&mut self, step: Step) -> Step {
        let inverse = step
            .inverse
            .into_iter()
            .rev()
            .map(|op| run(&mut self.document, op))
            .collect();
        Step::new(step.label, inverse)
    }

    fn trim_history(&mut self) {
        if let Some(limit) = self.history_limit
            && self.undo.len() > limit
        {
            let excess = self.undo.len() - limit;
            self.undo.drain(..excess);
        }
        if let Some(limit) = self.size_limit {
            let mut size = self.history_size();
            let mut excess = 0;
            while size > limit && excess + 1 < self.undo.len() {
                size -= self.undo[excess].size;
                excess += 1;
            }
            self.undo.drain(..excess);
        }
    }

    fn allocate(&mut self, chart: usize) -> Result<ObjectId, EditError> {
        let chart = &self.document.charts[chart];
        let last = self
            .last_ids
            .entry(chart.id.clone())
            .or_insert_with(|| chart.max_object_id().map_or(0, |id| id.0));
        let id = IdAllocator::after(Some(ObjectId(*last)))
            .allocate()
            .map_err(|_| EditError::IdsExhausted(chart.id.clone()))?;
        *last = id.0;
        Ok(id)
    }

    /// Plans `edits`, two or more edits of one `kind` on the chart named `chart` in a row, with the result that
    /// planning them one at a time would have, but with one pass over the chart to find them (D340).
    fn plan_batch(
        &mut self,
        kind: Batch,
        chart: String,
        edits: Vec<Edit>,
        inverse: &mut Vec<Op>,
    ) -> Result<(), EditError> {
        match kind {
            Batch::RemoveRing => {
                let ids: Vec<ObjectId> = edits
                    .into_iter()
                    .filter_map(|edit| match edit {
                        Edit::RemoveRingNote { id, .. } => Some(id),
                        _ => None,
                    })
                    .collect();
                self.remove_ring_notes(chart, &ids, inverse)
            }
            Batch::RemoveLine => {
                let ids: Vec<ObjectId> = edits
                    .into_iter()
                    .filter_map(|edit| match edit {
                        Edit::RemoveLineNote { id, .. } => Some(id),
                        _ => None,
                    })
                    .collect();
                self.remove_line_notes(chart, &ids, inverse)
            }
            Batch::UpdateRing => {
                let notes = edits
                    .into_iter()
                    .filter_map(|edit| match edit {
                        Edit::UpdateRingNote { note, .. } => Some(note),
                        _ => None,
                    })
                    .collect();
                self.update_ring_notes(chart, notes, inverse)
            }
            Batch::UpdateLine => {
                let notes = edits
                    .into_iter()
                    .filter_map(|edit| match edit {
                        Edit::UpdateLineNote { note, .. } => Some(note),
                        _ => None,
                    })
                    .collect();
                self.update_line_notes(chart, notes, inverse)
            }
        }
    }

    /// Updates the ring notes of the chart named `name` to `notes`, as that many [`Edit::UpdateRingNote`] in a row
    /// would. Where each note is is kept up to date as the updates move notes, so that each one is found without a
    /// search.
    fn update_ring_notes(
        &mut self,
        name: String,
        notes: Vec<RingNote>,
        inverse: &mut Vec<Op>,
    ) -> Result<(), EditError> {
        let chart = self.chart_index(&name)?;
        let Some(mut at) = unique_positions(
            ring_notes(&self.document, chart).iter().map(|note| note.id),
            notes.iter().map(|note| note.id),
        ) else {
            // A chart with two notes of one ID needs the search that finds the first of them each time.
            for note in notes {
                let edit = Edit::UpdateRingNote {
                    chart: name.clone(),
                    note,
                };
                self.plan(edit, inverse, &mut Vec::new())?;
            }
            return Ok(());
        };
        for note in notes {
            let from = *at.get(&note.id).ok_or_else(|| EditError::RingNoteNotFound {
                chart: name.clone(),
                id: note.id,
            })?;
            let to = new_position(ring_notes(&self.document, chart), from, |note| note.beat, note.beat);
            record(&mut self.document, inverse, Op::MoveRingNote { chart, from, to, note });
            let (low, high) = (from.min(to), from.max(to));
            follow(&mut at, &ring_notes(&self.document, chart)[low..=high], low, |note| {
                note.id
            });
        }
        Ok(())
    }

    /// Updates the line notes of the chart named `name` to `notes`, as that many [`Edit::UpdateLineNote`] in a row
    /// would, as [`Project::update_ring_notes`] does for ring notes.
    fn update_line_notes(
        &mut self,
        name: String,
        notes: Vec<LineNote>,
        inverse: &mut Vec<Op>,
    ) -> Result<(), EditError> {
        let chart = self.chart_index(&name)?;
        let lines = judge_lines(&self.document, chart, &name)?;
        let ids = lines.iter().flat_map(|line| &line.notes).map(|note| note.id);
        let Some(mut at) = unique_positions(ids, notes.iter().map(|note| note.id)) else {
            for note in notes {
                let edit = Edit::UpdateLineNote {
                    chart: name.clone(),
                    note,
                };
                self.plan(edit, inverse, &mut Vec::new())?;
            }
            return Ok(());
        };
        // The positions count through the notes of every line in turn; `starts` gives where each line begins.
        let starts: Vec<usize> = lines
            .iter()
            .scan(0, |start, line| {
                let this = *start;
                *start += line.notes.len();
                Some(this)
            })
            .collect();
        for note in notes {
            let position = *at.get(&note.id).ok_or_else(|| EditError::LineNoteNotFound {
                chart: name.clone(),
                id: note.id,
            })?;
            let line = starts.partition_point(|start| *start <= position) - 1;
            let from = position - starts[line];
            let line_notes = &judge_lines(&self.document, chart, &name)?[line].notes;
            let to = new_position(line_notes, from, |note| note.beat, note.beat);
            let op = Op::MoveLineNote {
                chart,
                line,
                from,
                to,
                note,
            };
            record(&mut self.document, inverse, op);
            let (low, high) = (from.min(to), from.max(to));
            let line_notes = &judge_lines(&self.document, chart, &name)?[line].notes;
            follow(&mut at, &line_notes[low..=high], starts[line] + low, |note| note.id);
        }
        Ok(())
    }

    /// Removes the ring notes with `ids` from the chart named `name`, as that many [`Edit::RemoveRingNote`] in a row
    /// would.
    fn remove_ring_notes(&mut self, name: String, ids: &[ObjectId], inverse: &mut Vec<Op>) -> Result<(), EditError> {
        let chart = self.chart_index(&name)?;
        let notes = ring_notes(&self.document, chart);
        let indices = positions(notes.iter().enumerate().map(|(index, note)| (note.id, index)), ids)
            .map_err(|id| EditError::RingNoteNotFound { chart: name, id })?;
        record(&mut self.document, inverse, Op::RemoveRingNotes { chart, indices });
        Ok(())
    }

    /// Removes the line notes with `ids` from the chart named `name`, as that many [`Edit::RemoveLineNote`] in a row
    /// would.
    fn remove_line_notes(&mut self, name: String, ids: &[ObjectId], inverse: &mut Vec<Op>) -> Result<(), EditError> {
        let chart = self.chart_index(&name)?;
        let lines = judge_lines(&self.document, chart, &name)?;
        let notes = lines.iter().enumerate().flat_map(|(line, candidate)| {
            candidate
                .notes
                .iter()
                .enumerate()
                .map(move |(index, note)| (note.id, (line, index)))
        });
        let found = positions(notes, ids).map_err(|id| EditError::LineNoteNotFound { chart: name, id })?;
        for group in found.chunk_by(|(line, _), (other, _)| line == other) {
            let line = group[0].0;
            let indices = group.iter().map(|(_, index)| *index).collect();
            record(
                &mut self.document,
                inverse,
                Op::RemoveLineNotes { chart, line, indices },
            );
        }
        Ok(())
    }

    fn chart_index(&self, id: &str) -> Result<usize, EditError> {
        self.document
            .charts
            .iter()
            .position(|chart| chart.id == id)
            .ok_or_else(|| EditError::ChartNotFound(id.to_owned()))
    }

    /// Checks an update of a line's properties and returns where the line is, with the line as it is stored: without
    /// notes, since a line keeps its own.
    fn line_update(&self, name: &str, mut line: JudgeLine) -> Result<(usize, usize, JudgeLine), EditError> {
        let chart = self.chart_index(name)?;
        let lines = judge_lines(&self.document, chart, name)?;
        let index = lines
            .iter()
            .position(|old| old.id == line.id)
            .ok_or_else(|| EditError::LineNotFound {
                chart: name.to_owned(),
                id: line.id,
            })?;
        if let Some(parent) = line.parent {
            check_parent(lines, line.id, parent, name)?;
        }
        line.notes = Vec::new();
        Ok((chart, index, line))
    }

    /// The charts a timing change reaches, by index, with the timing each one takes: the chart itself first, then,
    /// when `shared` is set, each other chart that shares a property it changes (D235).
    fn timings(&self, id: &str, timing: Timing, shared: bool) -> Result<Vec<(usize, Timing)>, EditError> {
        let index = self.chart_index(id)?;
        let old = &self.document.charts[index].timing;
        let mut timings = Vec::new();
        if shared {
            for (other, chart) in self.document.charts.iter().enumerate() {
                let followed = shared::follow(old, &timing, &chart.timing);
                if other != index && followed != chart.timing {
                    timings.push((other, followed));
                }
            }
        }
        timings.insert(0, (index, timing));
        Ok(timings)
    }

    /// Resolves one edit into operations, runs them and collects their inverses.
    fn plan(&mut self, edit: Edit, inverse: &mut Vec<Op>, created: &mut Vec<ObjectId>) -> Result<(), EditError> {
        let mut push = |document: &mut Document, op: Op| record(document, inverse, op);
        match edit {
            Edit::SetMetadata(metadata) => push(&mut self.document, Op::Metadata(metadata)),
            Edit::SetTiming { chart, timing, shared } => {
                for (chart, timing) in self.timings(&chart, timing, shared)? {
                    push(&mut self.document, Op::Timing { chart, timing });
                }
            }
            Edit::Retime {
                chart,
                timing,
                rule,
                shared,
            } => {
                // Every chart is moved before any is replaced, so a failure leaves the document as it was.
                let mut moved = Vec::new();
                for (index, timing) in self.timings(&chart, timing, shared)? {
                    moved.push((index, retime::retime(&self.document.charts[index], timing, rule)?));
                }
                for (index, chart) in moved {
                    push(&mut self.document, Op::RemoveChart { index });
                    push(
                        &mut self.document,
                        Op::InsertChart {
                            index,
                            chart: Box::new(chart),
                        },
                    );
                }
            }
            Edit::ShiftBeats {
                chart,
                at,
                beats,
                shared,
            } => {
                let index = self.chart_index(&chart)?;
                let mut indices = vec![index];
                if shared {
                    let others = shared::shifting(&self.document, &chart);
                    indices.extend(
                        self.document
                            .charts
                            .iter()
                            .enumerate()
                            .filter_map(|(other, chart)| others.contains(&chart.id).then_some(other)),
                    );
                }
                // Every chart is shifted before any is replaced, so a failure leaves the document as it was.
                let mut shifted = Vec::new();
                for index in indices {
                    shifted.push((index, shift::shift(&self.document.charts[index], at, beats)?.chart));
                }
                for (index, chart) in shifted {
                    push(&mut self.document, Op::RemoveChart { index });
                    push(
                        &mut self.document,
                        Op::InsertChart {
                            index,
                            chart: Box::new(chart),
                        },
                    );
                }
            }
            Edit::AddChart(chart) => {
                if self.document.chart(&chart.id).is_some() {
                    return Err(EditError::DuplicateChart(chart.id));
                }
                // A chart added under an ID used earlier in the session keeps counting from where that chart left
                // off, and never below the IDs the new chart already uses.
                remember_chart(&mut self.last_ids, &chart);
                let index = self.document.charts.len();
                push(&mut self.document, Op::InsertChart { index, chart });
            }
            Edit::RemoveChart { chart } => {
                let index = self.chart_index(&chart)?;
                push(&mut self.document, Op::RemoveChart { index });
            }
            Edit::ReplaceChart(chart) => {
                let index = self.chart_index(&chart.id)?;
                // New objects keep counting from the highest ID either chart used.
                remember_chart(&mut self.last_ids, &chart);
                push(&mut self.document, Op::RemoveChart { index });
                push(&mut self.document, Op::InsertChart { index, chart });
            }
            Edit::MoveChart { chart, index } => {
                let from = self.chart_index(&chart)?;
                let to = index.min(self.document.charts.len() - 1);
                if from != to {
                    let moved = Box::new(self.document.charts[from].clone());
                    push(&mut self.document, Op::RemoveChart { index: from });
                    push(
                        &mut self.document,
                        Op::InsertChart {
                            index: to,
                            chart: moved,
                        },
                    );
                }
            }
            Edit::SetChartInfo { chart, info } => {
                let chart = self.chart_index(&chart)?;
                for id in [&info.music, &info.illustration, &info.video].into_iter().flatten() {
                    if !self.document.resources.iter().any(|resource| resource.id == *id) {
                        return Err(EditError::ResourceNotFound(id.clone()));
                    }
                }
                push(&mut self.document, Op::ChartInfo { chart, info });
            }
            Edit::SetResource(resource) => {
                let mut resources = self.document.resources.clone();
                match resources.iter_mut().find(|old| old.id == resource.id) {
                    Some(old) => *old = resource,
                    None => resources.push(resource),
                }
                push(&mut self.document, Op::Resources(resources));
            }
            Edit::RemoveResource { id } => {
                let Some(index) = self.document.resources.iter().position(|resource| resource.id == id) else {
                    return Err(EditError::ResourceNotFound(id));
                };
                if let Some(chart) = self.document.charts.iter().find(|chart| {
                    [&chart.music, &chart.illustration, &chart.video]
                        .into_iter()
                        .any(|link| link.as_deref() == Some(id.as_str()))
                }) {
                    return Err(EditError::ResourceInUse {
                        resource: id,
                        chart: chart.id.clone(),
                    });
                }
                let mut resources = self.document.resources.clone();
                resources.remove(index);
                push(&mut self.document, Op::Resources(resources));
            }
            Edit::SetSpeedChanges {
                chart,
                mut speed_changes,
            } => {
                let chart = self.chart_index(&chart)?;
                if self.document.charts[chart].ring.is_none() {
                    push(
                        &mut self.document,
                        Op::Ring {
                            chart,
                            ring: Some(RingPlayfield::default()),
                        },
                    );
                }
                speed_changes.sort_by_key(|change| change.beat);
                push(
                    &mut self.document,
                    Op::SpeedChanges {
                        chart,
                        changes: speed_changes,
                    },
                );
            }
            Edit::AddRingNote { chart, mut note } => {
                let chart = self.chart_index(&chart)?;
                if self.document.charts[chart].ring.is_none() {
                    push(
                        &mut self.document,
                        Op::Ring {
                            chart,
                            ring: Some(RingPlayfield::default()),
                        },
                    );
                }
                note.id = self.allocate(chart)?;
                created.push(note.id);
                let notes = ring_notes(&self.document, chart);
                let index = insertion_point(notes, |note| note.beat, note.beat);
                push(&mut self.document, Op::InsertRingNote { chart, index, note });
            }
            Edit::UpdateRingNote { chart: name, note } => {
                let chart = self.chart_index(&name)?;
                let notes = ring_notes(&self.document, chart);
                let index = notes
                    .iter()
                    .position(|old| old.id == note.id)
                    .ok_or(EditError::RingNoteNotFound {
                        chart: name,
                        id: note.id,
                    })?;
                let to = new_position(notes, index, |note| note.beat, note.beat);
                push(
                    &mut self.document,
                    Op::MoveRingNote {
                        chart,
                        from: index,
                        to,
                        note,
                    },
                );
            }
            Edit::RemoveRingNote { chart: name, id } => {
                let chart = self.chart_index(&name)?;
                let index = ring_notes(&self.document, chart)
                    .iter()
                    .position(|note| note.id == id)
                    .ok_or(EditError::RingNoteNotFound { chart: name, id })?;
                push(&mut self.document, Op::RemoveRingNote { chart, index });
            }
            Edit::AddLine { chart: name, mut line } => {
                let chart = self.chart_index(&name)?;
                let Some(playfield) = &self.document.charts[chart].lines else {
                    return Err(EditError::NoLinePlayfield(name));
                };
                if let Some(parent) = line.parent
                    && !playfield.lines.iter().any(|line| line.id == parent)
                {
                    return Err(EditError::LineNotFound {
                        chart: name,
                        id: parent,
                    });
                }
                let index = playfield.lines.len();
                line.id = self.allocate(chart)?;
                created.push(line.id);
                for note in &mut line.notes {
                    note.id = self.allocate(chart)?;
                    created.push(note.id);
                }
                // Notes are kept in beat order; a stable sort leaves notes on the same beat as written.
                line.notes.sort_by_key(|note| note.beat);
                push(
                    &mut self.document,
                    Op::InsertLine {
                        chart,
                        index,
                        line: Box::new(line),
                    },
                );
            }
            Edit::UpdateSharedLine { chart: name, line } => {
                // The sharing is read before anything changes, so every line is matched against the old version.
                let others = shared::line_sharing(&self.document, &name, line.id);
                let mut updates = vec![self.line_update(&name, line.clone())?];
                for (other, id) in others {
                    let chart = self.chart_index(&other)?;
                    let lines = judge_lines(&self.document, chart, &other)?;
                    let index = lines
                        .iter()
                        .position(|old| old.id == id)
                        .ok_or_else(|| EditError::LineNotFound {
                            chart: other.clone(),
                            id,
                        })?;
                    let mut copy = line.clone();
                    copy.id = id;
                    copy.parent = lines[index].parent;
                    copy.notes = Vec::new();
                    updates.push((chart, index, copy));
                }
                for (chart, index, line) in updates {
                    push(
                        &mut self.document,
                        Op::LineProperties {
                            chart,
                            index,
                            line: Box::new(line),
                        },
                    );
                }
            }
            Edit::UpdateLine { chart: name, line } => {
                let (chart, index, line) = self.line_update(&name, line)?;
                push(
                    &mut self.document,
                    Op::LineProperties {
                        chart,
                        index,
                        line: Box::new(line),
                    },
                );
            }
            Edit::RemoveLine { chart: name, id } => {
                let chart = self.chart_index(&name)?;
                let lines = judge_lines(&self.document, chart, &name)?;
                let index = lines
                    .iter()
                    .position(|line| line.id == id)
                    .ok_or_else(|| EditError::LineNotFound {
                        chart: name.clone(),
                        id,
                    })?;
                if let Some(child) = lines.iter().find(|line| line.parent == Some(id)) {
                    return Err(EditError::LineHasChildren {
                        chart: name,
                        line: id,
                        child: child.id,
                    });
                }
                push(&mut self.document, Op::RemoveLine { chart, index });
            }
            Edit::AddLineNote {
                chart: name,
                line,
                mut note,
            } => {
                let chart = self.chart_index(&name)?;
                let line = judge_lines(&self.document, chart, &name)?
                    .iter()
                    .position(|candidate| candidate.id == line)
                    .ok_or_else(|| EditError::LineNotFound {
                        chart: name.clone(),
                        id: line,
                    })?;
                note.id = self.allocate(chart)?;
                created.push(note.id);
                let notes = &judge_lines(&self.document, chart, &name)?[line].notes;
                let index = insertion_point(notes, |note| note.beat, note.beat);
                push(
                    &mut self.document,
                    Op::InsertLineNote {
                        chart,
                        line,
                        index,
                        note,
                    },
                );
            }
            Edit::UpdateLineNote { chart: name, note } => {
                let chart = self.chart_index(&name)?;
                let (line, index) =
                    find_line_note(judge_lines(&self.document, chart, &name)?, note.id).ok_or_else(|| {
                        EditError::LineNoteNotFound {
                            chart: name.clone(),
                            id: note.id,
                        }
                    })?;
                let notes = &judge_lines(&self.document, chart, &name)?[line].notes;
                let to = new_position(notes, index, |note| note.beat, note.beat);
                push(
                    &mut self.document,
                    Op::MoveLineNote {
                        chart,
                        line,
                        from: index,
                        to,
                        note,
                    },
                );
            }
            Edit::RemoveLineNote { chart: name, id } => {
                let chart = self.chart_index(&name)?;
                let (line, index) = find_line_note(judge_lines(&self.document, chart, &name)?, id)
                    .ok_or(EditError::LineNoteNotFound { chart: name, id })?;
                push(&mut self.document, Op::RemoveLineNote { chart, line, index });
            }
        }
        Ok(())
    }
}

/// A kind of note edit that [`Project::apply`] plans together when several come in a row on one chart (D340).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Batch {
    RemoveRing,
    RemoveLine,
    UpdateRing,
    UpdateLine,
}

/// The kind of batch `edit` can join, with the chart it is on.
fn batch_of(edit: &Edit) -> Option<(Batch, &str)> {
    match edit {
        Edit::RemoveRingNote { chart, .. } => Some((Batch::RemoveRing, chart)),
        Edit::RemoveLineNote { chart, .. } => Some((Batch::RemoveLine, chart)),
        Edit::UpdateRingNote { chart, .. } => Some((Batch::UpdateRing, chart)),
        Edit::UpdateLineNote { chart, .. } => Some((Batch::UpdateLine, chart)),
        _ => None,
    }
}

/// The positions of the objects with the `wanted` IDs in a list whose IDs are `ids`, or `None` when one of them is
/// in the list twice.
fn unique_positions(
    ids: impl Iterator<Item = ObjectId>,
    wanted: impl Iterator<Item = ObjectId>,
) -> Option<HashMap<ObjectId, usize>> {
    let wanted: HashSet<ObjectId> = wanted.collect();
    let mut positions = HashMap::with_capacity(wanted.len());
    for (position, id) in ids.enumerate() {
        if wanted.contains(&id) && positions.insert(id, position).is_some() {
            return None;
        }
    }
    Some(positions)
}

/// Brings `at` up to date for the items of `moved`, a stretch of a list starting at position `first`, after an item
/// moved within it.
fn follow<T>(at: &mut HashMap<ObjectId, usize>, moved: &[T], first: usize, id_of: impl Fn(&T) -> ObjectId) {
    for (offset, item) in moved.iter().enumerate() {
        if let Some(position) = at.get_mut(&id_of(item)) {
            *position = first + offset;
        }
    }
}

/// The positions, in ascending order, of the items with `ids` among `items`, given as each item's ID and position.
/// Each ID takes the first item with it that an earlier ID has not taken, as removing the items one at a time would,
/// and the first ID left without one is the error.
fn positions<P: Copy + Ord>(items: impl Iterator<Item = (ObjectId, P)>, ids: &[ObjectId]) -> Result<Vec<P>, ObjectId> {
    let wanted: HashSet<ObjectId> = ids.iter().copied().collect();
    let mut found: HashMap<ObjectId, VecDeque<P>> = HashMap::new();
    for (id, position) in items.filter(|(id, _)| wanted.contains(id)) {
        found.entry(id).or_default().push_back(position);
    }
    let mut positions = ids
        .iter()
        .map(|id| found.get_mut(id).and_then(VecDeque::pop_front).ok_or(*id))
        .collect::<Result<Vec<_>, _>>()?;
    positions.sort_unstable();
    Ok(positions)
}

/// Takes the items at `indices`, which are in ascending order, out of `list`, with the position each had.
fn take_out<T>(list: &mut Vec<T>, indices: &[usize]) -> Vec<(usize, T)> {
    let mut taken = Vec::with_capacity(indices.len());
    let mut kept = Vec::with_capacity(list.len().saturating_sub(indices.len()));
    let mut next = indices.iter().copied().peekable();
    for (index, item) in std::mem::take(list).into_iter().enumerate() {
        if next.next_if_eq(&index).is_some() {
            taken.push((index, item));
        } else {
            kept.push(item);
        }
    }
    *list = kept;
    taken
}

/// Puts `items` into `list`, each at its position in the list as it is afterwards, in ascending order, and returns
/// those positions. The inverse of [`take_out`].
fn put_in<T>(list: &mut Vec<T>, items: Vec<(usize, T)>) -> Vec<usize> {
    let mut merged = Vec::with_capacity(list.len() + items.len());
    let mut indices = Vec::with_capacity(items.len());
    let mut items = items.into_iter().peekable();
    let mut rest = std::mem::take(list).into_iter();
    loop {
        while let Some((_, item)) = items.next_if(|(index, _)| *index == merged.len()) {
            indices.push(merged.len());
            merged.push(item);
        }
        match rest.next() {
            Some(item) => merged.push(item),
            None => break,
        }
    }
    // A position past the end only comes from a history that does not fit the document, which is checked before it
    // is used; such items go at the end rather than being lost.
    for (_, item) in items {
        indices.push(merged.len());
        merged.push(item);
    }
    *list = merged;
    indices
}

/// Whether `indices` are in ascending order without repeats and all below `end`.
fn ascending_below(indices: impl IntoIterator<Item = usize>, end: usize) -> bool {
    let mut next = 0;
    for index in indices {
        if index < next || index >= end {
            return false;
        }
        next = index + 1;
    }
    true
}

fn ring_notes(document: &Document, chart: usize) -> &[RingNote] {
    document.charts[chart]
        .ring
        .as_ref()
        .map_or(&[], |ring| ring.notes.as_slice())
}

fn judge_lines<'a>(document: &'a Document, chart: usize, name: &str) -> Result<&'a [JudgeLine], EditError> {
    document.charts[chart]
        .lines
        .as_ref()
        .map(|lines| lines.lines.as_slice())
        .ok_or_else(|| EditError::NoLinePlayfield(name.to_owned()))
}

fn find_line_note(lines: &[JudgeLine], id: ObjectId) -> Option<(usize, usize)> {
    lines.iter().enumerate().find_map(|(line, candidate)| {
        candidate
            .notes
            .iter()
            .position(|note| note.id == id)
            .map(|index| (line, index))
    })
}

/// Checks that following `parent` keeps the parent chain of `line` free of loops.
fn check_parent(lines: &[JudgeLine], line: ObjectId, parent: ObjectId, chart: &str) -> Result<(), EditError> {
    let mut current = Some(parent);
    // A chain longer than the number of lines must have a loop that was already in the document; stop there
    // instead of walking forever.
    for _ in 0..=lines.len() {
        let Some(id) = current else {
            return Ok(());
        };
        if id == line {
            return Err(EditError::ParentCycle {
                chart: chart.to_owned(),
                line,
            });
        }
        let Some(next) = lines.iter().find(|candidate| candidate.id == id) else {
            return Err(EditError::LineNotFound {
                chart: chart.to_owned(),
                id,
            });
        };
        current = next.parent;
    }
    Ok(())
}

/// Returns where a note on `beat` goes: after every note on the same or an earlier beat, so notes written at the
/// same beat keep their order.
fn insertion_point<T>(notes: &[T], beat_of: impl Fn(&T) -> Rational, beat: Rational) -> usize {
    notes.partition_point(|note| beat_of(note) <= beat)
}

/// Where the note at `index` goes when it is updated to `beat`, as a position in the list without it: where it is
/// when the beat stays the same, and otherwise after the notes up to that beat, as for a new note.
fn new_position<T>(notes: &[T], index: usize, beat_of: impl Fn(&T) -> Rational, beat: Rational) -> usize {
    if beat_of(&notes[index]) == beat {
        return index;
    }
    let at = insertion_point(notes, beat_of, beat);
    // The list is in beat order, so the old note counts among the notes before `at` exactly when it lies before it.
    if at > index { at - 1 } else { at }
}

/// Takes the item at `from` out of `list` and puts it back at `to`, shifting only the items in between.
fn shift<T>(list: &mut [T], from: usize, to: usize) {
    if from < to {
        list[from..=to].rotate_left(1);
    } else {
        list[to..=from].rotate_right(1);
    }
}

/// Runs `op` and keeps its inverse in `inverse`, unless the op left the document as it was (D337).
///
/// An edit that changes nothing, such as setting a value to the one it has or updating a note to itself, then adds
/// nothing to the step, so a step made only of such edits records no undo step. [`Project::apply`] also checks a step
/// that changes one thing more than once, which may have put it back.
fn record(document: &mut Document, inverse: &mut Vec<Op>, op: Op) {
    if inverse.last().is_some_and(|last| restores(last, &op)) {
        // The op puts back exactly what the previous op took out, at the same place, so the pair changed nothing.
        inverse.pop();
        run(document, op);
        return;
    }
    // Setting the speed changes of a chart with no ring adds an empty ring, which is a change even when the list
    // stays empty.
    let had_ring = match op {
        Op::SpeedChanges { chart, .. } => document.charts[chart].ring.is_some(),
        _ => true,
    };
    let mut undo = run(document, op);
    if !(had_ring && unchanged(document, &mut undo)) {
        inverse.push(undo);
    }
}

/// Whether `op` inserts what the inverse `last` would insert, at the same place, or removes what the op before it
/// inserted there.
fn restores(last: &Op, op: &Op) -> bool {
    match (last, op) {
        (Op::RemoveChart { index }, Op::RemoveChart { index: at }) => index == at,
        (Op::RemoveRingNote { chart, index }, Op::RemoveRingNote { chart: on, index: at })
        | (Op::RemoveLine { chart, index }, Op::RemoveLine { chart: on, index: at }) => chart == on && index == at,
        (
            Op::RemoveLineNote { chart, line, index },
            Op::RemoveLineNote {
                chart: on,
                line: of,
                index: at,
            },
        ) => chart == on && line == of && index == at,
        (Op::InsertChart { index, chart }, Op::InsertChart { index: at, chart: new }) => index == at && chart == new,
        (
            Op::InsertRingNote { chart, index, note },
            Op::InsertRingNote {
                chart: on,
                index: at,
                note: new,
            },
        ) => chart == on && index == at && note == new,
        (
            Op::InsertLine { chart, index, line },
            Op::InsertLine {
                chart: on,
                index: at,
                line: new,
            },
        ) => chart == on && index == at && line == new,
        (
            Op::InsertLineNote {
                chart,
                line,
                index,
                note,
            },
            Op::InsertLineNote {
                chart: on,
                line: of,
                index: at,
                note: new,
            },
        ) => chart == on && line == of && index == at && note == new,
        _ => false,
    }
}

/// Whether the inverses of a step change one value, or take out one object, more than once, so that the step may
/// have put it back as it was.
fn touches_twice(inverse: &[Op]) -> bool {
    #[derive(PartialEq, Eq, Hash)]
    enum Touched<'a> {
        Metadata,
        Resources,
        Info(usize),
        Timing(usize),
        Ring(usize),
        Speed(usize),
        Chart(&'a str),
        RingNote(usize, ObjectId),
        Line(usize, ObjectId),
        LineNote(usize, ObjectId),
    }
    let mut seen = HashSet::new();
    let mut again = |touched| !seen.insert(touched);
    inverse.iter().any(|op| match op {
        Op::Metadata(_) => again(Touched::Metadata),
        Op::Resources(_) => again(Touched::Resources),
        Op::ChartInfo { chart, .. } => again(Touched::Info(*chart)),
        Op::Timing { chart, .. } => again(Touched::Timing(*chart)),
        Op::Ring { chart, .. } => again(Touched::Ring(*chart)),
        Op::SpeedChanges { chart, .. } => again(Touched::Speed(*chart)),
        Op::InsertChart { chart, .. } => again(Touched::Chart(&chart.id)),
        Op::InsertRingNote { chart, note, .. } | Op::MoveRingNote { chart, note, .. } => {
            again(Touched::RingNote(*chart, note.id))
        }
        Op::InsertRingNotes { chart, notes } => notes.iter().any(|(_, note)| again(Touched::RingNote(*chart, note.id))),
        Op::InsertLine { chart, line, .. } | Op::LineProperties { chart, line, .. } => {
            again(Touched::Line(*chart, line.id))
        }
        Op::InsertLineNote { chart, note, .. } | Op::MoveLineNote { chart, note, .. } => {
            again(Touched::LineNote(*chart, note.id))
        }
        Op::InsertLineNotes { chart, notes, .. } => {
            notes.iter().any(|(_, note)| again(Touched::LineNote(*chart, note.id)))
        }
        Op::RemoveChart { .. }
        | Op::RemoveRingNote { .. }
        | Op::RemoveRingNotes { .. }
        | Op::RemoveLine { .. }
        | Op::RemoveLineNote { .. }
        | Op::RemoveLineNotes { .. } => false,
    })
}

/// Whether undoing the step whose inverses are `inverse` would give `document` back as it is.
fn undoes_to(document: &Document, inverse: &[Op]) -> bool {
    let mut before = document.clone();
    for op in inverse.iter().rev() {
        run(&mut before, op.clone());
    }
    before == *document
}

/// Whether the inverse `undo` of an op that replaced a value holds the value the document has now, so the op changed
/// nothing. A line's notes are left out, because [`Op::LineProperties`] keeps them in the document.
fn unchanged(document: &mut Document, undo: &mut Op) -> bool {
    match undo {
        Op::Metadata(old) => *old == document.metadata,
        Op::Resources(old) => *old == document.resources,
        Op::ChartInfo { chart, info } => *info == ChartInfo::of(&document.charts[*chart]),
        Op::Timing { chart, timing } => *timing == document.charts[*chart].timing,
        Op::Ring { chart, ring } => *ring == document.charts[*chart].ring,
        Op::SpeedChanges { chart, changes } => document.charts[*chart]
            .ring
            .as_ref()
            .is_some_and(|ring| ring.speed_changes == *changes),
        Op::LineProperties { chart, index, line } => {
            let current = &mut lines_mut(document, *chart).lines[*index];
            let notes = std::mem::take(&mut current.notes);
            let given = std::mem::take(&mut line.notes);
            let same = **line == *current;
            current.notes = notes;
            line.notes = given;
            same
        }
        Op::MoveRingNote { chart, from, to, note } => {
            from == to
                && document.charts[*chart]
                    .ring
                    .as_ref()
                    .is_some_and(|ring| ring.notes[*from] == *note)
        }
        Op::MoveLineNote {
            chart,
            line,
            from,
            to,
            note,
        } => from == to && lines_mut(document, *chart).lines[*line].notes[*from] == *note,
        _ => false,
    }
}

/// Runs one operation and returns the operation that reverses it.
///
/// The positions in an operation were resolved against the document as it is when the operation runs, so the
/// indexing here cannot go out of bounds unless the history and the document have come apart.
fn run(document: &mut Document, op: Op) -> Op {
    match op {
        Op::Metadata(metadata) => Op::Metadata(std::mem::replace(&mut document.metadata, metadata)),
        Op::Resources(resources) => Op::Resources(std::mem::replace(&mut document.resources, resources)),
        Op::ChartInfo { chart, info } => Op::ChartInfo {
            chart,
            info: info.swap_into(&mut document.charts[chart]),
        },
        Op::Timing { chart, timing } => Op::Timing {
            chart,
            timing: std::mem::replace(&mut document.charts[chart].timing, timing),
        },
        Op::InsertChart { index, chart } => {
            document.charts.insert(index, *chart);
            Op::RemoveChart { index }
        }
        Op::RemoveChart { index } => Op::InsertChart {
            index,
            chart: Box::new(document.charts.remove(index)),
        },
        Op::Ring { chart, ring } => Op::Ring {
            chart,
            ring: std::mem::replace(&mut document.charts[chart].ring, ring),
        },
        Op::SpeedChanges { chart, changes } => Op::SpeedChanges {
            chart,
            changes: std::mem::replace(&mut ring_mut(document, chart).speed_changes, changes),
        },
        Op::InsertRingNote { chart, index, note } => {
            ring_mut(document, chart).notes.insert(index, note);
            Op::RemoveRingNote { chart, index }
        }
        Op::RemoveRingNote { chart, index } => Op::InsertRingNote {
            chart,
            index,
            note: ring_mut(document, chart).notes.remove(index),
        },
        Op::InsertLine { chart, index, line } => {
            lines_mut(document, chart).lines.insert(index, *line);
            Op::RemoveLine { chart, index }
        }
        Op::RemoveLine { chart, index } => Op::InsertLine {
            chart,
            index,
            line: Box::new(lines_mut(document, chart).lines.remove(index)),
        },
        Op::LineProperties { chart, index, mut line } => {
            let current = &mut lines_mut(document, chart).lines[index];
            std::mem::swap(&mut line.notes, &mut current.notes);
            std::mem::swap(current, &mut line);
            // `line` now holds the old properties, and the notes went back to the document with the new ones.
            Op::LineProperties { chart, index, line }
        }
        Op::InsertLineNote {
            chart,
            line,
            index,
            note,
        } => {
            lines_mut(document, chart).lines[line].notes.insert(index, note);
            Op::RemoveLineNote { chart, line, index }
        }
        Op::RemoveLineNote { chart, line, index } => Op::InsertLineNote {
            chart,
            line,
            index,
            note: lines_mut(document, chart).lines[line].notes.remove(index),
        },
        Op::MoveRingNote { chart, from, to, note } => {
            let notes = &mut ring_mut(document, chart).notes;
            let note = std::mem::replace(&mut notes[from], note);
            shift(notes, from, to);
            Op::MoveRingNote {
                chart,
                from: to,
                to: from,
                note,
            }
        }
        Op::RemoveRingNotes { chart, indices } => Op::InsertRingNotes {
            chart,
            notes: take_out(&mut ring_mut(document, chart).notes, &indices),
        },
        Op::InsertRingNotes { chart, notes } => Op::RemoveRingNotes {
            chart,
            indices: put_in(&mut ring_mut(document, chart).notes, notes),
        },
        Op::RemoveLineNotes { chart, line, indices } => Op::InsertLineNotes {
            chart,
            line,
            notes: take_out(&mut lines_mut(document, chart).lines[line].notes, &indices),
        },
        Op::InsertLineNotes { chart, line, notes } => Op::RemoveLineNotes {
            chart,
            line,
            indices: put_in(&mut lines_mut(document, chart).lines[line].notes, notes),
        },
        Op::MoveLineNote {
            chart,
            line,
            from,
            to,
            note,
        } => {
            let notes = &mut lines_mut(document, chart).lines[line].notes;
            let note = std::mem::replace(&mut notes[from], note);
            shift(notes, from, to);
            Op::MoveLineNote {
                chart,
                line,
                from: to,
                to: from,
                note,
            }
        }
    }
}

/// Replays a step as [`Project::undo`] does, after checking that each operation fits the document, and returns the
/// step that reverses it. On an error the document may be left part of the way through the step.
fn checked_replay(
    document: &mut Document,
    step: Step,
    last_ids: &mut HashMap<String, u64>,
) -> Result<Step, HistoryError> {
    let mut inverse = Vec::new();
    for op in step.inverse.into_iter().rev() {
        if !fits(document, &op) {
            return Err(HistoryError::Invalid(step.label));
        }
        remember_replayed(last_ids, document, &op);
        inverse.push(run(document, op));
    }
    Ok(Step::new(step.label, inverse))
}

/// Whether running `op` stays within the document's lists, so that [`run`] does not panic.
fn fits(document: &Document, op: &Op) -> bool {
    let charts = &document.charts;
    let ring = |chart: usize| charts[chart].ring.as_ref().map_or(0, |ring| ring.notes.len());
    let lines = |chart: usize| charts[chart].lines.as_ref().map_or(&[][..], |lines| &lines.lines[..]);
    match *op {
        Op::Metadata(_) | Op::Resources(_) => true,
        Op::InsertChart { index, .. } => index <= charts.len(),
        Op::RemoveChart { index } => index < charts.len(),
        Op::ChartInfo { chart, .. }
        | Op::Timing { chart, .. }
        | Op::Ring { chart, .. }
        | Op::SpeedChanges { chart, .. } => chart < charts.len(),
        Op::InsertRingNote { chart, index, .. } => chart < charts.len() && index <= ring(chart),
        Op::RemoveRingNote { chart, index } => chart < charts.len() && index < ring(chart),
        Op::InsertLine { chart, index, .. } => chart < charts.len() && index <= lines(chart).len(),
        Op::RemoveLine { chart, index } | Op::LineProperties { chart, index, .. } => {
            chart < charts.len() && index < lines(chart).len()
        }
        Op::InsertLineNote { chart, line, index, .. } => {
            chart < charts.len() && lines(chart).get(line).is_some_and(|line| index <= line.notes.len())
        }
        Op::RemoveLineNote { chart, line, index } => {
            chart < charts.len() && lines(chart).get(line).is_some_and(|line| index < line.notes.len())
        }
        Op::MoveRingNote { chart, from, to, .. } => chart < charts.len() && from.max(to) < ring(chart),
        Op::MoveLineNote {
            chart, line, from, to, ..
        } => {
            chart < charts.len()
                && lines(chart)
                    .get(line)
                    .is_some_and(|line| from.max(to) < line.notes.len())
        }
        Op::RemoveRingNotes { chart, ref indices } => {
            chart < charts.len() && ascending_below(indices.iter().copied(), ring(chart))
        }
        Op::InsertRingNotes { chart, ref notes } => {
            chart < charts.len() && ascending_below(notes.iter().map(|(index, _)| *index), ring(chart) + notes.len())
        }
        Op::RemoveLineNotes {
            chart,
            line,
            ref indices,
        } => {
            chart < charts.len()
                && lines(chart)
                    .get(line)
                    .is_some_and(|line| ascending_below(indices.iter().copied(), line.notes.len()))
        }
        Op::InsertLineNotes { chart, line, ref notes } => {
            chart < charts.len()
                && lines(chart).get(line).is_some_and(|line| {
                    ascending_below(notes.iter().map(|(index, _)| *index), line.notes.len() + notes.len())
                })
        }
    }
}

fn ring_mut(document: &mut Document, chart: usize) -> &mut RingPlayfield {
    document.charts[chart].ring.get_or_insert_with(RingPlayfield::default)
}

fn lines_mut(document: &mut Document, chart: usize) -> &mut LinePlayfield {
    document.charts[chart].lines.get_or_insert_with(LinePlayfield::default)
}

#[cfg(test)]
mod tests;
