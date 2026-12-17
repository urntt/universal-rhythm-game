//! Accessibility settings, as VISION's accessibility and assistance settings list them (D161).
//!
//! [`Comfort`] is the "reduce visual stimulation" switch with per-effect choices: the switch limits every
//! [`Effect`] at once, and the player can then allow some again, such as keeping particles while flashes and camera
//! shake stay off. [`Display`] holds the visual aids, [`Haptics`] the vibration settings and [`Operation`] the
//! operation aids (D164): one-handed use, a left- or right-handed layout and holding a control in place of pressing
//! it again and again. [`Settings::check`] finds values out of range before they are saved.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

/// An effect the "reduce visual stimulation" switch limits.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Effect {
    /// Strong flashes, such as judgement lines blinking (limited as D133 describes).
    Flashes,
    /// Fast changes of color.
    ColorChanges,
    /// Camera and screen shake.
    CameraShake,
    /// Particle effects.
    Particles,
    /// Interface animations, which become short fades.
    Animations,
}

impl Effect {
    /// Every effect.
    pub const ALL: [Self; 5] = [
        Self::Flashes,
        Self::ColorChanges,
        Self::CameraShake,
        Self::Particles,
        Self::Animations,
    ];
}

/// The "reduce visual stimulation" switch and the effects the player chose one by one.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Comfort {
    /// Whether the switch is on.
    pub reduce_stimulation: bool,
    /// Effects whose choice differs from what the switch says: `true` allows one while the switch is on, `false`
    /// limits one while it is off.
    pub exceptions: BTreeMap<Effect, bool>,
}

impl Comfort {
    /// Whether `effect` may be shown.
    pub fn allows(&self, effect: Effect) -> bool {
        self.exceptions
            .get(&effect)
            .copied()
            .unwrap_or(!self.reduce_stimulation)
    }

    /// Turns the switch on or off. The choices made one by one are cleared, so that the switch limits or allows
    /// everything at once, as its name says.
    pub fn set_reduce_stimulation(&mut self, is_on: bool) {
        self.reduce_stimulation = is_on;
        self.exceptions.clear();
    }

    /// Allows or limits one effect, keeping it as an exception only when it differs from what the switch says.
    pub fn set(&mut self, effect: Effect, allows: bool) {
        if allows == !self.reduce_stimulation {
            self.exceptions.remove(&effect);
        } else {
            self.exceptions.insert(effect, allows);
        }
    }

    /// Whether each effect may be shown.
    pub fn effects(&self) -> BTreeMap<Effect, bool> {
        Effect::ALL
            .into_iter()
            .map(|effect| (effect, self.allows(effect)))
            .collect()
    }
}

/// The smallest interface text scale.
pub const MIN_TEXT_SCALE: f64 = 0.8;
/// The largest interface text scale.
pub const MAX_TEXT_SCALE: f64 = 2.0;

/// Visual aids.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Display {
    /// How much larger interface text is, from [`MIN_TEXT_SCALE`] to [`MAX_TEXT_SCALE`].
    pub text_scale: f64,
    /// Whether the interface uses high-contrast colors.
    pub high_contrast: bool,
    /// Whether notes get an outline that sets them off from the background.
    pub note_outline: bool,
    /// How bright the background image or video is, from 0 (black) to 1 (as made).
    pub background_brightness: f64,
    /// Whether notes differ by shape as well as color.
    pub note_shapes: bool,
    /// Whether the beat is shown on screen, for players who cannot hear it well.
    pub beat_cue: bool,
    /// Whether sounds such as a missed note or a countdown get a visual cue.
    pub sound_cues: bool,
}

impl Default for Display {
    fn default() -> Self {
        Self {
            text_scale: 1.0,
            high_contrast: false,
            note_outline: false,
            background_brightness: 0.6,
            note_shapes: false,
            beat_cue: false,
            sound_cues: false,
        }
    }
}

/// What can make the device vibrate.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Vibrate {
    /// A note is hit.
    Hit,
    /// A note is missed.
    Miss,
    /// Each beat, as a cue for players who cannot hear it well.
    Beat,
    /// Buttons and other controls in the interface.
    Interface,
}

