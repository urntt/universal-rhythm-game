//! Output devices and their settings, as VISION's advanced audio settings describe them.
//!
//! Each output device keeps its own [`Profile`]: sample rate, buffer size, how many sounds may play at once,
//! low-latency and exclusive mode, and its audio calibration. [`select`] picks the device to play on from the ones
//! the host found: the player's choice while it is connected, otherwise the system default. Switching devices, or
//! losing one, brings back the profile saved for the device in use, so headphones keep their own calibration.
//!
//! ```
//! use urg_audio::devices::{Output, Profile, Settings, select};
//!
//! let speakers = Output::new("speakers", true);
//! let headphones = Output::new("bt-headphones", false);
//! let mut settings = Settings { preferred: Some("bt-headphones".into()), ..Settings::default() };
//! settings.profiles.insert("bt-headphones".into(), Profile { audio_offset: 0.18, ..Profile::default() });
//!
//! let chosen = select(&settings, &[speakers.clone(), headphones]).expect("a device is connected");
//! assert_eq!((chosen.id.as_str(), chosen.profile.audio_offset), ("bt-headphones", 0.18));
//! // The headphones disconnect: play on the system default with its own calibration.
//! let fallback = select(&settings, &[speakers]).expect("a device is connected");
//! assert_eq!((fallback.id.as_str(), fallback.is_preferred, fallback.profile.audio_offset), ("speakers", false, 0.0));
//! ```

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use thiserror::Error;

/// The largest calibration offset either way, in seconds, the same as the calibration centre's limit in
/// `urg_playback`.
pub const MAX_OFFSET: f64 = 2.0;
/// The smallest and largest buffer, in frames.
pub const BUFFER_FRAMES: std::ops::RangeInclusive<u32> = 16..=16_384;
/// The most sounds that may play at once.
pub const MAX_VOICES: u16 = 256;
/// How many sounds may play at once by default.
pub const DEFAULT_VOICES: u16 = 64;

/// An output device the host found.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Output {
    /// A name that stays the same across runs.
    pub id: String,
    /// The name to show.
    #[serde(default)]
    pub name: String,
    /// Whether the system plays on it by default.
    #[serde(default)]
    pub is_system_default: bool,
    /// Whether it can be opened for URG alone.
    #[serde(default)]
    pub supports_exclusive: bool,
    /// Whether it has a low-latency mode.
    #[serde(default)]
    pub supports_low_latency: bool,
    /// The sample rates it takes, or empty when the host cannot tell.
    #[serde(default)]
    pub sample_rates: Vec<u32>,
}

impl Output {
    /// A device without exclusive or low-latency mode, taking any sample rate, named after its ID.
    pub fn new(id: &str, is_system_default: bool) -> Self {
        Self {
            id: id.to_owned(),
            name: id.to_owned(),
            is_system_default,
            supports_exclusive: false,
            supports_low_latency: false,
            sample_rates: Vec::new(),
        }
    }
}

/// Physical output pairs exposed for independent attenuation.
pub const OUTPUT_PAIRS: usize = 4;

/// Routing of a stereo mix to numbered device outputs, in consecutive pairs.
/// A single remaining channel receives the arithmetic mean. Channels after eight remain silent.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ChannelMix {
    /// Send the mean of left and right to each enabled channel instead of preserving stereo.
    pub mono: bool,
    /// Percent of the final mix for outputs 1–2, 3–4, 5–6 and 7–8, respectively.
    pub pairs: [u8; OUTPUT_PAIRS],
}

impl Default for ChannelMix {
    fn default() -> Self {
        // Additional pairs can feed a separate room or recording device. They require explicit opt-in.
        Self {
            mono: false,
            pairs: [100, 0, 0, 0],
        }
    }
}

impl ChannelMix {
    /// Whether a connected output can receive any part of the mix at these levels.
    pub fn is_enabled_on(&self, channels: u16) -> bool {
        self.pairs
            .iter()
            .take(usize::from(channels).div_ceil(2))
            .any(|&gain| gain > 0)
    }

    /// Whether playback uses the original front pair without any attenuation or remapping.
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }
}

/// One device's settings.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Profile {
    /// The sample rate to open it at, or `None` for the device's own.
    pub sample_rate: Option<u32>,
    /// The buffer size in frames, or `None` for the platform's choice.
    pub buffer_frames: Option<u32>,
    /// How many sounds may play at once; the quietest oldest one stops for a new one past this.
    pub max_voices: u16,
    /// Output channel levels for this device, after all music and cue gains.
    #[serde(skip_serializing_if = "ChannelMix::is_default")]
    pub channels: ChannelMix,
    /// Whether to ask for low-latency mode.
    pub is_low_latency: bool,
    /// Whether to open the device for URG alone.
    pub is_exclusive: bool,
    /// How late sound is heard on this device, in seconds, as the calibration centre's audio offset.
    pub audio_offset: f64,
    /// How much later hit sounds are heard beyond `audio_offset`, in seconds.
    pub hitsound_offset: f64,
}

