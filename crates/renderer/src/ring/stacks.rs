//! Which Touches can show each overlap border during this preview.

use std::collections::{BTreeMap, BTreeSet};

use super::{NoteModifiers, ObjectId, RingScene, SceneShape, touch_time};
use crate::Preview;

/// A Touch's own markings and the borders it can use while waiting behind other Touches.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TouchAppearance {
    /// Original chart identifier.
    pub id: ObjectId,
    /// Source markings, independent of the note in front.
    pub modifiers: NoteModifiers,
    /// Whether the source has a simultaneous onset.
    pub is_each: bool,
    /// Whether the note stays until its tail.
    pub is_hold: bool,
    /// Whether it is ever second or third in its area. One note may use both.
    pub behind: [bool; 2],
}

impl RingScene {
    /// Count potential layers before visual mods mask them. Use the same speed and lifetime
    /// as [`Self::preview_frame`], without sampling frames or depending on the device refresh rate.
    pub fn touch_appearances(&self, preview: Preview) -> Vec<TouchAppearance> {
        let speed_scale = self.scrolls(preview)[1];
        let mut areas = BTreeMap::new();
        for note in &self.notes {
            let SceneShape::Touch { area, speed, end, .. } = note.shape else {
                continue;
            };
            let lead = touch_time(speed * speed_scale);
            let stop = end.unwrap_or_else(|| touch_end(note.time, preview.is_auto));
            let appearance = TouchAppearance {
                id: note.id,
                modifiers: note.modifiers,
                is_each: note.is_each,
                is_hold: end.is_some(),
                behind: [false; 2],
            };
            areas
                .entry(area)
                .or_insert_with(Vec::new)
                .push((note.time, lead, stop, appearance));
        }

        let mut result = Vec::new();
        for (_, mut notes) in areas {
            // touch_stacks sorts in onset order, with Holds before ordinary Touches at equal onsets.
            notes.sort_by(|a, b| a.0.total_cmp(&b.0).then(b.3.is_hold.cmp(&a.3.is_hold)));
            let mut events = Vec::with_capacity(notes.len() * 2);
            for (index, &(time, lead, stop, _)) in notes.iter().enumerate() {
                if lead.is_finite() && time - lead < stop {
                    events.push((time - lead, index, true));
                    events.push((stop, index, false));
                }
            }
            events.sort_unstable_by(|a, b| a.0.total_cmp(&b.0));
            let mut visible = BTreeSet::new();
            // A note that arrives exactly when another disappears must not create a phantom
            // overlap. Only inspect the set after all changes at the same instant.
            for batch in events.chunk_by(|a, b| a.0 == b.0) {
                for &(_, index, enters) in batch {
                    if enters {
                        visible.insert(index);
                    } else {
                        visible.remove(&index);
                    }
                }
                for (rank, &index) in visible.iter().skip(1).take(2).enumerate() {
                    notes[index].3.behind[rank] = true;
                }
            }
            result.extend(notes.into_iter().map(|(_, _, _, appearance)| appearance));
        }
        result
    }
}

pub(super) fn touch_end(time: f64, auto: bool) -> f64 {
    if auto { time } else { time + crate::lines::FADE_OUT }
}
