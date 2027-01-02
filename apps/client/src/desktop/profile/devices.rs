//! Physical output latency stays on this host, separate from portable playback settings.

use std::time::Instant;

use serde::{Deserialize, Serialize};
use urg_audio::devices::{self, ChannelMix, DEFAULT_VOICES};
use urg_client::audio::{MAX_SAMPLE_RATE, OutputKey};
use urg_client::choices::CHOICES;

use super::{DEBOUNCE, Issue, Profile};

// Leave room for every other setting, including a pinned output, in the 64 KiB preferences file.
// A regression test fills the entire map and checks the size of the formatted document.
pub(crate) const MAX_RECORDS: usize = 256;

// Retain the numeric wire format for existing manual preferences. The short
// preset is mutually exclusive with a fixed size and takes no more space.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Buffer {
    #[serde(rename = "low")]
    LowLatency,
    #[serde(untagged)]
    Fixed(u32),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Tuning {
    pub audio_ms: i32,
    pub hitsound_ms: i32,
    pub voices: u16,
    #[serde(skip_serializing_if = "ChannelMix::is_default")]
    pub channels: ChannelMix,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sample_rate: Option<u32>,
    #[serde(rename = "buffer_frames", skip_serializing_if = "Option::is_none")]
    pub buffer: Option<Buffer>,
}

impl Default for Tuning {
    fn default() -> Self {
        Self {
            audio_ms: 0,
            hitsound_ms: 0,
            voices: DEFAULT_VOICES,
            channels: ChannelMix::default(),
            sample_rate: None,
            buffer: None,
        }
    }
}

impl Tuning {
    pub(super) fn valid(self) -> bool {
        let limit = CHOICES.offset_limit_ms;
        (-limit..=limit).contains(&self.audio_ms)
            && (-limit..=limit).contains(&self.hitsound_ms)
            && self.sample_rate.is_none_or(|rate| rate <= MAX_SAMPLE_RATE)
            && self.profile().check().is_ok()
    }

    pub fn profile(self) -> devices::Profile {
        devices::Profile {
            audio_offset: f64::from(self.audio_ms) / 1000.0,
            hitsound_offset: f64::from(self.hitsound_ms) / 1000.0,
            max_voices: self.voices,
            channels: self.channels,
            sample_rate: self.sample_rate,
            buffer_frames: match self.buffer {
                Some(Buffer::Fixed(n)) => Some(n),
                _ => None,
            },
            is_low_latency: self.buffer == Some(Buffer::LowLatency),
            ..devices::Profile::default()
        }
    }
}

impl Profile {
    pub fn tuning(&self, actual: Option<OutputKey>) -> Tuning {
        actual
            .and_then(|key| self.saved.device_audio.get(&key).copied())
            .unwrap_or_default()
    }

    pub fn device_keys(&self) -> impl Iterator<Item = OutputKey> + '_ {
        self.saved.device_audio.keys().copied()
    }

    pub fn set_tuning(&mut self, key: OutputKey, next: Tuning, now: Instant) -> Result<bool, Issue> {
        let records = &mut self.saved.device_audio;
        if !next.valid() {
            return Err(Issue::Invalid);
        }
        if next == Tuning::default() {
            if records.remove(&key).is_none() {
                return Ok(false);
            }
        } else {
            if records.len() >= MAX_RECORDS && !records.contains_key(&key) {
                return Err(Issue::Invalid);
            }
            if records.insert(key, next) == Some(next) {
                return Ok(false);
            }
        }
        if self.writable() {
            self.due = Some(now + DEBOUNCE);
        }
        Ok(true)
    }
}
