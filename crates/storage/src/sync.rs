//! Cloud sync settings and reconciling each item (D195), as VISION's cloud sync and backups describe them.
//!
//! The player picks a [`Target`]: the official service, a self-hosted or other sync server, WebDAV or S3-compatible
//! storage, so no full URG server is needed. Each of the ten [`Category`] kinds of data is chosen on its own. New
//! settings turn on the small, personal categories and leave chart files, recordings, resources and projects on the
//! device, since those are large. Sync runs by itself or only when asked, and can wait for Wi-Fi.
//!
//! Device calibration (audio latency, screen parameters, hardware settings) is never synced: settings that belong
//! to one device are kept apart from the shared settings by [`is_device_setting`]. Syncing personal scores between
//! devices is separate from submitting scores to chart servers, which `urg-network` decides.
//!
//! [`reconcile`] compares each item with the version both sides last agreed on, so changes made offline sync once
//! the device is back online. An item changed on one side only is copied to the other; one changed on both sides is
//! a conflict for the player, except in categories whose records only accumulate, such as scores, where both sides
//! are merged.
//!
//! ```
//! use urg_storage::sync::{Action, Category, Network, Settings, Target, Timing, reconcile};
//!
//! let mut settings = Settings::new(Target::WebDav { url: "https://dav.example.org/urg".into() });
//! assert!(settings.categories.contains(&Category::Scores));
//! assert!(!settings.categories.contains(&Category::Charts));
//! settings.wifi_only = true;
//! assert_eq!(settings.when(Network::Metered, false), Timing::WaitForWifi);
//!
//! // Arguments: the version both sides last agreed on, this device's, the target's.
//! assert_eq!(reconcile(Category::Library, Some("a"), Some("a"), Some("b")), Action::Download);
//! assert_eq!(reconcile(Category::Library, Some("a"), Some("b"), Some("c")), Action::Conflict);
//! assert_eq!(reconcile(Category::Scores, Some("a"), Some("b"), Some("c")), Action::Merge);
//! ```

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

#[cfg(test)]
mod tests;

/// A kind of data that is synced or kept on the device as a whole.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Category {
    /// Interface, language, display and play preferences.
    Settings,
    /// Key bindings, device mappings and input presets.
    Input,
    /// Play history, personal bests and statistics.
    Scores,
    /// Favorites, playlists, tags and recently played.
    Library,
    /// Private charts and their assets.
    Charts,
    /// Bookmarks, practice sections and progress.
    Practice,
    /// Input replays and play recordings.
    Recordings,
    /// Mod, judgment and note-mapping presets.
    Presets,
    /// Skins, sound packs and templates.
    Resources,
    /// Chart editor projects, their assets and version history.
    Projects,
}

impl Category {
    /// Every category, in the order of VISION's list.
    pub const ALL: [Self; 10] = [
        Self::Settings,
        Self::Input,
        Self::Scores,
        Self::Library,
        Self::Charts,
        Self::Practice,
        Self::Recordings,
        Self::Presets,
        Self::Resources,
        Self::Projects,
    ];

    /// Whether new sync settings include it: everything but the large files, which stay on the device until the
    /// player adds them.
    pub const fn is_on_by_default(self) -> bool {
        !matches!(self, Self::Charts | Self::Recordings | Self::Resources | Self::Projects)
    }

    /// Whether its records only accumulate, so changes on two devices are merged rather than asked about. Each play
    /// is a record of its own, and personal bests are worked out from all of them.
    pub const fn merges(self) -> bool {
        matches!(self, Self::Scores | Self::Recordings)
    }
}

/// Where synced data goes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "kind")]
pub enum Target {
    /// URG's official sync service, with the player's official account.
    Official,
    /// A self-hosted or other sync server, by host name.
    Server {
        /// The server's host, with a port if needed.
        host: String,
    },
    /// A WebDAV folder.
    WebDav {
        /// The folder's `https://` address.
        url: String,
    },
    /// An S3-compatible bucket.
    S3 {
        /// The service's `https://` address.
        endpoint: String,
        /// The bucket.
        bucket: String,
        /// The folder inside the bucket, or empty for its root.
        #[serde(default)]
        prefix: String,
    },
}

/// Something about sync settings that cannot be used.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, thiserror::Error)]
#[serde(rename_all = "snake_case")]
pub enum Problem {
    /// The server host is not a host name with an optional port, as `urg_protocol::host::is_host` reads one.
    #[error("the sync server must be a host name")]
    BadHost,
    /// A WebDAV or S3 address does not start with `https://`.
    #[error("the storage address must start with https://")]
    NotHttps,
    /// A WebDAV or S3 address starts with `https://` but its server is not a host name with an optional port, or it
    /// holds a space (D348).
    #[error("the storage address must name a server after https://")]
    BadAddress,
    /// The S3 bucket is empty.
    #[error("the S3 bucket is missing")]
    MissingBucket,
}

impl Target {
    /// What keeps this target from being used, if anything. Addresses must use HTTPS, because synced data includes
    /// scores, settings and private charts.
    pub fn check(&self) -> Option<Problem> {
        match self {
            Self::Official => None,
            // Hosts compare in lower case, so a host typed in capitals is still one (D347).
            Self::Server { host } => {
                (!urg_protocol::host::is_host(&host.to_ascii_lowercase())).then_some(Problem::BadHost)
            }
            Self::WebDav { url } => check_address(url),
            Self::S3 { endpoint, bucket, .. } => {
                if let Some(problem) = check_address(endpoint) {
                    Some(problem)
                } else if bucket.trim().is_empty() {
                    Some(Problem::MissingBucket)
                } else {
                    None
                }
            }
        }
    }
}

