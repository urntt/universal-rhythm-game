//! Which resources each skin component uses, as VISION's skins and resource packs and resource priority describe
//! them.
//!
//! A [`Preset`] mixes resource packs by [`Component`], for example the notes from one skin, the judgement text from
//! another and the hit sounds from a sound pack. [`Assignments`] say which preset applies: one set for a chart comes
//! first, then one set for its playfield, then the global one. When the chart and the preset both have a component,
//! the [`Priority`] decides: the chart first, the player first, or a choice per component. A component that neither
//! has uses the built-in default, so a chart missing a resource still opens.
//!
//! ```
//! use std::collections::{BTreeMap, BTreeSet};
//! use urg_resources::skin::{Component, Pack, Preset, Priority, Source, resolve};
//!
//! let packs = BTreeMap::from([
//!     ("blue".to_owned(), Pack::new([Component::Notes, Component::JudgementText])),
//!     ("clicks".to_owned(), Pack::new([Component::HitSounds])),
//! ]);
//! let mut preset = Preset::default();
//! preset.components.insert(Component::Notes, "blue".into());
//! preset.components.insert(Component::HitSounds, "clicks".into());
//! let chart = BTreeSet::from([Component::Notes]);
//!
//! let choices = resolve(&chart, Some(&preset), &packs, &Priority::default());
//! assert_eq!(choices[&Component::Notes].source, Source::Chart);
//! assert_eq!(choices[&Component::HitSounds].pack.as_deref(), Some("clicks"));
//! assert_eq!(choices[&Component::Hud].source, Source::Default);
//! ```

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

/// A part of the game a skin or resource pack can change.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Component {
    /// Tap, Hold, Slide, Touch, Drag and Flick notes.
    Notes,
    /// Notes that look different on purpose, such as Break and EX notes.
    SpecialNotes,
    /// Slide arrows, path textures and the lines that join notes.
    Tracks,
    /// Rings, keys, judgement lines and touch areas.
    JudgementAreas,
    /// Judgement text, its colours and the Fast and Late marks.
    JudgementText,
    /// Hit, particle, explosion, firework and combo effects.
    Effects,
    /// Hit sounds and the sounds played for a judgement.
    HitSounds,
    /// Score, combo, progress bar and the layout of what is shown while playing.
    Hud,
    /// Fonts for judgements and numbers.
    Fonts,
    /// Menus, controls, interface fonts, backgrounds, colours, page transitions and interface sounds.
    Theme,
}

impl Component {
    /// Every component, in a fixed order.
    pub const ALL: [Component; 10] = [
        Self::Notes,
        Self::SpecialNotes,
        Self::Tracks,
        Self::JudgementAreas,
        Self::JudgementText,
        Self::Effects,
        Self::HitSounds,
        Self::Hud,
        Self::Fonts,
        Self::Theme,
    ];

    /// Whether a chart may bring its own resources for this component. The app theme belongs to the player alone.
    pub fn may_come_from_chart(self) -> bool {
        self != Self::Theme
    }
}

/// An installed skin or resource pack, by what it provides.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Pack {
    /// The components it has resources for.
    pub provides: BTreeSet<Component>,
}

impl Pack {
    /// A pack with resources for `components`.
    pub fn new(components: impl IntoIterator<Item = Component>) -> Self {
        Self {
            provides: components.into_iter().collect(),
        }
    }
}

/// A player's mix of resource packs, saved under a name.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Preset {
    /// The pack to take each component from, by pack ID. Components not listed use the built-in default.
    #[serde(default)]
    pub components: BTreeMap<Component, String>,
}

impl Preset {
    /// A preset that takes every component `pack` provides from it.
    pub fn whole(pack_id: &str, pack: &Pack) -> Self {
        Self {
            components: pack
                .provides
                .iter()
                .map(|&component| (component, pack_id.to_owned()))
                .collect(),
        }
    }
}

/// Which preset applies where. A chart's own choice comes first, then its playfield's, then the global one.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Assignments {
    /// The preset used when nothing more specific is set.
    #[serde(default)]
    pub global: Option<String>,
    /// Presets by playfield, such as `ring` or `falling`.
    #[serde(default)]
    pub playfields: BTreeMap<String, String>,
    /// Presets by chart ID.
    #[serde(default)]
    pub charts: BTreeMap<String, String>,
}