impl Default for Profile {
    fn default() -> Self {
        Self {
            sample_rate: None,
            buffer_frames: None,
            max_voices: DEFAULT_VOICES,
            channels: ChannelMix::default(),
            is_low_latency: false,
            is_exclusive: false,
            audio_offset: 0.0,
            hitsound_offset: 0.0,
        }
    }
}

/// Why a profile cannot be saved.
#[derive(Debug, Clone, Copy, PartialEq, Error, Serialize)]
#[serde(rename_all = "snake_case", tag = "problem", content = "value")]
pub enum Invalid {
    /// The sample rate is 0.
    #[error("the sample rate must be above 0")]
    SampleRate,
    /// The buffer is outside [`BUFFER_FRAMES`].
    #[error("the buffer of {0} frames is not from 16 to 16384")]
    Buffer(u32),
    /// No sound could play, or more than [`MAX_VOICES`] would.
    #[error("{0} sounds at once is not from 1 to {MAX_VOICES}")]
    Voices(u16),
    /// A pair would exceed full volume.
    #[error("output pair volume {0}% is above 100%")]
    ChannelVolume(u8),
    /// An offset is not a number within [`MAX_OFFSET`] either way.
    #[error("the offset {0} is not within {MAX_OFFSET} seconds")]
    Offset(f64),
}

impl Profile {
    /// The profile, if its values can be used.
    ///
    /// # Errors
    ///
    /// The first [`Invalid`] value in the sample rate, buffer, voice count, channel volumes or offsets.
    pub fn check(self) -> Result<Self, Invalid> {
        if self.sample_rate == Some(0) {
            return Err(Invalid::SampleRate);
        }
        if let Some(frames) = self.buffer_frames.filter(|frames| !BUFFER_FRAMES.contains(frames)) {
            return Err(Invalid::Buffer(frames));
        }
        if !(1..=MAX_VOICES).contains(&self.max_voices) {
            return Err(Invalid::Voices(self.max_voices));
        }
        if let Some(value) = self.channels.pairs.into_iter().find(|&value| value > 100) {
            return Err(Invalid::ChannelVolume(value));
        }
        for offset in [self.audio_offset, self.hitsound_offset] {
            if !(-MAX_OFFSET..=MAX_OFFSET).contains(&offset) {
                return Err(Invalid::Offset(offset));
            }
        }
        Ok(self)
    }
}

/// The player's audio output settings.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Settings {
    /// The device the player chose, by ID, or `None` to follow the system default.
    #[serde(default)]
    pub preferred: Option<String>,
    /// Each device's saved settings, by ID.
    #[serde(default)]
    pub profiles: BTreeMap<String, Profile>,
}

/// A setting the device in use cannot honour, switched off for it without changing the saved profile.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Dropped {
    /// Exclusive mode.
    Exclusive,
    /// Low-latency mode.
    LowLatency,
    /// The sample rate, which goes back to the device's own.
    SampleRate,
}

/// The device to play on.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Selection {
    /// Its ID.
    pub id: String,
    /// Whether it is the device the player chose; `false` while that one is missing or when none was chosen.
    pub is_preferred: bool,
    /// Whether no profile was saved for it, so that the host can suggest calibrating it.
    pub is_new: bool,
    /// The settings to open it with: its saved profile with what it cannot do switched off.
    pub profile: Profile,
    /// What was switched off.
    pub dropped: Vec<Dropped>,
}

