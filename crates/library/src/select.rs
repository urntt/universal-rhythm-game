//! Selecting several cards in the library for a batch action (D175), as VISION's song actions describe it: favorite,
//! file, export, convert or delete many songs at once.
//!
//! A [`Selection`] follows the usual rules of file managers. A plain click selects one card, a toggle (Ctrl or ⌘,
//! or a tap while selecting on a touch screen) adds or removes one card, and a range (Shift) selects every card from
//! the last clicked one, the anchor, to this one in the order the library shows them. A range with the toggle held
//! adds the range to what was selected.
//!
//! When the search or the filters change, [`Selection::retain`] drops the cards that are no longer shown, so a
//! batch action never reaches a card the player cannot see. [`favorite`] decides what the favorite button does for
//! the selection: it removes the mark when every selected card has it, and adds it otherwise.
//!
//! ```
//! use urg_library::select::{Click, Selection};
//!
//! let shown = ["a", "b", "c", "d", "e"];
//! let mut selection = Selection::default();
//! selection.click(&shown, "b", Click::Only);
//! selection.click(&shown, "d", Click::Range);
//! assert_eq!(selection.ids(), ["b", "c", "d"]);
//! selection.click(&shown, "c", Click::Toggle);
//! assert_eq!(selection.ids(), ["b", "d"]);
//! selection.retain(&["a", "d"]);
//! assert_eq!(selection.ids(), ["d"]);
//! ```

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

use crate::Card;

/// How a card was clicked.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Click {
    /// A plain click: only this card is selected.
    Only,
    /// With Ctrl or ⌘, or a tap while selecting: this card is added or removed.
    Toggle,
    /// With Shift: the cards from the anchor to this one are selected, and nothing else.
    Range,
    /// With Shift and Ctrl or ⌘: the cards from the anchor to this one are added.
    AddRange,
}

/// The selected cards, by ID.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Selection {
    ids: BTreeSet<String>,
    /// The card a range starts from: the last one clicked without Shift.
    anchor: Option<String>,
}

impl Selection {
    /// The selected IDs, in order of ID. Order them as the library shows them with [`Selection::in_order`].
    pub fn ids(&self) -> Vec<&str> {
        self.ids.iter().map(String::as_str).collect()
    }

    /// The selected IDs among `shown`, in the order of `shown`.
    pub fn in_order<'a>(&self, shown: &[&'a str]) -> Vec<&'a str> {
        shown.iter().copied().filter(|id| self.ids.contains(*id)).collect()
    }

    /// How many cards are selected.
    pub fn len(&self) -> usize {
        self.ids.len()
    }

    /// Whether nothing is selected, which on a touch screen also ends the selection mode.
    pub fn is_empty(&self) -> bool {
        self.ids.is_empty()
    }

    /// Whether the card `id` is selected.
    pub fn contains(&self, id: &str) -> bool {
        self.ids.contains(id)
    }

    /// Clicks the card `id` among the cards `shown`, in the order the library shows them, as the module describes.
    /// A range whose anchor is no longer shown, or with no anchor, starts at the clicked card.
    pub fn click(&mut self, shown: &[&str], id: &str, click: Click) {
        match click {
            Click::Only => {
                self.ids.clear();
                self.ids.insert(id.to_owned());
                self.anchor = Some(id.to_owned());
            }
            Click::Toggle => {
                if !self.ids.remove(id) {
                    self.ids.insert(id.to_owned());
                }
                self.anchor = Some(id.to_owned());
            }
            Click::Range | Click::AddRange => {
                let end = shown.iter().position(|shown| *shown == id);
                let start = self
                    .anchor
                    .as_deref()
                    .and_then(|anchor| shown.iter().position(|shown| *shown == anchor))
                    .or(end);
                if click == Click::Range {
                    self.ids.clear();
                }
                match (start, end) {
                    (Some(start), Some(end)) => {
                        let (low, high) = (start.min(end), start.max(end));
                        self.ids.extend(shown[low..=high].iter().map(|id| (*id).to_owned()));
                    }
                    _ => {
                        self.ids.insert(id.to_owned());
                    }
                }
                if self.anchor.is_none() {
                    self.anchor = Some(id.to_owned());
                }
            }
        }
    }

    /// Selects every card in `shown`, keeping the anchor.
    pub fn select_all(&mut self, shown: &[&str]) {
        self.ids.extend(shown.iter().map(|id| (*id).to_owned()));
    }

    /// Selects nothing.
    pub fn clear(&mut self) {
        self.ids.clear();
        self.anchor = None;
    }

    /// Keeps only the cards still in `shown`, after the search or the filters changed.
    pub fn retain(&mut self, shown: &[&str]) {
        self.ids.retain(|id| shown.contains(&id.as_str()));
        if self.anchor.as_deref().is_some_and(|anchor| !shown.contains(&anchor)) {
            self.anchor = None;
        }
    }
}

