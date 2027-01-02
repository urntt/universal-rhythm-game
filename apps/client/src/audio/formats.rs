//! Negotiate the stream on the resolved endpoint. The settings screen's earlier probe is only a hint.

use std::collections::BTreeSet;

use anyhow::{Result, ensure};
use cpal::traits::DeviceTrait;
use cpal::{
    BufferSize, SampleFormat, StreamConfig, SupportedBufferSize, SupportedStreamConfig, SupportedStreamConfigRange,
};
use urg_audio::devices::{BUFFER_FRAMES, Profile};

use super::{MAX_SAMPLE_RATE, OutputKey, routes};

// Offer common rates within continuous ranges and keep individually reported rates such as 44,056 Hz.
// Neither rate nor period ranges from a driver may be expanded frame by frame.
const RATES: &[u32] = &[
    8000, 11025, 16000, 22050, 24000, 32000, 44100, 48000, 88200, 96000, 176400, 192000, 352800, 384000,
];

// Scale the 128-frame target at 48 kHz with the stream rate. Compare integer
// products so that 5 ms is a strict upper bound even at non-standard rates.
const TARGET_FRAMES: u64 = 128;
const REFERENCE_RATE: u64 = 48_000;
const SHORT_PERIOD_MS: u64 = 5;

fn short_period(rate: u32, frames: u32) -> bool {
    BUFFER_FRAMES.contains(&frames) && u64::from(frames) * 1_000 <= u64::from(rate) * SHORT_PERIOD_MS
}

/// Pick a short period request from the reported options for this rate, if available.
/// This describes the requested period only. It cannot predict callback sizes or output latency.
pub fn low_latency_buffer(rate: u32, options: &[u32]) -> Option<u32> {
    if !(1..=MAX_SAMPLE_RATE).contains(&rate) {
        return None;
    }
    let target = u64::from(rate) * TARGET_FRAMES;
    options
        .iter()
        .copied()
        .filter(|&n| short_period(rate, n))
        .min_by_key(|&n| ((u64::from(n) * REFERENCE_RATE).abs_diff(target), n))
}

/// The sample rate and period request accepted when opening a stream.
/// The callback may deliver a different number of frames on every call.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct StreamFormat {
    /// The mixer's output rate, in frames per second.
    pub sample_rate: u32,
    /// Fixed period request, or `None` for the backend's default.
    pub buffer_frames: Option<u32>,
}

impl StreamFormat {
    /// Whether the stream had to drop a rate, period or mode preference.
    /// This backend cannot request exclusive access. Low latency requests a short
    /// period, with an explicit frame count taking precedence if both are supplied.
    pub fn differs_from(self, profile: Profile) -> bool {
        let period_matches = if profile.is_low_latency {
            self.buffer_frames.is_some_and(|n| {
                short_period(self.sample_rate, n) && profile.buffer_frames.is_none_or(|requested| n == requested)
            })
        } else {
            profile.buffer_frames == self.buffer_frames
        };
        profile.is_exclusive || profile.sample_rate.is_some_and(|rate| rate != self.sample_rate) || !period_matches
    }
}

/// Choices for one endpoint, keeping the default channel layout.
#[derive(Clone, Debug)]
pub struct OutputFormats {
    default: SupportedStreamConfig,
    ranges: Vec<SupportedStreamConfigRange>,
}

impl OutputFormats {
    /// Probe one connected output, without opening a stream or substituting another device.
    /// Run this off the UI thread. Probe again when starting audio.
    ///
    /// # Errors
    ///
    /// The output is missing or its stream configuration could not be read.
    pub fn probe(key: OutputKey) -> Result<Self> {
        let (endpoint, device) = routes::resolve(Some(key))?;
        ensure!(endpoint.key == Some(key), "selected audio output unavailable");
        let default = device.default_output_config()?;
        Ok(Self::new(default, device.supported_output_configs()?))
    }

    fn new(default: SupportedStreamConfig, ranges: impl IntoIterator<Item = SupportedStreamConfigRange>) -> Self {
        let mut ranges = ranges
            .into_iter()
            .filter(|range| range.channels() == default.channels() && !range.sample_format().is_dsd())
            .collect::<Vec<_>>();
        ranges.sort_by(|a, b| {
            let same = |range: &SupportedStreamConfigRange| range.sample_format() == default.sample_format();
            same(b).cmp(&same(a)).then_with(|| b.cmp_default_heuristics(a))
        });
        Self { default, ranges }
    }

    /// Channel count the player will open, independent of the requested sample rate.
    pub fn output_channels(&self) -> u16 {
        self.default.channels()
    }