/// The device to play on among `outputs`: the preferred one while it is connected, otherwise the system default,
/// otherwise the first. `None` when no device is connected.
pub fn select(settings: &Settings, outputs: &[Output]) -> Option<Selection> {
    let preferred = settings
        .preferred
        .as_ref()
        .and_then(|id| outputs.iter().find(|output| &output.id == id));
    let output = preferred
        .or_else(|| outputs.iter().find(|output| output.is_system_default))
        .or_else(|| outputs.first())?;
    let saved = settings.profiles.get(&output.id);
    let mut profile = saved.copied().unwrap_or_default();
    let mut dropped = Vec::new();
    if profile.is_exclusive && !output.supports_exclusive {
        profile.is_exclusive = false;
        dropped.push(Dropped::Exclusive);
    }
    if profile.is_low_latency && !output.supports_low_latency {
        profile.is_low_latency = false;
        dropped.push(Dropped::LowLatency);
    }
    if let Some(rate) = profile.sample_rate
        && !output.sample_rates.is_empty()
        && !output.sample_rates.contains(&rate)
    {
        profile.sample_rate = None;
        dropped.push(Dropped::SampleRate);
    }
    Some(Selection {
        id: output.id.clone(),
        is_preferred: preferred.is_some(),
        is_new: saved.is_none(),
        profile,
        dropped,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn outputs() -> Vec<Output> {
        let mut interface = Output::new("interface", false);
        interface.supports_exclusive = true;
        interface.sample_rates = vec![44_100, 48_000];
        vec![Output::new("speakers", true), interface]
    }

    #[test]
    fn the_preferred_device_wins_while_connected() {
        let settings = Settings {
            preferred: Some("interface".into()),
            ..Settings::default()
        };
        let chosen = select(&settings, &outputs()).unwrap();
        assert_eq!(chosen.id, "interface");
        assert!(chosen.is_preferred && chosen.is_new);
        assert_eq!(chosen.profile, Profile::default());
    }

    #[test]
    fn a_missing_device_falls_back_to_the_system_default_then_the_first() {
        let settings = Settings {
            preferred: Some("gone".into()),
            ..Settings::default()
        };
        let chosen = select(&settings, &outputs()).unwrap();
        assert_eq!((chosen.id.as_str(), chosen.is_preferred), ("speakers", false));
        let no_default = vec![Output::new("a", false), Output::new("b", false)];
        assert_eq!(select(&Settings::default(), &no_default).unwrap().id, "a");
        assert_eq!(select(&settings, &[]), None);
    }

    #[test]
    fn channel_levels_are_optional_per_device_and_never_amplify() {
        let default = Profile::default();
        let mut saved = serde_json::to_value(default).unwrap();
        assert!(saved.get("channels").is_none());
        assert_eq!(serde_json::from_value::<Profile>(saved.clone()).unwrap(), default);
        assert_eq!(default.channels.pairs, [100, 0, 0, 0]);
        saved["channels"] = serde_json::json!({ "mono": true, "pairs": [0, 80, 100, 21] });
        let custom = serde_json::from_value::<Profile>(saved.clone())
            .unwrap()
            .check()
            .unwrap();
        assert!(custom.channels.mono);
        assert_eq!(serde_json::to_value(custom).unwrap(), saved);
        for index in 0..OUTPUT_PAIRS {
            let mut mix = ChannelMix {
                pairs: [0; OUTPUT_PAIRS],
                ..ChannelMix::default()
            };
            assert!(!mix.is_enabled_on(u16::MAX));
            mix.pairs[index] = 1;
            let first = index as u16 * 2 + 1;
            assert!(!mix.is_enabled_on(first - 1));
            assert!(mix.is_enabled_on(first));
            assert!(mix.is_enabled_on(first + 1));
            let mut invalid = custom;
            invalid.channels.pairs[index] = 101;
            assert_eq!(invalid.check(), Err(Invalid::ChannelVolume(101)));
        }
        saved["channels"]["pairs"] = serde_json::json!([100, 0]);
        assert!(serde_json::from_value::<Profile>(saved).is_err());
    }

    #[test]
    fn settings_a_device_cannot_honour_are_switched_off_for_it() {
        let wanted = Profile {
            is_exclusive: true,
            is_low_latency: true,
            sample_rate: Some(96_000),
            ..Profile::default()
        };
        let mut settings = Settings {
            preferred: Some("interface".into()),
            ..Settings::default()
        };
        settings.profiles.insert("interface".into(), wanted);
        let chosen = select(&settings, &outputs()).unwrap();
        assert!(chosen.profile.is_exclusive && !chosen.profile.is_low_latency);
        assert_eq!(chosen.profile.sample_rate, None);
        assert_eq!(chosen.dropped, [Dropped::LowLatency, Dropped::SampleRate]);
        assert!(!chosen.is_new);
        settings.profiles.insert(
            "interface".into(),
            Profile {
                sample_rate: Some(48_000),
                ..wanted
            },
        );
        assert_eq!(select(&settings, &outputs()).unwrap().profile.sample_rate, Some(48_000));
        settings.profiles.insert(
            "speakers".into(),
            Profile {
                sample_rate: Some(96_000),
                ..Profile::default()
            },
        );
        settings.preferred = None;
        let speakers = select(&settings, &outputs()).unwrap();
        assert_eq!(speakers.profile.sample_rate, Some(96_000));
        assert!(speakers.dropped.is_empty());
    }

    #[test]
    fn profiles_are_checked_before_saving() {
        assert!(Profile::default().check().is_ok());
        assert_eq!(
            Profile {
                sample_rate: Some(0),
                ..Profile::default()
            }
            .check(),
            Err(Invalid::SampleRate)
        );
        assert_eq!(
            Profile {
                buffer_frames: Some(8),
                ..Profile::default()
            }
            .check(),
            Err(Invalid::Buffer(8))
        );
        assert_eq!(
            Profile {
                max_voices: 0,
                ..Profile::default()
            }
            .check(),
            Err(Invalid::Voices(0))
        );
        assert_eq!(
            Profile {
                audio_offset: 2.5,
                ..Profile::default()
            }
            .check(),
            Err(Invalid::Offset(2.5))
        );
        assert!(
            Profile {
                hitsound_offset: f64::NAN,
                ..Profile::default()
            }
            .check()
            .is_err()
        );
    }

    #[test]
    fn settings_read_as_json() {
        let settings: Settings =
            serde_json::from_str(r#"{"preferred": "a", "profiles": {"a": {"audio_offset": 0.1}}}"#).unwrap_or_default();
        assert_eq!(settings.profiles["a"].max_voices, DEFAULT_VOICES);
        let output: Output = serde_json::from_str(r#"{"id": "a"}"#).unwrap_or_else(|_| Output::new("x", false));
        assert!(output.sample_rates.is_empty());
    }
}
