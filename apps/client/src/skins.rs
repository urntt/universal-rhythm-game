//! Map the actual preview layout to independently replaceable play-skin assets.

use std::collections::HashMap;

use urg_resources::conversion::Part;
use urg_resources::mix::{Scope, Slot, Variant};
use urg_urc::line::LineNoteKind;
use urg_urc::ring::{NoteModifiers, RingNoteKind, SlideHead, TapStyle};
use urg_urc::{Chart, ObjectId};

use crate::{Scene, TouchPiece, View};

mod atlas;
mod library;
mod lines;
mod sounds;
/// Longest accepted hit animation before applying the player's duration multiplier.
pub(crate) const MAX_IMPACT_SECONDS: f64 = 10.0;

pub use atlas::{AtlasError, Impact, Skin, Sprite, Stretch};
pub use library::{Assignment, Book, Catalog, Context, Edit, EditError, ImportError, Installed, Profile, Selection};
pub use lines::{LineSource, LineTextures, LineUsage};
pub use sounds::{HitSample, HitSounds, SKIN_SOUNDS};

pub use urg_resources::mix::Counts;

impl View {
    // Count sound slots before host decoding and same-onset voice merging. A temporarily masked
    // choice still belongs to the preset and must be included in a replacement prompt.
    pub(crate) fn count_sound_slots(&mut self) {
        let mut totals = SKIN_SOUNDS.map(|(role, part)| (role, part, 0));
        for cue in self.unsorted_cues() {
            if let Some((_, _, count)) = totals.iter_mut().find(|(role, _, _)| *role == cue.sound) {
                *count += 1;
            }
        }
        for (_, part, count) in totals {
            if count != 0 {
                self.skin_counts.record(&[Slot::normal(part)], count);
            }
        }
    }

    /// The exact variant counts for conflict prompts, including assets masked by the current priority.
    pub fn skin_counts(&self) -> &Counts {
        &self.skin_counts
    }

    /// Count the occurrences targeted by an edit without mutating or playing the chart.
    pub fn skin_uses(&self, scope: Scope) -> usize {
        self.skin_counts.uses(scope)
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

pub(crate) struct RingArt {
    pub base: Slot,
    pub ex: Option<Slot>,
}

impl RingArt {
    pub fn new(part: Part, modifiers: NoteModifiers, each: bool, double: bool) -> Self {
        use Variant::*;
        let variant = match (double, modifiers.is_mine, modifiers.is_break, each) {
            (true, true, true, _) => DoubleBreakMine,
            (true, true, false, _) => DoubleMine,
            (true, false, true, _) => DoubleBreak,
            (true, false, false, true) => DoubleEach,
            (true, false, false, false) => Double,
            (false, true, true, _) => BreakMine,
            (false, true, false, _) => Mine,
            (false, false, true, _) => Break,
            (false, false, false, true) => Simultaneous,
            (false, false, false, false) => Normal,
        };
        let base = Slot { part, variant };
        let ex = (modifiers.is_ex && matches!(part, Part::Tap | Part::Hold | Part::Slide)).then_some(Slot {
            part,
            variant: match (double, modifiers.is_break) {
                (true, true) => DoubleBreakEx,
                (true, false) => DoubleEx,
                (false, true) => BreakEx,
                (false, false) => Ex,
            },
        });
        Self { base, ex }
    }

    fn record(self, counts: &mut Counts) {
        // Auto play never presses a mine or releases a Hold early.
        let active = self
            .base
            .held()
            .filter(|_| !matches!(self.base.variant, Variant::Mine | Variant::BreakMine));
        match (self.ex, active) {
            (Some(layer), Some(active)) => counts.record(&[self.base, layer, active], 1),
            (None, Some(active)) => counts.record(&[self.base, active], 1),
            (Some(layer), None) => counts.record(&[self.base, layer], 1),
            (None, None) => counts.record(&[self.base], 1),
        }
    }
}

pub(crate) fn counts(
    chart: &Chart,
    scene: &Scene,
    mapped: Option<&HashMap<ObjectId, bool>>,
    touches: &HashMap<ObjectId, TouchPiece>,
    gestures: &crate::gestures::Gestures,
) -> Counts {
    let mut counts = Counts::default();
    let mut add = |slot| counts.record(&[slot], 1);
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
            for action in gestures.entries.values() {
                add(line_slot(action.kind, gestures.simultaneous.contains(&action.target)));
            }
            let eaches = scene.eaches();
            for (modifiers, each) in scene.path_appearances() {
                RingArt::new(Part::SlidePath, modifiers, each, false).record(&mut counts);
            }
            for note in chart.ring.iter().flat_map(|ring| &ring.notes) {
                if gestures.entries.contains_key(&note.id) {
                    continue;
                }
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
                RingArt::new(part, note.modifiers, each, scene.is_double_star(note.id)).record(&mut counts);
            }
        }
    }
    counts
}
