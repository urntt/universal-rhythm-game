//! Timing shared between the difficulties of a song (D235).
//!
//! VISION's cross-difficulty rules have every difficulty share the timing (the offset, the tempo map and the time
//! signatures) unless the author overrides some of it for one difficulty. URC keeps a copy of the timing in each
//! chart, so sharing is worked out per property: a chart shares a property with another when the two values are the
//! same. A chart with its own offset still shares the tempo map with the others, and a change to the tempo reaches
//! it while its offset stays its own.
//!
//! [`follow`] gives a chart's timing after a shared change, and [`sharing`] lists the charts a change would reach.
//! [`shifting`] lists the charts a shared insert or delete of beats reaches.
//!
//! Judgment lines are shared the same way (D270): a line in another chart shares this line's look and animations
//! when everything but the ID, the notes and the parent's ID is the same and the parents are shared too.
//! [`line_sharing`] lists them, and [`Edit::UpdateSharedLine`](crate::Edit::UpdateSharedLine) changes all of them in
//! one step while each keeps its own notes.
//! [`Edit::SetTiming`](crate::Edit::SetTiming) and [`Edit::Retime`](crate::Edit::Retime) with `shared` set apply the
//! change to all of them in one step.
//!
//! ```
//! use urg_core::{Rational, TempoMap};
//! use urg_editor::shared::follow;
//! use urg_urc::Timing;
//!
//! let tempo = |bpm: i64| TempoMap::constant(Rational::from(bpm)).unwrap();
//! let master = Timing { offset: Rational::ZERO, tempo: tempo(120), meters: vec![] };
//! // Expert overrides the offset only.
//! let expert = Timing { offset: Rational::new(1, 10).unwrap(), ..master.clone() };
//! let faster = Timing { tempo: tempo(150), ..master.clone() };
//! let followed = follow(&master, &faster, &expert);
//! assert_eq!(followed.offset, Rational::new(1, 10).unwrap());
//! assert_eq!(followed.tempo, tempo(150));
//! ```

use urg_urc::line::JudgeLine;
use urg_urc::{Chart, Document, ObjectId, Timing};

/// The timing `other` has after a chart whose timing was `old` changes to `new`: each property `other` shared with
/// `old` takes the new value, and each one it overrode stays as it was.
pub fn follow(old: &Timing, new: &Timing, other: &Timing) -> Timing {
    Timing {
        offset: if other.offset == old.offset {
            new.offset
        } else {
            other.offset
        },
        tempo: if other.tempo == old.tempo {
            new.tempo.clone()
        } else {
            other.tempo.clone()
        },
        meters: if other.meters == old.meters {
            new.meters.clone()
        } else {
            other.meters.clone()
        },
    }
}

/// The IDs of the other charts that share at least one timing property with `chart`, in document order. A chart
/// that is not in the document shares with none.
pub fn sharing(document: &Document, chart: &str) -> Vec<String> {
    let Some(timing) = document.chart(chart).map(|chart| &chart.timing) else {
        return Vec::new();
    };
    document
        .charts
        .iter()
        .filter(|other| other.id != chart)
        .filter(|other| {
            other.timing.offset == timing.offset
                || other.timing.tempo == timing.tempo
                || other.timing.meters == timing.meters
        })
        .map(|other| other.id.clone())
        .collect()
}

/// The IDs of the other charts that a shared [`Edit::ShiftBeats`](crate::Edit::ShiftBeats) reaches, in document
/// order: those with the same tempo map as `chart` (D242). Only there does a beat fall at the same time in every
/// chart, so inserting or deleting a bar keeps them in step; a chart with its own offset still counts, because
/// the shift moves beats and leaves the offset alone. A chart that is not in the document reaches none.
pub fn shifting(document: &Document, chart: &str) -> Vec<String> {
    let Some(tempo) = document.chart(chart).map(|chart| &chart.timing.tempo) else {
        return Vec::new();
    };
    document
        .charts
        .iter()
        .filter(|other| other.id != chart && other.timing.tempo == *tempo)
        .map(|other| other.id.clone())
        .collect()
}

/// How many parents up [`line_sharing`] compares before it gives up, so a parent cycle ends.
const PARENT_DEPTH: usize = 64;

/// The lines of the other charts that share the look and animations of line `id` in `chart`, as chart and line
/// IDs in document order (D270).
///
/// Two lines share when they are the same apart from their IDs, their notes and the IDs of their parents, and their
/// parents share too (or neither has one). Copying a line to another difficulty leaves it sharing with the original
/// until one of them is changed on its own. When a chart has several lines alike, as with lines that have no
/// animation yet, they pair by their order among the alike lines, and only when both charts have as many of them;
/// otherwise none of them pairs, so a change never lands on a line picked by chance. A chart or line that is not in
/// the document shares with none.
pub fn line_sharing(document: &Document, chart: &str, id: ObjectId) -> Vec<(String, ObjectId)> {
    let Some(source) = document.chart(chart) else {
        return Vec::new();
    };
    let Some(line) = find(source, id) else {
        return Vec::new();
    };
    let alike = |other: &Chart| -> Vec<ObjectId> {
        lines(other)
            .iter()
            .filter(|candidate| shares(source, line, other, candidate, PARENT_DEPTH))
            .map(|candidate| candidate.id)
            .collect()
    };
    let own = alike(source);
    let Some(rank) = own.iter().position(|&other| other == id) else {
        return Vec::new();
    };
    document
        .charts
        .iter()
        .filter(|other| other.id != chart)
        .filter_map(|other| {
            let theirs = alike(other);
            (theirs.len() == own.len()).then(|| (other.id.clone(), theirs[rank]))
        })
        .collect()
}

fn lines(chart: &Chart) -> &[JudgeLine] {
    chart.lines.as_ref().map_or(&[], |playfield| &playfield.lines)
}

fn find(chart: &Chart, id: ObjectId) -> Option<&JudgeLine> {
    lines(chart).iter().find(|line| line.id == id)
}

/// Whether `a` in `a_chart` and `b` in `b_chart` look and move alike, parents included.
fn shares(a_chart: &Chart, a: &JudgeLine, b_chart: &Chart, b: &JudgeLine, depth: usize) -> bool {
    let same_parents = match (a.parent, b.parent) {
        (None, None) => true,
        (Some(a_parent), Some(b_parent)) => {
            depth > 0
                && match (find(a_chart, a_parent), find(b_chart, b_parent)) {
                    (Some(a_parent), Some(b_parent)) => shares(a_chart, a_parent, b_chart, b_parent, depth - 1),
                    _ => false,
                }
        }
        _ => false,
    };
    same_parents && same_look(a, b)
}

/// Whether two lines are the same apart from their IDs, notes and parents.
fn same_look(a: &JudgeLine, b: &JudgeLine) -> bool {
    let JudgeLine {
        id: _,
        name,
        texture,
        parent: _,
        rotate_with_parent,
        offset_axes,
        attach_ui,
        z_order,
        is_cover,
        bpm_factor,
        layers,
        judge_layers,
        extended,
        controls,
        notes: _,
        extensions,
    } = a;
    *name == b.name
        && *texture == b.texture
        && *rotate_with_parent == b.rotate_with_parent
        && *offset_axes == b.offset_axes
        && *attach_ui == b.attach_ui
        && *z_order == b.z_order
        && *is_cover == b.is_cover
        && bpm_factor.to_bits() == b.bpm_factor.to_bits()
        && *layers == b.layers
        && *judge_layers == b.judge_layers
        && *extended == b.extended
        && *controls == b.controls
        && *extensions == b.extensions
}

#[cfg(test)]
mod tests;
