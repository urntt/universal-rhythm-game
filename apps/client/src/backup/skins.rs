//! Two independently selectable parts of the storage layer's Skins category.

use std::collections::BTreeMap;

use urg_resources::mix::Scope;
use urg_resources::skin::Component;
use urg_storage::backup::restore;

use super::*;
use crate::skins::Book;

pub(super) const MAX_PACK_SIZE: u64 = urg_resources::pack::PLAY_LIMITS.max_total_size;

/// A portable preset book and the inventory of installed archives. Neither contains installation paths.
/// An omitted field was not selected. An explicitly empty one represents an empty collection.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct PlaySkins {
    /// Profiles and their global, playfield and chart assignments.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub presets: Option<Book>,
    /// Installed archives, each identified by a content digest.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub packs: Option<Vec<Original>>,
}

fn valid_book(book: &Book) -> bool {
    let names = &book.assignments;
    let assigned = names
        .global
        .iter()
        .chain(names.playfields.values())
        .chain(names.charts.values());
    if !assigned
        .into_iter()
        .all(|name| name.is_empty() || book.presets.contains_key(name))
        || !names
            .playfields
            .keys()
            .all(|key| matches!(key.as_str(), "ring" | "falling"))
        || !names
            .charts
            .keys()
            .all(|key| key.split_once('/').is_some_and(|(package, _)| digest(package)))
    {
        return false;
    }
    book.presets.iter().all(|(name, profile)| {
        let scopes = std::iter::once(Scope::Whole).chain(profile.mix.overrides());
        name.trim() == name
            && name.chars().count() <= 48
            && !name.chars().any(char::is_control)
            && (25..=200).contains(&profile.note_size)
            && (25..=200).contains(&profile.effect_size)
            && !profile.priority.components.contains_key(&Component::Theme)
            && scopes.into_iter().all(|scope| {
                scope != Scope::Component(Component::Theme) && profile.mix.explicit(scope).is_none_or(digest)
            })
    })
}

impl PlaySkins {
    /// Validate all assignments and the sorted inventory without requiring referenced packs to be installed.
    ///
    /// # Errors
    ///
    /// Rejects unsafe or inconsistent identities, out-of-range values and oversized data.
    pub fn validate(&self) -> Result<(), Error> {
        if let Some(book) = &self.presets {
            if !valid_book(book) {
                return Err(Error::Skins);
            }
            if serde_json::to_vec(book)?.len() as u64 > MAX_SETTINGS {
                return Err(Error::Limit);
            }
        }
        if let Some(packs) = &self.packs {
            if packs
                .iter()
                .any(|p| !digest(&p.hash) || !(1..=MAX_PACK_SIZE).contains(&p.bytes))
                || packs.windows(2).any(|pair| pair[0].hash >= pair[1].hash)
            {
                return Err(Error::Skins);
            }
            if serde_json::to_vec(packs)?.len() as u64 > MAX_SETTINGS {
                return Err(Error::Limit);
            }
        }
        Ok(())
    }

    pub(super) fn record(
        &self,
        selected: Selection,
        base: &[Manifest],
        records: &mut Vec<Item>,
        metadata: &mut BTreeMap<String, Vec<u8>>,
    ) -> Result<(), Error> {
        if !selected.presets && !selected.packs {
            return Ok(());
        }
        if self.presets.is_some() != selected.presets || self.packs.is_some() != selected.packs {
            return Err(Error::Categories);
        }
        self.validate()?;
        if let Some(full) = base.first() {
            let available = available(full)?;
            if selected.intersect(available) != selected {
                return Err(Error::Categories);
            }
            // The generic planner drops missing files in a selected category. Carry the other
            // half forward unchanged, including the inventory marker for an empty collection.
            for step in restore(base, &[Category::Skins], &[])? {
                let preset = step.entry.path == PRESETS;
                if (preset && !selected.presets) || (!preset && !selected.packs) {
                    records.push(step.entry);
                }
            }
        }
        if let Some(book) = &self.presets {
            metadata.insert(PRESETS.to_owned(), serde_json::to_vec(book)?);
        }
        if let Some(files) = &self.packs {
            metadata.insert(PACKS.to_owned(), serde_json::to_vec(files)?);
            records.extend(files.iter().map(|file| Item {
                category: Category::Skins,
                path: format!("{PACK_FILES}{}", file.hash),
                hash: file.hash.clone(),
                bytes: file.bytes,
            }));
        }
        Ok(())
    }
}

pub(super) fn available(full: &Manifest) -> Result<Selection, Error> {
    let mut selected = Selection::from_categories(&full.categories)?;
    let skins = selected.presets;
    selected.presets = full.files.iter().any(|file| file.path == PRESETS);
    selected.packs = full.files.iter().any(|file| file.path == PACKS);
    if skins != (selected.presets || selected.packs) {
        return Err(Error::Integrity);
    }
    Ok(selected)
}
