//! Map the actual preview layout to independently replaceable play-skin assets.

use std::collections::{BTreeMap, HashMap};

use urg_resources::conversion::Part;
use urg_resources::mix::{Scope, Slot, Variant};
use urg_urc::line::LineNoteKind;
use urg_urc::ring::{NoteModifiers, RingNoteKind, SlideHead, TapStyle};
use urg_urc::{Chart, ObjectId};

use crate::{Scene, TouchPiece, View};

mod atlas;
mod library;
pub use atlas::{AtlasError, Impact, Skin, Sprite, Stretch};
pub use library::{Assignment, Book, Catalog, Context, Edit, EditError, ImportError, Installed, Profile, Selection};

/// Occurrences in the current layout, counted once per visible note head or track.
pub type Counts = BTreeMap<Slot, usize>;

impl View {
    /// The exact variant counts for conflict prompts, including assets masked by the current priority.
    pub fn skin_counts(&self) -> &Counts {
        &self.skin_counts
    }

    /// Count the occurrences targeted by an edit without mutating or playing the chart.
    pub fn skin_uses(&self, scope: Scope) -> usize {
        self.skin_counts
            .iter()
            .filter(|(slot, _)| scope.includes(**slot))
            .map(|(_, count)| count)
            .sum()
    }
}

pub(crate) fn line_slot(kind: LineNoteKind, each: bool) -> Slot {
    let part = match kind {
        LineNoteKind::Tap => Part::Tap,
        LineNoteKind::Hold => Part::Hold,
        LineNoteKind::Drag => Part::Drag,
        LineNoteKind::Flick => Part::Flick,
    };
    Slot::note(part, each)
}

pub(crate) fn ring_slot(part: Part, modifiers: NoteModifiers, each: bool) -> Slot {
    let variant = match (modifiers.is_break, modifiers.is_ex) {
        (true, true) => Variant::BreakEx,
        (true, false) => Variant::Break,
        (false, true) => Variant::Ex,
        (false, false) => return Slot::note(part, each),
    };
    Slot { part, variant }
}

pub(crate) fn counts(
    chart: &Chart,
    scene: &Scene,
    mapped: Option<&HashMap<ObjectId, bool>>,
    touches: &HashMap<ObjectId, TouchPiece>,
) -> Counts {
    let mut counts = Counts::new();
    let mut add = |slot| *counts.entry(slot).or_default() += 1;
    match scene {
        Scene::Lines(scene) => {
            for (note, each) in scene.note_appearances() {
                let each = mapped.map_or(each, |flags| flags.get(&note.id).copied().unwrap_or(false));
                if let Some(piece) = touches.get(&note.id) {
                    // Four converging pieces are one Touch in the player's count.
                    if piece.is_judged {
                        add(Slot::note(Part::Touch, each));
                    }
                } else {
                    add(line_slot(note.kind, each));
                }
            }
        }
        Scene::Ring { scene, .. } => {
            let eaches = scene.eaches();
            for (modifiers, each) in scene.path_appearances() {
                add(ring_slot(Part::SlidePath, modifiers, each));
            }
            for note in chart.ring.iter().flat_map(|ring| &ring.notes) {
                let each = eaches.contains(&note.id);
                let part = match &note.kind {
                    RingNoteKind::Tap {
                        style: TapStyle::Ring, ..
                    } => Part::Tap,
                    RingNoteKind::Tap { .. } => Part::Slide,
                    RingNoteKind::Hold { .. } => Part::Hold,
                    RingNoteKind::Touch { .. } | RingNoteKind::TouchHold { .. } => Part::Touch,
                    RingNoteKind::Slide { head, .. } => match head {
                        SlideHead::Tap => Part::Tap,
                        SlideHead::Star => Part::Slide,
                        SlideHead::Hidden { .. } => continue,
                    },
                    RingNoteKind::Raw { .. } => continue,
                };
                add(ring_slot(part, note.modifiers, each));
            }
        }
    }
    counts
}
