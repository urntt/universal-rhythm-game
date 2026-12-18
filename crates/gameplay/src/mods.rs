//! A combination of mods as one list, to save as a preset, check for options that clash and tell whether a run
//! with it counts toward a personal best, as VISION's mod system and play history need.
//!
//! Each mod is applied where it lives: chart transforms and note changes by the converter, the rate by the
//! transport, veils by the renderer through `urg_playback::Veil`, strictness and windows by the judge. This module
//! only describes the combination, so a preset reads the same on every device and a run's history can say which
//! mods were on.
//!
//! ```
//! use urg_gameplay::mods::{self, Mod};
//!
//! let preset: Vec<Mod> = serde_json::from_str(
//!     r#"[{"mod": "mirror_left_right"}, {"mod": "hidden"}, {"mod": "rate", "rate": 0.75}]"#,
//! )
//! .unwrap();
//! mods::check(&preset).unwrap();
//! assert!(mods::conflicts(&preset).is_empty());
//! // A slower song makes the run easier, so it is kept in the history but is not a personal best.
//! assert_eq!(mods::best_blockers(&preset), [2]);
//! ```

use serde::{Deserialize, Serialize};

use crate::falling::AutoKinds;
use crate::ring::Strictness;

/// One mod with its settings.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "mod", rename_all = "snake_case")]
pub enum Mod {
    /// Mirror the chart left to right.
    MirrorLeftRight,
    /// Mirror the chart top to bottom.
    MirrorUpDown,
    /// Turn the chart clockwise by `steps` of 45 degrees, the other way when negative.
    Rotate {
        /// The steps of 45 degrees.
        steps: i32,
    },
    /// Pick one of the chart's mirrors and turns from a seed.
    Random {
        /// The seed: the same seed picks the same one.
        seed: u64,
    },
    /// Move each note on its own to a key picked from a seed, as S-Random.
    Shuffle {
        /// The seed: the same seed moves the notes the same way.
        seed: u64,
    },
    /// Turn each phrase of a ring chart its own way, or mirror each phrase of a line chart or not, picked from a seed,
    /// so every pattern stays as playable as in the original (D271, D272).
    PhraseShuffle {
        /// The seed: the same seed turns the phrases the same way.
        seed: u64,
    },
    /// Give each note a kind picked from a seed: a break or EX note or neither on a ring chart, a Tap, Drag or Flick
    /// on a line chart, as VISION's random note types.
    RandomTypes {
        /// The seed: the same seed picks the same kinds.
        seed: u64,
    },
    /// Sway every judgment line about together, picked from a seed, as VISION's random line motion (D276).
    LineSway {
        /// The seed: the same seed sways the lines the same way.
        seed: u64,
    },
    /// Change the note speed every bar by a factor picked from a seed, as VISION's dynamic speed (D277).
    DynamicSpeed {
        /// The seed: the same seed picks the same speeds.
        seed: u64,
    },
    /// Play the song faster or slower. The pitch stays unless `nightcore` is set, as VISION's default.
    Rate {
        /// The playback rate, above zero.
        rate: f64,
        /// Let the pitch follow the rate.
        #[serde(default)]
        nightcore: bool,
    },
    /// Make notes move faster or slower without changing the song.
    NoteSpeed {
        /// The multiplier on note speed, above zero.
        scale: f64,
    },
    /// Notes disappear on the way.
    Hidden,
    /// Notes appear late on the way.
    Sudden,
    /// Notes fade out on the way.
    FadeOut,
    /// Notes fade in on the way.
    FadeIn,
    /// A strict judgment preset for ring charts.
    Strict {
        /// How strict.
        level: Strictness,
    },
    /// Make every touch area larger or smaller, the spatial tolerance of Touches (D283).
    TouchArea {
        /// The multiplier on the touch areas, above zero: above 1 is looser.
        scale: f64,
    },
    /// Widen or narrow every judgment window.
    Windows {
        /// The multiplier on the windows, above zero: above 1 is looser.
        scale: f64,
    },
    /// Judgment lines take the color of how the run stands, as [`crate::falling::Status::line_color`] gives.
    LineColor,
    /// Notes are drawn larger or smaller (D282). Only the drawing changes: judgment areas stay as they are.
    NoteSize {
        /// The multiplier on the size of each note, above zero: above 1 is larger.
        scale: f64,
    },
    /// Notes cycle through the colors of the rainbow instead of their skin's colors (D282).
    Rainbow,
    /// The chart's own shaders and screen effects are left out (D282).
    NoShaders,
    /// Judgment lines are not drawn; their notes still are (D282).
    HideLines,
    /// Slide tracks are not drawn; the stars still are (D282).
    HideSlideTracks,
    /// Where each touch is on the screen is marked (D282).
    TouchHighlight,
    /// The game plays itself.
    AutoPlay,
    /// The game plays itself like a person, with each press off by a random offset, as
    /// [`crate::replay::humanize`] makes it.
    HumanPlay {
        /// The seed: the same seed plays the same way.
        seed: u64,
        /// The normal spread of the offsets in song seconds, above zero.
        spread: f64,
    },
    /// The chosen kinds of judgment-line notes are played for the player, as
    /// [`crate::falling::KeyJudge::with_auto`] does (D280). A judgment preset that plays some kinds records this mod
    /// on the run, so the run does not count toward the best.
    AutoNotes {
        /// The kinds played for the player.
        kinds: AutoKinds,
    },
    /// Ring Touches, slide paths or both are played for the player, as [`crate::ring::TouchScheme::Auto`] and
    /// [`crate::ring::SlideScheme::Auto`] do (D283). A judgment preset that plays them records this mod on the run.
    RingAuto {
        /// Whether Touches and Touch Holds are played for the player.
        touches: bool,
        /// Whether slide paths are completed for the player.
        slides: bool,
    },
    /// The game does the moving and the player does the pressing (D281): ring slide paths are completed for the
    /// player, as [`crate::ring::SlideScheme::Auto`] does, and judgment-line Drags and Flicks are played for the
    /// player, as [`crate::falling::KeyJudge::with_auto`] does. [`auto_kinds`] and [`plays_slides`] give what the
    /// judges need.
    AutoPilot,
    /// Every ring note is a Break.
    AllBreak,
    /// Every ring note is an EX note.
    AllEx,
    /// Every ring note is a Touch.
    AllTouch,
    /// Slides start without a star to tap.
    NoSlideHeads,
    /// Touches become taps on the key of the same number.
    TouchToTap,
    /// Slides keep only their first path and fans become straight lines, VISION's simplified gestures (D285).
    Simplify,
    /// Break taps and break slide heads become flicks when played on judgment lines.
    BreakFlick,
    /// The head or the end of each slide becomes a flick when played on judgment lines (D278).
    SlideFlick {
        /// Which part of the slide.
        at: SlidePart,
    },
    /// A practice run: a range, a slower pace or quick retries.
    Practice,
    /// A mod of another player that URG has no counterpart for, kept on a run migrated from there (D204). URG
    /// cannot tell whether it made the chart easier, so the run is kept but does not count toward the best.
    Unknown {
        /// The mod's name in that player, as its data writes it.
        name: String,
    },
}

