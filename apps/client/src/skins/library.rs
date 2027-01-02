//! Personal play-skin presets. Archive bytes stay in host storage, outside preferences and chart files.

use std::collections::{BTreeMap, BTreeSet};
use std::io::Cursor;
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use thiserror::Error;
use urg_library::local::File;
use urg_resources::mix::{Conflicts, Decision, Mix, Scope, Slot};
use urg_resources::pack::{self, Metadata, PLAY_LIMITS, Pack};
use urg_resources::skin::{Assignments, Component, Prefer, Priority};
use urg_urc::PlayfieldKind;

use super::{AtlasError, Counts, Skin};

#[cfg(test)]
mod tests;

/// An empty name is reserved for the editable initial preset. Hosts localize its display label.
pub const INITIAL: &str = "";

/// The identity of a preview for selecting and editing a preset.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Context {
    /// The active playfield, independent of the source format.
    pub field: String,
    /// A stable package-and-difficulty key. Temporary previews may have no persistent key.
    pub chart: Option<String>,
}

impl Context {
    /// Use the same package identity as the library. A length-independent separator is safe because
    /// the package key is a fixed lowercase hexadecimal digest, not the name of a local file.
    pub fn new(field: PlayfieldKind, package: Option<&str>, difficulty: &str) -> Self {
        Self {
            field: match field {
                PlayfieldKind::Ring => "ring",
                PlayfieldKind::Lines => "falling",
            }
            .to_owned(),
            chart: package.map(|key| format!("{key}/{difficulty}")),
        }
    }
}

/// A named preset and its adjustable parameters. Percentages are relative to the chosen file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Profile {
    /// All explicit play-asset selections.
    pub mix: Mix,
    /// Resource preference and per-component exceptions.
    pub priority: Priority,
    /// Relative size of note graphics, in percent.
    pub note_size: u16,
    /// Relative size of hit effects, in percent.
    pub effect_size: u16,
}

impl Default for Profile {
    fn default() -> Self {
        Self {
            mix: Mix::default(),
            priority: Priority::default(),
            note_size: 100,
            effect_size: 100,
        }
    }
}

/// Where a preset is assigned.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Assignment {
    /// All previews without a more specific choice.
    Global,
    /// The currently visible playfield.
    Playfield,
    /// The current package and difficulty, independently of the playfield.
    Chart,
}

/// The portable settings for play skins, without media or installation paths.
#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Book {
    /// Presets indexed by the player's names. The unnamed initial preset need not be stored.
    pub presets: BTreeMap<String, Profile>,
    /// Which preset to use in each context.
    pub assignments: Assignments,
}

/// A single intentional edit. Use [`Book::edited`] to preview the result before committing it.
#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub enum Edit {
    /// Change one source in the effective preset.
    Pick {
        /// Whole skin, component, part or variant.
        scope: Scope,
        /// Installation ID.
        id: String,
        /// How to resolve lower-level conflicts.
        decision: Decision,
    },
    /// Make only this selection follow its parent.
    Inherit {
        /// Selection to remove.
        scope: Scope,
    },
    /// Assign an existing preset, or remove this assignment to restore inheritance.
    Use {
        /// A saved preset's name, including the empty name for the initial preset.
        name: Option<String>,
        /// Where this assignment takes effect.
        target: Assignment,
    },
    /// Make an independent copy for the chosen context.
    Copy {
        /// A new, unique display name.
        name: String,
        /// Where this assignment takes effect.
        target: Assignment,
    },
    /// Change the default priority or one exception.
    Priority {
        /// Component for an exception, or none for the default.
        component: Option<Component>,
        /// A missing value restores the default.
        prefer: Option<Prefer>,
    },
    /// Change the size of notes or hit effects relative to the installed images.
    Scale {
        /// Notes or effects.
        component: Component,
        /// Percentage from 25 through 200.
        percent: u16,
    },
}

/// Why an edit cannot be committed.
#[derive(Debug, Clone, Error, PartialEq, Eq)]
pub enum EditError {
    /// The UI must ask whether to keep the explicit choices, replace them or cancel.
    #[error(transparent)]
    Conflicts(#[from] Conflicts),
    /// The current preview lacks a persistent identity.
    #[error("no chart selected")]
    NoChart,
    /// A preset name is missing, repeated or not known.
    #[error("invalid or duplicate preset name")]
    Name,
    /// The requested scope or value cannot be applied.
    #[error("invalid play-skin setting")]
    Invalid,
}

impl Book {
    /// Exact assignment at one level, including an explicit choice of the initial preset.
    pub fn assigned(&self, context: &Context, target: Assignment) -> Option<&str> {
        match target {
            Assignment::Global => self.assignments.global.as_deref(),
            Assignment::Playfield => self.assignments.playfields.get(&context.field).map(String::as_str),
            Assignment::Chart => self.assignments.charts.get(context.chart.as_ref()?).map(String::as_str),
        }
    }

