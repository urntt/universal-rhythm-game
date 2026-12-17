//! Whether a network request may go out, as VISION's network controls describe them.
//!
//! The player can turn off every optional network feature, or turn on offline mode, in which URG starts no
//! request by itself: no statistics, update checks, background downloads or cloud sync. [`decide`] says, for the
//! [`Purpose`] of a request, whether it goes, is blocked, or needs the player's leave to go online. What the player
//! starts, such as downloading a chart they picked, is never blocked silently: in offline mode the host asks
//! whether to go online for it.
//!
//! The other switches still apply on top of this one: statistics need the player's consent
//! (`urg_logging::statistics`), and cloud sync and score uploads their own settings.
//!
//! ```
//! use urg_platform::network::{decide, Decision, Purpose, Reason, Settings};
//!
//! let offline = Settings { is_offline: true, ..Settings::default() };
//! assert_eq!(decide(Purpose::UpdateCheck, &offline), Decision::Blocked(Reason::OfflineMode));
//! assert_eq!(decide(Purpose::Download, &offline), Decision::AskToGoOnline);
//! assert_eq!(decide(Purpose::Download, &Settings::default()), Decision::Allowed);
//! ```

use serde::{Deserialize, Serialize};

/// What a request is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Purpose {
    /// Sending usage statistics.
    Statistics,
    /// Checking for a new version of URG, a plugin or a skin.
    UpdateCheck,
    /// Downloading an update or modules in the background.
    BackgroundDownload,
    /// Syncing with the cloud on its own schedule.
    CloudSync,
    /// Uploading a score after a play.
    ScoreUpload,
    /// Something the player asked for just now, such as downloading a chart, browsing an online library, signing
    /// in, sending feedback, uploading a report or syncing by hand.
    Download,
    /// Loading a module of the web app that a feature the player opened needs.
    WebModule,
}

impl Purpose {
    /// Whether the player started it, as opposed to URG starting it by itself.
    pub fn is_player_started(self) -> bool {
        matches!(self, Purpose::Download | Purpose::WebModule)
    }
}

/// The player's network settings.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// Whether offline mode is on.
    pub is_offline: bool,
    /// Whether URG may start optional requests by itself, such as update checks and background downloads.
    pub allows_optional: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            is_offline: false,
            allows_optional: true,
        }
    }
}

/// Why a request is blocked.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Reason {
    /// Offline mode is on.
    OfflineMode,
    /// The player turned optional network features off.
    OptionalOff,
}

/// Whether a request goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "decision", content = "reason")]
pub enum Decision {
    /// It may go.
    Allowed,
    /// It does not go. URG started it by itself, so there is nothing to ask the player.
    Blocked(Reason),
    /// The player asked for it in offline mode: ask whether to go online for it, and send nothing until they agree.
    AskToGoOnline,
}

/// Whether a request for `purpose` may go out under `settings`.
pub fn decide(purpose: Purpose, settings: &Settings) -> Decision {
    match (settings.is_offline, purpose.is_player_started()) {
        (true, true) => Decision::AskToGoOnline,
        (true, false) => Decision::Blocked(Reason::OfflineMode),
        (false, true) => Decision::Allowed,
        (false, false) if settings.allows_optional => Decision::Allowed,
        (false, false) => Decision::Blocked(Reason::OptionalOff),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const AUTOMATIC: [Purpose; 5] = [
        Purpose::Statistics,
        Purpose::UpdateCheck,
        Purpose::BackgroundDownload,
        Purpose::CloudSync,
        Purpose::ScoreUpload,
    ];

    #[test]
    fn offline_mode_starts_nothing_by_itself() {
        let offline = Settings {
            is_offline: true,
            allows_optional: true,
        };
        for purpose in AUTOMATIC {
            assert_eq!(decide(purpose, &offline), Decision::Blocked(Reason::OfflineMode));
        }
        assert_eq!(decide(Purpose::WebModule, &offline), Decision::AskToGoOnline);
    }

    #[test]
    fn turning_optional_features_off_keeps_what_the_player_starts() {
        let quiet = Settings {
            is_offline: false,
            allows_optional: false,
        };
        for purpose in AUTOMATIC {
            assert_eq!(decide(purpose, &quiet), Decision::Blocked(Reason::OptionalOff));
            assert_eq!(decide(purpose, &Settings::default()), Decision::Allowed);
        }
        assert_eq!(decide(Purpose::Download, &quiet), Decision::Allowed);
    }

    #[test]
    fn decisions_use_plain_json() {
        let json = serde_json::to_string(&Decision::Blocked(Reason::OfflineMode)).unwrap();
        assert_eq!(json, r#"{"decision":"blocked","reason":"offline_mode"}"#);
        let settings: Settings = serde_json::from_str(r#"{"is_offline": true}"#).unwrap();
        assert!(settings.allows_optional);
    }
}
