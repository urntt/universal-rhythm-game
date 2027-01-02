//! Play-skin selection at the resolution of an actual image, animation or sound.
//!
//! A pack advertising a component might contain just one asset in that component.
//! Neither that advertisement nor the conversion summary proves that a slot is usable.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::skin::{Choice, Component, Prefer, Preset, Priority, Source};

mod part;
#[cfg(test)]
mod tests;

pub use part::Part;

/// One independently supplied appearance of a part. Frames of a single animation are kept together.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Variant {
    /// Ordinary note or common asset.
    #[default]
    Normal,
    /// A note sharing its time with another note.
    Simultaneous,
    /// A protected ring note.
    Ex,
    /// A high-value ring note.
    Break,
    /// A protected high-value note.
    BreakEx,
    /// A note to avoid.
    Mine,
    /// A high-value mine.
    BreakMine,
    /// A star head shared by several real paths.
    Double,
    /// A shared star head at the same time as another head.
    DoubleEach,
    /// A high-value shared star head.
    DoubleBreak,
    /// A shared star head to avoid.
    DoubleMine,
    /// A high-value shared star head to avoid.
    DoubleBreakMine,
    /// The protected layer over a shared star head.
    DoubleEx,
    /// The protected layer over a high-value shared star head.
    DoubleBreakEx,
    /// A Hold while pressed.
    Active,
    /// A simultaneous Hold while pressed.
    ActiveEach,
    /// A high-value Hold while pressed.
    ActiveBreak,
    /// A mine Hold while pressed.
    ActiveMine,
    /// A high-value mine Hold while pressed.
    ActiveBreakMine,
    /// A Hold released before its tail.
    Released,
    /// Critical Perfect feedback.
    CriticalPerfect,
    /// Perfect feedback.
    Perfect,
    /// Great feedback.
    Great,
    /// Good feedback.
    Good,
    /// Bad feedback.
    Bad,
    /// Miss feedback.
    Miss,
    /// Early timing mark.
    Fast,
    /// Late timing mark.
    Late,
    /// Critical Perfect Fast combined timing label.
    CriticalPerfectFast,
    /// Critical Perfect Late combined timing label.
    CriticalPerfectLate,
    /// Perfect Fast combined timing label.
    PerfectFast,
    /// Perfect Late combined timing label.
    PerfectLate,
    /// Great Fast combined timing label.
    GreatFast,
    /// Great Late combined timing label.
    GreatLate,
    /// Good Fast combined timing label.
    GoodFast,
    /// Good Late combined timing label.
    GoodLate,
    /// Highlight over a Break's Critical Perfect label.
    CriticalPerfectShine,
    /// Highlight over a Break's Perfect label.
    PerfectShine,
    /// Highlight over a Break's numeric label.
    Shine,
}

/// An exact asset identity, independent of the file name and its source pack.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Slot {
    /// The role of the asset, such as a Flick note, a track or a hit sound.
    pub part: Part,
    /// Its specific variant. An ordinary Flick and a simultaneous Flick are different slots.
    #[serde(default)]
    pub variant: Variant,
}

impl Slot {
    const HOLD_STATES: [(Variant, Variant); 5] = [
        (Variant::Normal, Variant::Active),
        (Variant::Simultaneous, Variant::ActiveEach),
        (Variant::Break, Variant::ActiveBreak),
        (Variant::Mine, Variant::ActiveMine),
        (Variant::BreakMine, Variant::ActiveBreakMine),
    ];

    /// The held state of a resting Hold, keeping simultaneous, Break and mine flags.
    pub fn held(self) -> Option<Self> {
        if self.part != Part::Hold {
            return None;
        }
        Self::HOLD_STATES
            .into_iter()
            .find_map(|(body, variant)| (body == self.variant).then_some(Self { variant, ..self }))
    }

