//! Shared player limits and picker choices. The browser build embeds the same JSON without network I/O.

use std::sync::LazyLock;

use serde::{Deserialize, Serialize};

/// Which local visual calibration to use with the current audio output.
#[derive(Debug, Clone, Copy, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum OutputGroup {
    /// The shared fallback for any unconfigured group.
    #[default]
    Global,
    /// Built-in or external speakers.
    Speakers,
    /// Wired headphones.
    Wired,
    /// Bluetooth headphones.
    Bluetooth,
    /// An external audio interface.
    Interface,
}

/// A named calibration target, presented in the same order on desktop and web.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CalibrationTarget {
    /// Stable key independent of the selected language.
    pub id: OutputGroup,
    /// Simplified Chinese name.
    pub zh: String,
    /// English name.
    pub en: String,
}

/// Groups that can be reached from the preview panel heading, in the order given by the shared catalog.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum ViewSection {
    /// Timeline, skins, demonstration and note speed.
    Playback,
    /// Visibility and background.
    Display,
    /// Simulated ring switches, contact geometry and per-group reach.
    Contacts,
    /// Layout and gesture choices for the ring.
    Ring,
    /// Modifiers applied to ring notes.
    Mods,
    /// Grade placement, text and timing filters.
    Grades,
    /// Per-playfield sizing, timing and particles.
    Feedback,
    /// Falling layout, Touch and Slide conversion.
    Falling,
}

/// An option shared by the native and browser preview menus. The first item is the initial selection.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PreviewChoice<T> {
    /// Stable preference stored in the library.
    pub id: T,
    /// Simplified Chinese name.
    pub zh: String,
    /// English name.
    pub en: String,
    /// Optional explanation of the selected value, in Chinese and English.
    pub help: Option<[String; 2]>,
}

/// An explicit default for a switch or a slider with a nonstandard starting position.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(untagged)]
pub enum FeedbackDefault {
    /// Whether the switch starts enabled.
    Switch(bool),
    /// Raw slider units.
    Units(u8),
}

/// Matching controls in the two preview menus. Limits must match the library's portable format.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FeedbackControl {
    /// Relative adjustment or switch.
    pub id: urg_library::local::Adjustment,
    /// Switch state or raw slider value. Unspecified sliders start at 100%.
    pub initial: Option<FeedbackDefault>,
    /// Section for this control. Omitted when the control belongs to Hit feedback.
    pub section: Option<ViewSection>,
    /// In the falling quick panel, show only for a generated eight-lane playfield.
    #[serde(default, rename = "mappedLinesOnly")]
    pub mapped_lines_only: bool,
    /// Slider units per percent. Defaults to whole percentages.
    pub units: Option<u8>,
    /// Inclusive slider limits for HTML input controls.
    pub range: [u8; 2],
    /// Ring setting label, in Simplified Chinese and English.
    pub ring: Option<[String; 2]>,
    /// Falling setting label, in Simplified Chinese and English.
    pub line: Option<[String; 2]>,
}

