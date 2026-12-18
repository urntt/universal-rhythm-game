//! Update channels and going back to an older version (D198), as VISION's release channels and pre-release version
//! numbers describe them. The host lists the published releases of the client; [`check`] says whether the player
//! is offered one, and [`rollbacks`] lists the versions they can go back to.
//!
//! A channel takes every release of the channels above it: Preview also offers stable releases, and Nightly offers
//! everything. Versions are compared as semantic versions, so `0.2.0-rc.1` comes before `0.2.0`.
//!
//! ```
//! use semver::Version;
//! use urg_platform::updates::{Channel, Release, Status, check};
//!
//! let releases = [Release::new("0.2.0"), Release::new("0.3.0-beta.1")];
//! let current = Version::parse("0.1.0").unwrap();
//! let stable = check(&current, Channel::Stable, &releases, None);
//! assert_eq!(stable.status, Status::Update(Version::parse("0.2.0").unwrap()));
//! let preview = check(&current, Channel::Preview, &releases, None);
//! assert_eq!(preview.status, Status::Update(Version::parse("0.3.0-beta.1").unwrap()));
//! ```

use semver::Version;
use serde::{Deserialize, Serialize};

/// The pre-release label of nightly builds, followed by the build date as `YYYYMMDD`.
pub const NIGHTLY: &str = "nightly";

/// The pre-release labels of test stages, from earliest to latest.
pub const TEST_STAGES: [&str; 3] = ["alpha", "beta", "rc"];

/// Which builds the player receives.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Channel {
    /// Finished releases only, for everyday use. The default.
    #[default]
    Stable,
    /// Alpha, beta and release-candidate builds too, to try new features early.
    Preview,
    /// Daily development builds too.
    Nightly,
}

impl Channel {
    /// The channel of a running version, so that a preview or nightly build keeps hearing of its kind.
    pub fn of(version: &Version) -> Self {
        match Stage::of(version) {
            Stage::Stable => Self::Stable,
            Stage::Nightly { .. } => Self::Nightly,
            _ => Self::Preview,
        }
    }

    /// Whether the channel offers `version`.
    pub fn offers(self, version: &Version) -> bool {
        match (self, Stage::of(version)) {
            (_, Stage::Stable) | (Self::Nightly, _) => true,
            (Self::Preview, stage) => stage.is_test(),
            (Self::Stable, _) => false,
        }
    }
}

/// What a version number says about the build.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "kind")]
pub enum Stage {
    /// An early test build, `-alpha.N`.
    Alpha,
    /// A build with its features mostly done, `-beta.N`.
    Beta,
    /// A candidate for the finished release, `-rc.N`.
    Rc,
    /// A daily build, `-nightly.YYYYMMDD`.
    Nightly {
        /// The build date as `YYYYMMDD`, or `None` when the label has no valid date.
        date: Option<u32>,
    },
    /// A finished release, without a pre-release label.
    Stable,
    /// A pre-release label URG does not know, which only the nightly channel offers.
    Other,
}

impl Stage {
    /// The stage of `version`, from the first part of its pre-release label.
    pub fn of(version: &Version) -> Self {
        if version.pre.is_empty() {
            return Self::Stable;
        }
        let mut parts = version.pre.as_str().split('.');
        match parts.next() {
            Some("alpha") => Self::Alpha,
            Some("beta") => Self::Beta,
            Some("rc") => Self::Rc,
            Some(NIGHTLY) => Self::Nightly {
                date: parts
                    .next()
                    .filter(|date| is_date(date))
                    .and_then(|date| date.parse().ok()),
            },
            _ => Self::Other,
        }
    }

    /// Whether it is an alpha, beta or release candidate.
    pub const fn is_test(self) -> bool {
        matches!(self, Self::Alpha | Self::Beta | Self::Rc)
    }
}

/// Whether `text` is eight digits that make a plausible `YYYYMMDD` date.
fn is_date(text: &str) -> bool {
    if text.len() != 8 || !text.bytes().all(|byte| byte.is_ascii_digit()) {
        return false;
    }
    let month: u32 = text[4..6].parse().unwrap_or(0);
    let day: u32 = text[6..].parse().unwrap_or(0);
    (1..=12).contains(&month) && (1..=31).contains(&day)
}

/// A published release of the client.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Release {
    /// Its version.
    pub version: Version,
    /// Whether it was withdrawn, for example after a hotfix replaced it. Withdrawn releases are never offered.
    #[serde(default)]
    pub is_withdrawn: bool,
}

impl Release {
    /// A release that has not been withdrawn.
    ///
    /// # Panics
    ///
    /// Panics if `version` is not a semantic version; it is meant for constants and tests.
    pub fn new(version: &str) -> Self {
        Self {
            version: Version::parse(version).expect("a semantic version"),
            is_withdrawn: false,
        }
    }
}

