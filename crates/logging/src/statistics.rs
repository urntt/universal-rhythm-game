//! Usage statistics, as VISION's privacy and data management describes them.
//!
//! Statistics stay off until the player says yes. [`Consent`] records the answer: declining or closing the prompt
//! keeps them off, and the prompt is not shown again by itself; the player can change the answer at any time on the
//! privacy page. [`may_send`] also says no in offline mode, whatever the answer.
//!
//! A [`Sample`] holds only what VISION lists: the system, app version and hardware class, and counts under the
//! [`CATEGORIES`] such as how often a playfield or feature is used. [`Sample::check`] refuses any other key, and
//! keys that could carry a title, a path or an account: only short lower-case names are allowed, so that a chart's
//! name or a file path cannot get into the statistics by mistake.
//!
//! ```
//! use urg_logging::statistics::{may_send, Consent, Sample};
//!
//! let mut consent = Consent::default();
//! assert!(consent.should_ask() && !may_send(&consent, false));
//! consent.answer(Some(true), 0);
//! assert!(may_send(&consent, false) && !may_send(&consent, true));
//!
//! let mut sample = Sample { os: "linux".into(), app_version: "0.1.0".into(), ..Sample::default() };
//! sample.counts.insert("playfield.ring".into(), 3);
//! assert!(sample.check().is_ok());
//! sample.counts.insert("chart.My Song".into(), 1);
//! assert!(sample.check().is_err());
//! ```

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// The kinds of count a sample may hold, as the part of a key before the dot.
pub const CATEGORIES: [&str; 5] = ["playfield", "feature", "format", "performance", "compatibility"];

/// The longest name allowed after the category.
pub const MAX_NAME_LENGTH: usize = 48;

/// What the player answered.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "state")]
pub enum Consent {
    /// Not asked yet.
    #[default]
    NotAsked,
    /// Said yes.
    Granted {
        /// When, in milliseconds since the Unix epoch.
        at: i64,
    },
    /// Said no, or turned statistics off later.
    Declined {
        /// When, in milliseconds since the Unix epoch.
        at: i64,
    },
    /// Closed the prompt without answering.
    Dismissed {
        /// When, in milliseconds since the Unix epoch.
        at: i64,
    },
}

impl Consent {
    /// Whether to show the prompt: only when the player was never asked.
    pub fn should_ask(&self) -> bool {
        *self == Consent::NotAsked
    }

    /// Records the player's answer at `now`: `Some(true)` for yes, `Some(false)` for no, `None` for closing the
    /// prompt or the privacy page's switch left as it was.
    pub fn answer(&mut self, answer: Option<bool>, now: i64) {
        *self = match answer {
            Some(true) => Consent::Granted { at: now },
            Some(false) => Consent::Declined { at: now },
            None if matches!(self, Consent::NotAsked) => Consent::Dismissed { at: now },
            None => *self,
        };
    }

    /// Whether statistics are on.
    pub fn is_granted(&self) -> bool {
        matches!(self, Consent::Granted { .. })
    }
}

/// Whether statistics may be collected and sent: only with the player's yes and outside offline mode.
pub fn may_send(consent: &Consent, is_offline: bool) -> bool {
    consent.is_granted() && !is_offline
}

/// One batch of statistics.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Sample {
    /// The operating system or browser family, such as `windows` or `android`.
    pub os: String,
    /// The app version.
    pub app_version: String,
    /// The hardware class, such as `desktop`, `phone` or `tablet`.
    pub hardware_class: String,
    /// Counts by key, such as `playfield.ring` or `format.simai`.
    pub counts: BTreeMap<String, u64>,
}

/// Why a sample was refused.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Rejected {
    /// A key is not a category in [`CATEGORIES`] followed by a short lower-case name.
    #[error("statistics key {0:?} is not one of the allowed kinds")]
    Key(String),
    /// The system, version or hardware class is not a short plain name.
    #[error("statistics field {0} is not a short plain name")]
    Field(&'static str),
}

fn is_plain_name(name: &str, extra: &[char]) -> bool {
    !name.is_empty()
        && name.len() <= MAX_NAME_LENGTH
        && name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || extra.contains(&c))
}

impl Sample {
    /// Checks that the sample holds only what statistics may hold.
    ///
    /// # Errors
    ///
    /// [`Rejected::Field`] when the system, version or hardware class is not a short plain name, and
    /// [`Rejected::Key`] for a count whose key is not an allowed category and a short lower-case name.
    pub fn check(&self) -> Result<(), Rejected> {
        for (field, value, extra) in [
            ("os", &self.os, &[][..]),
            ("app_version", &self.app_version, &['.', '-', '+'][..]),
            ("hardware_class", &self.hardware_class, &[][..]),
        ] {
            if !value.is_empty() && !is_plain_name(value, extra) {
                return Err(Rejected::Field(field));
            }
        }
        for key in self.counts.keys() {
            let allowed = key
                .split_once('.')
                .is_some_and(|(category, name)| CATEGORIES.contains(&category) && is_plain_name(name, &['.']));
            if !allowed {
                return Err(Rejected::Key(key.clone()));
            }
        }
        Ok(())
    }

    /// Adds `count` to `key`.
    pub fn add(&mut self, key: &str, count: u64) {
        let total = self.counts.entry(key.to_owned()).or_default();
        *total = total.saturating_add(count);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn statistics_stay_off_until_the_player_says_yes() {
        let mut consent = Consent::default();
        consent.answer(None, 1);
        assert_eq!(consent, Consent::Dismissed { at: 1 });
        assert!(!consent.should_ask() && !may_send(&consent, false));
        consent.answer(Some(true), 2);
        assert!(may_send(&consent, false));
        consent.answer(None, 3);
        assert_eq!(consent, Consent::Granted { at: 2 });
        consent.answer(Some(false), 4);
        assert!(!consent.is_granted() && !consent.should_ask());
    }

    #[test]
    fn offline_mode_sends_nothing() {
        assert!(!may_send(&Consent::Granted { at: 0 }, true));
    }

    #[test]
    fn samples_hold_only_allowed_keys() {
        let mut sample = Sample {
            os: "windows".into(),
            app_version: "0.1.0-alpha.1".into(),
            ..Sample::default()
        };
        sample.add("feature.practice", 2);
        sample.add("feature.practice", u64::MAX);
        sample.add("compatibility.renderer.webgl2", 1);
        assert_eq!(sample.counts["feature.practice"], u64::MAX);
        assert!(sample.check().is_ok());
        for key in [
            "title.song",
            "format",
            "format.",
            "format.Simai",
            "format./home/kim",
            "feature.a b",
            ".x",
        ] {
            let mut bad = sample.clone();
            bad.add(key, 1);
            assert_eq!(bad.check(), Err(Rejected::Key(key.into())), "{key}");
        }
        let long = format!("feature.{}", "a".repeat(MAX_NAME_LENGTH + 1));
        let mut bad = sample.clone();
        bad.add(&long, 1);
        assert!(bad.check().is_err());
        let mut bad = sample.clone();
        bad.os = "Windows 11 (kim's PC)".into();
        assert_eq!(bad.check(), Err(Rejected::Field("os")));
    }

    #[test]
    fn consent_reads_from_plain_json() {
        let consent: Consent = serde_json::from_str(r#"{"state": "granted", "at": 5}"#).unwrap();
        assert!(consent.is_granted());
        assert_eq!(
            serde_json::to_string(&Consent::NotAsked).unwrap(),
            r#"{"state":"not_asked"}"#
        );
    }
}