    /// Sample rate used when following this device's default.
    pub fn default_rate(&self) -> u32 {
        self.default.sample_rate()
    }

    /// Explicit rate choices, including the default if the mixer supports it.
    pub fn sample_rates(&self) -> Vec<u32> {
        let mut rates = BTreeSet::from([self.default_rate()]);
        for range in &self.ranges {
            let supported = range.min_sample_rate()..=range.max_sample_rate();
            if supported.is_empty() {
                continue;
            }
            let mut standard = RATES.iter().copied().filter(|r| supported.contains(r)).peekable();
            if standard.peek().is_none() {
                // Keep narrow, non-standard intervals selectable without expanding arbitrary ranges.
                rates.extend([*supported.start(), *supported.end()]);
            }
            rates.extend(standard);
        }
        rates.into_iter().filter(|&rate| self.config(rate).is_some()).collect()
    }

    fn config(&self, rate: u32) -> Option<SupportedStreamConfig> {
        if !(1..=MAX_SAMPLE_RATE).contains(&rate) {
            return None;
        }
        if rate == self.default_rate() && !self.default.sample_format().is_dsd() {
            return Some(self.default);
        }
        self.ranges.iter().find_map(|range| range.try_with_sample_rate(rate))
    }

    fn limits(&self, rate: u32) -> Option<std::ops::RangeInclusive<u32>> {
        match *self.config(rate)?.buffer_size() {
            SupportedBufferSize::Unknown => None,
            SupportedBufferSize::Range { min, max } => {
                let range = min.max(*BUFFER_FRAMES.start())..=max.min(*BUFFER_FRAMES.end());
                (!range.is_empty()).then_some(range)
            }
        }
    }

    /// Fixed period options for a rate, or the default rate when omitted.
    /// Include both boundaries even for non-power-of-two and fixed device periods.
    pub fn buffer_sizes(&self, rate: Option<u32>) -> Vec<u32> {
        let Some(range) = self.limits(rate.unwrap_or_else(|| self.default_rate())) else {
            return Vec::new();
        };
        let mut sizes = vec![*range.start(), *range.end()];
        sizes.extend((0..u32::BITS).map(|i| 1 << i).filter(|n| range.contains(n)));
        sizes.sort_unstable();
        sizes.dedup();
        sizes
    }

    // Retain the requested rate when only the period is unavailable. If the driver rejects the
    // whole rate, try the same period at its default, then the unmodified default. Never retry a pair.
    fn attempts(&self, profile: Profile) -> Vec<StreamFormat> {
        let mut choices = Vec::with_capacity(4);
        for rate in [profile.sample_rate, Some(self.default_rate())].into_iter().flatten() {
            if self.config(rate).is_none() {
                continue;
            }
            let fixed = if profile.is_low_latency && profile.buffer_frames.is_none() {
                low_latency_buffer(rate, &self.buffer_sizes(Some(rate)))
            } else {
                profile
                    .buffer_frames
                    .filter(|size| self.limits(rate).is_some_and(|r| r.contains(size)))
            };
            for buffer_frames in [fixed, None] {
                let option = StreamFormat {
                    sample_rate: rate,
                    buffer_frames,
                };
                if !choices.contains(&option) {
                    choices.push(option);
                }
            }
        }
        choices
    }

    pub(super) fn open<T>(
        &self,
        profile: Profile,
        mut start: impl FnMut(StreamConfig, SampleFormat) -> Result<T>,
    ) -> Result<(T, StreamFormat)> {
        let mut failure = None;
        for option in self.attempts(profile.check()?) {
            let Some(supported) = self.config(option.sample_rate) else {
                continue;
            };
            let mut config = supported.config();
            ensure!(config.channels != 0, "invalid output channel count");
            if let Some(size) = option.buffer_frames {
                config.buffer_size = BufferSize::Fixed(size);
            }
            match start(config, supported.sample_format()) {
                Ok(stream) => return Ok((stream, option)),
                Err(error) => failure = Some(error),
            }
        }
        Err(failure.unwrap_or_else(|| anyhow::anyhow!("no usable output sample rate")))
    }

    pub(super) fn for_playback(device: &cpal::Device, profile: Profile) -> Result<Self> {
        let default = device.default_output_config()?;
        // Only probe alternatives when the user requests a different rate. Some drivers can
        // open the default even when probing fails. The host reports a dropped rate to the user.
        if profile.sample_rate.is_some_and(|rate| rate != default.sample_rate())
            && let Ok(ranges) = device.supported_output_configs()
        {
            return Ok(Self::new(default, ranges));
        }
        Ok(Self::new(default, []))
    }
}

#[cfg(test)]
mod tests;
