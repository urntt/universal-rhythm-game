//! The note text of one difficulty, for an editor's Simai text view (D243).
//!
//! [`chart_text`] gives the `&inote_N` text of a chart as export writes it, and [`apply_chart_text`] reads edited
//! text back into the chart. The text holds the notes, the BPM, the time signatures (`||s3/4`), the other comments
//! and the end mark `E`; the offset and the other difficulties stay as they are. Notes that the edit left alone keep
//! their IDs, and so do notes edited in place, such as a hold made longer, so an editor keeps them selected.
//!
//! ```
//! use urg_format_simai::Simai;
//! use urg_format_simai::text::{apply_chart_text, chart_text};
//! use urg_urc::ChartFormat;
//!
//! let document = Simai.import(b"&inote_5=(120){4}1,2h[4:1],3,E\n")?.document;
//! let chart = &document.charts[0];
//! let text = chart_text(chart)?.text;
//! assert_eq!(text, "(120){4}1,2h[4:1],3,E\n");
//!
//! let edited = apply_chart_text(chart, "(120){4}1,2h[8:1],3,4,E\n")?;
//! let notes = &edited.chart.ring.as_ref().expect("a ring").notes;
//! assert_eq!(notes.len(), 4);
//! // The taps on 1 and 3 and the hold on 2, now shorter, keep their IDs.
//! let old = &chart.ring.as_ref().expect("a ring").notes;
//! assert_eq!([notes[0].id, notes[1].id, notes[2].id], [old[0].id, old[1].id, old[2].id]);
//! # Ok::<(), urg_urc::FormatError>(())
//! ```

use std::collections::BTreeMap;
use std::mem::discriminant;

use serde_json::Value;
use urg_core::{Diagnostic, Location, Rational, TempoMap, TextPosition};
use urg_urc::ring::{RingNote, RingPlayfield};
use urg_urc::{Chart, FormatError, IdAllocator, ObjectId};

use crate::{EXTENSION_VERSION, FORMAT_ID, chart_extension, note_text, parse};

/// Text read or written for one chart, with the problems found.
#[derive(Debug, Clone, PartialEq)]
pub struct ChartText {
    /// The note text, without the `&inote_N=` key.
    pub text: String,
    /// Problems found while writing, such as times rounded to fit.
    pub diagnostics: Vec<Diagnostic>,
}

/// A chart with edited text read into it.
#[derive(Debug, Clone, PartialEq)]
pub struct TextEdit {
    /// The chart with the new notes, BPM, time signatures, comments and end mark.
    pub chart: Chart,
    /// Problems found in the text. Their locations count lines and columns from the start of the text, in the
    /// section `inote_N` of the chart's difficulty.
    pub diagnostics: Vec<Diagnostic>,
}

/// The note text of `chart`, the same as export writes after `&inote_N=`.
///
/// # Errors
///
/// [`FormatError::NothingToExport`] when the chart has no ring playfield, and [`FormatError::Overflow`] when a
/// time is too far into the chart to be written.
pub fn chart_text(chart: &Chart) -> Result<ChartText, FormatError> {
    let ring = chart
        .ring
        .as_ref()
        .ok_or_else(|| FormatError::NothingToExport(format!("chart `{}` has no ring playfield", chart.id)))?;
    let (text, diagnostics) = note_text(chart, ring);
    if urg_core::diagnostics::has_errors(&diagnostics) {
        return Err(FormatError::Overflow(chart.id.clone()));
    }
    Ok(ChartText { text, diagnostics })
}

/// Reads `text` as the note text of `chart` and gives the chart with it in place of its ring playfield, BPM, time
/// signatures, comments and end mark. The offset, the line playfield and the rest of the chart stay.
///
/// Notes keep the ID of an old note at the same beat when they are the same note, and otherwise when they are the
/// same kind of note, so that a hold made longer keeps its ID. The other notes get new IDs above every ID in the
/// chart. Notes before the first `(bpm)` use the chart's first BPM, as on import.
///
/// # Errors
///
/// [`FormatError::Unreadable`] for an invalid tempo, or [`FormatError::Overflow`] for exhausted object IDs.
pub fn apply_chart_text(chart: &Chart, text: &str) -> Result<TextEdit, FormatError> {
    apply_chart_text_after(chart, text, None)
}

