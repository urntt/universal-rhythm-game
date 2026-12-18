//! Judgment presets a player makes, saves and shares: the rules of each playstyle under one name.
//!
//! A [`Preset`] holds how each kind of ring note is played, the ring judge mode and strictness, how wide the windows
//! of each playstyle are, which kinds of judgment-line notes are played for the player, and how far a touch may land
//! from its area. It is plain data, written as JSON with a
//! [`FORMAT`] number, so a player can copy it to another device or give it to someone else. [`Preset::check`] lists
//! what is out of range before the preset is used, and [`Preset::from_json`] refuses a preset from a newer format.
//!
//! The built-in rules stay free to combine without a preset: a preset only records one combination. Rules that a
//! chart designer writes into note templates are not presets.
//!
//! ```
//! use urg_gameplay::presets::Preset;
//!
//! let mut preset = Preset::named("Relaxed");
//! preset.ring.windows = 1.5;
//! let shared = preset.to_json();
//! let read = Preset::from_json(&shared).unwrap();
//! assert_eq!(read, preset);
//! assert!(read.check().is_empty());
//! assert_eq!(read.ring.rules().windows, 1.5);
//! ```

use crate::falling::{AutoKinds, Limits};
use crate::history::Playfield;
use crate::mods::Mod;
use crate::ring::{ButtonScheme, JudgeMode, Rules, Schemes, SlideScheme, Strictness, TouchScheme};

/// The format number written into every preset. A preset with a higher number comes from a newer URG.
pub const FORMAT: u32 = 1;

/// The longest name a preset may have, in characters.
pub const MAX_NAME_LENGTH: usize = 64;

/// The narrowest window scale a preset may set: half as wide as the built-in windows.
pub const MIN_WINDOWS: f64 = 0.5;

/// The widest window scale a preset may set: twice as wide as the built-in windows.
pub const MAX_WINDOWS: f64 = 2.0;

/// The smallest touch area scale a preset may set.
pub const MIN_AREA: f64 = 0.5;

/// The largest touch area scale a preset may set.
pub const MAX_AREA: f64 = 2.0;

/// A player's judgment preset.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Preset {
    /// The format the preset was written in; [`FORMAT`] for presets this version writes.
    pub format: u32,
    /// The name shown to players.
    pub name: String,
    /// The rules of the ring playstyle.
    pub ring: RingRules,
    /// The rules of the judgment-line playstyle.
    pub falling: FallingRules,
    /// How large each touch area is against its drawn size, the spatial tolerance of Touches. It multiplies the
    /// area scale of the device's touch calibration, so the calibration fits the screen and the preset sets the
    /// rule. On the ring it scales the finger radius ([`Preset::finger_radius`]).
    pub touch_area: f64,
}

impl Default for Preset {
    fn default() -> Self {
        Self {
            format: FORMAT,
            name: String::new(),
            ring: RingRules::default(),
            falling: FallingRules::default(),
            touch_area: 1.0,
        }
    }
}

/// The ring rules of a [`Preset`].
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct RingRules {
    /// The judge mode.
    pub mode: JudgeMode,
    /// How strictly grades are kept.
    pub strictness: Strictness,
    /// How many times as wide every window is, as [`Rules::windows`].
    pub windows: f64,
    /// How Taps, Holds and slide heads are played.
    pub buttons: ButtonScheme,
    /// How Touches and Touch Holds are played. A new preset follows them by key; playing them automatically is
    /// left for the player to pick.
    pub touch: TouchScheme,
    /// How slide paths are played. A new preset follows them by key, for the same reason.
    pub slide: SlideScheme,
    /// Whether a slide path followed by area may skip one area, as [`Rules::is_slide_skipping`] (D313). On by
    /// default, as MajdataPlay has it; a preset saved before it reads as on.
    pub is_slide_skipping: bool,
}

