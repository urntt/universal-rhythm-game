//! When each note starts and ends in song seconds, and which notes fall in a stretch of time.

use urg_core::TempoMap;
use urg_urc::ring::{RingNote, RingNoteKind};
use urg_urc::{Chart, ObjectId, PlayfieldKind};

use crate::Timeline;

/// Where a note is played.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Place {
    /// On the ring playfield.
    Ring,
    /// On the judgment line at this index of the line playfield.
    Line(usize),
}

/// The time a note takes, in song seconds.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct NoteSpan {
    /// The note's ID.
    pub id: ObjectId,
    /// Where the note is played.
    pub place: Place,
    /// When the note is hit: for a slide, its head.
    pub start: f64,
    /// When the note is over: the end of a hold or of a slide's last path. The same as `start` for a tap.
    pub end: f64,
    /// Whether the note is judged. Fake line notes are drawn but not judged.
    pub is_judged: bool,
}

impl NoteSpan {
    /// How much of the note is left at `seconds`: the whole length before it starts and 0 once it is over. A hold
    /// from 8 s to 12 s has 2 s left at 10 s.
    pub fn remaining(&self, seconds: f64) -> f64 {
        (self.end - seconds.max(self.start)).max(0.0)
    }

    /// How far through the note `seconds` is, from 0 at its start to 1 at its end. A note with no length is at 0
    /// before its time and 1 from then on.
    pub fn progress(&self, seconds: f64) -> f64 {
        if seconds >= self.end {
            1.0
        } else if seconds <= self.start {
            0.0
        } else {
            (seconds - self.start) / (self.end - self.start)
        }
    }
}

/// Every note of a chart with its time span, for finding the notes in view or under judgment at any moment.
///
/// The index has no idea of what was already drawn or judged, so asking about a time after a seek gives the same
/// answer as reaching it by playing. Text notes that the importer kept as source text have no time and are left out.
#[derive(Debug, Clone, PartialEq)]
pub struct NoteIndex {
    /// Sorted by start, then by end.
    spans: Vec<NoteSpan>,
    /// The latest end among `spans[..=i]`, so that a search back from a time can stop once no earlier note reaches it.
    reach: Vec<f64>,
}

impl NoteIndex {
    /// Indexes the notes of `chart`, on both playfields.
    pub fn new(chart: &Chart) -> Self {
        Self::build(chart, None)
    }

    /// Indexes just one field. A missing field returns `None`, while an empty field gives an empty index.
    pub fn for_playfield(chart: &Chart, field: PlayfieldKind) -> Option<Self> {
        chart.has_playfield(field).then(|| Self::build(chart, Some(field)))
    }

    fn build(chart: &Chart, field: Option<PlayfieldKind>) -> Self {
        Self::build_with_starts(chart, field, |_| None)
    }

    /// Index a playfield with earlier gesture starts for notes that represent a whole path.
    /// Only finite times no later than the original onset can extend the span. End times and
    /// judgment flags remain those of the playfield.
    pub fn for_gestures(chart: &Chart, field: PlayfieldKind, start: impl Fn(ObjectId) -> Option<f64>) -> Option<Self> {
        chart
            .has_playfield(field)
            .then(|| Self::build_with_starts(chart, Some(field), start))
    }

    fn build_with_starts(chart: &Chart, field: Option<PlayfieldKind>, start: impl Fn(ObjectId) -> Option<f64>) -> Self {
        let mut spans = Vec::new();
        visit_spans(chart, field, |mut span| {
            if let Some(time) = start(span.id).filter(|t| t.is_finite() && *t < span.start) {
                span.start = time;
            }
            spans.push(span);
        });
        spans.sort_by(|a, b| a.start.total_cmp(&b.start).then(a.end.total_cmp(&b.end)));
        let mut reach = Vec::with_capacity(spans.len());
        let mut latest = f64::NEG_INFINITY;
        for span in &spans {
            latest = latest.max(span.end);
            reach.push(latest);
        }
        Self { spans, reach }
    }