/// The kinds of mod in VISION's mod table, for grouping them in menus and filtering a history by kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Category {
    /// Mirrors, turns and random picks.
    Transform,
    /// Song rate and note speed.
    Speed,
    /// What is drawn.
    Visual,
    /// Stricter or looser judgment.
    Difficulty,
    /// Auto play.
    Auto,
    /// Changes of note kind.
    Notes,
    /// Practice help.
    Practice,
    /// Play for fun, such as random note types.
    Fun,
    /// A mod of another player URG does not know (D204).
    Unknown,
}

impl Mod {
    /// The kind of mod.
    pub const fn category(&self) -> Category {
        match self {
            Self::MirrorLeftRight
            | Self::MirrorUpDown
            | Self::Rotate { .. }
            | Self::Random { .. }
            | Self::Shuffle { .. }
            | Self::PhraseShuffle { .. } => Category::Transform,
            Self::Rate { .. } | Self::NoteSpeed { .. } => Category::Speed,
            Self::Hidden
            | Self::Sudden
            | Self::FadeOut
            | Self::FadeIn
            | Self::LineColor
            | Self::NoteSize { .. }
            | Self::Rainbow
            | Self::NoShaders
            | Self::HideLines
            | Self::HideSlideTracks
            | Self::TouchHighlight => Category::Visual,
            Self::Strict { .. } | Self::Windows { .. } | Self::TouchArea { .. } => Category::Difficulty,
            Self::AutoPlay
            | Self::HumanPlay { .. }
            | Self::AutoNotes { .. }
            | Self::RingAuto { .. }
            | Self::AutoPilot => Category::Auto,
            Self::AllBreak
            | Self::AllEx
            | Self::AllTouch
            | Self::NoSlideHeads
            | Self::TouchToTap
            | Self::BreakFlick
            | Self::SlideFlick { .. } => Category::Notes,
            Self::Simplify => Category::Difficulty,
            Self::Practice => Category::Practice,
            Self::RandomTypes { .. } | Self::LineSway { .. } | Self::DynamicSpeed { .. } => Category::Fun,
            Self::Unknown { .. } => Category::Unknown,
        }
    }