/// The shortest vibration in milliseconds that most devices can play.
pub const MIN_VIBRATION_MS: u32 = 5;
/// The longest vibration in milliseconds, so that one note does not run into the next.
pub const MAX_VIBRATION_MS: u32 = 100;

/// Vibration settings.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Haptics {
    /// How strong, from 0 to 1.
    pub strength: f64,
    /// How long each vibration is, from [`MIN_VIBRATION_MS`] to [`MAX_VIBRATION_MS`].
    pub duration_ms: u32,
    /// What makes the device vibrate. Empty turns vibration off.
    pub on: BTreeSet<Vibrate>,
}

impl Default for Haptics {
    fn default() -> Self {
        Self {
            strength: 0.5,
            duration_ms: 20,
            on: BTreeSet::from([Vibrate::Interface]),
        }
    }
}

/// The hand the interface is laid out for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Hand {
    /// The left hand: controls that sit on one side move to the left.
    Left,
    /// The right hand, the default.
    #[default]
    Right,
}

/// The shortest wait in milliseconds before a held control starts repeating.
pub const MIN_REPEAT_DELAY_MS: u32 = 200;
/// The longest wait in milliseconds before a held control starts repeating.
pub const MAX_REPEAT_DELAY_MS: u32 = 2_000;
/// The shortest time in milliseconds between repeats of a held control.
pub const MIN_REPEAT_INTERVAL_MS: u32 = 50;
/// The longest time in milliseconds between repeats of a held control.
pub const MAX_REPEAT_INTERVAL_MS: u32 = 1_000;

/// Operation aids (D164).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Operation {
    /// Gather the controls the interface needs most within reach of one thumb, on the side of [`Operation::hand`].
    pub one_handed: bool,
    /// The hand the layout is for: controls that sit on one side, such as the pause button and sliders, go on its
    /// side.
    pub hand: Hand,
    /// Holding a control that steps a value, such as an offset or a rate, repeats it in place of pressing again and
    /// again.
    pub hold_to_repeat: bool,
    /// How long a control is held before it starts repeating, from [`MIN_REPEAT_DELAY_MS`] to
    /// [`MAX_REPEAT_DELAY_MS`].
    pub repeat_delay_ms: u32,
    /// The time between repeats, from [`MIN_REPEAT_INTERVAL_MS`] to [`MAX_REPEAT_INTERVAL_MS`].
    pub repeat_interval_ms: u32,
}

impl Default for Operation {
    fn default() -> Self {
        Self {
            one_handed: false,
            hand: Hand::Right,
            hold_to_repeat: false,
            repeat_delay_ms: 500,
            repeat_interval_ms: 100,
        }
    }
}

impl Operation {
    /// How many times a control held for `held_ms` has repeated, not counting the first press: none before the
    /// delay or with [`Operation::hold_to_repeat`] off, then one at the delay and one more every interval.
    pub fn repeats(&self, held_ms: u64) -> u64 {
        let delay = u64::from(self.repeat_delay_ms);
        if !self.hold_to_repeat || held_ms < delay {
            return 0;
        }
        1 + (held_ms - delay) / u64::from(self.repeat_interval_ms.max(1))
    }
}

/// Every accessibility setting.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// The "reduce visual stimulation" switch.
    pub comfort: Comfort,
    /// Visual aids.
    pub display: Display,
    /// Vibration.
    pub haptics: Haptics,
    /// Operation aids.
    pub operation: Operation,
}

/// A setting out of range.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "problem")]
pub enum Problem {
    /// The text scale is not from [`MIN_TEXT_SCALE`] to [`MAX_TEXT_SCALE`].
    TextScale,
    /// The background brightness is not from 0 to 1.
    BackgroundBrightness,
    /// The vibration strength is not from 0 to 1.
    VibrationStrength,
    /// The vibration length is not from [`MIN_VIBRATION_MS`] to [`MAX_VIBRATION_MS`].
    VibrationLength,
    /// The wait before a held control repeats is not from [`MIN_REPEAT_DELAY_MS`] to [`MAX_REPEAT_DELAY_MS`].
    RepeatDelay,
    /// The time between repeats is not from [`MIN_REPEAT_INTERVAL_MS`] to [`MAX_REPEAT_INTERVAL_MS`].
    RepeatInterval,
}