impl Assignments {
    /// The name of the preset for a chart played on `playfield`, or `None` for the built-in skin.
    pub fn preset_for(&self, chart: Option<&str>, playfield: &str) -> Option<&str> {
        chart
            .and_then(|chart| self.charts.get(chart))
            .or_else(|| self.playfields.get(playfield))
            .or(self.global.as_ref())
            .map(String::as_str)
    }
}

/// Whose resources to use first when the chart and the player's preset both have a component.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Prefer {
    /// The resources the charter shipped with the chart, keeping the chart's design.
    #[default]
    Chart,
    /// The player's skin and sound packs, keeping what the player is used to.
    Player,
}

/// The resource priority: one preference for every component, with exceptions per component.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Priority {
    /// The preference for components without an exception. The chart first by default.
    #[serde(default)]
    pub prefer: Prefer,
    /// Exceptions by component.
    #[serde(default)]
    pub components: BTreeMap<Component, Prefer>,
}

/// The three priority strategies VISION names.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Strategy {
    /// The chart first for every component.
    ChartFirst,
    /// The player first for every component.
    PlayerFirst,
    /// Chosen per component.
    Custom,
}

impl Priority {
    /// The priority for one of the two whole strategies, with no exceptions.
    pub fn whole(prefer: Prefer) -> Self {
        Self {
            prefer,
            components: BTreeMap::new(),
        }
    }

    /// The preference for `component`.
    pub fn for_component(&self, component: Component) -> Prefer {
        self.components.get(&component).copied().unwrap_or(self.prefer)
    }

    /// Which strategy this is, to show in the settings: custom when any exception differs from the preference.
    pub fn strategy(&self) -> Strategy {
        if self.components.values().any(|&prefer| prefer != self.prefer) {
            Strategy::Custom
        } else if self.prefer == Prefer::Chart {
            Strategy::ChartFirst
        } else {
            Strategy::PlayerFirst
        }
    }
}

/// Where a component's resources come from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Source {
    /// The chart's own resources.
    Chart,
    /// A pack from the player's preset.
    Player,
    /// The built-in default.
    Default,
}

/// The source chosen for one component.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Choice {
    /// Where its resources come from.
    pub source: Source,
    /// The pack ID, for [`Source::Player`].
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pack: Option<String>,
}

