//! The notes and lines of a chart by ID, so that a selection of many objects is found in one pass over the chart
//! rather than with one search of the chart for each ID (D340).

use std::collections::HashMap;

use urg_urc::line::{JudgeLine, LineNote};
use urg_urc::ring::RingNote;
use urg_urc::{Chart, ObjectId};

/// The objects of one chart by ID. When a chart has two objects of a kind with one ID, the first is found, as a
/// search from the start of the chart would find it.
pub(crate) struct ChartIndex<'a> {
    ring_notes: HashMap<ObjectId, &'a RingNote>,
    lines: HashMap<ObjectId, &'a JudgeLine>,
    line_notes: HashMap<ObjectId, (&'a JudgeLine, &'a LineNote)>,
}

impl<'a> ChartIndex<'a> {
    /// Indexes every ring note, line and line note of `chart`.
    pub(crate) fn new(chart: &'a Chart) -> Self {
        let mut index = Self {
            ring_notes: HashMap::new(),
            lines: HashMap::new(),
            line_notes: HashMap::new(),
        };
        for note in chart.ring.iter().flat_map(|ring| &ring.notes) {
            index.ring_notes.entry(note.id).or_insert(note);
        }
        for line in chart.lines.iter().flat_map(|lines| &lines.lines) {
            index.lines.entry(line.id).or_insert(line);
            for note in &line.notes {
                index.line_notes.entry(note.id).or_insert((line, note));
            }
        }
        index
    }

    /// The ring note with `id`.
    pub(crate) fn ring_note(&self, id: ObjectId) -> Option<&'a RingNote> {
        self.ring_notes.get(&id).copied()
    }

    /// The judgment line with `id`.
    pub(crate) fn line(&self, id: ObjectId) -> Option<&'a JudgeLine> {
        self.lines.get(&id).copied()
    }

    /// The line note with `id`, with the line it is on.
    pub(crate) fn line_note(&self, id: ObjectId) -> Option<(&'a JudgeLine, &'a LineNote)> {
        self.line_notes.get(&id).copied()
    }
}
