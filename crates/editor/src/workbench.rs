//! Keeping the workbench as it was across a test playback or a test play (D180), as VISION's live preview, test
//! playback and test play describe it: leaving either brings back the selected objects, the timeline position and
//! the zoom from before.
//!
//! A [`View`] is what the workbench shows: the chart being edited, the selection, the cursor in song seconds and the
//! zoom. [`View::preview`] starts a [`Preview`] from the beginning, from the cursor or from a given time, and keeps
//! the view. [`Preview::leave`] gives it back against the document as it is then: a test runs on the unsaved
//! project, but another window or a script may still change it meanwhile, so selected objects that no longer exist
//! are dropped and listed rather than left dangling, and a chart that is gone leaves nothing open.
//!
//! The view and the preview are serde types, so a host can keep them with the window state.
//!
//! ```
//! use urg_core::Rational;
//! use urg_editor::clipboard::Selection;
//! use urg_editor::workbench::{Mode, Start, View};
//! use urg_urc::{Chart, Document};
//!
//! let mut document = Document::new();
//! document.charts.push(Chart::new("master", Rational::from(120)));
//! let view = View { chart: Some("master".into()), selection: Selection::default(), cursor: 42.0, zoom: 2.0 };
//!
//! let preview = view.preview(Mode::Play, Start::Cursor)?;
//! assert_eq!(preview.start, 42.0);
//! let restored = preview.leave(&document);
//! assert_eq!(restored.view, view);
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```

use serde::{Deserialize, Serialize};
use thiserror::Error;
use urg_urc::{Chart, Document, ObjectId};

use crate::clipboard::Selection;

/// What the workbench shows.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct View {
    /// The ID of the chart being edited, or none when no chart is open.
    pub chart: Option<String>,
    /// The selected objects of that chart.
    #[serde(default)]
    pub selection: Selection,
    /// The timeline cursor, in song seconds, at least 0.
    pub cursor: f64,
    /// The timeline zoom, in whatever unit the host draws with, more than 0.
    pub zoom: f64,
}

/// Whether the charter watches or plays.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    /// Test playback: the editing tools are hidden and the chart plays itself.
    Playback,
    /// Test play: the charter plays the notes.
    Play,
}

/// Where a preview starts.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(tag = "from", rename_all = "snake_case")]
pub enum Start {
    /// The start of the song.
    Beginning,
    /// The timeline cursor.
    Cursor,
    /// A time in song seconds, at least 0.
    At {
        /// The time.
        seconds: f64,
    },
}

/// A test playback or test play under way, with the view to go back to.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Preview {
    /// The view before the preview.
    pub view: View,
    /// Whether the charter watches or plays.
    pub mode: Mode,
    /// Where the preview starts, in song seconds.
    pub start: f64,
}

/// The view after a preview, as far as the document still has it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Restored {
    /// The view to show.
    pub view: View,
    /// The selected objects that are gone, to say so.
    pub dropped: Selection,
    /// Whether the chart being edited is gone, which leaves no chart open.
    pub chart_gone: bool,
}

/// Why a view or a start does not work.
#[derive(Debug, Clone, Copy, PartialEq, Error)]
pub enum WorkbenchError {
    /// The cursor is negative or not a number.
    #[error("invalid timeline cursor: {0}")]
    Cursor(f64),
    /// The zoom is not more than 0 or not a number.
    #[error("invalid timeline zoom: {0}")]
    Zoom(f64),
    /// The start time is negative or not a number.
    #[error("invalid preview start: {0}")]
    Start(f64),
}

fn is_time(seconds: f64) -> bool {
    seconds.is_finite() && seconds >= 0.0
}

impl View {
    /// Checks that the cursor and the zoom can be shown.
    ///
    /// # Errors
    ///
    /// [`WorkbenchError::Cursor`] or [`WorkbenchError::Zoom`] for a value that cannot.
    pub fn check(&self) -> Result<(), WorkbenchError> {
        if !is_time(self.cursor) {
            return Err(WorkbenchError::Cursor(self.cursor));
        }
        if !(self.zoom.is_finite() && self.zoom > 0.0) {
            return Err(WorkbenchError::Zoom(self.zoom));
        }
        Ok(())
    }

    /// Starts a preview from `start`, keeping this view to go back to.
    ///
    /// # Errors
    ///
    /// The errors of [`View::check`], and [`WorkbenchError::Start`] for a start time that is negative or not a
    /// number.
    pub fn preview(&self, mode: Mode, start: Start) -> Result<Preview, WorkbenchError> {
        self.check()?;
        let start = match start {
            Start::Beginning => 0.0,
            Start::Cursor => self.cursor,
            Start::At { seconds } if is_time(seconds) => seconds,
            Start::At { seconds } => return Err(WorkbenchError::Start(seconds)),
        };
        Ok(Preview {
            view: self.clone(),
            mode,
            start,
        })
    }
}

impl Preview {
    /// The view to go back to, keeping only the selected objects `document` still has.
    pub fn leave(self, document: &Document) -> Restored {
        let mut view = self.view;
        let Some(chart) = view.chart.as_deref().and_then(|id| document.chart(id)) else {
            let chart_gone = view.chart.take().is_some();
            let dropped = std::mem::take(&mut view.selection);
            return Restored {
                view,
                dropped,
                chart_gone,
            };
        };
        let (kept, dropped) = split(chart, view.selection);
        view.selection = kept;
        Restored {
            view,
            dropped,
            chart_gone: false,
        }
    }
}

fn split(chart: &Chart, selection: Selection) -> (Selection, Selection) {
    let ring = chart
        .ring
        .as_ref()
        .map(|ring| ring.notes.as_slice())
        .unwrap_or_default();
    let lines = chart
        .lines
        .as_ref()
        .map(|lines| lines.lines.as_slice())
        .unwrap_or_default();
    let has_ring_note = |id: &ObjectId| ring.iter().any(|note| note.id == *id);
    let has_line = |id: &ObjectId| lines.iter().any(|line| line.id == *id);
    let has_line_note = |id: &ObjectId| lines.iter().any(|line| line.notes.iter().any(|note| note.id == *id));
    let (mut kept, mut dropped) = (Selection::default(), Selection::default());
    for id in selection.ring_notes {
        if has_ring_note(&id) { &mut kept } else { &mut dropped }
            .ring_notes
            .push(id);
    }
    for id in selection.lines {
        if has_line(&id) { &mut kept } else { &mut dropped }.lines.push(id);
    }
    for id in selection.line_notes {
        if has_line_note(&id) { &mut kept } else { &mut dropped }
            .line_notes
            .push(id);
    }
    (kept, dropped)
}