/// What the favorite button sets on the selected cards: `false` when every selected card in `cards` is a favorite
/// already, `true` otherwise, also when nothing is selected.
pub fn favorite(cards: &[Card], selection: &Selection) -> bool {
    let mut selected = cards.iter().filter(|card| selection.contains(&card.id)).peekable();
    selected.peek().is_none() || !selected.all(|card| card.favorite)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SHOWN: [&str; 6] = ["a", "b", "c", "d", "e", "f"];

    #[test]
    fn ranges_go_both_ways_from_the_anchor() {
        let mut selection = Selection::default();
        selection.click(&SHOWN, "d", Click::Only);
        selection.click(&SHOWN, "b", Click::Range);
        assert_eq!(selection.in_order(&SHOWN), ["b", "c", "d"]);
        // The anchor stays at d, so a second Shift-click moves the end of the range.
        selection.click(&SHOWN, "f", Click::Range);
        assert_eq!(selection.in_order(&SHOWN), ["d", "e", "f"]);
        selection.click(&SHOWN, "a", Click::Toggle);
        selection.click(&SHOWN, "b", Click::AddRange);
        assert_eq!(selection.in_order(&SHOWN), ["a", "b", "d", "e", "f"]);
    }

    #[test]
    fn a_range_without_an_anchor_selects_the_card() {
        let mut selection = Selection::default();
        selection.click(&SHOWN, "c", Click::Range);
        assert_eq!(selection.ids(), ["c"]);
        selection.click(&SHOWN, "e", Click::Range);
        assert_eq!(selection.ids(), ["c", "d", "e"]);
        selection.click(&SHOWN, "z", Click::Range);
        assert_eq!(selection.ids(), ["z"]);
    }

    #[test]
    fn toggles_select_all_and_clear() {
        let mut selection = Selection::default();
        selection.click(&SHOWN, "a", Click::Toggle);
        selection.click(&SHOWN, "a", Click::Toggle);
        assert!(selection.is_empty());
        selection.select_all(&SHOWN);
        assert_eq!(selection.len(), 6);
        selection.retain(&["b", "c"]);
        assert_eq!(selection.ids(), ["b", "c"]);
        selection.clear();
        assert!(selection.is_empty());
        let json = serde_json::to_string(&selection).unwrap();
        assert_eq!(serde_json::from_str::<Selection>(&json).unwrap(), selection);
    }

    #[test]
    fn the_favorite_button_follows_the_selection() {
        let card = |id: &str, favorite| Card {
            id: id.to_owned(),
            favorite,
            ..Card::default()
        };
        let cards = [card("a", true), card("b", false), card("c", true)];
        let mut selection = Selection::default();
        assert!(favorite(&cards, &selection));
        selection.click(&SHOWN, "a", Click::Only);
        selection.click(&SHOWN, "c", Click::Toggle);
        assert!(!favorite(&cards, &selection));
        selection.click(&SHOWN, "b", Click::Toggle);
        assert!(favorite(&cards, &selection));
    }
}