/// The source for every component.
///
/// `chart` lists the components the chart has its own resources for; the theme is never taken from a chart.
/// `preset` is the player's preset, if one applies; a preset entry whose pack is not installed, or does not provide
/// that component, counts as missing. A component that neither has uses the built-in default.
pub fn resolve(
    chart: &BTreeSet<Component>,
    preset: Option<&Preset>,
    packs: &BTreeMap<String, Pack>,
    priority: &Priority,
) -> BTreeMap<Component, Choice> {
    Component::ALL
        .into_iter()
        .map(|component| {
            let from_chart = component.may_come_from_chart() && chart.contains(&component);
            let from_player = preset
                .and_then(|preset| preset.components.get(&component))
                .filter(|id| packs.get(*id).is_some_and(|pack| pack.provides.contains(&component)));
            let chart_choice = || {
                from_chart.then_some(Choice {
                    source: Source::Chart,
                    pack: None,
                })
            };
            let player_choice = || {
                from_player.map(|id| Choice {
                    source: Source::Player,
                    pack: Some(id.clone()),
                })
            };
            let choice = match priority.for_component(component) {
                Prefer::Chart => chart_choice().or_else(player_choice),
                Prefer::Player => player_choice().or_else(chart_choice),
            };
            (
                component,
                choice.unwrap_or(Choice {
                    source: Source::Default,
                    pack: None,
                }),
            )
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn packs() -> BTreeMap<String, Pack> {
        BTreeMap::from([
            (
                "a".to_owned(),
                Pack::new([Component::Notes, Component::Tracks, Component::Theme]),
            ),
            ("b".to_owned(), Pack::new([Component::JudgementText])),
            ("c".to_owned(), Pack::new([Component::HitSounds])),
        ])
    }

    fn preset() -> Preset {
        let mut preset = Preset::whole("a", &packs()["a"]);
        preset.components.insert(Component::JudgementText, "b".into());
        preset.components.insert(Component::HitSounds, "c".into());
        preset
    }

    #[test]
    fn a_preset_mixes_packs_by_component() {
        let choices = resolve(&BTreeSet::new(), Some(&preset()), &packs(), &Priority::default());
        assert_eq!(choices[&Component::Notes].pack.as_deref(), Some("a"));
        assert_eq!(choices[&Component::JudgementText].pack.as_deref(), Some("b"));
        assert_eq!(choices[&Component::HitSounds].pack.as_deref(), Some("c"));
        assert_eq!(choices[&Component::Effects].source, Source::Default);
        assert_eq!(choices.len(), Component::ALL.len());
    }

    #[test]
    fn chart_first_and_player_first_decide_shared_components() {
        let chart = BTreeSet::from([Component::Notes, Component::Effects]);
        let chart_first = resolve(&chart, Some(&preset()), &packs(), &Priority::whole(Prefer::Chart));
        assert_eq!(chart_first[&Component::Notes].source, Source::Chart);
        assert_eq!(chart_first[&Component::Tracks].source, Source::Player);
        let player_first = resolve(&chart, Some(&preset()), &packs(), &Priority::whole(Prefer::Player));
        assert_eq!(player_first[&Component::Notes].source, Source::Player);
        assert_eq!(player_first[&Component::Effects].source, Source::Chart);
    }

    #[test]
    fn custom_priority_chooses_per_component() {
        let chart = BTreeSet::from([Component::Notes, Component::Tracks]);
        let mut priority = Priority::whole(Prefer::Player);
        priority.components.insert(Component::Tracks, Prefer::Chart);
        assert_eq!(priority.strategy(), Strategy::Custom);
        let choices = resolve(&chart, Some(&preset()), &packs(), &priority);
        assert_eq!(choices[&Component::Notes].source, Source::Player);
        assert_eq!(choices[&Component::Tracks].source, Source::Chart);
        priority.components.insert(Component::Tracks, Prefer::Player);
        assert_eq!(priority.strategy(), Strategy::PlayerFirst);
        assert_eq!(Priority::default().strategy(), Strategy::ChartFirst);
    }

    #[test]
    fn missing_packs_and_chart_themes_fall_back() {
        let mut preset = preset();
        preset.components.insert(Component::Hud, "gone".into());
        preset.components.insert(Component::Fonts, "b".into());
        let chart = BTreeSet::from([Component::Theme]);
        let choices = resolve(&chart, Some(&preset), &packs(), &Priority::default());
        assert_eq!(choices[&Component::Hud].source, Source::Default);
        assert_eq!(choices[&Component::Fonts].source, Source::Default);
        assert_eq!(choices[&Component::Theme].pack.as_deref(), Some("a"));
        let none = resolve(&chart, None, &packs(), &Priority::default());
        assert_eq!(none[&Component::Theme].source, Source::Default);
    }

    #[test]
    fn chart_presets_beat_playfield_and_global_ones() {
        let assignments = Assignments {
            global: Some("g".into()),
            playfields: BTreeMap::from([("ring".to_owned(), "r".to_owned())]),
            charts: BTreeMap::from([("song".to_owned(), "s".to_owned())]),
        };
        assert_eq!(assignments.preset_for(Some("song"), "ring"), Some("s"));
        assert_eq!(assignments.preset_for(Some("other"), "ring"), Some("r"));
        assert_eq!(assignments.preset_for(None, "falling"), Some("g"));
        assert_eq!(Assignments::default().preset_for(Some("song"), "ring"), None);
    }

    #[test]
    fn choices_read_as_json() {
        let choices = resolve(&BTreeSet::new(), Some(&preset()), &packs(), &Priority::default());
        let text = serde_json::to_string(&choices).unwrap_or_default();
        assert!(text.contains(r#""notes":{"source":"player","pack":"a"}"#));
        assert!(text.contains(r#""hud":{"source":"default"}"#));
        let priority: Priority =
            serde_json::from_str(r#"{"prefer":"player","components":{"hud":"chart"}}"#).unwrap_or_default();
        assert_eq!(priority.for_component(Component::Hud), Prefer::Chart);
    }
}
