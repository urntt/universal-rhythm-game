//! Keeping a note mapped to another playfield in step with its source, one attribute at a time (D170), as VISION's
//! syncing attributes across playfields describes it.
//!
//! When a ring chart is also shown as a falling chart, each falling note comes from a ring note, and each of its
//! attributes, such as its beat, its lane or its path, is synced on its own. An [`Attribute`] remembers the value
//! the mapping last gave it as well as the value the note has now: when the two differ, the charter adjusted it by
//! hand. [`Attribute::sync`] then takes a new mapping result:
//!
//! - an attribute nobody adjusted follows the mapping;
//! - an adjusted attribute stays adjusted while the mapping gives the same as before, so moving the source note
//!   half a beat earlier moves the falling note too, but keeps the path the charter drew;
//! - an adjusted attribute whose mapping has changed is a [`Outcome::Conflict`]: the adjustment stays until the
//!   charter [resolves](Attribute::resolve) it, keeping the adjustment or regenerating the attribute, while the
//!   other attributes go on syncing.
//!
//! A [`Link`] holds the attributes of one mapped note. The charter can also unlink it to edit it on its own, list
//! the adjusted attributes and restore any of them to the mapping, and decide, when the source note is deleted,
//! whether an adjusted note goes too ([`Link::on_source_deleted`]).
//!
//! ```
//! use urg_editor::sync::{Attribute, Outcome, Resolution};
//!
//! let mut path = Attribute::new("arc");
//! path.value = "custom"; // The charter redraws the falling path.
//! assert_eq!(path.sync("arc"), Outcome::KeptManual);
//! assert_eq!(path.sync("line"), Outcome::Conflict { manual: "custom", mapped: "line" });
//! path.resolve("line", Resolution::Regenerate);
//! assert_eq!(path.value, "line");
//! assert!(!path.is_manual());
//! ```

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// One attribute of a mapped note.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Attribute<T> {
    /// What the mapping gave it when it was last synced or resolved.
    pub synced: T,
    /// What it is now.
    pub value: T,
}

/// What a sync did to an attribute.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "outcome")]
pub enum Outcome<T> {
    /// Nothing changed.
    Unchanged,
    /// The attribute took the new mapping result.
    Updated,
    /// The attribute was adjusted by hand and the mapping gives the same as before, so the adjustment stays.
    KeptManual,
    /// The attribute was adjusted by hand and the mapping now gives something else: the adjustment stays until the
    /// charter resolves it.
    Conflict {
        /// The adjusted value, which stays for now.
        manual: T,
        /// The new mapping result.
        mapped: T,
    },
}

/// How the charter settles a conflict.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Resolution {
    /// Keep the adjustment: it stays adjusted against the new mapping result, and conflicts again only when the
    /// mapping changes again.
    KeepManual,
    /// Take the new mapping result and sync again from now on.
    Regenerate,
}

impl<T: Clone + PartialEq> Attribute<T> {
    /// An attribute as the mapping gave it.
    pub fn new(mapped: T) -> Self {
        Self {
            synced: mapped.clone(),
            value: mapped,
        }
    }

    /// Whether the charter adjusted it by hand.
    pub fn is_manual(&self) -> bool {
        self.value != self.synced
    }

    /// Takes a new mapping result, as the module describes.
    pub fn sync(&mut self, mapped: T) -> Outcome<T> {
        if mapped == self.synced {
            return if self.is_manual() {
                Outcome::KeptManual
            } else {
                Outcome::Unchanged
            };
        }
        if self.is_manual() {
            return Outcome::Conflict {
                manual: self.value.clone(),
                mapped,
            };
        }
        self.synced = mapped.clone();
        self.value = mapped;
        Outcome::Updated
    }

    /// Settles a conflict with the mapping result `mapped`.
    pub fn resolve(&mut self, mapped: T, resolution: Resolution) {
        if resolution == Resolution::Regenerate {
            self.value = mapped.clone();
        }
        self.synced = mapped;
    }

    /// Drops the adjustment and goes back to what the mapping last gave.
    pub fn restore(&mut self) {
        self.value = self.synced.clone();
    }
}

/// What to do with a mapped note when its source note is deleted.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Deletion {
    /// Delete it too: nothing in it was adjusted.
    Delete,
    /// Ask the charter whether to delete it too or keep it as a note of its own, since some of it was adjusted.
    Ask,
    /// Keep it: it is unlinked already.
    Keep,
}

/// The attributes of one mapped note, by name, such as `beat`, `lane` or `path`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Link<T> {
    /// The attributes.
    pub attributes: BTreeMap<String, Attribute<T>>,
    /// Whether the charter unlinked the note to edit it on its own: it no longer syncs.
    #[serde(default)]
    pub is_unlinked: bool,
}

impl<T: Clone + PartialEq> Link<T> {
    /// A note with the attributes the mapping gave it.
    pub fn new(mapped: impl IntoIterator<Item = (String, T)>) -> Self {
        Self {
            attributes: mapped
                .into_iter()
                .map(|(name, value)| (name, Attribute::new(value)))
                .collect(),
            is_unlinked: false,
        }
    }

