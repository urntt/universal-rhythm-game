//! Updates, version locks and rollback, as VISION's plugin manager lists them (D156).
//!
//! A plugin source lists [`Release`]s. [`update`] picks the newest release a plugin can move to, says whether the
//! move is a breaking one and which installed plugins would stop working with it, and holds it back while the
//! version is locked. [`History`] keeps the versions the player moved away from, so that [`rollback_targets`] can
//! offer them, and rolling back locks the version so that the next check does not undo it.

use serde::{Deserialize, Serialize};

use crate::{Installed, Version, VersionReq};

/// How many earlier versions of each plugin are kept for rollback.
pub const KEPT_VERSIONS: usize = 2;

/// A version of a plugin that a source offers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Release {
    /// Its version.
    pub version: Version,
    /// The plugin API versions it works with, or `None` for any.
    #[serde(default)]
    pub api: Option<VersionReq>,
    /// Whether the source withdrew it, so that it is never offered.
    #[serde(default)]
    pub is_withdrawn: bool,
}

/// What a check for updates found for one plugin.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "update")]
pub enum Update {
    /// No newer release works with this plugin API.
    UpToDate,
    /// The newest release it can move to.
    Available {
        /// Its version.
        version: Version,
        /// Whether it may break what worked before: a new major version, or a new minor version before 1.0.
        is_breaking: bool,
        /// The installed plugins whose requirement it does not meet, by ID.
        breaks: Vec<String>,
    },
    /// A newer release works, but the player locked the current version.
    Locked {
        /// The newest release it could move to.
        version: Version,
    },
    /// A newer release exists, but only for a newer plugin API, so URG has to be updated first.
    NeedsNewerApi {
        /// The newest such release.
        version: Version,
    },
}

/// The update for the installed plugin with the ID `id` among `installed`, from the releases its source offers, with
/// plugin API version `api`. A plugin that is not installed is up to date. Pre-releases are offered only to a plugin
/// whose installed version is itself a pre-release (D346), so a player on a full release is not moved onto a test
/// build.
pub fn update(id: &str, installed: &[Installed], releases: &[Release], api: &Version) -> Update {
    let Some(plugin) = installed.iter().find(|plugin| plugin.manifest.id == id) else {
        return Update::UpToDate;
    };
    let current = &plugin.manifest.version;
    let takes_pre_releases = !current.pre.is_empty();
    let newer = || {
        releases.iter().filter(move |release| {
            !release.is_withdrawn
                && release.version > *current
                && (takes_pre_releases || release.version.pre.is_empty())
        })
    };
    let works = |release: &&Release| release.api.as_ref().is_none_or(|requirement| requirement.matches(api));
    let Some(newest) = newer().filter(works).max_by(|a, b| a.version.cmp(&b.version)) else {
        return match newer().max_by(|a, b| a.version.cmp(&b.version)) {
            Some(release) => Update::NeedsNewerApi {
                version: release.version.clone(),
            },
            None => Update::UpToDate,
        };
    };
    let version = newest.version.clone();
    if plugin.is_locked {
        return Update::Locked { version };
    }
    let breaks = installed
        .iter()
        .filter(|other| {
            other
                .manifest
                .dependencies
                .get(id)
                .is_some_and(|requirement| !requirement.matches(&version))
        })
        .map(|other| other.manifest.id.clone())
        .collect();
    Update::Available {
        is_breaking: is_breaking(current, &version),
        version,
        breaks,
    }
}

/// Whether moving from `from` to `to` may break what worked before, by semantic versioning: the major version
/// changes, or before 1.0 the minor version changes, or before 0.1 any version changes, or the move goes back to
/// an earlier version number. Pre-release and build labels are not looked at (D345), so moving to a pre-release of
/// the next minor version breaks no more than moving to that version would.
pub fn is_breaking(from: &Version, to: &Version) -> bool {
    let numbers = |version: &Version| (version.major, version.minor, version.patch);
    if numbers(to) < numbers(from) {
        return true;
    }
    if from.major > 0 {
        to.major != from.major
    } else if from.minor > 0 {
        (to.major, to.minor) != (0, from.minor)
    } else {
        numbers(to) != numbers(from)
    }
}

/// The earlier versions of one plugin kept for rollback, newest first.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct History {
    /// The versions kept, newest first, at most [`KEPT_VERSIONS`].
    pub kept: Vec<Version>,
}

impl History {
    /// Keeps `version`, the one the player moved away from, and drops the oldest past [`KEPT_VERSIONS`]. Returns the
    /// versions dropped, whose files the host can delete.
    pub fn keep(&mut self, version: Version) -> Vec<Version> {
        self.kept.retain(|kept| *kept != version);
        self.kept.insert(0, version);
        self.kept.sort_by(|a, b| b.cmp(a));
        self.kept.split_off(self.kept.len().min(KEPT_VERSIONS))
    }
}

