//! Showing the notes of other difficulties over the one being edited (D176), as VISION's reference overlay
//! describes it, to compare rhythms and patterns.
//!
//! [`overlay`] lists the notes of the other charts that fall in a stretch of the chart being edited, with each
//! note's beat in that chart. Difficulties usually share the timing, and then the beats are the same; a chart that
//! overrides the BPM, the offset or the music is matched by the time in the audio, so a note shows where it is heard.
//! Each [`Layer`] says whether its chart plays the same music as the chart being edited; when it does not, the times
//! do not line up with anything heard, and the editor can show the layer dimmed or leave it out.
//!
//! The overlay only reads: the notes keep their own chart and ID, and the editor draws them from those, for example
//! with [`Project::ring_note`](crate::Project::ring_note).
//!
//! ```
//! use urg_core::{Rational, TempoMap};
//! use urg_editor::overlay::overlay;
//! use urg_urc::ring::{Key, NoteModifiers, RingNote, RingNoteKind, RingPlayfield};
//! use urg_urc::{Chart, Document, ObjectId};
//!
//! let tap = |beat| RingNote {
//!     id: ObjectId(1),
//!     beat: Rational::from(beat),
//!     kind: RingNoteKind::Tap { key: Key::new(1).unwrap(), style: Default::default() },
//!     modifiers: NoteModifiers::default(),
//!     extensions: Default::default(),
//! };
//! let mut document = Document::new();
//! document.charts.push(Chart::new("master", Rational::from(120)));
//! // Expert was written at 60 BPM, so its beat 2 is heard at beat 4 of Master.
//! let mut expert = Chart::new("expert", Rational::from(60));
//! expert.ring = Some(RingPlayfield { notes: vec![tap(2)], ..Default::default() });
//! document.charts.push(expert);
//!
//! let layers = overlay(&document, "master", &["expert"], Rational::ZERO, Rational::from(8))?;
//! assert_eq!(layers[0].notes[0].beat, Rational::from(4));
//! # Ok::<(), urg_editor::overlay::OverlayError>(())
//! ```

use serde::{Deserialize, Serialize};
use thiserror::Error;
use urg_core::{Rational, TempoError};
use urg_urc::{Chart, Document, ObjectId, Timing};

/// A note of another chart, placed in the chart being edited.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ghost {
    /// The note's ID in its own chart.
    pub id: ObjectId,
    /// The judgment line it is on in its own chart, or `None` for a ring note.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub line: Option<ObjectId>,
    /// Where it falls in the chart being edited.
    pub beat: Rational,
}

/// The notes of one other chart.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Layer {
    /// The chart's ID.
    pub chart: String,
    /// Whether it plays the same music as the chart being edited.
    pub same_music: bool,
    /// Its notes in the stretch, in beat order.
    pub notes: Vec<Ghost>,
}

/// Why the overlay could not be made.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum OverlayError {
    /// No chart has this ID.
    #[error("no chart has the ID `{0}`")]
    UnknownChart(String),
    /// A time does not fit.
    #[error("a time is out of range: {0}")]
    Time(#[from] TempoError),
}

/// The notes of the charts `others` that fall from beat `from` up to beat `to` of the chart `chart`, as the module
/// describes. Notes that land before beat 0 or out of range of the chart being edited are left out.
///
/// # Errors
///
/// [`OverlayError::UnknownChart`] for a chart the document does not have, and [`OverlayError::Time`] when the
/// stretch itself does not fit in seconds.
pub fn overlay(
    document: &Document,
    chart: &str,
    others: &[&str],
    from: Rational,
    to: Rational,
) -> Result<Vec<Layer>, OverlayError> {
    let find = |id: &str| {
        document
            .chart(id)
            .ok_or_else(|| OverlayError::UnknownChart(id.to_owned()))
    };
    let current = find(chart)?;
    let start = current.timing.audio_seconds_at(from)?;
    let end = current.timing.audio_seconds_at(to)?;
    let mut layers = Vec::new();
    for &id in others {
        let other = find(id)?;
        let same_timing = other.timing == current.timing;
        let place = |beat: Rational| -> Option<Rational> {
            if same_timing {
                return (from <= beat && beat < to).then_some(beat);
            }
            let heard = other.timing.audio_seconds_at(beat).ok()?;
            if heard < start || heard >= end {
                return None;
            }
            beat_at(&current.timing, heard)
                .ok()
                .filter(|beat| *beat >= Rational::ZERO)
        };
        let mut notes: Vec<Ghost> = ring_beats(other)
            .chain(line_beats(other))
            .filter_map(|(id, line, beat)| place(beat).map(|beat| Ghost { id, line, beat }))
            .collect();
        notes.sort_by_key(|ghost| ghost.beat);
        layers.push(Layer {
            chart: id.to_owned(),
            same_music: other.music == current.music,
            notes,
        });
    }
    Ok(layers)
}