impl Settings {
    /// The settings out of range.
    pub fn check(&self) -> Vec<Problem> {
        let mut problems = Vec::new();
        if !(MIN_TEXT_SCALE..=MAX_TEXT_SCALE).contains(&self.display.text_scale) {
            problems.push(Problem::TextScale);
        }
        if !(0.0..=1.0).contains(&self.display.background_brightness) {
            problems.push(Problem::BackgroundBrightness);
        }
        if !(0.0..=1.0).contains(&self.haptics.strength) {
            problems.push(Problem::VibrationStrength);
        }
        if !(MIN_VIBRATION_MS..=MAX_VIBRATION_MS).contains(&self.haptics.duration_ms) {
            problems.push(Problem::VibrationLength);
        }
        if !(MIN_REPEAT_DELAY_MS..=MAX_REPEAT_DELAY_MS).contains(&self.operation.repeat_delay_ms) {
            problems.push(Problem::RepeatDelay);
        }
        if !(MIN_REPEAT_INTERVAL_MS..=MAX_REPEAT_INTERVAL_MS).contains(&self.operation.repeat_interval_ms) {
            problems.push(Problem::RepeatInterval);
        }
        problems
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_switch_limits_every_effect_until_one_is_allowed_again() {
        let mut comfort = Comfort::default();
        assert!(Effect::ALL.into_iter().all(|effect| comfort.allows(effect)));
        comfort.set_reduce_stimulation(true);
        assert!(Effect::ALL.into_iter().all(|effect| !comfort.allows(effect)));
        comfort.set(Effect::Particles, true);
        assert!(comfort.allows(Effect::Particles) && !comfort.allows(Effect::Flashes));
        comfort.set(Effect::Particles, false);
        assert!(comfort.exceptions.is_empty());
        comfort.set(Effect::Particles, true);
        comfort.set_reduce_stimulation(false);
        assert!(comfort.exceptions.is_empty());
        comfort.set(Effect::CameraShake, false);
        let effects = comfort.effects();
        assert!(!effects[&Effect::CameraShake] && effects[&Effect::Flashes]);
    }

    #[test]
    fn settings_out_of_range_are_found() {
        assert_eq!(Settings::default().check(), []);
        let mut settings = Settings::default();
        settings.display.text_scale = 3.0;
        settings.display.background_brightness = f64::NAN;
        settings.haptics.strength = -0.1;
        settings.haptics.duration_ms = 1;
        settings.operation.repeat_delay_ms = 10_000;
        settings.operation.repeat_interval_ms = 0;
        assert_eq!(
            settings.check(),
            [
                Problem::TextScale,
                Problem::BackgroundBrightness,
                Problem::VibrationStrength,
                Problem::VibrationLength,
                Problem::RepeatDelay,
                Problem::RepeatInterval
            ]
        );
    }

    #[test]
    fn held_controls_repeat_after_the_delay() {
        let mut operation = Operation::default();
        assert_eq!(operation.repeats(5_000), 0);
        operation.hold_to_repeat = true;
        assert_eq!(operation.repeats(499), 0);
        assert_eq!(operation.repeats(500), 1);
        assert_eq!(operation.repeats(699), 2);
        assert_eq!(operation.repeats(700), 3);
        operation.repeat_interval_ms = 0;
        assert_eq!(operation.repeats(502), 3);
    }

    #[test]
    fn settings_read_as_json() {
        let settings: Settings = serde_json::from_str(
            r#"{"comfort": {"reduce_stimulation": true, "exceptions": {"particles": true}},
                "haptics": {"on": []}}"#,
        )
        .unwrap();
        assert!(settings.comfort.allows(Effect::Particles));
        assert!(settings.haptics.on.is_empty());
        assert_eq!(settings.display, Display::default());
        let settings: Settings =
            serde_json::from_str(r#"{"operation": {"one_handed": true, "hand": "left"}}"#).unwrap();
        assert!(settings.operation.one_handed && settings.operation.hand == Hand::Left);
        assert!(!settings.operation.hold_to_repeat);
    }
}