/// Application limits, independent of platform storage and user preferences.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Choices {
    /// Order and localized names of the preview panel sections.
    pub view_sections: Vec<PreviewChoice<ViewSection>>,
    /// Music speed multipliers offered in the list.
    pub rates: Vec<f64>,
    /// The limits of a typed music speed, which can fall between the listed ones (D814).
    pub rate: Stepper,
    /// Multiplier applied to the saved music rate when Nightcore is enabled (D885).
    pub nightcore_factor: f64,
    /// Maximum real-time interval between pointer activations when double pause is on.
    pub pause_confirm_ms: u32,
    /// Size cap for a browser audio source or its temporary local PCM copy.
    pub preview_audio_bytes: usize,
    /// Selectable display frame limits. Zero follows the display.
    pub fps: Vec<u32>,
    /// The ring's tap and touch speeds, as MajdataPlay's settings (D813).
    pub ring_speed: Stepper,
    /// Ring heads' growth per unit before they start approaching the rim.
    pub appear_rate: Stepper,
    /// Offset in milliseconds for the start of Slide arrow fade-in.
    pub slide_fade_ms: Stepper,
    /// The judgment-line view's note speed multiplier (D813).
    pub scroll: Stepper,
    /// Bilingual names of individual replaceable parts, including optional layers.
    pub skin_parts: std::collections::BTreeMap<urg_resources::mix::Part, [String; 2]>,
    /// Bilingual names of the exact play-skin variants shared by both hosts.
    pub skin_variants: std::collections::BTreeMap<urg_resources::mix::Variant, [String; 2]>,
    /// Sound categories in worker order. Each entry adjusts the selected sample of an action.
    pub hit_groups: Vec<PreviewChoice<urg_library::local::HitGroup>>,
    /// Which tap replaces each falling Flick in the ring preview.
    pub ring_flicks: Vec<PreviewChoice<urg_library::local::RingFlicks>>,
    /// How consecutive falling Drags appear in the ring preview.
    pub ring_drags: Vec<PreviewChoice<urg_library::local::RingDrags>>,
    /// Where the ring preview samples the position of a note on a moving line.
    pub ring_lanes: Vec<PreviewChoice<urg_library::local::RingLanes>>,
    /// How a ring slide appears in the falling preview.
    pub slide_style: Vec<PreviewChoice<urg_library::local::SlideStyle>>,
    /// Replace a whole falling path, keeping its head.
    pub path_flick: Vec<PreviewChoice<urg_library::local::PathFlick>>,
    /// Replace only part of an independent Drag sequence.
    pub drag_flick: Vec<PreviewChoice<urg_library::local::DragFlick>>,
    /// Where ring judgments appear.
    pub ring_grade: Vec<PreviewChoice<urg_library::local::GradePosition>>,
    /// Where falling judgments appear.
    pub line_grade: Vec<PreviewChoice<urg_library::local::GradePosition>>,
    /// How to label a Critical Perfect on the ring.
    pub perfect_label: Vec<PreviewChoice<urg_library::local::PerfectLabel>>,
    /// What to show when a Break scores.
    pub break_label: Vec<PreviewChoice<urg_library::local::BreakLabel>>,
    /// Whether to label the start of a ring Hold.
    pub hold_label: Vec<PreviewChoice<urg_library::local::HoldLabel>>,
    /// Which ring grades to show, per note family.
    pub ring_filter: Vec<PreviewChoice<urg_library::local::RingFilter>>,
    /// Which falling grades to show.
    pub line_filter: Vec<PreviewChoice<urg_library::local::LineFilter>>,
    /// Visibility as falling notes approach their onset.
    pub line_fade: Vec<PreviewChoice<urg_library::local::LineFade>>,
    /// Areas that pulse when a simulated finger enters.
    pub area_feedback: Vec<PreviewChoice<urg_library::local::AreaFeedback>>,
    /// Whether to draw the simulated contact radius and samples.
    pub touch_radius: Vec<PreviewChoice<urg_library::local::TouchRadius>>,
    /// Color scheme of the ring touch map.
    pub sensor_style: Vec<PreviewChoice<urg_library::local::SensorStyle>>,
    /// Options for all three ring readings. The first three are their defaults.
    pub ring_meters: Vec<PreviewChoice<urg_library::local::RingMeter>>,
    /// Arrow placement at joints on a chained ring Slide.
    pub slide_spacing: Vec<PreviewChoice<urg_library::local::SlideSpacing>>,
    /// Fallback color of a plain judgment line.
    pub line_indicator: Vec<PreviewChoice<urg_library::local::LineIndicator>>,
    /// Aspect of the native falling canvas.
    pub line_aspect: Vec<PreviewChoice<urg_library::local::LineAspect>>,
    /// Signed rotation in steps of one ring key.
    pub ring_rotation: Vec<PreviewChoice<urg_library::local::RingRotation>>,
    /// Shared reflection choices for either playfield.
    pub mirror: Vec<PreviewChoice<urg_library::local::Mirror>>,
    /// Initial threshold for both timing direction settings.
    pub timing_default: urg_library::local::RingFilter,
    /// Default placement for both ring judgment distances, in percent.
    pub grade_distance: u8,
    /// Per-playfield hit and grade adjustments.
    pub feedback: Vec<FeedbackControl>,
    /// Maximum number of paired submission and music clock readings to retain.
    pub sync_samples: usize,
    /// Largest absolute presentation offset in milliseconds.
    pub offset_limit_ms: i32,
    /// Selectable output profiles. Picking one never changes the system output.
    pub calibration_targets: Vec<CalibrationTarget>,
    /// Default percentage opacity of the background image or movie.
    pub background_percent: u8,
    /// Maximum longer side in pixels of a softened backdrop before upload.
    pub cover_edge: u32,
    /// The amount of blur applied to a static backdrop.
    pub cover_blur: Vec<PreviewChoice<urg_library::local::CoverBlur>>,
    /// Combined chart and attachment limit in MiB.
    #[serde(rename = "maxOpenMiB")]
    pub max_open_mib: u64,
    /// File extensions identifying the chart when several files are selected.
    pub extensions: Vec<String>,
}