    /// The resting sprite of a held variant, also the fallback when that state has no image.
    pub fn resting(self) -> Option<Self> {
        if self.part != Part::Hold {
            return None;
        }
        Self::HOLD_STATES
            .into_iter()
            .find_map(|(variant, state)| (state == self.variant).then_some(Self { variant, ..self }))
    }

    /// The ordinary asset for a part.
    pub const fn normal(part: Part) -> Self {
        Self {
            part,
            variant: Variant::Normal,
        }
    }

    /// A note's variant after the renderer has determined its simultaneous status.
    pub const fn note(part: Part, simultaneous: bool) -> Self {
        Self {
            part,
            variant: if simultaneous {
                Variant::Simultaneous
            } else {
                Variant::Normal
            },
        }
    }
}

/// A single edit in a personal play-skin preset. The application theme has a separate lifecycle.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Scope {
    /// The base play skin.
    Whole,
    /// One group, such as all notes.
    Component(Component),
    /// All variants of a part.
    Part(Part),
    /// A single asset.
    Variant(Slot),
}

impl Scope {
    /// The next broader play selection, if any. The application theme is a separate root.
    pub fn parent(self) -> Option<Self> {
        match self {
            Self::Whole | Self::Component(Component::Theme) => None,
            Self::Component(_) => Some(Self::Whole),
            Self::Part(part) => Some(Self::Component(part.component())),
            Self::Variant(slot) => Some(Self::Part(slot.part)),
        }
    }

    /// Whether an asset belongs to this selection, including more specific overrides.
    pub fn includes(self, slot: Slot) -> bool {
        let mut scope = Some(Self::Variant(slot));
        while let Some(current) = scope {
            if self == current {
                return true;
            }
            scope = current.parent();
        }
        false
    }
}

/// Count chart occurrences that use at least one matching asset. A note may have several layers.
pub trait Occurrences {
    /// Count each occurrence once, even if several of its slots match.
    fn count_matching(&self, matches: impl Fn(Slot) -> bool) -> usize;
}

impl Occurrences for BTreeMap<Slot, usize> {
    fn count_matching(&self, matches: impl Fn(Slot) -> bool) -> usize {
        self.iter()
            .filter(|(slot, _)| matches(**slot))
            .fold(0_usize, |sum, (_, count)| sum.saturating_add(*count))
    }
}

/// A histogram of slot combinations. Only distinct combinations allocate storage, so repeated
/// notes add no per-note overhead. A single Hold can use a base, an EX layer and a held state.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Counts {
    totals: BTreeMap<Slot, usize>,
    combinations: BTreeMap<Vec<Slot>, usize>,
}

impl Counts {
    /// Record `count` objects using the same slots. Repeated slots on one object count once.
    pub fn record(&mut self, slots: &[Slot], count: usize) {
        if slots.is_empty() || count == 0 {
            return;
        }
        if let Some(total) = self.combinations.get_mut(slots) {
            *total = total.saturating_add(count);
        } else {
            self.combinations.insert(slots.to_owned(), count);
        }
        for (index, &slot) in slots.iter().enumerate() {
            if !slots[..index].contains(&slot) {
                let total = self.totals.entry(slot).or_default();
                *total = total.saturating_add(count);
            }
        }
    }

    /// Distinct sets of layers as they occur together on a single object, with frequencies.
    /// Used to resolve context-dependent replacements without iterating the entire chart.
    pub fn groups(&self) -> impl Iterator<Item = (&[Slot], usize)> {
        self.combinations
            .iter()
            .map(|(slots, &count)| (slots.as_slice(), count))
    }

    /// All slots used by at least one object.
    pub fn slots(&self) -> impl Iterator<Item = &Slot> {
        self.totals.keys()
    }

    /// Counts of the individual assets. Use [`Self::uses`] to count a group without duplicates.
    pub fn totals(&self) -> &BTreeMap<Slot, usize> {
        &self.totals
    }

    /// The number of distinct occurrences covered by a selection.
    pub fn uses(&self, scope: Scope) -> usize {
        self.count_matching(|slot| scope.includes(slot))
    }
}