    /// Whether a run with this mod is easier than without, so it is kept in the history but not as a personal
    /// best: auto play, notes played for the player, practice, a slower song, looser windows, note changes that make
    /// notes easier or worth more, and mods of other players URG does not know.
    pub fn makes_easier(&self) -> bool {
        match self {
            Self::AutoPlay
            | Self::HumanPlay { .. }
            | Self::AutoPilot
            | Self::Practice
            | Self::AllBreak
            | Self::AllEx
            | Self::AllTouch
            | Self::NoSlideHeads
            | Self::TouchToTap
            | Self::BreakFlick
            | Self::SlideFlick { .. }
            | Self::Simplify
            | Self::RandomTypes { .. }
            | Self::Unknown { .. } => true,
            Self::Rate { rate, .. } => *rate < 1.0,
            Self::Windows { scale } => *scale > 1.0,
            Self::AutoNotes { kinds } => !kinds.is_none(),
            Self::RingAuto { touches, slides } => *touches || *slides,
            Self::TouchArea { scale } => *scale > 1.0,
            _ => false,
        }
    }

    /// The name of the mod in `snake_case`, as presets write it.
    pub const fn name(&self) -> &'static str {
        match self {
            Self::MirrorLeftRight => "mirror_left_right",
            Self::MirrorUpDown => "mirror_up_down",
            Self::Rotate { .. } => "rotate",
            Self::Random { .. } => "random",
            Self::Shuffle { .. } => "shuffle",
            Self::PhraseShuffle { .. } => "phrase_shuffle",
            Self::Rate { .. } => "rate",
            Self::NoteSpeed { .. } => "note_speed",
            Self::Hidden => "hidden",
            Self::Sudden => "sudden",
            Self::FadeOut => "fade_out",
            Self::FadeIn => "fade_in",
            Self::Strict { .. } => "strict",
            Self::Windows { .. } => "windows",
            Self::TouchArea { .. } => "touch_area",
            Self::LineColor => "line_color",
            Self::NoteSize { .. } => "note_size",
            Self::Rainbow => "rainbow",
            Self::NoShaders => "no_shaders",
            Self::HideLines => "hide_lines",
            Self::HideSlideTracks => "hide_slide_tracks",
            Self::TouchHighlight => "touch_highlight",
            Self::AutoPlay => "auto_play",
            Self::HumanPlay { .. } => "human_play",
            Self::AutoNotes { .. } => "auto_notes",
            Self::AutoPilot => "auto_pilot",
            Self::RingAuto { .. } => "ring_auto",
            Self::AllBreak => "all_break",
            Self::AllEx => "all_ex",
            Self::AllTouch => "all_touch",
            Self::NoSlideHeads => "no_slide_heads",
            Self::TouchToTap => "touch_to_tap",
            Self::Simplify => "simplify",
            Self::BreakFlick => "break_flick",
            Self::SlideFlick { .. } => "slide_flick",
            Self::Practice => "practice",
            Self::RandomTypes { .. } => "random_types",
            Self::LineSway { .. } => "line_sway",
            Self::DynamicSpeed { .. } => "dynamic_speed",
            Self::Unknown { .. } => "unknown",
        }
    }
}