/// A value picked in even steps between two limits (D813).
#[derive(Debug, Clone, Copy, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Stepper {
    /// The lowest value.
    pub min: f64,
    /// The highest value.
    pub max: f64,
    /// The distance between two values.
    pub step: f64,
    /// The value to start from.
    pub default: f64,
    /// Decimal places kept for typed values and for rounding steps.
    #[serde(default = "speed_decimals")]
    pub decimals: u8,
}

fn speed_decimals() -> u8 {
    2
}

impl Stepper {
    fn units(&self) -> f64 {
        10.0_f64.powi(i32::from(self.decimals))
    }

    fn rounded(&self, value: f64) -> f64 {
        let units = self.units();
        (value * units).round() / units
    }

    /// Whether the value fits the range and precision. Typed values can be finer than a slider step.
    pub fn contains(&self, value: f64) -> bool {
        value.is_finite()
            && (self.min..=self.max).contains(&value)
            && ((value - self.rounded(value)) * self.units()).abs() < 1e-6
    }

    /// `value` kept within the limits and rounded to its configured precision, or `None` when it is not a number.
    pub fn clamp(&self, value: f64) -> Option<f64> {
        value
            .is_finite()
            .then(|| self.rounded(value.clamp(self.min, self.max)).clamp(self.min, self.max))
    }

    /// The value `steps` steps from `value`, on a step and within the limits. A value between two steps moves to
    /// the next one that way first, so a typed 7.33 goes up to 7.5 and down to 7.25.
    pub fn moved(&self, value: f64, steps: i32) -> f64 {
        let at = if value.is_finite() {
            (value - self.min) / self.step
        } else {
            0.0
        };
        let last = ((self.max - self.min) / self.step).round();
        let near = at.round();
        let start = if (at - near).abs() < 1e-6 {
            near
        } else if steps > 0 {
            at.floor()
        } else if steps < 0 {
            at.ceil()
        } else {
            near
        };
        let index = (start + f64::from(steps)).clamp(0.0, last);
        // Keep round trips stable for controls such as the 0.001 growth step.
        self.rounded(self.min + index * self.step)
    }

    /// Where `value` is between the limits, from 0 to 1, as a slider shows it.
    pub fn share(&self, value: f64) -> f64 {
        ((value - self.min) / (self.max - self.min)).clamp(0.0, 1.0)
    }

    /// The value at `share` of the way between the limits, on a step, as a slider sets it.
    pub fn at_share(&self, share: f64) -> f64 {
        self.moved(self.min + share.clamp(0.0, 1.0) * (self.max - self.min), 0)
    }
}

impl Choices {
    /// Keep a hundredth-step base speed unchanged and preserve its half steps after multiplication.
    pub fn playback_rate(&self, base: f64, nightcore: bool) -> f64 {
        if nightcore {
            ((base * self.nightcore_factor * 1000.0).round() / 1000.0).min(self.rate.max)
        } else {
            base
        }
    }

    /// The listed rate `steps` entries from `rate`. A rate between two listed ones moves to the next one that way
    /// first, so a typed 1.37 goes up to 1.5 and down to 1.25. With `wrap`, moving past either end comes round to
    /// the other, as the R key does.
    pub fn moved_rate(&self, rate: f64, steps: i32, wrap: bool) -> f64 {
        let list = &self.rates;
        let last = list.len() as i32 - 1;
        let exact = list.iter().position(|&listed| (listed - rate).abs() < 1e-9);
        let index = match exact {
            Some(index) => index as i32 + steps,
            None if steps > 0 => {
                list.iter()
                    .position(|&listed| listed > rate)
                    .map_or(last + 1, |i| i as i32)
                    + steps
                    - 1
            }
            None if steps < 0 => list.iter().rposition(|&listed| listed < rate).map_or(-1, |i| i as i32) + steps + 1,
            None => return rate,
        };
        let index = if wrap {
            index.rem_euclid(last + 1)
        } else {
            index.clamp(0, last)
        };
        list[index as usize]
    }

    /// Maximum total number of original bytes in one selection.
    pub fn max_open_bytes(&self) -> u64 {
        self.max_open_mib * 1024 * 1024
    }
}

