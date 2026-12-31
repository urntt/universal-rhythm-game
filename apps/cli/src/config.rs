//! Conversion settings from a TOML config file, and named presets inside it.
//!
//! Settings are layered: the built-in defaults, then the file's `[convert]` table, then the chosen
//! `[presets.<name>]` table, then the flags given on the command line. Each layer only sets the values it names.

use std::collections::BTreeMap;
use std::path::Path;

use anyhow::{Context, Result, bail};
use serde::Deserialize;
use urg_converter::{
    BreakLayout, DragMapping, FireworkLayout, FlickMapping, LaneSource, MineLayout, Options, SlideFlickLayout,
    StarLayout, Strategy, TouchLayout,
};

use crate::batch::Existing;
use crate::naming::NameTemplate;
use crate::{
    BreaksArg, DragsArg, FireworksArg, FlicksArg, LanesArg, MinesArg, MirrorArg, Mods, NotesArg, SlideFlicksArg,
    StarsArg, StrategyArg, TouchesArg,
};

/// Conversion settings. A value that is not set falls back to the layer below.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "kebab-case")]
pub struct Settings {
    pub strategy: Option<StrategyArg>,
    pub lanes: Option<LanesArg>,
    pub lane_width: Option<f64>,
    pub drags: Option<DragsArg>,
    pub flicks: Option<FlicksArg>,
    pub touches: Option<TouchesArg>,
    pub stars: Option<StarsArg>,
    pub fireworks: Option<FireworksArg>,
    pub breaks: Option<BreaksArg>,
    pub slide_flicks: Option<SlideFlicksArg>,
    pub mines: Option<MinesArg>,
    /// Only used by `urg batch convert`.
    pub existing: Option<Existing>,
    /// The output name template. Only used by `urg batch convert`.
    pub name: Option<NameTemplate>,
    pub mirror: Option<MirrorArg>,
    pub rotate: Option<i32>,
    pub random: Option<u64>,
    pub shuffle: Option<u64>,
    pub phrase_shuffle: Option<u64>,
    pub notes: Option<NotesArg>,
    pub random_types: Option<u64>,
    pub line_sway: Option<u64>,
    pub dynamic_speed: Option<u64>,
}

impl Settings {
    /// Takes every value this layer sets, and the rest from `below`.
    #[must_use]
    pub fn over(self, below: Self) -> Self {
        Self {
            strategy: self.strategy.or(below.strategy),
            lanes: self.lanes.or(below.lanes),
            lane_width: self.lane_width.or(below.lane_width),
            drags: self.drags.or(below.drags),
            flicks: self.flicks.or(below.flicks),
            touches: self.touches.or(below.touches),
            stars: self.stars.or(below.stars),
            fireworks: self.fireworks.or(below.fireworks),
            breaks: self.breaks.or(below.breaks),
            slide_flicks: self.slide_flicks.or(below.slide_flicks),
            mines: self.mines.or(below.mines),
            existing: self.existing.or(below.existing),
            name: self.name.or(below.name),
            mirror: self.mirror.or(below.mirror),
            rotate: self.rotate.or(below.rotate),
            random: self.random.or(below.random),
            shuffle: self.shuffle.or(below.shuffle),
            phrase_shuffle: self.phrase_shuffle.or(below.phrase_shuffle),
            notes: self.notes.or(below.notes),
            random_types: self.random_types.or(below.random_types),
            line_sway: self.line_sway.or(below.line_sway),
            dynamic_speed: self.dynamic_speed.or(below.dynamic_speed),
        }
    }

