//! The same missing image can have different actual replacements on different notes.

use std::collections::BTreeMap;

use serde::Serialize;
use urg_resources::mix::{Counts, Part, Problem, Scope, Slot};

use super::Skin;
use crate::skins::LineTextures;

/// One row of the player's asset report, grouped by the requested and actual slot.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct LayerUsage {
    /// Requested layer.
    pub slot: Slot,
    /// Number of objects that share this outcome.
    pub count: usize,
    /// Selected pack, even if it was uninstalled.
    pub id: Option<String>,
    /// Why this layer could not be used, if any.
    pub problem: Option<Problem>,
    /// Another layer actually used instead. A failed layer without one uses the built-in drawing.
    pub replacement: Option<Slot>,
}

fn underlying(part: Part) -> Option<Part> {
    if part.is_fan_band() {
        Some(Part::SlidePath)
    } else if Part::TOUCH_HOLD_CORNERS.contains(&part) {
        Some(Part::Touch)
    } else {
        None
    }
}

impl Skin {
    /// Preserve explicitly requested or damaged layers in the report. A pack that supplies
    /// only ordinary arrows should not produce eleven identical warnings for each fan.
    fn requested(&self, slot: Slot) -> bool {
        self.sprites.contains_key(&slot)
            || self.mix.explicit(Scope::Variant(slot)).is_some()
            || self.mix.explicit(Scope::Part(slot.part)).is_some()
    }

    /// Resolve optional layers alongside the other layers on the same note. Conflict totals
    /// remain independent of installation and visibility. Only lines needing built-in art
    /// contribute to a warning about the selected player's line texture.
    pub fn usage(&self, counts: &Counts, builtin_lines: usize) -> Vec<LayerUsage> {
        let mut totals = BTreeMap::<(Slot, Option<Slot>), usize>::new();
        for (group, count) in counts.groups() {
            let detailed = group
                .iter()
                .find_map(|&slot| underlying(slot.part).filter(|_| self.requested(slot)));
            for (index, &slot) in group.iter().enumerate() {
                if slot.part.is_sound() || group[..index].contains(&slot) || detailed == Some(slot.part) {
                    continue;
                }
                let replacement = if let Some(part) = underlying(slot.part) {
                    if detailed != Some(part) {
                        continue;
                    }
                    // An EACH Touch Hold shares plain quadrants with a single one but uses
                    // the EACH Touch as their fallback. Use the actual base of this group.
                    group
                        .iter()
                        .copied()
                        .find(|body| body.part == part && self.sprite(slot).is_err() && self.sprite(*body).is_ok())
                } else {
                    self.replacement(slot)
                };
                let total = totals.entry((slot, replacement)).or_default();
                *total = total.saturating_add(count);
            }
        }
        totals
            .into_iter()
            .map(|((slot, replacement), count)| LayerUsage {
                slot,
                count: if slot == LineTextures::SLOT {
                    builtin_lines
                } else {
                    count
                },
                id: self.mix.selected(Scope::Variant(slot)).map(str::to_owned),
                problem: self.sprite(slot).err(),
                replacement,
            })
            .collect()
    }
}