/// The built-in configuration. No user-controlled input is read at initialization.
pub static CHOICES: LazyLock<Choices> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../web/options.json")).expect("valid built-in playback choices")
});

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hit_faders_follow_the_worker_group_numbers() {
        let groups: Vec<_> = CHOICES.hit_groups.iter().map(|item| item.id).collect();
        assert_eq!(groups, urg_library::local::HitGroup::ALL);
    }

    #[test]
    fn live_motion_preserves_every_step_and_rounds_signed_halves_away_from_zero() {
        for steps in [CHOICES.appear_rate, CHOICES.slide_fade_ms] {
            let count = ((steps.max - steps.min) / steps.step).round() as i32;
            for index in 0..=count {
                let value = steps.moved(steps.min, index);
                assert!(steps.contains(value));
                assert_eq!(steps.clamp(value), Some(value));
                assert_eq!(steps.at_share(steps.share(value)), value);
            }
        }
        assert_eq!(CHOICES.slide_fade_ms.clamp(-0.5), Some(-1.0));
        assert_eq!(CHOICES.slide_fade_ms.clamp(0.5), Some(1.0));
        assert!(!CHOICES.slide_fade_ms.contains(0.5));
        assert!(!CHOICES.appear_rate.contains(0.3371));
    }

    #[test]
    fn choices_include_defaults_and_are_ordered() {
        assert!(CHOICES.rates.contains(&1.0));
        let (first, last) = (CHOICES.rates[0], *CHOICES.rates.last().unwrap());
        assert_eq!(
            (CHOICES.rate.min, CHOICES.rate.max, CHOICES.rate.default),
            (first, last, 1.0)
        );
        assert!(CHOICES.rates.iter().all(|&rate| CHOICES.rate.contains(rate)));
        assert!(CHOICES.rate.contains(1.37) && !CHOICES.rate.contains(1.375) && !CHOICES.rate.contains(4.01));
        assert_eq!(CHOICES.moved_rate(1.37, 1, false), 1.5);
        assert_eq!(CHOICES.moved_rate(1.37, -1, false), 1.25);
        assert_eq!(CHOICES.moved_rate(1.37, 2, false), 1.75);
        assert_eq!(CHOICES.moved_rate(1.25, 1, false), 1.5);
        assert_eq!(CHOICES.moved_rate(4.0, 1, false), 4.0);
        assert_eq!(CHOICES.moved_rate(4.0, 1, true), 0.25);
        assert_eq!(CHOICES.moved_rate(0.25, -1, true), 4.0);
        assert_eq!(CHOICES.moved_rate(0.3, -1, true), 0.25);
        assert_eq!(CHOICES.moved_rate(3.9, 1, true), 4.0);
        assert!(CHOICES.rates.windows(2).all(|pair| pair[0] < pair[1]));
        assert!(CHOICES.fps.contains(&0));
        for stepper in [
            CHOICES.ring_speed,
            CHOICES.scroll,
            CHOICES.appear_rate,
            CHOICES.slide_fade_ms,
        ] {
            assert!(
                stepper.contains(stepper.default) && stepper.contains(stepper.min) && stepper.contains(stepper.max)
            );
            assert_eq!(stepper.moved(stepper.max, 1), stepper.max);
            assert_eq!(stepper.moved(stepper.min, -3), stepper.min);
        }
        assert_eq!(CHOICES.ring_speed.moved(7.5, 1), 7.75);
        assert_eq!(CHOICES.scroll.moved(1.1, 1), 1.15);
        assert_eq!(CHOICES.scroll.moved(1.12, 0), 1.1);
        // A typed value between two steps moves to the next step either way.
        assert_eq!(CHOICES.ring_speed.moved(7.33, 1), 7.5);
        assert_eq!(CHOICES.ring_speed.moved(7.33, -1), 7.25);
        assert!(CHOICES.scroll.contains(1.12) && !CHOICES.scroll.contains(1.125) && !CHOICES.scroll.contains(f64::NAN));
        assert_eq!(CHOICES.ring_speed.clamp(12.0), Some(10.0));
        assert_eq!(CHOICES.ring_speed.clamp(7.333), Some(7.33));
        assert_eq!(CHOICES.ring_speed.clamp(f64::NAN), None);
        assert_eq!(CHOICES.scroll.at_share(CHOICES.scroll.share(1.0)), 1.0);
        assert!(CHOICES.sync_samples > 0);
        assert!(CHOICES.fps.windows(2).all(|pair| pair[0] < pair[1]));
        assert!(CHOICES.max_open_bytes() > 0);
        assert!(CHOICES.offset_limit_ms > 0);
        use OutputGroup::*;
        let groups: Vec<_> = CHOICES.calibration_targets.iter().map(|t| t.id).collect();
        assert_eq!(groups, [Global, Speakers, Wired, Bluetooth, Interface]);
        assert!(
            CHOICES
                .calibration_targets
                .iter()
                .all(|t| !t.zh.is_empty() && !t.en.is_empty())
        );
        assert!(CHOICES.background_percent <= 100);
        assert!(
            CHOICES
                .extensions
                .iter()
                .all(|ext| !ext.is_empty() && ext.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit()))
        );
    }
}