    /// Syncs every attribute with a new mapping result and says what happened to each that changed or conflicts:
    /// attributes left unchanged or kept are not listed. An attribute the mapping gives for the first time is
    /// added; one it no longer gives stays as it is. An unlinked note does not sync.
    pub fn sync(&mut self, mapped: impl IntoIterator<Item = (String, T)>) -> BTreeMap<String, Outcome<T>> {
        let mut outcomes = BTreeMap::new();
        if self.is_unlinked {
            return outcomes;
        }
        for (name, value) in mapped {
            match self.attributes.get_mut(&name) {
                Some(attribute) => match attribute.sync(value) {
                    Outcome::Unchanged | Outcome::KeptManual => {}
                    outcome => {
                        outcomes.insert(name, outcome);
                    }
                },
                None => {
                    self.attributes.insert(name.clone(), Attribute::new(value));
                    outcomes.insert(name, Outcome::Updated);
                }
            }
        }
        outcomes
    }

    /// Settles the conflict on the attribute `name` with the mapping result `mapped`, and says whether the note has
    /// such an attribute.
    pub fn resolve(&mut self, name: &str, mapped: T, resolution: Resolution) -> bool {
        self.attributes
            .get_mut(name)
            .map(|attribute| attribute.resolve(mapped, resolution))
            .is_some()
    }

    /// Restores the attribute `name` to what the mapping last gave, and says whether the note has such an attribute.
    pub fn restore(&mut self, name: &str) -> bool {
        self.attributes.get_mut(name).map(Attribute::restore).is_some()
    }

    /// The names of the attributes adjusted by hand, in order.
    pub fn manual(&self) -> Vec<&str> {
        self.attributes
            .iter()
            .filter(|(_, attribute)| attribute.is_manual())
            .map(|(name, _)| name.as_str())
            .collect()
    }

    /// What to do with the note when its source note is deleted.
    pub fn on_source_deleted(&self) -> Deletion {
        if self.is_unlinked {
            Deletion::Keep
        } else if self.manual().is_empty() {
            Deletion::Delete
        } else {
            Deletion::Ask
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn link() -> Link<i64> {
        Link::new([("beat".to_owned(), 8), ("lane".to_owned(), 3), ("path".to_owned(), 1)])
    }

    #[test]
    fn untouched_attributes_follow_the_source() {
        let mut beat = Attribute::new(8);
        assert_eq!(beat.sync(8), Outcome::Unchanged);
        assert_eq!(beat.sync(7), Outcome::Updated);
        assert_eq!((beat.value, beat.synced), (7, 7));
    }

    #[test]
    fn a_moved_source_moves_the_note_and_keeps_the_drawn_path() {
        let mut link = link();
        link.attributes.get_mut("path").unwrap().value = 9;
        let outcomes = link.sync([("beat".to_owned(), 7), ("lane".to_owned(), 3), ("path".to_owned(), 1)]);
        assert_eq!(outcomes, BTreeMap::from([("beat".to_owned(), Outcome::Updated)]));
        assert_eq!((link.attributes["beat"].value, link.attributes["path"].value), (7, 9));
        assert_eq!(link.manual(), ["path"]);
    }

    #[test]
    fn conflicts_wait_for_the_charter() {
        let mut link = link();
        link.attributes.get_mut("path").unwrap().value = 9;
        let outcomes = link.sync([("beat".to_owned(), 6), ("path".to_owned(), 2)]);
        assert_eq!(outcomes["path"], Outcome::Conflict { manual: 9, mapped: 2 });
        assert_eq!(outcomes["beat"], Outcome::Updated);
        let path = link.attributes.get_mut("path").unwrap();
        assert_eq!(path.value, 9);
        path.resolve(2, Resolution::KeepManual);
        assert_eq!((path.value, path.synced), (9, 2));
        assert_eq!(path.sync(2), Outcome::KeptManual);
        assert!(matches!(path.sync(4), Outcome::Conflict { .. }));
        path.resolve(4, Resolution::Regenerate);
        assert!(!path.is_manual());
        path.value = 5;
        path.restore();
        assert_eq!(path.value, 4);
    }

    #[test]
    fn unlinked_and_new_attributes() {
        let mut link = link();
        let outcomes = link.sync([("speed".to_owned(), 2)]);
        assert_eq!(outcomes["speed"], Outcome::Updated);
        assert_eq!(link.attributes["lane"].value, 3);
        link.is_unlinked = true;
        assert!(link.sync([("beat".to_owned(), 0)]).is_empty());
        assert_eq!(link.attributes["beat"].value, 8);
    }

    #[test]
    fn deleting_the_source_asks_only_for_adjusted_notes() {
        let mut link = link();
        assert_eq!(link.on_source_deleted(), Deletion::Delete);
        link.attributes.get_mut("lane").unwrap().value = 4;
        assert_eq!(link.on_source_deleted(), Deletion::Ask);
        assert!(link.restore("lane") && !link.restore("speed"));
        assert_eq!(link.on_source_deleted(), Deletion::Delete);
        assert!(link.resolve("lane", 5, Resolution::Regenerate) && !link.resolve("speed", 5, Resolution::KeepManual));
        assert_eq!(link.attributes["lane"].value, 5);
        link.is_unlinked = true;
        assert_eq!(link.on_source_deleted(), Deletion::Keep);
    }

    #[test]
    fn links_read_and_write_json() {
        let json = serde_json::to_value(Outcome::Conflict { manual: 1, mapped: 2 }).unwrap();
        assert_eq!(
            json,
            serde_json::json!({"outcome": "conflict", "manual": 1, "mapped": 2})
        );
        let link: Link<i64> = serde_json::from_str(r#"{"attributes": {"beat": {"synced": 1, "value": 2}}}"#).unwrap();
        assert_eq!(link.manual(), ["beat"]);
    }
}