/// What is wrong with a WebDAV or S3 address, if anything (D348): it must start with `https://`, in any case as
/// schemes are, then name its server as [`urg_protocol::host::is_host`] reads one, in any case as hosts are, before
/// an optional path, and hold no space or control character. A user name or password in the address is refused
/// with the server, since it is not a host name; credentials belong in the host's own store.
fn check_address(url: &str) -> Option<Problem> {
    const SCHEME: &str = "https://";
    let is_https = url
        .get(..SCHEME.len())
        .is_some_and(|scheme| scheme.eq_ignore_ascii_case(SCHEME));
    if !is_https {
        return Some(Problem::NotHttps);
    }
    let rest = &url[SCHEME.len()..];
    let server = rest.split(['/', '?', '#']).next().unwrap_or_default();
    let is_clean = !rest.chars().any(|c| c.is_whitespace() || c.is_control());
    (!is_clean || !urg_protocol::host::is_host(&server.to_ascii_lowercase())).then_some(Problem::BadAddress)
}

/// Whether sync runs by itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    /// After changes and at start, when the network allows.
    #[default]
    Automatic,
    /// Only when the player asks.
    Manual,
}

/// The network the device is on now, as the platform reports it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Network {
    /// No connection.
    Offline,
    /// Wi-Fi, Ethernet or another unmetered connection.
    Wifi,
    /// Mobile data or another metered connection.
    Metered,
}

/// What to do about syncing now.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Timing {
    /// Sync now.
    Now,
    /// Keep the changes and sync once a connection is back.
    WaitForConnection,
    /// Keep the changes and sync once on Wi-Fi.
    WaitForWifi,
    /// Nothing to do until the player asks, or sync is off.
    Idle,
}

/// A player's sync choices for one local profile.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// Where data goes, or `None` while sync is off.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub target: Option<Target>,
    /// The categories synced.
    pub categories: BTreeSet<Category>,
    /// Whether sync runs by itself.
    pub mode: Mode,
    /// Whether to sync only on Wi-Fi.
    pub wifi_only: bool,
}

impl Settings {
    /// New settings syncing to `target`, with the categories that are on by default, running by itself on any
    /// network.
    pub fn new(target: Target) -> Self {
        Self {
            target: Some(target),
            categories: Category::ALL
                .into_iter()
                .filter(|category| category.is_on_by_default())
                .collect(),
            mode: Mode::Automatic,
            wifi_only: false,
        }
    }

    /// Whether to sync now on `network`, `asked` when the player pressed sync. A request by the player goes ahead on
    /// mobile data even with Wi-Fi only on, since they chose to; offline it waits like everything else.
    pub fn when(&self, network: Network, asked: bool) -> Timing {
        let is_ready = self.target.is_some() && !self.categories.is_empty();
        if !is_ready || (self.mode == Mode::Manual && !asked) {
            return Timing::Idle;
        }
        match network {
            Network::Offline => Timing::WaitForConnection,
            Network::Metered if self.wifi_only && !asked => Timing::WaitForWifi,
            _ => Timing::Now,
        }
    }

    /// Whether `category` is synced.
    pub fn syncs(&self, category: Category) -> bool {
        self.target.is_some() && self.categories.contains(&category)
    }
}

/// Setting keys that belong to one device and are never synced: audio latency and other calibration, screen
/// parameters and hardware settings. Keys are dotted names; these prefixes cover the key itself and everything under
/// it.
pub const DEVICE_SETTING_PREFIXES: [&str; 5] = ["audio.latency", "calibration", "display.screen", "hardware", "device"];

/// Whether the setting `key` belongs to this device alone, so syncing shared settings leaves it as it is.
pub fn is_device_setting(key: &str) -> bool {
    DEVICE_SETTING_PREFIXES.iter().any(|prefix| {
        key.strip_prefix(prefix)
            .is_some_and(|rest| rest.is_empty() || rest.starts_with('.'))
    })
}

/// What to do with one synced item.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Action {
    /// Both sides already agree.
    Nothing,
    /// Copy this device's version to the target.
    Upload,
    /// Copy the target's version to this device.
    Download,
    /// Delete it from the target, because it was deleted here.
    DeleteRemote,
    /// Delete it here, because it was deleted on another device.
    DeleteLocal,
    /// Combine both versions, for categories whose records only accumulate.
    Merge,
    /// Both sides changed it differently; the player chooses which to keep, and the other is kept as an earlier
    /// version.
    Conflict,
}

/// What to do with one item, given its content hash on this device (`local`), on the target (`remote`) and when the
/// two last agreed (`base`); `None` means absent. A side that still matches the base gives way to the side that
/// changed. Two different changes conflict, or merge in a category that [`Category::merges`]; a deletion on one side
/// against a change on the other keeps the change, by copying it back.
pub fn reconcile(category: Category, base: Option<&str>, local: Option<&str>, remote: Option<&str>) -> Action {
    if local == remote {
        return Action::Nothing;
    }
    if local == base {
        return if remote.is_some() {
            Action::Download
        } else {
            Action::DeleteLocal
        };
    }
    if remote == base {
        return if local.is_some() {
            Action::Upload
        } else {
            Action::DeleteRemote
        };
    }
    match (local, remote) {
        (Some(_), None) => Action::Upload,
        (None, Some(_)) => Action::Download,
        _ if category.merges() => Action::Merge,
        _ => Action::Conflict,
    }
}
