//! The notes of a chart grouped by kind, for VISION's detail page: tapping the count of one kind of note highlights
//! those notes in the preview.
//!
//! A note is in the group of its kind and in the group of each of its flags, so a break tap is listed under both
//! [`Kind::Tap`] and [`Kind::Break`]. Fake judgment line notes are listed only under [`Kind::Fake`], since they are
//! not played, and notes the importer kept as source text are left out.
//!
//! ```
//! use urg_analyzer::groups::{Kind, groups};
//! use urg_urc::ChartFormat;
//!
//! let document = urg_format_simai::Simai.import(b"&inote_5=(120){4}1b,2,3h[4:1],\n").unwrap().document;
//! let found = groups(&document.charts[0]);
//! let kinds: Vec<(Kind, usize)> = found.iter().map(|group| (group.kind, group.notes.len())).collect();
//! assert_eq!(kinds, [(Kind::Tap, 2), (Kind::Hold, 1), (Kind::Break, 1)]);
//! ```

use serde::Serialize;
use urg_core::Rational;
use urg_urc::Chart;
use urg_urc::id::ObjectId;
use urg_urc::line::LineNoteKind;
use urg_urc::ring::RingNoteKind;

/// A kind of note, or a flag a note can carry. Groups come in this order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    /// A tap on a key or a judgment line.
    Tap,
    /// A hold on a key or a judgment line.
    Hold,
    /// A slide: a head with paths to follow.
    Slide,
    /// A tap in a touch area.
    Touch,
    /// A hold in a touch area.
    TouchHold,
    /// A judgment line flick.
    Flick,
    /// A judgment line drag.
    Drag,
    /// A break note, whatever its kind.
    Break,
    /// An EX note, whatever its kind.
    Ex,
    /// A mine, whatever its kind.
    Mine,
    /// A fake judgment line note, drawn but not played.
    Fake,
}

/// The notes of one kind.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Group {
    /// The kind.
    pub kind: Kind,
    /// The IDs of the notes, by beat and then in chart order.
    pub notes: Vec<ObjectId>,
}

/// The notes of `chart` grouped by kind, leaving out kinds with no notes.
pub fn groups(chart: &Chart) -> Vec<Group> {
    let mut found: Vec<(Kind, Rational, usize, ObjectId)> = Vec::new();
    let mut order = 0;
    let mut add = |kind, beat, id: ObjectId| {
        found.push((kind, beat, order, id));
        order += 1;
    };
    if let Some(ring) = &chart.ring {
        for note in &ring.notes {
            let kind = match note.kind {
                RingNoteKind::Tap { .. } => Kind::Tap,
                RingNoteKind::Hold { .. } => Kind::Hold,
                RingNoteKind::Touch { .. } => Kind::Touch,
                RingNoteKind::TouchHold { .. } => Kind::TouchHold,
                RingNoteKind::Slide { .. } => Kind::Slide,
                RingNoteKind::Raw { .. } => continue,
            };
            add(kind, note.beat, note.id);
            let flags = [
                (note.modifiers.is_break, Kind::Break),
                (note.modifiers.is_ex, Kind::Ex),
                (note.modifiers.is_mine, Kind::Mine),
            ];
            for (_, flag) in flags.into_iter().filter(|(on, _)| *on) {
                add(flag, note.beat, note.id);
            }
        }
    }
    if let Some(lines) = &chart.lines {
        for note in lines.lines.iter().flat_map(|line| &line.notes) {
            let kind = match (note.is_fake, note.kind) {
                (true, _) => Kind::Fake,
                (false, LineNoteKind::Tap) => Kind::Tap,
                (false, LineNoteKind::Hold) => Kind::Hold,
                (false, LineNoteKind::Flick) => Kind::Flick,
                (false, LineNoteKind::Drag) => Kind::Drag,
            };
            add(kind, note.beat, note.id);
        }
    }
    found.sort_unstable_by_key(|&(kind, beat, order, _)| (kind, beat, order));
    let mut groups: Vec<Group> = Vec::new();
    for (kind, _, _, id) in found {
        match groups.last_mut() {
            Some(group) if group.kind == kind => group.notes.push(id),
            _ => groups.push(Group { kind, notes: vec![id] }),
        }
    }
    groups
}

#[cfg(test)]
mod tests {
    use urg_urc::ChartFormat;

    use super::*;

    fn simai(text: &str) -> Chart {
        urg_format_simai::Simai
            .import(text.as_bytes())
            .unwrap()
            .document
            .charts
            .remove(0)
    }

    fn kinds(chart: &Chart) -> Vec<(Kind, usize)> {
        groups(chart)
            .iter()
            .map(|group| (group.kind, group.notes.len()))
            .collect()
    }

    #[test]
    fn notes_are_listed_by_beat_within_a_group() {
        let chart = simai("&inote_5=(120){4}2,1,E\n");
        let taps = &groups(&chart)[0];
        let first = chart
            .ring
            .as_ref()
            .unwrap()
            .notes
            .iter()
            .min_by_key(|note| note.beat)
            .unwrap();
        assert_eq!(taps.notes[0], first.id);
        assert_eq!(taps.notes.len(), 2);
    }

    #[test]
    fn ring_kinds_and_flags() {
        let chart = simai("&inote_5=(120){4}1-5[4:1],C,B1h[4:1],2x,3bx,E\n");
        assert_eq!(
            kinds(&chart),
            [
                (Kind::Tap, 2),
                (Kind::Slide, 1),
                (Kind::Touch, 1),
                (Kind::TouchHold, 1),
                (Kind::Break, 1),
                (Kind::Ex, 2)
            ]
        );
    }

    #[test]
    fn fake_line_notes_are_only_fake() {
        let bytes = std::fs::read(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../tests/samples/rpe/features/chart.json"
        ));
        let chart = urg_format_rpe::Rpe
            .import(&bytes.unwrap())
            .unwrap()
            .document
            .charts
            .remove(0);
        let found = kinds(&chart);
        assert!(found.contains(&(Kind::Fake, 1)));
        let notes: usize = found.iter().map(|(_, count)| count).sum();
        let all: usize = chart
            .lines
            .as_ref()
            .unwrap()
            .lines
            .iter()
            .map(|line| line.notes.len())
            .sum();
        assert_eq!(notes, all);
    }

    #[test]
    fn a_chart_with_no_notes_has_no_groups() {
        assert!(groups(&simai("&inote_5=(120){4}E\n")).is_empty());
    }
}