    /// Effective name and assignment. Empty means the initial, editable preset.
    pub fn current(&self, context: &Context) -> (&str, Assignment) {
        let target = if context
            .chart
            .as_ref()
            .is_some_and(|key| self.assignments.charts.contains_key(key))
        {
            Assignment::Chart
        } else if self.assignments.playfields.contains_key(&context.field) {
            Assignment::Playfield
        } else {
            Assignment::Global
        };
        let name = self
            .assignments
            .preset_for(context.chart.as_deref(), &context.field)
            .unwrap_or(INITIAL);
        (name, target)
    }

    /// Resolve one preset, without merging independent presets or persisting a fallback.
    pub fn profile(&self, context: &Context) -> Profile {
        self.presets.get(self.current(context).0).cloned().unwrap_or_default()
    }

    /// Return a candidate. Dropping it cancels the entire operation, including for failed media loads.
    ///
    /// # Errors
    ///
    /// Reports unresolved conflicts, invalid edits and assignments without a stable context.
    pub fn edited(&self, context: &Context, counts: &Counts, edit: Edit) -> Result<Self, EditError> {
        let mut next = self.clone();
        let name = self.current(context).0;
        let mut profile = self.profile(context);
        match edit {
            Edit::Pick { scope, id, decision } => {
                if id.is_empty() || id.len() > 128 || scope == Scope::Component(Component::Theme) {
                    return Err(EditError::Invalid);
                }
                profile.mix.assign(scope, &id, decision, counts)?;
            }
            Edit::Inherit { scope } => profile.mix.inherit(scope),
            Edit::Use { name, target } => {
                if name
                    .as_ref()
                    .is_some_and(|key| !key.is_empty() && !next.presets.contains_key(key))
                {
                    return Err(EditError::Name);
                }
                next.assign(context, target, name)?;
                return Ok(next);
            }
            Edit::Copy { name, target } => {
                let name = name.trim().to_owned();
                if name.is_empty()
                    || name.chars().count() > 48
                    || name.chars().any(char::is_control)
                    || next.presets.contains_key(&name)
                {
                    return Err(EditError::Name);
                }
                next.presets.insert(name.clone(), profile);
                next.assign(context, target, Some(name))?;
                return Ok(next);
            }
            Edit::Priority { component, prefer } => match component {
                Some(component) if !component.may_come_from_chart() => return Err(EditError::Invalid),
                Some(component) => {
                    if let Some(prefer) = prefer {
                        profile.priority.components.insert(component, prefer);
                    } else {
                        profile.priority.components.remove(&component);
                    }
                }
                None => profile.priority.prefer = prefer.unwrap_or_default(),
            },
            Edit::Scale { component, percent } => {
                if !(25..=200).contains(&percent) {
                    return Err(EditError::Invalid);
                }
                match component {
                    Component::Notes => profile.note_size = percent,
                    Component::Effects => profile.effect_size = percent,
                    _ => return Err(EditError::Invalid),
                }
            }
        }
        next.presets.insert(name.to_owned(), profile);
        Ok(next)
    }

    fn assign(&mut self, context: &Context, target: Assignment, name: Option<String>) -> Result<(), EditError> {
        let (collection, key) = match target {
            Assignment::Global => {
                self.assignments.global = name;
                return Ok(());
            }
            Assignment::Playfield => (&mut self.assignments.playfields, &context.field),
            Assignment::Chart => (
                &mut self.assignments.charts,
                context.chart.as_ref().ok_or(EditError::NoChart)?,
            ),
        };
        if let Some(name) = name {
            collection.insert(key.clone(), name);
        } else {
            collection.remove(key);
        }
        Ok(())
    }
}

/// A local installation. Only a digest is used as the storage key.
#[derive(Debug, Clone, Serialize)]
pub struct Installed {
    /// SHA-256 of the selected archive, independent of its location or display name.
    pub id: String,
    /// Display name, author, licence and format.
    pub metadata: Metadata,
    /// Recognized assets that can be selected. Sound playback also depends on the device decoder.
    pub slots: Vec<Slot>,
    /// Recognized assets that could not be prepared.
    pub invalid: Vec<Slot>,
    /// Unsafe paths and links omitted by the archive reader.
    pub skipped: usize,
    /// Number of bytes kept for this original on disk.
    pub bytes: u64,
}

/// Validated local packs, shared across chart selections. They never grant access to external files.
#[derive(Debug, Default, Clone)]
pub struct Catalog {
    packs: BTreeMap<String, Pack>,
    installed: BTreeMap<String, Installed>,
}

/// An editable row in the mix, including a saved choice with no installed media.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Selection {
    /// Exact scope of the edit.
    pub scope: Scope,
    /// Pinned at this level, independently of the parent.
    pub explicit: Option<String>,
    /// Saved selection including inheritance.
    pub selected: Option<String>,
    /// Current chart occurrences in the group.
    pub count: usize,
    /// Packs offering at least one usable asset here.
    pub available: Vec<String>,
}