/// Where the running version stands on its channel.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "kind", content = "version")]
pub enum Status {
    /// A newer version is offered.
    Update(Version),
    /// The newest version on the channel is the one that is running.
    UpToDate,
    /// The newest version the player skipped is the only newer one, so nothing is offered until a newer one comes.
    Skipped(Version),
    /// The running version is newer than anything on the channel, as after moving from Preview to Stable. Nothing
    /// is offered until the channel catches up; the player can go back to the newest version it has instead.
    Ahead,
    /// Nothing has been published on the channel.
    NoRelease,
}

/// What an update check found.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Check {
    /// The channel that was checked.
    pub channel: Channel,
    /// The newest version on it, if any.
    pub latest: Option<Version>,
    /// What that means for the running version.
    pub status: Status,
}

/// The releases `channel` offers, newest first.
fn offered(channel: Channel, releases: &[Release]) -> Vec<&Version> {
    let mut versions: Vec<_> = releases
        .iter()
        .filter(|release| !release.is_withdrawn && channel.offers(&release.version))
        .map(|release| &release.version)
        .collect();
    versions.sort_by(|a, b| b.cmp(a));
    versions.dedup();
    versions
}

/// Whether `current` is offered an update on `channel` among `releases`. `skipped` is a version the player chose
/// to skip: it and anything older are not offered, but a newer release is.
pub fn check(current: &Version, channel: Channel, releases: &[Release], skipped: Option<&Version>) -> Check {
    let offered = offered(channel, releases);
    let latest = offered.first().map(|version| (*version).clone());
    let status = match &latest {
        None => Status::NoRelease,
        Some(latest) if latest == current => Status::UpToDate,
        Some(latest) if latest < current => Status::Ahead,
        Some(latest) => match skipped {
            Some(skipped) if latest <= skipped => Status::Skipped(skipped.clone()),
            _ => Status::Update(latest.clone()),
        },
    };
    Check {
        channel,
        latest,
        status,
    }
}

/// A version the player can go back to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rollback {
    /// The version.
    pub version: Version,
    /// Whether it is outside the running version's compatibility range, so data saved since may not open in it.
    /// The host warns before going back and offers a backup first.
    pub is_breaking: bool,
}

/// The versions older than `current` that `channel` offers, newest first, for going back.
pub fn rollbacks(current: &Version, channel: Channel, releases: &[Release]) -> Vec<Rollback> {
    offered(channel, releases)
        .into_iter()
        .filter(|version| *version < current)
        .map(|version| Rollback {
            version: version.clone(),
            is_breaking: !is_compatible(version, current),
        })
        .collect()
}

