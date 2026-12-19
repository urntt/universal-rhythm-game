//! `urg check-update`: asks GitHub Releases whether a newer `urg` has been published.
//!
//! The tool only goes online when this command runs. The request carries nothing but the `urg` version in its
//! `User-Agent` header.

use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail, ensure};
use clap::ValueEnum;
use semver::Version;
use serde::{Deserialize, Serialize};
use ureq::Body;
use ureq::http::header::{ACCEPT, LINK, USER_AGENT};
use ureq::http::{Request, Response, StatusCode};

/// The releases of the project, newest first.
const RELEASES_URL: &str = "https://api.github.com/repos/urntt/universal-rhythm-game/releases?per_page=100";

/// Release tags of the command-line tool start with this, followed by its version.
const TAG_PREFIX: &str = "cli-v";

/// How long the whole request may take.
const TIMEOUT: Duration = Duration::from_secs(15);

/// Shared limits across all pages, including releases of other components.
const MAX_PAGES: usize = 10;
const MAX_ANSWER_BYTES: u64 = 8 * 1024 * 1024;

/// Which releases count.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Channel {
    /// Only full GitHub releases whose versions have no pre-release suffix.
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
    #[serde(default)]
    prerelease: bool,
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
        // max_by takes the last tie. Keep the first listing when only the build metadata differs.
        .rev()
        .filter(|release| !release.draft)
        .filter_map(|release| {
            let version = Version::parse(release.tag_name.strip_prefix(TAG_PREFIX)?).ok()?;
            Some((version, release))
        })
        .filter(|(version, release)| channel == Channel::Preview || (!release.prerelease && version.pre.is_empty()))
        .max_by(|(a, _), (b, _)| a.cmp_precedence(b))
}

fn compare(current: &Version, channel: Channel, releases: &[Release]) -> UpdateCheck {
    let newest = newest(releases, channel);
    UpdateCheck {
        current: current.to_string(),
        channel,
        update_available: newest
            .as_ref()
            .is_some_and(|(version, _)| version.cmp_precedence(current).is_gt()),
        latest: newest.as_ref().map(|(version, _)| version.to_string()),
        url: newest.map(|(_, release)| release.html_url.clone()),
    }
}

/// Asks GitHub for the releases and compares them with the running version.
///
/// # Errors
///
/// Fails when the complete release list cannot be fetched or decoded within the check's limits.
pub fn check(channel: Option<Channel>) -> Result<UpdateCheck> {
    let agent = github_agent();
    check_with(channel, |request, timeout| {
        let request = agent.configure_request(request).timeout_global(Some(timeout)).build();
        Ok(agent.run(request)?)
    })
}

fn github_agent() -> ureq::Agent {
    // Match the other CLI release targets without adding an extra native toolchain for the TLS provider.
    #[allow(deprecated)]
    let crypto = Arc::new(rustls::crypto::ring::default_provider());
    ureq::Agent::config_builder()
        .https_only(true)
        .max_redirects(0)
        .tls_config(
            ureq::tls::TlsConfig::builder()
                .unversioned_rustls_crypto_provider(crypto)
                // Use the system's certificates so that a proxy the system trusts works too.
                .root_certs(ureq::tls::RootCerts::PlatformVerifier)
                .build(),
        )
        .build()
        .into()
}

// GitHub lists releases by page number. Use the next relation as a flag and construct the request locally
// so a response cannot send the client to an unrelated address.
fn has_next_page(answer: &Response<Body>) -> Result<bool> {
    for header in answer.headers().get_all(LINK) {
        let links = header.to_str().context("invalid GitHub pagination header")?;
        for link in links.split(',') {
            let Some((_, params)) = link.split_once('>') else {
                continue;
            };
            for param in params.split(';') {
                if let Some((name, value)) = param.split_once('=')
                    && name.trim().eq_ignore_ascii_case("rel")
                    && value
                        .trim()
                        .trim_matches('"')
                        .split_ascii_whitespace()
                        .any(|r| r == "next")
                {
                    return Ok(true);
                }
            }
        }
    }
    Ok(false)
}

