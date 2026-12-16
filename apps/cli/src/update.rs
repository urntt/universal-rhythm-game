//! `urg check-update`: asks GitHub Releases whether a newer `urg` has been published.
//!
//! The tool only goes online when this command runs. The request carries nothing but the `urg` version in its
//! `User-Agent` header.

use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context, Result};
use clap::ValueEnum;
use semver::Version;
use serde::{Deserialize, Serialize};

/// The releases of the project, newest first.
const RELEASES_URL: &str = "https://api.github.com/repos/urntt/universal-rhythm-game/releases?per_page=100";

/// Release tags of the command-line tool start with this, followed by its version.
const TAG_PREFIX: &str = "cli-v";

/// How long the whole request may take.
const TIMEOUT: Duration = Duration::from_secs(15);

/// The most of the answer that is read; a hundred releases come to far less.
const MAX_ANSWER_BYTES: u64 = 8 * 1024 * 1024;

/// Which releases count.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Channel {
    /// Only releases without a pre-release version, such as `0.2.0`.
    Stable,
    /// Pre-releases too, such as `0.2.0-alpha.1`.
    Preview,
}

impl Channel {
    /// The channel of a version: preview for a pre-release, so that a preview build hears of newer previews.
    pub fn of(version: &Version) -> Self {
        if version.pre.is_empty() {
            Self::Stable
        } else {
            Self::Preview
        }
    }
}

/// A release as the GitHub API lists it.
#[derive(Debug, Deserialize)]
struct Release {
    tag_name: String,
    html_url: String,
    #[serde(default)]
    draft: bool,
}

/// What the check found.
#[derive(Debug, Serialize)]
pub struct UpdateCheck {
    /// The version that is running.
    pub current: String,
    /// The channel that was checked.
    pub channel: Channel,
    /// The newest published version on the channel, if any.
    pub latest: Option<String>,
    /// The page of that release.
    pub url: Option<String>,
    /// Whether `latest` is newer than `current`.
    pub update_available: bool,
}

impl UpdateCheck {
    /// A line for the terminal.
    pub fn describe(&self) -> String {
        match (&self.latest, &self.url) {
            (Some(latest), Some(url)) if self.update_available => {
                format!(
                    "urg {latest} is available; you have {}. Download it from {url}",
                    self.current
                )
            }
            (Some(_), _) => format!("urg {} is up to date.", self.current),
            _ => format!(
                "No {} release of urg has been published yet.",
                channel_name(self.channel)
            ),
        }
    }
}

fn channel_name(channel: Channel) -> &'static str {
    match channel {
        Channel::Stable => "stable",
        Channel::Preview => "preview",
    }
}

/// Picks the newest published release of the tool on `channel`. Drafts, tags of other components and tags that
/// are not a version are left out.
fn newest(releases: &[Release], channel: Channel) -> Option<(Version, &Release)> {
    releases
        .iter()
        .filter(|release| !release.draft)
        .filter_map(|release| {
            let version = Version::parse(release.tag_name.strip_prefix(TAG_PREFIX)?).ok()?;
            Some((version, release))
        })
        .filter(|(version, _)| channel == Channel::Preview || version.pre.is_empty())
        .max_by(|(a, _), (b, _)| a.cmp(b))
}

fn compare(current: &Version, channel: Channel, releases: &[Release]) -> UpdateCheck {
    let newest = newest(releases, channel);
    UpdateCheck {
        current: current.to_string(),
        channel,
        update_available: newest.as_ref().is_some_and(|(version, _)| version > current),
        latest: newest.as_ref().map(|(version, _)| version.to_string()),
        url: newest.map(|(_, release)| release.html_url.clone()),
    }
}