impl<const N: usize> From<[(Slot, usize); N]> for Counts {
    fn from(values: [(Slot, usize); N]) -> Self {
        let mut counts = Self::default();
        for (slot, count) in values {
            counts.record(&[slot], count);
        }
        counts
    }
}

impl Occurrences for Counts {
    fn count_matching(&self, matches: impl Fn(Slot) -> bool) -> usize {
        self.combinations
            .iter()
            .filter(|(slots, _)| slots.iter().copied().any(&matches))
            .fold(0_usize, |sum, (_, count)| sum.saturating_add(*count))
    }
}

/// The visible and saved results of a potential parent change.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, thiserror::Error)]
#[error("the skin change conflicts with explicit selections affecting {affected} occurrences")]
pub struct Conflicts {
    /// Explicit selections that would be discarded, even if unavailable on the current chart.
    pub settings: Vec<Scope>,
    /// Occurrences whose selection would change on replacement, counting nested choices only once.
    pub affected: usize,
}

/// What to do with explicit descendants when changing a parent.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Decision {
    /// Report conflicts without applying the change. With no conflicts, apply directly.
    Ask,
    /// Change the parent only.
    Keep,
    /// Drop conflicting descendants and change the parent.
    Replace,
}

/// The saved choices, independent of installation, chart overrides and runtime fallbacks.
/// An old component-only [preset](Preset) is also a valid mix.
#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Mix {
    #[serde(skip_serializing_if = "Option::is_none")]
    base: Option<String>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    components: BTreeMap<Component, String>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    parts: BTreeMap<Part, String>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    variants: BTreeMap<Part, BTreeMap<Variant, String>>,
}

impl From<Preset> for Mix {
    fn from(preset: Preset) -> Self {
        Self {
            components: preset.components,
            ..Self::default()
        }
    }
}

impl Mix {
    /// Select a base pack with no lower-level overrides.
    pub fn whole(id: &str) -> Self {
        Self {
            base: Some(id.to_owned()),
            ..Self::default()
        }
    }

    /// The explicit selection at this level, even if equal to its parent's.
    pub fn explicit(&self, scope: Scope) -> Option<&str> {
        match scope {
            Scope::Whole => self.base.as_deref(),
            Scope::Component(component) => self.components.get(&component).map(String::as_str),
            Scope::Part(part) => self.parts.get(&part).map(String::as_str),
            Scope::Variant(slot) => self.variants.get(&slot.part)?.get(&slot.variant).map(String::as_str),
        }
    }

    /// The nearest saved choice. A missing installation never changes this result.
    pub fn selected(&self, mut scope: Scope) -> Option<&str> {
        loop {
            if let Some(id) = self.explicit(scope) {
                return Some(id);
            }
            scope = scope.parent()?;
        }
    }

    /// Remove only this choice, restoring inheritance without modifying any descendants.
    pub fn inherit(&mut self, scope: Scope) {
        match scope {
            Scope::Whole => self.base = None,
            Scope::Component(component) => {
                self.components.remove(&component);
            }
            Scope::Part(part) => {
                self.parts.remove(&part);
            }
            Scope::Variant(slot) => {
                if let Some(entries) = self.variants.get_mut(&slot.part) {
                    entries.remove(&slot.variant);
                    if entries.is_empty() {
                        self.variants.remove(&slot.part);
                    }
                }
            }
        }
    }

