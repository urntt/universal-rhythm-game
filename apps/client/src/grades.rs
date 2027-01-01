//! Grade feedback in the auto-play preview. Display events never feed the score or sound schedule.

use std::collections::{HashMap, HashSet};

use urg_gameplay::demo::{Demo, Target};
use urg_gameplay::ring::{Grade, Kind, Part};
use urg_urc::geometry::{Point, key_position, touch_position};
use urg_urc::ring::{Key, RingNoteKind, TouchArea};
use urg_urc::{Chart, ObjectId};

/// Independent positions whose labels can overlap in time.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Landing {
    /// A key, including the endpoint of a slide track.
    Key(Key),
    /// A Touch or Touch Hold zone.
    Touch(TouchArea),
}

impl Landing {
    /// The impact point in normalized ring coordinates.
    pub fn point(self) -> Point {
        match self {
            Self::Key(key) => key_position(key),
            Self::Touch(area) => touch_position(area),
        }
    }
}

/// A separately filterable type of grade text. Break takes precedence over the gesture.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Family {
    /// A Tap, a Hold or the head of a Slide.
    Key,
    /// A Touch or Touch Hold.
    Touch,
    /// A completed path, independent of its head.
    Slide,
    /// A Break, including Break heads and paths.
    Break,
}

/// One possible display event for a real (non-fake) part of an automatic ring demonstration.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Mark {
    /// Original ring note ID. Several tracks may belong to this note.
    pub id: ObjectId,
    /// The key or Touch area to update.
    pub landing: Landing,
    /// The grade filter applicable to this event.
    pub family: Family,
    /// When the animation should restart, in song seconds.
    pub at: f64,
    /// A Hold press can have its own text but never earns an extra judgment.
    pub is_press: bool,
    /// Which part of the note triggered this event.
    pub part: Part,
}

impl Mark {
    /// Automatic play always earns Critical Perfect. Its shorter presentation and a Break's
    /// earned points are display choices, and never change the result stored in the demo.
    pub fn text(self, critical: bool, break_score: bool) -> String {
        if self.family == Family::Break && break_score && !self.is_press {
            Kind::Break.judgment_points(Grade::CriticalPerfect).to_string()
        } else if critical {
            "CRITICAL PERFECT".to_owned()
        } else {
            "PERFECT".to_owned()
        }
    }
}

/// Chronological display events for a prepared ring layout. Empty for a falling preview.
#[derive(Debug, Default)]
pub struct RingMarks(Vec<Mark>);

impl RingMarks {
    pub(crate) fn prepare(chart: &Chart, demo: &Demo) -> Self {
        let Some(ring) = &chart.ring else {
            return Self::default();
        };
        let notes: HashMap<_, _> = ring.notes.iter().map(|note| (note.id, &note.kind)).collect();
        let mut marks = Vec::with_capacity(demo.hits().len());
        for hit in demo.hits() {
            let Target::Ring { part, kind } = hit.target else {
                continue;
            };
            let Some(note) = notes.get(&hit.id) else { continue };
            let landing = match (note, part) {
                (RingNoteKind::Tap { key, .. } | RingNoteKind::Hold { key, .. }, Part::Note)
                | (RingNoteKind::Slide { key, .. }, Part::Head) => Landing::Key(*key),
                (RingNoteKind::Touch { area, .. } | RingNoteKind::TouchHold { area, .. }, Part::Note) => {
                    Landing::Touch(*area)
                }
                (RingNoteKind::Slide { key, tracks, .. }, Part::Path(index)) => {
                    let end = tracks.get(index).and_then(|track| track.segments.last());
                    Landing::Key(end.map_or(*key, |segment| segment.end))
                }
                _ => continue,
            };
            let family = match (kind, part, landing) {
                (Kind::Break, _, _) => Family::Break,
                (_, Part::Path(_), _) => Family::Slide,
                (_, _, Landing::Touch(_)) => Family::Touch,
                _ => Family::Key,
            };
            let end = Mark {
                id: hit.id,
                landing,
                family,
                at: hit.at,
                is_press: false,
                part,
            };
            if part == Part::Note && hit.start < hit.at {
                marks.push(Mark {
                    at: hit.start,
                    is_press: true,
                    ..end
                });
            }
            marks.push(end);
        }
        // A simultaneous release and new press share a position. Keep the settlement on top.
        marks.sort_by(|a, b| a.at.total_cmp(&b.at).then(b.is_press.cmp(&a.is_press)));
        Self(marks)
    }

    /// Return all events, including Hold presses, in `(after, through]` in stable demo order.
    pub fn between(&self, after: f64, through: f64) -> &[Mark] {
        if !through.is_finite() || after.is_nan() || after >= through {
            return &[];
        }
        let rest = &self.0[self.0.partition_point(|mark| mark.at <= after)..];
        &rest[..rest.partition_point(|mark| mark.at <= through)]
    }

    /// Select the most recent eligible label at each landing, from oldest to newest. Filtering
    /// precedes replacement so an undisplayed press never erases the previous judgment.
    pub fn latest(&self, after: f64, through: f64, show: impl Fn(&Mark) -> bool) -> Vec<Mark> {
        let mut used = HashSet::new();
        let mut visible: Vec<_> = self
            .between(after, through)
            .iter()
            .rev()
            .filter(|mark| show(mark) && used.insert(mark.landing))
            .copied()
            .collect();
        visible.reverse();
        visible
    }
}