/// Whether `older` and `newer` share a compatibility range: the same major version, for `0.x` the same minor
/// version, and for `0.0.x` the same patch, as Cargo reads semantic versions. Pre-releases of the same version are
/// not compatible with each other, since their data formats may still change.
fn is_compatible(older: &Version, newer: &Version) -> bool {
    let same_range = match (older.major, older.minor) {
        (0, 0) => (newer.major, newer.minor, newer.patch) == (0, 0, older.patch),
        (0, minor) => (newer.major, newer.minor) == (0, minor),
        (major, _) => newer.major == major,
    };
    let same_release = (older.major, older.minor, older.patch) == (newer.major, newer.minor, newer.patch);
    same_range && (newer.pre.is_empty() || !same_release)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn version(text: &str) -> Version {
        Version::parse(text).unwrap()
    }

    fn releases(versions: &[&str]) -> Vec<Release> {
        versions.iter().map(|text| Release::new(text)).collect()
    }

    #[test]
    fn stages_come_from_the_pre_release_label() {
        assert_eq!(Stage::of(&version("1.0.0")), Stage::Stable);
        assert_eq!(Stage::of(&version("0.2.0-alpha.1")), Stage::Alpha);
        assert_eq!(Stage::of(&version("0.2.0-beta.3")), Stage::Beta);
        assert_eq!(Stage::of(&version("0.2.0-rc.1")), Stage::Rc);
        assert_eq!(
            Stage::of(&version("0.2.0-nightly.20261215")),
            Stage::Nightly { date: Some(20261215) }
        );
        assert_eq!(
            Stage::of(&version("0.2.0-nightly.20261399")),
            Stage::Nightly { date: None }
        );
        assert_eq!(Stage::of(&version("0.2.0-nightly")), Stage::Nightly { date: None });
        assert_eq!(Stage::of(&version("0.2.0-dev")), Stage::Other);
        assert_eq!(Channel::of(&version("0.2.0-rc.1")), Channel::Preview);
        assert_eq!(Channel::of(&version("0.2.0-nightly.20261215")), Channel::Nightly);
        assert_eq!(Channel::of(&version("0.2.0")), Channel::Stable);
    }

    #[test]
    fn each_channel_takes_the_ones_above_it() {
        let all = releases(&["0.1.0", "0.2.0-alpha.1", "0.2.0-nightly.20261215", "0.2.0-dev"]);
        let newest = |channel| check(&version("0.0.1"), channel, &all, None).latest;
        assert_eq!(newest(Channel::Stable), Some(version("0.1.0")));
        assert_eq!(newest(Channel::Preview), Some(version("0.2.0-alpha.1")));
        // Semantic versions put `nightly` after `alpha`; unknown labels are offered only to nightly.
        assert_eq!(newest(Channel::Nightly), Some(version("0.2.0-nightly.20261215")));
        assert!(!Channel::Preview.offers(&version("0.2.0-dev")));
        assert!(Channel::Nightly.offers(&version("0.2.0-dev")));
        // A finished release outranks its candidates.
        let preview = releases(&["0.2.0-rc.2", "0.2.0"]);
        assert_eq!(
            check(&version("0.2.0-rc.1"), Channel::Preview, &preview, None).latest,
            Some(version("0.2.0"))
        );
    }

    #[test]
    fn the_check_says_where_the_running_version_stands() {
        let all = releases(&["0.1.0", "0.2.0", "0.3.0-beta.1"]);
        let status = |current, channel, skipped: Option<&str>| {
            check(&version(current), channel, &all, skipped.map(version).as_ref()).status
        };
        assert_eq!(status("0.1.0", Channel::Stable, None), Status::Update(version("0.2.0")));
        assert_eq!(status("0.2.0", Channel::Stable, None), Status::UpToDate);
        assert_eq!(status("0.3.0-beta.1", Channel::Stable, None), Status::Ahead);
        assert_eq!(
            status("0.1.0", Channel::Stable, Some("0.2.0")),
            Status::Skipped(version("0.2.0"))
        );
        assert_eq!(
            status("0.1.0", Channel::Preview, Some("0.2.0")),
            Status::Update(version("0.3.0-beta.1"))
        );
        assert_eq!(
            check(&version("0.1.0"), Channel::Stable, &[], None).status,
            Status::NoRelease
        );
    }

    #[test]
    fn withdrawn_releases_are_never_offered() {
        let mut all = releases(&["0.1.0", "0.1.1"]);
        all[1].is_withdrawn = true;
        assert_eq!(
            check(&version("0.1.0"), Channel::Stable, &all, None).status,
            Status::UpToDate
        );
        assert!(
            rollbacks(&version("0.1.2"), Channel::Stable, &all)
                .iter()
                .all(|back| back.version != version("0.1.1"))
        );
    }

    #[test]
    fn every_0_0_patch_is_its_own_compatibility_range() {
        let all = releases(&["0.0.1", "0.0.2", "0.0.3"]);
        let back: Vec<_> = rollbacks(&version("0.0.3"), Channel::Stable, &all)
            .into_iter()
            .map(|back| back.is_breaking)
            .collect();
        assert_eq!(back, [true, true]);
        assert!(is_compatible(&version("0.0.3-rc.1"), &version("0.0.3")));
    }

    #[test]
    fn rollbacks_warn_when_leaving_the_compatibility_range() {
        let all = releases(&["0.1.0", "0.2.0", "0.2.1", "0.3.0-rc.1", "1.0.0", "1.4.0"]);
        let back: Vec<_> = rollbacks(&version("0.2.2"), Channel::Stable, &all)
            .into_iter()
            .map(|back| (back.version.to_string(), back.is_breaking))
            .collect();
        assert_eq!(
            back,
            [("0.2.1".into(), false), ("0.2.0".into(), false), ("0.1.0".into(), true)]
        );
        let back = rollbacks(&version("1.5.0"), Channel::Stable, &all);
        assert_eq!(
            back[0],
            Rollback {
                version: version("1.4.0"),
                is_breaking: false
            }
        );
        assert!(
            back.iter()
                .any(|back| back.version == version("0.2.1") && back.is_breaking)
        );
        // Going back from a release candidate to the one before it: its data format may still have changed.
        let back = rollbacks(&version("0.3.0-rc.2"), Channel::Preview, &all);
        assert_eq!(
            back[0],
            Rollback {
                version: version("0.3.0-rc.1"),
                is_breaking: true
            }
        );
    }

    #[test]
    fn releases_read_from_json() {
        let release: Release = serde_json::from_str(r#"{"version": "0.2.0-beta.1"}"#).unwrap();
        assert!(!release.is_withdrawn);
        let check = check(&version("0.1.0"), Channel::Preview, &[release], None);
        let json = serde_json::to_value(&check).unwrap();
        assert_eq!(
            json["status"],
            serde_json::json!({"kind": "update", "version": "0.2.0-beta.1"})
        );
        assert_eq!(
            serde_json::to_value(Status::Ahead).unwrap(),
            serde_json::json!({"kind": "ahead"})
        );
    }
}