impl Default for RingRules {
    fn default() -> Self {
        let rules = Rules::default();
        Self {
            mode: rules.mode,
            strictness: rules.strictness,
            windows: rules.windows,
            buttons: ButtonScheme::default(),
            touch: TouchScheme::Keys,
            slide: SlideScheme::Keys,
            is_slide_skipping: rules.is_slide_skipping,
        }
    }
}

impl RingRules {
    /// The rules to give [`crate::ring::KeyJudge::with_rules`].
    #[must_use]
    pub fn rules(&self) -> Rules {
        Rules {
            mode: self.mode,
            strictness: self.strictness,
            windows: self.windows,
            is_slide_skipping: self.is_slide_skipping,
        }
    }

    /// The schemes to give [`crate::ring::KeyJudge::with_rules`].
    #[must_use]
    pub fn schemes(&self) -> Schemes {
        Schemes {
            buttons: self.buttons,
            touch: self.touch,
            slide: self.slide,
        }
    }
}

/// The judgment-line rules of a [`Preset`].
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct FallingRules {
    /// How many times as wide the Perfect, Good and Bad windows are against Phira's, as [`Limits::scaled`].
    pub windows: f64,
    /// The kinds of notes played for the player, as [`crate::falling::KeyJudge::with_auto`] (D279). A new preset
    /// plays none of them for the player.
    #[serde(skip_serializing_if = "AutoKinds::is_none")]
    pub auto: AutoKinds,
}

impl Default for FallingRules {
    fn default() -> Self {
        Self {
            windows: 1.0,
            auto: AutoKinds::NONE,
        }
    }
}

impl FallingRules {
    /// The limits to give [`crate::falling::KeyJudge::with_limits`].
    #[must_use]
    pub fn limits(&self) -> Limits {
        Limits::PHIRA.scaled(self.windows)
    }
}

/// A setting of a [`Preset`] that is out of range.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Problem {
    /// The name is empty, only spaces or longer than [`MAX_NAME_LENGTH`].
    Name,
    /// The ring window scale is not between [`MIN_WINDOWS`] and [`MAX_WINDOWS`].
    RingWindows,
    /// The judgment-line window scale is not between [`MIN_WINDOWS`] and [`MAX_WINDOWS`].
    FallingWindows,
    /// The touch area scale is not between [`MIN_AREA`] and [`MAX_AREA`].
    TouchArea,
}

/// Why a shared preset could not be read.
#[derive(Debug, thiserror::Error)]
pub enum PresetError {
    /// The text is not a preset.
    #[error("not a judgment preset: {0}")]
    Json(#[from] serde_json::Error),
    /// The preset comes from a newer format than this version reads.
    #[error("the judgment preset uses format {0}, newer than {FORMAT}")]
    Newer(u32),
}

impl Preset {
    /// A preset with the built-in rules, named `name`.
    #[must_use]
    pub fn named(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            ..Self::default()
        }
    }

    /// What is out of range, in the order of [`Problem`]; empty when the preset can be used.
    #[must_use]
    pub fn check(&self) -> Vec<Problem> {
        let mut problems = Vec::new();
        if self.name.trim().is_empty() || self.name.chars().count() > MAX_NAME_LENGTH {
            problems.push(Problem::Name);
        }
        if !(MIN_WINDOWS..=MAX_WINDOWS).contains(&self.ring.windows) {
            problems.push(Problem::RingWindows);
        }
        if !(MIN_WINDOWS..=MAX_WINDOWS).contains(&self.falling.windows) {
            problems.push(Problem::FallingWindows);
        }
        if !(MIN_AREA..=MAX_AREA).contains(&self.touch_area) {
            problems.push(Problem::TouchArea);
        }
        problems
    }