    /// The converter options, with the defaults of the chosen strategy for values no layer set.
    pub fn options(&self) -> Options {
        let strategy = self.strategy.map_or(Strategy::default(), |strategy| match strategy {
            StrategyArg::Strict => Strategy::Strict,
            StrategyArg::BestEffort => Strategy::BestEffort,
            StrategyArg::Gameplay => Strategy::Gameplay,
            StrategyArg::Presentation => Strategy::Presentation,
        });
        let defaults = Options::from(strategy);
        Options {
            strategy,
            lanes: self.lanes.map_or(defaults.lanes, |lanes| match lanes {
                LanesArg::Screen => LaneSource::Screen,
                LanesArg::Line => LaneSource::Line,
            }),
            lane_width: self.lane_width.or(defaults.lane_width),
            drags: self.drags.map_or(defaults.drags, |drags| match drags {
                DragsArg::Slide => DragMapping::Slide,
                DragsArg::Tap => DragMapping::Tap,
            }),
            flicks: self.flicks.map_or(defaults.flicks, |flicks| match flicks {
                FlicksArg::BreakEx => FlickMapping::BreakEx,
                FlicksArg::Break => FlickMapping::Break,
                FlicksArg::Ex => FlickMapping::Ex,
                FlicksArg::Tap => FlickMapping::Tap,
            }),
            touches: self.touches.map_or(defaults.touches, |touches| match touches {
                TouchesArg::Hover => TouchLayout::Hover,
                TouchesArg::Converge => TouchLayout::Converge,
                TouchesArg::Line => TouchLayout::Line,
            }),
            stars: self.stars.map_or(defaults.stars, |stars| match stars {
                StarsArg::Plain => StarLayout::Plain,
                StarsArg::Spin => StarLayout::Spin,
            }),
            fireworks: self.fireworks.map_or(defaults.fireworks, |fireworks| match fireworks {
                FireworksArg::None => FireworkLayout::None,
                FireworksArg::Lines => FireworkLayout::Lines,
            }),
            breaks: self.breaks.map_or(defaults.breaks, |breaks| match breaks {
                BreaksArg::Marker => BreakLayout::Marker,
                BreaksArg::Flick => BreakLayout::Flick,
            }),
            slide_flicks: self.slide_flicks.map_or(defaults.slide_flicks, |flicks| match flicks {
                SlideFlicksArg::None => SlideFlickLayout::None,
                SlideFlicksArg::Head => SlideFlickLayout::Head,
                SlideFlicksArg::End => SlideFlickLayout::End,
            }),
            // Gray fake mines are for the player's preview (D828); a written chart drops its mines unless asked for
            // noise areas (D830).
            mines: self.mines.map_or(defaults.mines, |mines| match mines {
                MinesArg::Drop => MineLayout::Drop,
                MinesArg::Block => MineLayout::Block,
            }),
        }
    }

    /// The mirror, rotation, random transform, shuffles, note change and random note types to make after converting.
    pub fn mods(&self) -> Mods {
        Mods {
            mirror: self.mirror,
            rotate: self.rotate,
            random: self.random,
            shuffle: self.shuffle,
            phrase_shuffle: self.phrase_shuffle,
            notes: self.notes,
            random_types: self.random_types,
            line_sway: self.line_sway,
            dynamic_speed: self.dynamic_speed,
        }
    }

    fn check(&self, table: &str) -> Result<()> {
        if let Some(width) = self.lane_width
            && !(width.is_finite() && width > 0.0)
        {
            bail!("{table}: lane-width must be a positive number, not {width}");
        }
        Ok(())
    }
}

/// The contents of a config file.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
    /// Settings used by every conversion.
    #[serde(default)]
    pub convert: Settings,
    /// Named settings picked with `--preset`.
    #[serde(default)]
    pub presets: BTreeMap<String, Settings>,
}

impl Config {
    /// Parses a config file's text.
    pub fn parse(text: &str) -> Result<Self> {
        let config: Self = toml::from_str(text)?;
        config.convert.check("[convert]")?;
        for (name, preset) in &config.presets {
            preset.check(&format!("[presets.{name}]"))?;
        }
        Ok(config)
    }

    /// Reads a config file.
    pub fn read(path: &Path) -> Result<Self> {
        let text = std::fs::read_to_string(path).with_context(|| format!("cannot read {}", path.display()))?;
        Self::parse(&text).with_context(|| format!("{} is not a valid urg config file", path.display()))
    }

    /// Layers `flags` over the chosen preset and the `[convert]` table.
    pub fn resolve(&self, preset: Option<&str>, flags: Settings) -> Result<Settings> {
        let preset = match preset {
            None => Settings::default(),
            Some(name) => match self.presets.get(name) {
                Some(preset) => preset.clone(),
                None if self.presets.is_empty() => bail!("unknown preset `{name}`: the config file has no presets"),
                None => {
                    let names: Vec<&str> = self.presets.keys().map(String::as_str).collect();
                    bail!("unknown preset `{name}`; the config file has {}", names.join(", "))
                }
            },
        };
        Ok(flags.over(preset).over(self.convert.clone()))
    }
}