/// Applies the same edits as [`apply_chart_text`], reserving IDs up to the highest used in this editing session.
///
/// Pass the highest ID seen before deletions and undo. Existing objects retain their IDs, and new ones must be
/// above both `last` and the highest ID still present on either playfield.
///
/// # Errors
///
/// Returns the errors of [`apply_chart_text`], including ID exhaustion when a new note needs an ID above `last`.
pub fn apply_chart_text_after(chart: &Chart, text: &str, last: Option<ObjectId>) -> Result<TextEdit, FormatError> {
    let section = chart_extension(chart)
        .and_then(|data| data.get("difficulty"))
        .and_then(Value::as_u64)
        .map_or_else(|| "inote".to_owned(), |index| format!("inote_{index}"));
    let fallback_bpm = chart.timing.tempo.changes()[0].bpm;
    let start = TextPosition { line: 1, column: 1 };
    let parsed = parse::parse_chart(text, start, &section, &mut IdAllocator::new(), fallback_bpm);
    let tempo = if parsed.tempo.is_empty() {
        TempoMap::constant(fallback_bpm)
    } else {
        TempoMap::new(parsed.tempo)
    }
    .map_err(|error| FormatError::Unreadable {
        message: format!("invalid tempo in {section}: {error}"),
        location: Some(Location::Text {
            section: Some(section.clone()),
            position: start,
        }),
    })?;
    let mut notes: Vec<RingNote> = parsed.notes.into_iter().map(|(note, _)| note).collect();
    notes.sort_by_key(|note| note.beat);
    keep_ids(chart, &mut notes, last)?;

    let mut edited = chart.clone();
    edited.timing.tempo = tempo;
    edited.timing.meters = parsed.signatures.iter().map(|signature| signature.meter()).collect();
    edited.ring = Some(RingPlayfield {
        notes,
        speed_changes: parsed.speed_changes,
    });
    let version = chart
        .extensions
        .get(FORMAT_ID)
        .map_or(EXTENSION_VERSION, |extension| extension.version);
    let mut data = chart_extension(chart).cloned().unwrap_or_default();
    // The signatures are now the chart's meters, which writers read first.
    for key in ["end_beat", "comments", "signatures"] {
        data.remove(key);
    }
    if let Some(end) = parsed.end_beat {
        data.insert("end_beat".into(), Value::String(end.to_string()));
    }
    if !parsed.comments.is_empty() {
        let comments = parsed
            .comments
            .iter()
            .map(|comment| serde_json::json!({ "beat": comment.beat.to_string(), "text": comment.text }))
            .collect();
        data.insert("comments".into(), Value::Array(comments));
    }
    edited.extensions.0.remove(FORMAT_ID);
    edited.extensions.insert_object(FORMAT_ID, version, data);
    Ok(TextEdit {
        chart: edited,
        diagnostics: parsed.diagnostics,
    })
}

/// Gives each note in `notes` the ID of a note of `chart` at the same beat: the same note first, then a note of the
/// same kind, each old note at most once and in order. The rest get new IDs above every ID in the chart.
fn keep_ids(chart: &Chart, notes: &mut [RingNote], last: Option<ObjectId>) -> Result<(), FormatError> {
    let mut old: BTreeMap<Rational, Vec<Option<&RingNote>>> = BTreeMap::new();
    for note in chart.ring.iter().flat_map(|ring| &ring.notes) {
        old.entry(note.beat).or_default().push(Some(note));
    }
    let mut kept: Vec<Option<ObjectId>> = vec![None; notes.len()];
    let passes: [fn(&RingNote, &RingNote) -> bool; 2] = [same_note, same_kind];
    for matches in passes {
        for (note, kept) in notes.iter().zip(&mut kept).filter(|(_, kept)| kept.is_none()) {
            let Some(candidates) = old.get_mut(&note.beat) else {
                continue;
            };
            if let Some(slot) = candidates
                .iter_mut()
                .find(|candidate| (**candidate).is_some_and(|old| matches(old, note)))
            {
                *kept = slot.take().map(|old| old.id);
            }
        }
    }
    let mut ids = IdAllocator::after(chart.max_object_id().max(last));
    for (note, kept) in notes.iter_mut().zip(kept) {
        note.id = match kept {
            Some(id) => id,
            None => ids.allocate()?,
        };
    }
    Ok(())
}

/// Whether two notes are of the same kind, such as two holds.
fn same_kind(old: &RingNote, new: &RingNote) -> bool {
    discriminant(&old.kind) == discriminant(&new.kind)
}

/// Whether two notes are the same apart from their IDs.
fn same_note(old: &RingNote, new: &RingNote) -> bool {
    old.beat == new.beat && old.kind == new.kind && old.modifiers == new.modifiers && old.extensions == new.extensions
}

#[cfg(test)]
mod tests;
