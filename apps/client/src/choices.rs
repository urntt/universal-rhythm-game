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

/// Application limits, independent of platform storage and user preferences.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Choices {
    /// Selectable music and note speed multipliers.
    pub rates: Vec<f64>,
    /// Selectable display frame limits. Zero follows the display.
    pub fps: Vec<u32>,
    /// Maximum number of paired submission and music clock readings to retain.
    pub sync_samples: usize,
    /// Largest absolute presentation offset in milliseconds.
    pub offset_limit_ms: i32,
    /// Selectable output profiles. Picking one never changes the system output.
    pub calibration_targets: Vec<CalibrationTarget>,
    /// Default percentage opacity of the background image or movie.
    pub background_percent: u8,
    /// Combined chart and attachment limit in MiB.
    #[serde(rename = "maxOpenMiB")]
    pub max_open_mib: u64,
    /// File extensions identifying the chart when several files are selected.
    pub extensions: Vec<String>,
}

impl Choices {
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
    fn choices_include_defaults_and_are_ordered() {
        assert!(CHOICES.rates.contains(&1.0));
        assert!(CHOICES.rates.windows(2).all(|pair| pair[0] < pair[1]));
        assert!(CHOICES.fps.contains(&0));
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