/// Resolves the settings of one command from its flags and, when given, a config file and preset.
pub fn settings(config: Option<&Path>, preset: Option<&str>, flags: Settings) -> Result<Settings> {
    match config {
        Some(path) => Config::read(path)?.resolve(preset, flags),
        None if preset.is_some() => bail!("--preset needs a config file; pass --config or set URG_CONFIG"),
        None => Ok(flags),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FILE: &str = r#"
[convert]
strategy = "strict"
flicks = "tap"

[presets.phira]
lanes = "line"
lane-width = 150
flicks = "ex"
existing = "skip"
name = "{artist}/{title}"
"#;

    #[test]
    fn flags_override_the_preset_and_the_preset_overrides_the_file() -> Result<()> {
        let config = Config::parse(FILE)?;
        let flags = Settings {
            flicks: Some(FlicksArg::Break),
            ..Settings::default()
        };
        let settings = config.resolve(Some("phira"), flags)?;
        let options = settings.options();
        assert_eq!(options.strategy, Strategy::Strict);
        assert_eq!(options.lanes, LaneSource::Line);
        assert_eq!(options.lane_width, Some(150.0));
        assert_eq!(options.flicks, FlickMapping::Break);
        assert_eq!(
            options.drags,
            DragMapping::Slide,
            "unset values keep the built-in default"
        );
        assert_eq!(settings.existing, Some(Existing::Skip));
        assert_eq!(
            settings.name.map(|name| name.to_string()).as_deref(),
            Some("{artist}/{title}")
        );

        let without_preset = config.resolve(None, Settings::default())?.options();
        assert_eq!(without_preset.flicks, FlickMapping::Tap);
        assert_eq!(without_preset.lanes, LaneSource::Screen);
        Ok(())
    }

    #[test]
    fn a_strategy_from_one_layer_sets_the_defaults_of_the_others() -> Result<()> {
        let config = Config::parse("[convert]\nstars = \"plain\"\n\n[presets.show]\nstrategy = \"presentation\"\n")?;
        let options = config.resolve(Some("show"), Settings::default())?.options();
        assert_eq!(options.strategy, Strategy::Presentation);
        assert_eq!(
            options.stars,
            StarLayout::Plain,
            "a value set in any layer wins over the strategy"
        );
        assert_eq!(options.touches, TouchLayout::Converge);
        assert_eq!(options.fireworks, FireworkLayout::Lines);
        assert_eq!(options.breaks, BreakLayout::Marker);
        let flicks = Config::parse("[convert]\nbreaks = \"flick\"\n")?;
        assert_eq!(
            flicks.resolve(None, Settings::default())?.options().breaks,
            BreakLayout::Flick
        );
        let ends = Config::parse("[convert]\nslide-flicks = \"end\"\n")?;
        assert_eq!(
            ends.resolve(None, Settings::default())?.options().slide_flicks,
            SlideFlickLayout::End
        );
        let gameplay = Settings {
            strategy: Some(StrategyArg::Gameplay),
            ..Settings::default()
        };
        assert_eq!(gameplay.options().touches, TouchLayout::Line);
        Ok(())
    }

    #[test]
    fn mistakes_in_the_file_are_reported() {
        let unknown_key = Config::parse("[convert]\nlane-widht = 150\n").unwrap_err();
        assert!(format!("{unknown_key:#}").contains("lane-widht"));
        let bad_value = Config::parse("[convert]\nflicks = \"slide\"\n").unwrap_err();
        assert!(format!("{bad_value:#}").contains("slide"));
        let bad_width = Config::parse("[presets.wide]\nlane-width = -3\n").unwrap_err();
        assert!(format!("{bad_width:#}").contains("[presets.wide]"));
        let bad_name = Config::parse("[convert]\nname = \"{nope}\"\n").unwrap_err();
        assert!(format!("{bad_name:#}").contains("{nope}"));
    }

    #[test]
    fn unknown_presets_list_the_known_ones() {
        let error = Config::parse(FILE)
            .and_then(|config| config.resolve(Some("osu"), Settings::default()))
            .unwrap_err();
        assert!(error.to_string().contains("phira"));
        let error = settings(None, Some("phira"), Settings::default()).unwrap_err();
        assert!(error.to_string().contains("--config"));
    }

    #[test]
    fn presets_can_mirror_rotate_and_change_notes() -> Result<()> {
        let config = Config::parse(
            "[presets.practice]\nmirror = \"up-down\"\nrotate = -1\nrandom = 7\nshuffle = 9\nnotes = \"all-ex\"\n\
             random-types = 4\nphrase-shuffle = 5\nline-sway = 6\ndynamic-speed = 8\n",
        )?;
        let settings = config.resolve(Some("practice"), Settings::default())?;
        assert_eq!(
            settings.mods(),
            Mods {
                mirror: Some(MirrorArg::UpDown),
                rotate: Some(-1),
                random: Some(7),
                shuffle: Some(9),
                phrase_shuffle: Some(5),
                notes: Some(NotesArg::AllEx),
                random_types: Some(4),
                line_sway: Some(6),
                dynamic_speed: Some(8),
            }
        );
        assert_eq!(Settings::default().mods(), Mods::default());
        Ok(())
    }
}