    /// Explicit component, part and variant selections, including uninstalled packages.
    pub fn overrides(&self) -> impl Iterator<Item = Scope> + '_ {
        let components = self.components.keys().copied().map(Scope::Component);
        let parts = self.parts.keys().copied().map(Scope::Part);
        let variants = self
            .variants
            .iter()
            .flat_map(|(&part, map)| map.keys().map(move |&variant| Scope::Variant(Slot { part, variant })));
        components.chain(parts).chain(variants)
    }

    /// List the choices affected by changing this parent. Selection counts include unloaded packs.
    pub fn conflicts(&self, scope: Scope, id: &str, counts: &impl Occurrences) -> Conflicts {
        let settings: Vec<_> = self
            .overrides()
            .filter(|&child| {
                let mut parent = child.parent();
                while let Some(current) = parent {
                    if current == scope {
                        return self.explicit(child) != Some(id);
                    }
                    parent = current.parent();
                }
                false
            })
            .collect();
        let affected = counts.count_matching(|slot| {
            // A narrower choice already pointing to the new pack stays pinned.
            self.selected(Scope::Variant(slot)) != Some(id) && settings.iter().any(|selection| selection.includes(slot))
        });
        Conflicts { settings, affected }
    }

    /// Set an explicit choice. Selecting the same source as a parent still pins that choice.
    ///
    /// # Errors
    ///
    /// With [`Decision::Ask`], conflicts leave the entire mix unchanged. Cancel by dropping
    /// the request, or apply it again with the user's decision.
    pub fn assign(
        &mut self,
        scope: Scope,
        id: &str,
        decision: Decision,
        counts: &impl Occurrences,
    ) -> Result<(), Conflicts> {
        if decision != Decision::Keep {
            let conflicts = self.conflicts(scope, id, counts);
            if !conflicts.settings.is_empty() && decision == Decision::Ask {
                return Err(conflicts);
            }
            for target in conflicts.settings {
                self.inherit(target);
            }
        }
        let id = id.to_owned();
        match scope {
            Scope::Whole => self.base = Some(id),
            Scope::Component(component) => {
                self.components.insert(component, id);
            }
            Scope::Part(part) => {
                self.parts.insert(part, id);
            }
            Scope::Variant(slot) => {
                self.variants.entry(slot.part).or_default().insert(slot.variant, id);
            }
        }
        Ok(())
    }
}

/// Why a requested asset was not used. No local paths or decoder messages are retained.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Problem {
    /// No pack with this ID is currently installed.
    Uninstalled,
    /// The requested file or variant does not exist in the source.
    Missing,
    /// The declared data did not decode.
    Invalid,
    /// The format or this variant cannot be used on the current playfield.
    Incompatible,
}

/// Which exact asset won, and why any preferred source could not be used.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Resolution {
    /// The actual asset source.
    pub choice: Choice,
    /// The issue with the chart asset if one was specified but failed.
    pub chart_problem: Option<Problem>,
    /// The issue with the selected player pack, if it was tried.
    pub player_problem: Option<Problem>,
}

impl Mix {
    /// Resolve one actual occurrence, not the entire component. `None` means the chart
    /// specifies no custom asset *for this note*. An unrelated note may have its own.
    /// Only probe a player pack when needed. The saved selection is never rewritten.
    pub fn resolve(
        &self,
        slot: Slot,
        chart: Option<Result<(), Problem>>,
        priority: &Priority,
        probe: impl FnOnce(&str, Slot) -> Result<(), Problem>,
    ) -> Resolution {
        let component = slot.part.component();
        let chart_first = priority.for_component(component) == Prefer::Chart;
        let chart_choice = || Choice {
            source: Source::Chart,
            pack: None,
        };
        if chart_first && chart == Some(Ok(())) {
            return Resolution {
                choice: chart_choice(),
                chart_problem: None,
                player_problem: None,
            };
        }
        let player = self.selected(Scope::Variant(slot));
        let result = player.map(|id| probe(id, slot));
        if result == Some(Ok(())) {
            return Resolution {
                choice: Choice {
                    source: Source::Player,
                    pack: player.map(str::to_owned),
                },
                chart_problem: if chart_first { chart.and_then(Result::err) } else { None },
                player_problem: None,
            };
        }
        let choice = if chart == Some(Ok(())) {
            chart_choice()
        } else {
            Choice {
                source: Source::Default,
                pack: None,
            }
        };
        Resolution {
            choice,
            chart_problem: chart.and_then(Result::err),
            player_problem: result.and_then(Result::err),
        }
    }
}