/// Why a mod's settings were refused.
#[derive(Debug, Clone, Copy, PartialEq, thiserror::Error)]
pub enum ModError {
    /// A rate, note speed, window scale, touch area scale, note size or human play spread must be a finite number
    /// above zero.
    #[error("mod {index} ({name}) needs a finite number above zero, not {value}")]
    NotPositive {
        /// The place of the mod in the list.
        index: usize,
        /// The mod's name.
        name: &'static str,
        /// The value given.
        value: f64,
    },
}

/// Why two mods cannot be on together.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Clash {
    /// The same mod twice: only one setting can apply.
    Twice,
    /// Two veils hide the same end of the approach.
    SameCover,
    /// One undoes the other, as All Touch and Touch to Tap, random note types and All Break, auto play and human
    /// play, or no slide heads and slide heads to flicks.
    Opposite,
}

/// The part of a slide that [`Mod::SlideFlick`] turns into a flick.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SlidePart {
    /// The tap for the head.
    Head,
    /// The last drag of each track.
    End,
}

/// Two mods that cannot be on together, by their places in the list.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
pub struct Conflict {
    /// The earlier mod.
    pub first: usize,
    /// The later mod.
    pub second: usize,
    /// Why.
    pub clash: Clash,
}

/// Checks each mod's settings.
///
/// # Errors
///
/// [`ModError::NotPositive`] for the first rate, note speed, window scale, touch area scale, note size or human
/// play spread that is not a finite number above zero.
pub fn check(mods: &[Mod]) -> Result<(), ModError> {
    for (index, item) in mods.iter().enumerate() {
        let value = match item {
            Mod::Rate { rate, .. } => *rate,
            Mod::NoteSpeed { scale } | Mod::Windows { scale } | Mod::NoteSize { scale } | Mod::TouchArea { scale } => {
                *scale
            }
            Mod::HumanPlay { spread, .. } => *spread,
            _ => continue,
        };
        if !value.is_finite() || value <= 0.0 {
            return Err(ModError::NotPositive {
                index,
                name: item.name(),
                value,
            });
        }
    }
    Ok(())
}

/// Every pair of mods that cannot be on together, in list order. Hidden and Sudden hide different ends and can be
/// on together; Hidden and fade out both hide the end and cannot.
pub fn conflicts(mods: &[Mod]) -> Vec<Conflict> {
    let mut found = Vec::new();
    for (second, later) in mods.iter().enumerate() {
        for (first, earlier) in mods[..second].iter().enumerate() {
            if let Some(clash) = clash(earlier, later) {
                found.push(Conflict { first, second, clash });
            }
        }
    }
    found
}

/// The places of the mods that keep a run out of the personal best, as [`Mod::makes_easier`] says. Pausing never
/// does, as VISION says.
pub fn best_blockers(mods: &[Mod]) -> Vec<usize> {
    mods.iter()
        .enumerate()
        .filter(|(_, item)| item.makes_easier())
        .map(|(index, _)| index)
        .collect()
}