    /// The mods a run with this preset on `playfield` records in its history (D283), so whether it counts toward
    /// the personal best follows from the mod list alone: on the ring, a stricter level, windows and touch areas
    /// that are not 1 and the Touches or slide paths played for the player; on judgment lines, windows that are not
    /// 1 and the kinds of notes played for the player. A built-in preset records none.
    #[must_use]
    pub fn mods(&self, playfield: Playfield) -> Vec<Mod> {
        let mut mods = Vec::new();
        match playfield {
            Playfield::Ring => {
                if self.ring.strictness != Strictness::Normal {
                    mods.push(Mod::Strict {
                        level: self.ring.strictness,
                    });
                }
                if (self.ring.windows - 1.0).abs() > f64::EPSILON {
                    mods.push(Mod::Windows {
                        scale: self.ring.windows,
                    });
                }
                if (self.touch_area - 1.0).abs() > f64::EPSILON {
                    mods.push(Mod::TouchArea { scale: self.touch_area });
                }
                let touches = self.ring.touch == TouchScheme::Auto;
                let slides = self.ring.slide == SlideScheme::Auto;
                if touches || slides {
                    mods.push(Mod::RingAuto { touches, slides });
                }
            }
            Playfield::Lines => {
                if (self.falling.windows - 1.0).abs() > f64::EPSILON {
                    mods.push(Mod::Windows {
                        scale: self.falling.windows,
                    });
                }
                // The touch judge of judgment lines takes the area scale too (D315).
                if (self.touch_area - 1.0).abs() > f64::EPSILON {
                    mods.push(Mod::TouchArea { scale: self.touch_area });
                }
                if !self.falling.auto.is_none() {
                    mods.push(Mod::AutoNotes {
                        kinds: self.falling.auto,
                    });
                }
            }
        }
        mods
    }

    /// The area scale to judge Touches with on a device whose touch calibration has `calibrated`.
    #[must_use]
    pub fn area_scale(&self, calibrated: f64) -> f64 {
        calibrated * self.touch_area
    }

    /// The finger radius to judge ring charts played on a touch screen with (D308), on a device whose touch
    /// calibration has `calibrated`: [`FINGER_RADIUS`](crate::ring::touch::FINGER_RADIUS) scaled by
    /// [`Preset::area_scale`], so a larger area lets a finger reach areas further from its center.
    #[must_use]
    pub fn finger_radius(&self, calibrated: f64) -> f64 {
        crate::ring::touch::FINGER_RADIUS * self.area_scale(calibrated)
    }

    /// The preset as JSON to save or share, with [`FORMAT`] as its format.
    #[must_use]
    pub fn to_json(&self) -> String {
        let preset = Self {
            format: FORMAT,
            ..self.clone()
        };
        serde_json::to_string(&preset).unwrap_or_default()
    }