    /// Every note, sorted by start.
    pub fn spans(&self) -> &[NoteSpan] {
        &self.spans
    }

    /// When the last note is over, or `None` for a chart with no notes.
    pub fn end(&self) -> Option<f64> {
        self.reach.last().copied()
    }

    /// The notes that take any time from `from` to `to`, both included, sorted by start. A hold that started before
    /// `from` and is still going is included.
    pub fn overlapping(&self, from: f64, to: f64) -> Vec<&NoteSpan> {
        let last = self.spans.partition_point(|span| span.start <= to);
        let mut found: Vec<&NoteSpan> = Vec::new();
        for index in (0..last).rev() {
            if self.reach[index] < from {
                break;
            }
            let span = &self.spans[index];
            if span.end >= from {
                found.push(span);
            }
        }
        found.reverse();
        found
    }

    /// How many judged notes start in each stretch of `bucket` seconds from 0 to the end of the last note, for a
    /// density curve under the progress bar. Notes before 0 count in the first stretch. A `bucket` that is not a
    /// positive number gives an empty list.
    pub fn density(&self, bucket: f64) -> Vec<u32> {
        let Some(end) = self.end() else {
            return Vec::new();
        };
        if !bucket.is_finite() || bucket <= 0.0 {
            return Vec::new();
        }
        let count = bucket_index(end.max(0.0) / bucket) + 1;
        let mut counts = vec![0u32; count];
        for span in self.spans.iter().filter(|span| span.is_judged) {
            let index = bucket_index(span.start.max(0.0) / bucket).min(count - 1);
            counts[index] = counts[index].saturating_add(1);
        }
        counts
    }
}

/// Visits each timed note once, returning the count of unparsed text notes without a time.
pub(super) fn visit_spans(chart: &Chart, field: Option<PlayfieldKind>, mut emit: impl FnMut(NoteSpan)) -> usize {
    let timeline = Timeline::from_timing(&chart.timing);
    let tempo = &chart.timing.tempo;
    let mut raw = 0;
    if field != Some(PlayfieldKind::Lines)
        && let Some(ring) = &chart.ring
    {
        for note in &ring.notes {
            if let Some((start, end)) = ring_times(note, &timeline, tempo) {
                emit(NoteSpan {
                    id: note.id,
                    place: Place::Ring,
                    start,
                    end,
                    is_judged: true,
                });
            } else {
                raw += 1;
            }
        }
    }
    if field != Some(PlayfieldKind::Ring)
        && let Some(lines) = &chart.lines
    {
        for (index, line) in lines.lines.iter().enumerate() {
            for note in &line.notes {
                let start = timeline.seconds_at(note.beat);
                emit(NoteSpan {
                    id: note.id,
                    place: Place::Line(index),
                    start,
                    end: timeline.seconds_at(note.end_beat).max(start),
                    is_judged: !note.is_fake,
                });
            }
        }
    }
    raw
}

/// The start and end of a ring note, or `None` for text the importer kept as source.
fn ring_times(note: &RingNote, timeline: &Timeline, tempo: &TempoMap) -> Option<(f64, f64)> {
    let start = timeline.seconds_at(note.beat);
    let end = match &note.kind {
        RingNoteKind::Raw { .. } => return None,
        RingNoteKind::Tap { .. } | RingNoteKind::Touch { .. } => start,
        RingNoteKind::Hold { duration, .. } | RingNoteKind::TouchHold { duration, .. } => duration
            .end_beat(note.beat, tempo)
            .map_or(start, |end| timeline.seconds_at(end)),
        RingNoteKind::Slide { tracks, .. } => tracks
            .iter()
            .map(|track| timeline.slide_times(note.beat, track).1)
            .fold(start, f64::max),
    };
    Some((start, end.max(start)))
}

/// The whole number of buckets below a non-negative float, saturating far out.
fn bucket_index(value: f64) -> usize {
    const MOST: usize = 1 << 24;
    if value.is_nan() || value <= 0.0 {
        0
    } else if value >= MOST as f64 {
        MOST
    } else {
        value.floor() as usize
    }
}