/// The kinds of judgment-line notes the mods play for the player, to pass to
/// [`crate::falling::KeyJudge::with_auto`]: those of every [`Mod::AutoNotes`], and Drags and Flicks with
/// [`Mod::AutoPilot`]. Auto play is left out, since its inputs come from `auto_inputs`.
pub fn auto_kinds(mods: &[Mod]) -> AutoKinds {
    mods.iter().fold(AutoKinds::NONE, |all, item| {
        let more = match item {
            Mod::AutoNotes { kinds } => *kinds,
            Mod::AutoPilot => AutoKinds {
                drag: true,
                flick: true,
                ..AutoKinds::NONE
            },
            _ => return all,
        };
        AutoKinds {
            tap: all.tap || more.tap,
            hold: all.hold || more.hold,
            drag: all.drag || more.drag,
            flick: all.flick || more.flick,
        }
    })
}

/// Whether the mods complete ring slide paths for the player, so the ring judge takes
/// [`crate::ring::SlideScheme::Auto`]: with [`Mod::AutoPilot`] or a [`Mod::RingAuto`] for slides.
pub fn plays_slides(mods: &[Mod]) -> bool {
    mods.iter()
        .any(|item| matches!(item, Mod::AutoPilot | Mod::RingAuto { slides: true, .. }))
}

/// Whether the mods play ring Touches for the player, so the ring judge takes
/// [`crate::ring::TouchScheme::Auto`]: with a [`Mod::RingAuto`] for Touches.
pub fn plays_touches(mods: &[Mod]) -> bool {
    mods.iter()
        .any(|item| matches!(item, Mod::RingAuto { touches: true, .. }))
}

/// The veils the mods draw notes with (D312), in list order: [`Mod::Hidden`], [`Mod::Sudden`], [`Mod::FadeOut`] and
/// [`Mod::FadeIn`] as [`urg_playback::Veil`]'s presets.
pub fn veils(mods: &[Mod]) -> Vec<urg_playback::Veil> {
    mods.iter()
        .filter_map(|item| match item {
            Mod::Hidden => Some(urg_playback::Veil::HIDDEN),
            Mod::Sudden => Some(urg_playback::Veil::SUDDEN),
            Mod::FadeOut => Some(urg_playback::Veil::FADE_OUT),
            Mod::FadeIn => Some(urg_playback::Veil::FADE_IN),
            _ => None,
        })
        .collect()
}

/// The multiplier on the size notes are drawn at (D312): the product of every [`Mod::NoteSize`] scale, or 1. A scale
/// that is not finite and above zero, which [`check`] refuses, is left out.
pub fn note_size(mods: &[Mod]) -> f64 {
    mods.iter()
        .filter_map(|item| match item {
            Mod::NoteSize { scale } if scale.is_finite() && *scale > 0.0 => Some(*scale),
            _ => None,
        })
        .product()
}

/// Whether the mods leave slide tracks out of the drawing (D312): with [`Mod::HideSlideTracks`].
pub fn hides_slide_tracks(mods: &[Mod]) -> bool {
    mods.contains(&Mod::HideSlideTracks)
}

/// Whether the mods leave judgment lines out of the drawing (D312): with [`Mod::HideLines`].
pub fn hides_lines(mods: &[Mod]) -> bool {
    mods.contains(&Mod::HideLines)
}