/// The versions the plugin can go back to from `current`, newest first: the kept versions older than it.
pub fn rollback_targets(history: &History, current: &Version) -> Vec<Version> {
    history.kept.iter().filter(|kept| *kept < current).cloned().collect()
}

/// Rolls `plugin` back to `version` and locks it, so that the next check for updates does not move it forward
/// again; keeps the version it leaves in `history`. Returns the versions dropped from `history`. The host installs
/// the kept package, whose manifest replaces this one when it loads.
pub fn roll_back(plugin: &mut Installed, history: &mut History, version: Version) -> Vec<Version> {
    let left = std::mem::replace(&mut plugin.manifest.version, version.clone());
    history.kept.retain(|kept| *kept != version);
    plugin.is_locked = true;
    history.keep(left)
}

#[cfg(test)]
mod tests {
    use proptest::prelude::any;

    use super::*;
    use crate::Manifest;

    fn v(text: &str) -> Version {
        text.parse().unwrap()
    }

    fn release(version: &str, api: Option<&str>) -> Release {
        Release {
            version: v(version),
            api: api.map(|requirement| requirement.parse().unwrap()),
            is_withdrawn: false,
        }
    }

    fn plugins() -> Vec<Installed> {
        let mut extra = Manifest::new("extra", v("1.0.0"));
        extra.dependencies.insert("base".into(), "^1".parse().unwrap());
        vec![
            Installed::enabled(Manifest::new("base", v("1.2.0"))),
            Installed::enabled(extra),
        ]
    }

    #[test]
    fn updates_pick_the_newest_release_for_this_api() {
        let mut releases = vec![
            release("1.3.0", None),
            release("1.4.0", Some("^0.1")),
            release("2.0.0", Some("^0.2")),
            release("1.1.0", None),
        ];
        let api = Version::new(0, 1, 0);
        assert_eq!(
            update("base", &plugins(), &releases, &api),
            Update::Available {
                version: v("1.4.0"),
                is_breaking: false,
                breaks: vec![]
            }
        );
        releases[1].is_withdrawn = true;
        assert!(
            matches!(update("base", &plugins(), &releases, &api), Update::Available { version, .. }
            if version == v("1.3.0"))
        );
        let later = Version::new(0, 2, 0);
        assert_eq!(
            update("base", &plugins(), &releases, &later),
            Update::Available {
                version: v("2.0.0"),
                is_breaking: true,
                breaks: vec!["extra".into()]
            }
        );
        assert_eq!(
            update("base", &plugins(), &releases[2..3], &api),
            Update::NeedsNewerApi { version: v("2.0.0") }
        );
        assert_eq!(update("base", &plugins(), &releases[3..], &api), Update::UpToDate);
        assert_eq!(update("none", &plugins(), &releases, &api), Update::UpToDate);
    }

    #[test]
    fn pre_releases_are_offered_only_from_a_pre_release() {
        let releases = [release("1.3.0-beta.1", None), release("1.2.1", None)];
        let api = Version::new(0, 1, 0);
        let offered = |installed: &[Installed], releases: &[Release]| match update("base", installed, releases, &api) {
            Update::Available { version, .. } => Some(version),
            _ => None,
        };
        assert_eq!(offered(&plugins(), &releases), Some(v("1.2.1")));
        assert_eq!(update("base", &plugins(), &releases[..1], &api), Update::UpToDate);
        let mut testing = plugins();
        testing[0].manifest.version = v("1.3.0-alpha.2");
        assert_eq!(offered(&testing, &releases), Some(v("1.3.0-beta.1")));
        assert_eq!(offered(&testing, &[release("1.3.0", None)]), Some(v("1.3.0")));
    }

    #[test]
    fn locked_versions_hold_their_updates() {
        let mut installed = plugins();
        installed[0].is_locked = true;
        assert_eq!(
            update("base", &installed, &[release("1.3.0", None)], &Version::new(0, 1, 0)),
            Update::Locked { version: v("1.3.0") }
        );
    }

    #[test]
    fn breaking_follows_semantic_versioning() {
        assert!(!is_breaking(&v("1.2.0"), &v("1.9.3")));
        assert!(is_breaking(&v("1.2.0"), &v("2.0.0")));
        assert!(is_breaking(&v("0.3.1"), &v("0.4.0")));
        assert!(!is_breaking(&v("0.3.1"), &v("0.3.2")));
        assert!(is_breaking(&v("0.0.1"), &v("0.0.2")));
        // Pre-releases break as the version they lead to would (D345).
        assert!(!is_breaking(&v("1.0.0"), &v("1.1.0-beta.1")));
        assert!(!is_breaking(&v("1.2.0-beta.1"), &v("1.2.0-beta.2")));
        assert!(!is_breaking(&v("1.2.0-rc.1"), &v("1.2.0")));
        assert!(is_breaking(&v("1.9.0"), &v("2.0.0-alpha.1")));
        assert!(!is_breaking(&v("0.3.1"), &v("0.3.2-rc.1")));
        assert!(is_breaking(&v("1.2.0"), &v("1.1.9")));
    }