/// Errors loading one user-selected archive.
#[derive(Debug, Error)]
pub enum ImportError {
    /// Not a valid archive or manifest.
    #[error(transparent)]
    Pack(#[from] pack::Error),
    /// No supported play assets were usable.
    #[error("no usable play assets")]
    Empty,
    /// Selected media exceed the in-memory limit.
    #[error("too much play-skin data")]
    TooLarge,
    /// Failed to prepare an atlas for this skin.
    #[error(transparent)]
    Atlas(#[from] AtlasError),
}

impl Catalog {
    /// All editable scopes for this mix and preview, including installed variants absent from the chart.
    pub fn selections(&self, profile: &Profile, counts: &Counts) -> Vec<Selection> {
        let mut scopes = BTreeSet::from([Scope::Whole]);
        let slots = self.entries().flat_map(|pack| &pack.slots).chain(counts.keys());
        let sounds = super::SKIN_SOUNDS.map(|(_, part)| Scope::Variant(Slot::normal(part)));
        for item in profile
            .mix
            .overrides()
            .chain(slots.map(|slot| Scope::Variant(*slot)))
            .chain(sounds)
        {
            let mut next = Some(item);
            while let Some(scope) = next {
                if !scopes.insert(scope) {
                    break;
                }
                next = scope.parent();
            }
        }
        scopes
            .into_iter()
            .filter(|scope| *scope != Scope::Component(Component::Theme))
            .map(|scope| Selection {
                scope,
                explicit: profile.mix.explicit(scope).map(str::to_owned),
                selected: profile.mix.selected(scope).map(str::to_owned),
                count: counts
                    .iter()
                    .filter(|(slot, _)| scope.includes(**slot))
                    .map(|(_, n)| n)
                    .sum(),
                available: self
                    .entries()
                    .filter(|pack| pack.slots.iter().any(|&slot| scope.includes(slot)))
                    .map(|pack| pack.id.clone())
                    .collect(),
            })
            .collect()
    }

    /// Add a local archive, leaving other installs unchanged on failure. Reinstalling identical
    /// bytes returns the existing ID without duplicating the pack or rewriting preferences.
    ///
    /// # Errors
    ///
    /// Rejects invalid or excessive inputs, including packs without any recognised, usable media.
    pub fn install(&mut self, bytes: &[u8]) -> Result<Installed, ImportError> {
        if bytes.len() as u64 > PLAY_LIMITS.max_total_size {
            return Err(ImportError::TooLarge);
        }
        let id = File::describe("skin", bytes).hash;
        if let Some(installed) = self.installed.get(&id) {
            return Ok(installed.clone());
        }
        let pack = Pack::read(Cursor::new(bytes))?;
        let total = self.packs.values().map(Pack::encoded_size).sum::<u64>();
        if total + pack.encoded_size() > PLAY_LIMITS.max_total_size {
            return Err(ImportError::TooLarge);
        }
        let mix = Mix::whole(&id);
        let mut single = BTreeMap::from([(id.clone(), pack)]);
        let skin = Skin::build(&mix, &single)?;
        let pack = single.remove(&id).ok_or(ImportError::Empty)?;
        let (slots, invalid): (Vec<_>, Vec<_>) = pack.slots().partition(|&slot| {
            if slot.part.is_sound() {
                super::SKIN_SOUNDS
                    .iter()
                    .any(|&(role, part)| slot == Slot::normal(part) && matches!(skin.sounds.sample(role), Some(Ok(_))))
            } else {
                skin.sprite(slot).is_ok()
            }
        });
        if slots.is_empty() {
            return Err(ImportError::Empty);
        }
        let installed = Installed {
            id: id.clone(),
            metadata: pack.metadata.clone(),
            slots,
            invalid,
            skipped: pack.skipped,
            bytes: bytes.len() as u64,
        };
        self.packs.insert(id.clone(), pack);
        self.installed.insert(id, installed.clone());
        Ok(installed)
    }

    /// Remove only the locally installed media. Book entries still refer to their original IDs.
    pub fn remove(&mut self, id: &str) {
        self.packs.remove(id);
        self.installed.remove(id);
    }

    /// Local packs, without their bytes.
    pub fn entries(&self) -> impl Iterator<Item = &Installed> {
        self.installed.values()
    }

    /// Prepare a frame-ready mix from currently installed assets.
    ///
    /// # Errors
    ///
    /// Returns an error if the selected images do not fit together.
    pub fn prepare(&self, profile: &Profile) -> Result<Arc<Skin>, AtlasError> {
        let mut skin = Skin::build(&profile.mix, &self.packs)?;
        skin.apply_profile(profile);
        Ok(Arc::new(skin))
    }
}