fn clash(a: &Mod, b: &Mod) -> Option<Clash> {
    if let (Mod::Unknown { name: a }, Mod::Unknown { name: b }) = (a, b) {
        return (a == b).then_some(Clash::Twice);
    }
    if a.name() == b.name() {
        return Some(Clash::Twice);
    }
    let late = |item: &Mod| matches!(item, Mod::Hidden | Mod::FadeOut);
    let early = |item: &Mod| matches!(item, Mod::Sudden | Mod::FadeIn);
    if (late(a) && late(b)) || (early(a) && early(b)) {
        return Some(Clash::SameCover);
    }
    let pair = |x: &Mod, y: &Mod| {
        matches!(
            (x, y),
            (Mod::AllTouch, Mod::TouchToTap)
                | (Mod::RandomTypes { .. }, Mod::AllBreak | Mod::AllEx)
                | (Mod::AutoPlay, Mod::HumanPlay { .. })
                | (Mod::NoSlideHeads, Mod::SlideFlick { at: SlidePart::Head })
        )
    };
    if pair(a, b) || pair(b, a) {
        return Some(Clash::Opposite);
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_mod_is_named_as_its_json_tag_and_has_a_kind() {
        let mods = [
            Mod::MirrorLeftRight,
            Mod::MirrorUpDown,
            Mod::Rotate { steps: 1 },
            Mod::Random { seed: 1 },
            Mod::Shuffle { seed: 1 },
            Mod::PhraseShuffle { seed: 1 },
            Mod::RandomTypes { seed: 1 },
            Mod::LineSway { seed: 1 },
            Mod::DynamicSpeed { seed: 1 },
            Mod::Rate {
                rate: 1.5,
                nightcore: false,
            },
            Mod::NoteSpeed { scale: 2.0 },
            Mod::Hidden,
            Mod::Sudden,
            Mod::FadeOut,
            Mod::FadeIn,
            Mod::Strict {
                level: Strictness::Normal,
            },
            Mod::TouchArea { scale: 0.5 },
            Mod::Windows { scale: 0.5 },
            Mod::LineColor,
            Mod::NoteSize { scale: 1.0 },
            Mod::Rainbow,
            Mod::NoShaders,
            Mod::HideLines,
            Mod::HideSlideTracks,
            Mod::TouchHighlight,
            Mod::AutoPlay,
            Mod::HumanPlay { seed: 1, spread: 0.01 },
            Mod::AutoNotes {
                kinds: AutoKinds::default(),
            },
            Mod::RingAuto {
                touches: false,
                slides: false,
            },
            Mod::AutoPilot,
            Mod::AllBreak,
            Mod::AllEx,
            Mod::AllTouch,
            Mod::NoSlideHeads,
            Mod::TouchToTap,
            Mod::Simplify,
            Mod::BreakFlick,
            Mod::SlideFlick { at: SlidePart::Head },
            Mod::Practice,
        ];
        let mut names = std::collections::BTreeSet::new();
        for one in &mods {
            let json = serde_json::to_value(one).expect("a mod is JSON");
            assert_eq!(json["mod"], one.name(), "{json}");
            assert!(names.insert(one.name()), "{} is named once", one.name());
            assert_ne!(one.category(), Category::Unknown, "{}", one.name());
        }
        // Mods that change nothing, or make the run harder, still count toward the best.
        for kept in [
            Mod::AutoNotes {
                kinds: AutoKinds::default(),
            },
            Mod::RingAuto {
                touches: false,
                slides: false,
            },
            Mod::TouchArea { scale: 0.5 },
            Mod::Rate {
                rate: 1.5,
                nightcore: false,
            },
        ] {
            assert!(!kept.makes_easier(), "{}", kept.name());
        }
        let unknown = Mod::Unknown { name: "other".into() };
        assert_eq!((unknown.name(), unknown.category()), ("unknown", Category::Unknown));
    }

    #[test]
    fn hiding_mods_say_what_they_leave_out() {
        let mods = [Mod::HideLines, Mod::Hidden];
        assert!(hides_lines(&mods));
        assert!(!hides_slide_tracks(&mods));
        assert!(hides_slide_tracks(&[Mod::HideSlideTracks]));
        assert!(!hides_lines(&[]));
    }

    #[test]
    fn visual_mods_give_veils_and_a_note_size() {
        use urg_playback::Veil;
        let mods = [
            Mod::NoteSize { scale: 1.5 },
            Mod::Sudden,
            Mod::Rainbow,
            Mod::Hidden,
            Mod::NoteSize { scale: 2.0 },
            Mod::NoteSize { scale: f64::NAN },
        ];
        assert_eq!(veils(&mods), [Veil::SUDDEN, Veil::HIDDEN]);
        assert_eq!(veils(&[Mod::FadeIn, Mod::FadeOut]), [Veil::FADE_IN, Veil::FADE_OUT]);
        assert!((note_size(&mods) - 3.0).abs() < 1e-12);
        assert!((note_size(&[]) - 1.0).abs() < 1e-12);
        assert!(veils(&[Mod::HideLines]).is_empty());
    }

    #[test]
    fn mods_read_and_write_as_tagged_json() {
        let mods = vec![
            Mod::Rate {
                rate: 1.5,
                nightcore: true,
            },
            Mod::Strict {
                level: Strictness::Gachi,
            },
            Mod::Rotate { steps: -2 },
        ];
        let json = serde_json::to_string(&mods).expect("json");
        assert_eq!(
            json,
            concat!(
                r#"[{"mod":"rate","rate":1.5,"nightcore":true},"#,
                r#"{"mod":"strict","level":"gachi"},{"mod":"rotate","steps":-2}]"#
            )
        );
        assert_eq!(serde_json::from_str::<Vec<Mod>>(&json).expect("mods"), mods);
        let rate: Mod = serde_json::from_str(r#"{"mod":"rate","rate":2}"#).expect("a rate");
        assert_eq!(rate.name(), "rate");
        assert!(!rate.makes_easier());
    }

    #[test]
    fn check_refuses_rates_and_scales_that_are_not_positive() {
        assert!(check(&[Mod::NoteSpeed { scale: 2.0 }, Mod::Windows { scale: 0.5 }]).is_ok());
        assert_eq!(
            check(&[Mod::Hidden, Mod::Windows { scale: 0.0 }]),
            Err(ModError::NotPositive {
                index: 1,
                name: "windows",
                value: 0.0
            })
        );
        assert!(
            check(&[Mod::Rate {
                rate: f64::NAN,
                nightcore: false
            }])
            .is_err()
        );
    }

    #[test]
    fn conflicts_name_both_mods() {
        let mods = [
            Mod::Hidden,
            Mod::Sudden,
            Mod::FadeOut,
            Mod::AllTouch,
            Mod::TouchToTap,
            Mod::Windows { scale: 1.2 },
            Mod::Windows { scale: 0.8 },
        ];
        assert_eq!(
            conflicts(&mods),
            [
                Conflict {
                    first: 0,
                    second: 2,
                    clash: Clash::SameCover
                },
                Conflict {
                    first: 3,
                    second: 4,
                    clash: Clash::Opposite
                },
                Conflict {
                    first: 5,
                    second: 6,
                    clash: Clash::Twice
                },
            ]
        );
    }

    #[test]
    fn only_easier_runs_are_kept_out_of_the_best() {
        let mods = [
            Mod::MirrorUpDown,
            Mod::Random { seed: 7 },
            Mod::Shuffle { seed: 7 },
            Mod::PhraseShuffle { seed: 7 },
            Mod::Sudden,
            Mod::NoteSpeed { scale: 3.0 },
            Mod::Rate {
                rate: 1.25,
                nightcore: true,
            },
            Mod::Strict {
                level: Strictness::Gori,
            },
            Mod::Windows { scale: 0.75 },
        ];
        assert!(best_blockers(&mods).is_empty());
        let easier = [
            Mod::AutoPlay,
            Mod::Windows { scale: 1.5 },
            Mod::AllEx,
            Mod::Hidden,
            Mod::Practice,
        ];
        assert_eq!(best_blockers(&easier), [0, 1, 2, 4]);
        assert_eq!(Mod::Hidden.category(), Category::Visual);
        assert_eq!(Mod::BreakFlick.category(), Category::Notes);
        assert_eq!(Mod::RandomTypes { seed: 1 }.category(), Category::Fun);
        let human = Mod::HumanPlay { seed: 1, spread: 0.02 };
        assert!(human.makes_easier());
        assert_eq!(conflicts(&[human, Mod::AutoPlay])[0].clash, Clash::Opposite);
        assert!(check(&[Mod::HumanPlay { seed: 1, spread: -1.0 }]).is_err());
        assert_eq!(
            conflicts(&[Mod::AllEx, Mod::RandomTypes { seed: 1 }])[0].clash,
            Clash::Opposite
        );
        assert!(Mod::RandomTypes { seed: 1 }.makes_easier());
        let sway = Mod::LineSway { seed: 3 };
        assert_eq!(
            (sway.category(), sway.name(), sway.makes_easier()),
            (Category::Fun, "line_sway", false)
        );
        assert_eq!(
            (Mod::Simplify.category(), Mod::Simplify.makes_easier()),
            (Category::Difficulty, true)
        );
        let ends: Mod = serde_json::from_str(r#"{"mod": "slide_flick", "at": "end"}"#).unwrap();
        assert_eq!(ends, Mod::SlideFlick { at: SlidePart::End });
        assert_eq!((ends.category(), ends.makes_easier()), (Category::Notes, true));
        let heads = Mod::SlideFlick { at: SlidePart::Head };
        assert_eq!(conflicts(&[Mod::NoSlideHeads, heads])[0].clash, Clash::Opposite);
        assert!(conflicts(&[Mod::NoSlideHeads, ends]).is_empty());
        let speed = Mod::DynamicSpeed { seed: 3 };
        assert_eq!(
            (speed.category(), speed.name(), speed.makes_easier()),
            (Category::Fun, "dynamic_speed", false)
        );
        let moving: Mod = serde_json::from_str(r#"{"mod": "auto_notes", "kinds": {"drag": true, "flick": true}}"#)
            .expect("auto notes");
        assert_eq!((moving.category(), moving.name()), (Category::Auto, "auto_notes"));
        assert_eq!(best_blockers(&[Mod::Hidden, moving]), [1]);
        let none = Mod::AutoNotes { kinds: AutoKinds::NONE };
        assert!(!none.makes_easier());
    }

    #[test]
    fn visual_mods_count_toward_the_best() {
        let visual: Vec<Mod> = serde_json::from_str(concat!(
            r#"[{"mod": "note_size", "scale": 1.5}, {"mod": "rainbow"}, {"mod": "no_shaders"},"#,
            r#" {"mod": "hide_lines"}, {"mod": "hide_slide_tracks"}, {"mod": "touch_highlight"}]"#
        ))
        .expect("visual mods");
        assert!(visual.iter().all(|item| item.category() == Category::Visual));
        assert!(best_blockers(&visual).is_empty());
        assert!(conflicts(&visual).is_empty());
        assert!(check(&visual).is_ok());
        assert_eq!(
            check(&[Mod::NoteSize { scale: -1.0 }]),
            Err(ModError::NotPositive {
                index: 0,
                name: "note_size",
                value: -1.0
            })
        );
    }

    #[test]
    fn auto_pilot_plays_the_moving_notes() {
        let pilot: Mod = serde_json::from_str(r#"{"mod": "auto_pilot"}"#).expect("auto pilot");
        assert_eq!((pilot.category(), pilot.makes_easier()), (Category::Auto, true));
        assert!(plays_slides(&[Mod::Hidden, pilot.clone()]));
        assert!(!plays_slides(&[Mod::AutoPlay]));
        let taps = Mod::AutoNotes {
            kinds: AutoKinds {
                tap: true,
                ..AutoKinds::NONE
            },
        };
        assert_eq!(
            auto_kinds(&[pilot, taps]),
            AutoKinds {
                tap: true,
                hold: false,
                drag: true,
                flick: true
            }
        );
        assert!(auto_kinds(&[Mod::AutoPlay, Mod::Hidden]).is_none());
        let touches = Mod::RingAuto {
            touches: true,
            slides: false,
        };
        assert!(plays_touches(std::slice::from_ref(&touches)) && !plays_slides(std::slice::from_ref(&touches)));
        assert_eq!((touches.name(), touches.makes_easier()), ("ring_auto", true));
        let area = Mod::TouchArea { scale: 1.5 };
        assert_eq!((area.category(), area.makes_easier()), (Category::Difficulty, true));
        assert!(!Mod::TouchArea { scale: 0.8 }.makes_easier());
        assert!(check(&[Mod::TouchArea { scale: 0.0 }]).is_err());
    }
}