    #[test]
    fn rolling_back_keeps_two_versions_and_locks() {
        let mut history = History::default();
        assert!(history.keep(v("1.0.0")).is_empty());
        assert!(history.keep(v("1.1.0")).is_empty());
        assert_eq!(history.keep(v("1.2.0")), [v("1.0.0")]);
        assert_eq!(history.kept, [v("1.2.0"), v("1.1.0")]);
        assert_eq!(rollback_targets(&history, &v("1.2.5")), [v("1.2.0"), v("1.1.0")]);
        assert_eq!(rollback_targets(&history, &v("1.1.5")), [v("1.1.0")]);

        let mut plugin = Installed::enabled(Manifest::new("base", v("1.3.0")));
        let dropped = roll_back(&mut plugin, &mut history, v("1.1.0"));
        assert_eq!(plugin.manifest.version, v("1.1.0"));
        assert!(plugin.is_locked);
        assert!(dropped.is_empty());
        assert_eq!(history.kept, [v("1.3.0"), v("1.2.0")]);
    }

    #[test]
    fn updates_read_as_json() {
        let release: Release = serde_json::from_str(r#"{"version": "1.0.0"}"#).unwrap();
        assert!(release.api.is_none() && !release.is_withdrawn);
        assert_eq!(
            serde_json::to_string(&Update::Locked { version: v("1.0.0") }).unwrap(),
            r#"{"update":"locked","version":"1.0.0"}"#
        );
    }

    fn versions() -> impl proptest::strategy::Strategy<Value = Version> {
        use proptest::prelude::*;
        (0_u64..3, 0_u64..3, 0_u64..3, proptest::option::of(0_u8..2)).prop_map(|(major, minor, patch, pre)| {
            let mut version = Version::new(major, minor, patch);
            if let Some(pre) = pre {
                version.pre = semver::Prerelease::new(&format!("beta.{pre}")).unwrap();
            }
            version
        })
    }

    proptest::proptest! {
        #[test]
        fn any_update_moves_forward_to_an_offered_release(current in versions(), locked: bool,
                offered in proptest::collection::vec((versions(), any::<bool>(), any::<bool>()), 0..8)) {
            let mut plugin = Installed::enabled(Manifest::new("base", current.clone()));
            plugin.is_locked = locked;
            let releases: Vec<Release> = offered
                .iter()
                .map(|(version, for_newer_api, is_withdrawn)| Release {
                    version: version.clone(),
                    api: for_newer_api.then(|| "^9".parse().unwrap()),
                    is_withdrawn: *is_withdrawn,
                })
                .collect();
            let offers = |version: &Version, api_ok: bool| {
                releases.iter().any(|release| {
                    release.version == *version
                        && !release.is_withdrawn
                        && (!api_ok || release.api.is_none())
                })
            };
            match update("base", &[plugin], &releases, &crate::API_VERSION) {
                Update::UpToDate => {
                    let has_newer = releases.iter().any(|release| {
                        !release.is_withdrawn
                            && release.version > current
                            && (!current.pre.is_empty() || release.version.pre.is_empty())
                    });
                    proptest::prop_assert!(!has_newer);
                }
                Update::Available { version, .. } | Update::Locked { version } => {
                    proptest::prop_assert!(version > current && offers(&version, true));
                    proptest::prop_assert!(!current.pre.is_empty() || version.pre.is_empty());
                }
                Update::NeedsNewerApi { version } => {
                    proptest::prop_assert!(version > current && offers(&version, false));
                }
            }
        }

        #[test]
        fn history_keeps_at_most_two_versions_newest_first(moves in proptest::collection::vec(versions(), 0..12)) {
            let mut history = History::default();
            for version in moves {
                let before: Vec<Version> = history.kept.clone();
                let dropped = history.keep(version.clone());
                proptest::prop_assert!(history.kept.len() <= KEPT_VERSIONS);
                proptest::prop_assert!(history.kept.is_sorted_by(|a, b| a > b));
                // Nothing is lost without being handed back for deletion.
                for kept in before.iter().chain(std::iter::once(&version)) {
                    proptest::prop_assert!(history.kept.contains(kept) || dropped.contains(kept));
                }
            }
        }
    }
}