fn beat_at(timing: &Timing, seconds: Rational) -> Result<Rational, TempoError> {
    timing.tempo.beat_at(seconds.checked_sub(timing.offset)?)
}

fn ring_beats(chart: &Chart) -> impl Iterator<Item = (ObjectId, Option<ObjectId>, Rational)> + '_ {
    chart
        .ring
        .iter()
        .flat_map(|ring| &ring.notes)
        .map(|note| (note.id, None, note.beat))
}

fn line_beats(chart: &Chart) -> impl Iterator<Item = (ObjectId, Option<ObjectId>, Rational)> + '_ {
    chart
        .lines
        .iter()
        .flat_map(|playfield| &playfield.lines)
        .flat_map(|line| line.notes.iter().map(move |note| (note.id, Some(line.id), note.beat)))
}

#[cfg(test)]
mod tests {
    use urg_core::{TempoChange, TempoMap};
    use urg_urc::ring::{Key, NoteModifiers, RingNote, RingNoteKind, RingPlayfield};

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

    fn chart(id: &str, notes: Vec<RingNote>) -> Chart {
        let mut chart = Chart::new(id, Rational::from(120));
        chart.ring = Some(RingPlayfield {
            notes,
            ..Default::default()
        });
        chart
    }

    fn document() -> Document {
        let mut document = Document::new();
        document.charts.push(chart("master", vec![tap(1, 0)]));
        document
            .charts
            .push(chart("expert", vec![tap(1, 1), tap(2, 3), tap(3, 9)]));
        let mut basic = chart("basic", vec![tap(1, 0), tap(2, 2)]);
        // Basic starts half a second, a beat at 120 BPM, later in the audio.
        basic.timing.offset = Rational::new(1, 2).unwrap();
        basic.music = Some("other".to_owned());
        document.charts.push(basic);
        document
    }

    #[test]
    fn shared_timing_keeps_the_beats() {
        let layers = overlay(&document(), "master", &["expert"], Rational::from(1), Rational::from(9)).unwrap();
        let beats: Vec<_> = layers[0].notes.iter().map(|ghost| ghost.beat).collect();
        assert_eq!(beats, [Rational::from(1), Rational::from(3)]);
        assert!(layers[0].same_music);
    }

    #[test]
    fn other_timings_go_by_the_audio() {
        let layers = overlay(
            &document(),
            "master",
            &["basic", "expert"],
            Rational::ZERO,
            Rational::from(4),
        )
        .unwrap();
        let basic: Vec<_> = layers[0].notes.iter().map(|ghost| ghost.beat).collect();
        assert_eq!(basic, [Rational::from(1), Rational::from(3)]);
        assert!(!layers[0].same_music);
        assert_eq!(layers[1].chart, "expert");
    }

    #[test]
    fn tempo_changes_and_line_notes() {
        let mut document = document();
        let changes = vec![
            TempoChange {
                beat: Rational::ZERO,
                bpm: Rational::from(120),
            },
            TempoChange {
                beat: Rational::from(2),
                bpm: Rational::from(60),
            },
        ];
        document.charts[0].timing.tempo = TempoMap::new(changes).unwrap();
        // Expert's beat 3 is heard 1.5 s in, which is Master's beat 2.5 after the tempo halves at beat 2.
        let layers = overlay(&document, "master", &["expert"], Rational::from(2), Rational::from(4)).unwrap();
        assert_eq!(layers[0].notes[0].beat, Rational::new(5, 2).unwrap());
        assert_eq!(layers[0].notes[0].line, None);
        assert_eq!(
            overlay(&document, "master", &["none"], Rational::ZERO, Rational::ONE),
            Err(OverlayError::UnknownChart("none".to_owned()))
        );
    }
}