fn check_with(
    channel: Option<Channel>,
    mut send: impl FnMut(Request<()>, Duration) -> Result<Response<Body>>,
) -> Result<UpdateCheck> {
    let current = Version::parse(env!("CARGO_PKG_VERSION")).context("the version of urg is not a valid version")?;
    let channel = channel.unwrap_or_else(|| Channel::of(&current));
    let start = Instant::now();
    let mut left = MAX_ANSWER_BYTES;
    let mut releases = Vec::new();
    for page in 1..=MAX_PAGES {
        let request = Request::get(format!("{RELEASES_URL}&page={page}"))
            .header(USER_AGENT, format!("urg/{current}"))
            .header(ACCEPT, "application/vnd.github+json")
            .body(())?;
        let remaining = TIMEOUT.saturating_sub(start.elapsed());
        ensure!(!remaining.is_zero(), "timed out checking GitHub releases");
        let mut answer = send(request, remaining)
            .with_context(|| format!("cannot ask GitHub for releases at {RELEASES_URL} (page {page})"))?;
        ensure!(
            answer.status() == StatusCode::OK,
            "GitHub returned HTTP {}",
            answer.status()
        );
        let bytes = answer
            .body_mut()
            .with_config()
            .limit(left)
            .read_to_vec()
            .with_context(|| format!("cannot read GitHub release page {page} within the response limit"))?;
        left -= bytes.len() as u64;
        let items: Vec<Release> = serde_json::from_slice(&bytes)
            .with_context(|| format!("GitHub did not return a list of releases on page {page}"))?;
        releases.extend(items);
        if !has_next_page(&answer)? {
            return Ok(compare(&current, channel, &releases));
        }
    }
    bail!("GitHub returned more than {MAX_PAGES} pages of releases. Check the project's releases manually.")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn release(tag: &str, draft: bool) -> Release {
        Release {
            tag_name: tag.into(),
            html_url: format!("https://example.invalid/{tag}"),
            draft,
            prerelease: false,
        }
    }

    fn version(text: &str) -> Version {
        Version::parse(text).expect("a valid version")
    }

    #[test]
    fn replacement_builds_of_the_same_version_do_not_count_as_updates() {
        for (running, tag) in [
            ("1.2.3", "cli-v1.2.3+rebuilt.1"),
            ("1.2.3-alpha.1+1", "cli-v1.2.3-alpha.1+2"),
        ] {
            let current = version(running);
            let result = compare(&current, Channel::of(&current), &[release(tag, false)]);
            assert_eq!(result.latest.as_deref(), tag.strip_prefix(TAG_PREFIX));
            assert!(!result.update_available);
        }
    }

    #[test]
    fn github_prereleases_are_excluded_even_when_the_tag_looks_stable() -> Result<()> {
        let releases = serde_json::from_str::<Vec<Release>>(
            r#"[
                {"tag_name":"cli-v2.0.0","html_url":"https://example.invalid/pre","prerelease":true},
                {"tag_name":"cli-v1.9.9","html_url":"https://example.invalid/stable","prerelease":false}
            ]"#,
        )?;
        let current = version("1.9.9");
        let stable = compare(&current, Channel::Stable, &releases);
        assert_eq!(stable.latest.as_deref(), Some("1.9.9"));
        assert!(!stable.update_available);
        let preview = compare(&current, Channel::Preview, &releases);
        assert_eq!(preview.latest.as_deref(), Some("2.0.0"));
        assert!(preview.update_available);
        Ok(())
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

    fn page(body: impl Into<Vec<u8>>, has_next: bool) -> Response<Body> {
        let mut builder = Response::builder().header(LINK, r#"<https://example.invalid/previous>; rel="prev""#);
        if has_next {
            builder = builder.header(
                LINK,
                r#"<https://example.invalid/2>; rel="next", <https://example.invalid/10>; rel="last""#,
            );
        }
        builder.body(Body::builder().data(body)).expect("valid test page")
    }

    #[test]
    fn every_page_uses_the_same_repository_and_the_remaining_time() -> Result<()> {
        let agent = github_agent();
        assert!(agent.config().https_only());
        assert_eq!(agent.config().max_redirects(), 0);
        let mut requests = 0;
        let mut remaining = TIMEOUT;
        let result = check_with(None, |request, timeout| {
            requests += 1;
            assert_eq!(request.method(), "GET");
            assert_eq!(request.uri().to_string(), format!("{RELEASES_URL}&page={requests}"));
            let headers = request.headers();
            assert_eq!(headers.len(), 2);
            assert_eq!(headers[USER_AGENT], format!("urg/{}", env!("CARGO_PKG_VERSION")));
            assert_eq!(headers[ACCEPT], "application/vnd.github+json");
            assert!(timeout <= remaining);
            remaining = timeout;
            Ok(match requests {
                1 => page(
                    r#"[{"tag_name":"wasm-v9.0.0","html_url":"https://example.invalid/wasm"}]"#,
                    true,
                ),
                2 => page(
                    r#"[{"tag_name":"cli-v4.2.0","html_url":"https://example.invalid/cli"}]"#,
                    true,
                ),
                3 => page(
                    r#"[{"tag_name":"cli-v4.9.0","html_url":"https://example.invalid/new"}]"#,
                    false,
                ),
                _ => bail!("unexpected request"),
            })
        })?;
        assert_eq!(requests, 3);
        assert_eq!(result.latest.as_deref(), Some("4.9.0"));
        assert_eq!(result.url.as_deref(), Some("https://example.invalid/new"));
        assert_eq!(result.channel, Channel::of(&version(env!("CARGO_PKG_VERSION"))));
        Ok(())
    }

    #[test]
    fn a_failed_or_unreadable_page_cannot_announce_a_partial_result() -> Result<()> {
        for second in [
            Err(anyhow::anyhow!("connection interrupted")),
            Ok(page(b"not json", false)),
            Ok(page(r#"{"message":"please retry later"}"#, false)),
            Ok(Response::builder().status(302).body(Body::builder().data("[]"))?),
            Ok(Response::builder().status(403).body(Body::builder().data("[]"))?),
        ] {
            let first = page(
                r#"[{"tag_name":"cli-v1.0.0","html_url":"https://example.invalid"}]"#,
                true,
            );
            let mut pages = [Ok(first), second].into_iter();
            let error = check_with(Some(Channel::Stable), |_, _| pages.next().expect("only two pages"))
                .expect_err("incomplete release list");
            let message = error.to_string();
            assert!(message.contains("page 2") || message.contains("HTTP"), "{message}");
            assert!(pages.next().is_none());
        }
        Ok(())
    }

    #[test]
    fn limits_apply_to_the_entire_check() {
        let mut calls = 0;
        let error = check_with(None, |_, _| {
            calls += 1;
            Ok(page("[]", true))
        })
        .expect_err("pagination never ends");
        assert!(error.to_string().contains("pages"));
        assert_eq!(calls, MAX_PAGES);

        // The two bodies fit independently. Together they exceed the budget by one byte.
        let mut bytes = vec![b' '; MAX_ANSWER_BYTES as usize - 1];
        bytes[..2].copy_from_slice(b"[]");
        let mut pages = [page(bytes, true), page("[]", false)].into_iter();
        let error = check_with(None, |_, _| Ok(pages.next().expect("two pages"))).expect_err("answer too large");
        assert!(error.to_string().contains("page 2"));
    }

    #[test]
    fn the_answer_parses_from_github_json() -> Result<()> {
        let json = r#"[{"tag_name": "cli-v0.1.0", "html_url": "https://example.invalid/a", "draft": false,
                        "prerelease": false, "assets": []}]"#;
        let releases: Vec<Release> = serde_json::from_str(json)?;
        assert_eq!(
            newest(&releases, Channel::Stable).map(|(v, _)| v),
            Some(version("0.1.0"))
        );
        Ok(())
    }
}