/// Asks GitHub for the releases and compares them with the running version.
///
/// # Errors
///
/// Fails when GitHub cannot be reached or answers with something other than a list of releases.
pub fn check(channel: Option<Channel>) -> Result<UpdateCheck> {
    let current = Version::parse(env!("CARGO_PKG_VERSION")).context("the version of urg is not a valid version")?;
    let channel = channel.unwrap_or_else(|| Channel::of(&current));
    // rustls marks the ring provider deprecated because it has no post-quantum key exchange. That does not matter
    // for reading a public list of releases, and the alternative, aws-lc-rs, needs a heavier C toolchain on some
    // release targets.
    #[allow(deprecated)]
    let crypto = Arc::new(rustls::crypto::ring::default_provider());
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(TIMEOUT))
        .user_agent(format!("urg/{current}"))
        .tls_config(
            ureq::tls::TlsConfig::builder()
                .unversioned_rustls_crypto_provider(crypto)
                // The system's certificates, so that a proxy the system trusts works too.
                .root_certs(ureq::tls::RootCerts::PlatformVerifier)
                .build(),
        )
        .build()
        .into();
    let mut answer = agent
        .get(RELEASES_URL)
        .header("Accept", "application/vnd.github+json")
        .call()
        .with_context(|| format!("cannot ask GitHub for releases at {RELEASES_URL}"))?;
    let text = answer
        .body_mut()
        .with_config()
        .limit(MAX_ANSWER_BYTES)
        .read_to_string()
        .context("cannot read the list of releases from GitHub")?;
    let releases: Vec<Release> =
        serde_json::from_str(&text).context("GitHub answered with something other than a list of releases")?;
    Ok(compare(&current, channel, &releases))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn release(tag: &str, draft: bool) -> Release {
        Release {
            tag_name: tag.into(),
            html_url: format!("https://example.invalid/{tag}"),
            draft,
        }
    }

    fn version(text: &str) -> Version {
        Version::parse(text).expect("a valid version")
    }

    #[test]
    fn the_newest_published_release_on_the_channel_wins() {
        let releases = [
            release("cli-v0.1.0", false),
            release("cli-v0.3.0", true),
            release("cli-v0.2.0-alpha.2", false),
            release("cli-v0.2.0-alpha.10", false),
            release("wasm-v9.0.0", false),
            release("cli-vnext", false),
        ];
        let preview = compare(&version("0.1.0-alpha.1"), Channel::Preview, &releases);
        assert_eq!(
            preview.latest.as_deref(),
            Some("0.2.0-alpha.10"),
            "drafts and other tags are left out"
        );
        assert!(preview.update_available);
        assert!(
            preview
                .describe()
                .contains("https://example.invalid/cli-v0.2.0-alpha.10")
        );

        let stable = compare(&version("0.1.0"), Channel::Stable, &releases);
        assert_eq!(stable.latest.as_deref(), Some("0.1.0"));
        assert!(!stable.update_available);
        assert!(stable.describe().contains("up to date"));
    }

    #[test]
    fn no_release_yet_is_not_an_update() {
        let check = compare(
            &version("0.1.0-alpha.1"),
            Channel::Preview,
            &[release("cli-v0.1.0", true)],
        );
        assert!(!check.update_available);
        assert_eq!(check.latest, None);
        assert!(check.describe().contains("No preview release"));
    }

    #[test]
    fn previews_follow_previews_and_releases_follow_releases() {
        assert_eq!(Channel::of(&version("0.1.0-alpha.1")), Channel::Preview);
        assert_eq!(Channel::of(&version("1.0.0")), Channel::Stable);
    }

    #[test]
    fn the_answer_parses_from_github_json() -> Result<()> {
        let json = r#"[{"tag_name": "cli-v0.1.0", "html_url": "https://example.invalid/a", "draft": false,
                        "prerelease": true, "assets": []}]"#;
        let releases: Vec<Release> = serde_json::from_str(json)?;
        assert_eq!(
            newest(&releases, Channel::Stable).map(|(v, _)| v),
            Some(version("0.1.0"))
        );
        Ok(())
    }
}
