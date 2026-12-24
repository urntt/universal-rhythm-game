//! Cross-host preferences. Device-specific switches can be omitted when exporting from the other host.

use serde::{Deserialize, Serialize};

use crate::choices::CHOICES;

/// Portable settings for the two player hosts. Volumes are percentages. The backup header versions this schema.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Preferences {
    /// Interface locale.
    pub lang: String,
    /// Color scheme.
    pub theme: String,
    /// Default mapping policy, when set by the host.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub strategy: Option<String>,
    /// Independent playback speed.
    pub rate: f64,
    /// Independent note speed.
    pub scroll: f64,
    /// Timeline step unit.
    pub unit: String,
    /// Music gain.
    pub music: f64,
    /// Hit sound gain.
    pub hits: f64,
    /// Timing guide gain.
    pub guide: f64,
    /// Keep pitch while changing speed.
    pub pitch: bool,
    /// Visual offset in milliseconds.
    pub offset: i32,
    /// Background brightness in percent.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub brightness: Option<f64>,
    /// Play the automatic demo.
    pub auto: bool,
    /// Render hit effects.
    pub effects: bool,
    /// Render simulated contacts.
    pub contacts: bool,
    /// Display automatic performance.
    pub hud: bool,
    /// Show the waveform.
    pub wave: bool,
    /// Show note density.
    pub density: bool,
    /// Frame limit, or zero to follow the display.
    pub fps: u32,
    /// Show the performance monitor.
    pub monitor: bool,
    /// Desktop vertical synchronization.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub vsync: Option<bool>,
    /// Prefer the browser's compatibility renderer.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub compatibility: Option<bool>,
    /// Hide controls while playing.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hide: Option<bool>,
}

impl Preferences {
    /// Check the control choices, gains and offset before using the preferences on either device.
    pub fn valid(&self) -> bool {
        let percent = |value: f64| (0.0..=100.0).contains(&value);
        matches!(self.lang.as_str(), "zh-CN" | "en")
            && matches!(self.theme.as_str(), "dark" | "light")
            && matches!(self.unit.as_str(), "seconds" | "beats" | "measures" | "frames")
            && matches!(
                self.strategy.as_deref(),
                None | Some("best_effort" | "gameplay" | "presentation")
            )
            && CHOICES.rates.contains(&self.rate)
            && CHOICES.rates.contains(&self.scroll)
            && CHOICES.fps.contains(&self.fps)
            && (-CHOICES.offset_limit_ms..=CHOICES.offset_limit_ms).contains(&self.offset)
            && [self.music, self.hits, self.guide].into_iter().all(percent)
            && self.brightness.is_none_or(percent)
    }
}