    /// Reads a saved or shared preset. Settings it leaves out take the built-in rules, and fields this version does
    /// not know are skipped, so a preset from an older version still reads.
    ///
    /// # Errors
    ///
    /// Returns [`PresetError::Json`] for text that is not a preset, and [`PresetError::Newer`] for a preset whose
    /// format is above [`FORMAT`].
    pub fn from_json(text: &str) -> Result<Self, PresetError> {
        let preset: Self = serde_json::from_str(text)?;
        if preset.format > FORMAT {
            return Err(PresetError::Newer(preset.format));
        }
        Ok(preset)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mods;

    #[test]
    fn a_preset_records_its_rules_as_mods() {
        let mut preset = Preset::named("Mine");
        assert!(preset.mods(Playfield::Ring).is_empty() && preset.mods(Playfield::Lines).is_empty());
        preset.ring.strictness = Strictness::Gachi;
        preset.ring.slide = SlideScheme::Auto;
        preset.touch_area = 1.5;
        preset.falling.auto.drag = true;
        let ring = preset.mods(Playfield::Ring);
        assert_eq!(
            ring,
            [
                Mod::Strict {
                    level: Strictness::Gachi
                },
                Mod::TouchArea { scale: 1.5 },
                Mod::RingAuto {
                    touches: false,
                    slides: true
                },
            ]
        );
        assert_eq!(mods::best_blockers(&ring), [1, 2]);
        assert!(mods::plays_slides(&ring) && !mods::plays_touches(&ring));
        let lines = preset.mods(Playfield::Lines);
        assert_eq!(lines[0], Mod::TouchArea { scale: 1.5 });
        assert_eq!(mods::auto_kinds(&lines), preset.falling.auto);
        assert_eq!(mods::best_blockers(&lines), [0, 1]);
    }

    #[test]
    fn a_new_preset_has_the_built_in_rules_and_plays_by_key() {
        let preset = Preset::named("Mine");
        assert!(preset.check().is_empty());
        assert_eq!(preset.ring.rules(), Rules::default());
        assert_eq!(preset.ring.schemes().touch, TouchScheme::Keys);
        assert_eq!(preset.ring.schemes().slide, SlideScheme::Keys);
        assert_eq!(preset.falling.limits(), Limits::PHIRA);
        assert!((preset.area_scale(1.2) - 1.2).abs() < 1e-12);
        assert!((preset.finger_radius(1.0) - crate::ring::touch::FINGER_RADIUS).abs() < 1e-12);
        let wide = Preset {
            touch_area: 1.5,
            ..preset
        };
        assert!((wide.finger_radius(2.0) - crate::ring::touch::FINGER_RADIUS * 3.0).abs() < 1e-12);
    }

    #[test]
    fn a_shared_preset_reads_back_the_same() {
        let preset = Preset {
            name: "GACHI wide".into(),
            ring: RingRules {
                mode: JudgeMode::Classic,
                strictness: Strictness::Gachi,
                windows: 1.25,
                buttons: ButtonScheme::AnyKey,
                touch: TouchScheme::Auto,
                slide: SlideScheme::HoldAnyKey,
                is_slide_skipping: false,
            },
            falling: FallingRules {
                windows: 0.75,
                auto: AutoKinds {
                    flick: true,
                    ..AutoKinds::NONE
                },
            },
            touch_area: 1.5,
            ..Preset::default()
        };
        let json = preset.to_json();
        assert!(json.contains(r#""mode":"classic""#), "{json}");
        assert!(json.contains(r#""buttons":"any""#), "{json}");
        assert!(json.contains(r#""slide":"hold""#), "{json}");
        assert!(json.contains(r#""flick":true"#), "{json}");
        assert!(json.contains(r#""is_slide_skipping":false"#), "{json}");
        assert!(!preset.ring.rules().is_slide_skipping);
        assert!(!Preset::default().to_json().contains("auto"));
        assert_eq!(Preset::from_json(&json).unwrap(), preset);
    }

    #[test]
    fn missing_settings_take_the_built_in_rules_and_unknown_fields_are_skipped() {
        let preset = Preset::from_json(r#"{"name":"Old","ring":{"windows":1.5},"later":true}"#).unwrap();
        assert_eq!(preset.format, FORMAT);
        assert!((preset.ring.windows - 1.5).abs() < 1e-12);
        assert_eq!(preset.ring.strictness, Strictness::Normal);
        assert!(preset.ring.is_slide_skipping && preset.ring.rules().is_slide_skipping);
        assert_eq!(preset.falling, FallingRules::default());
    }

    #[test]
    fn a_preset_from_a_newer_format_is_refused() {
        let error = Preset::from_json(r#"{"format":2,"name":"Next"}"#).unwrap_err();
        assert!(matches!(error, PresetError::Newer(2)));
        assert!(matches!(Preset::from_json("\"Mine\""), Err(PresetError::Json(_))));
    }

    #[test]
    fn settings_out_of_range_are_listed() {
        let preset = Preset {
            name: " ".into(),
            ring: RingRules {
                windows: f64::NAN,
                ..RingRules::default()
            },
            falling: FallingRules {
                windows: 2.5,
                ..FallingRules::default()
            },
            touch_area: 0.25,
            ..Preset::default()
        };
        assert_eq!(
            preset.check(),
            [
                Problem::Name,
                Problem::RingWindows,
                Problem::FallingWindows,
                Problem::TouchArea
            ]
        );
        let long = Preset::named("x".repeat(MAX_NAME_LENGTH + 1));
        assert_eq!(long.check(), [Problem::Name]);
        assert!(Preset::named("x".repeat(MAX_NAME_LENGTH)).check().is_empty());
    }
}
