//! Share links, as VISION's share links describe them: each opens one thing on a server, in a browser or, where URG
//! is installed, in the client.
//!
//! A [`Link`] names what to open. [`web_address`] writes it as `https://<server>/s/<kind>/<id>`, which a browser
//! opens and the server answers with a page, and [`app_address`] writes the same path with the `urg` scheme, which
//! the system hands to the client. [`parse`] reads either back. Settings go in the query, as
//! `https://example.org/s/practice/abc?from=12.5&to=30&rate=0.75`. IDs are the server's and are percent-encoded, so
//! any text survives the trip.
//!
//! A link only says where to go: what the reader may see is the server's to decide, by the item's visibility, when
//! the link is opened.
//!
//! ```
//! use urg_protocol::share::{Link, app_address, parse, web_address};
//!
//! let link = Link::Practice { chart: "a b".into(), from: 12.5, to: 30.0, rate: Some(0.75) };
//! let web = web_address("example.org", &link)?;
//! assert_eq!(web, "https://example.org/s/practice/a%20b?from=12.5&to=30&rate=0.75");
//! let opened = parse(&app_address("example.org", &link)?)?;
//! assert_eq!((opened.server.as_str(), opened.is_app), ("example.org", true));
//! assert_eq!(opened.link, link);
//! # Ok::<(), urg_protocol::share::ShareError>(())
//! ```

use std::fmt::Write as _;

use serde::{Deserialize, Serialize};
use thiserror::Error;

/// The scheme of addresses that open the client.
pub const APP_SCHEME: &str = "urg";

/// The first part of the path of every share link on a server.
pub const PREFIX: &str = "s";

/// What a share link opens. As JSON it is an object with a `kind` field named as [`Link::kind`] gives, such as
/// `{"kind": "practice", "chart": "abc", "from": 12.5, "to": 30, "rate": null}`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Link {
    /// A song's details and the charts to pick from.
    Song {
        /// The song's ID on the server.
        song: String,
    },
    /// One chart, opened directly.
    Chart {
        /// The chart's ID on the server.
        chart: String,
    },
    /// One chart played with a given playfield and rules.
    Play {
        /// The chart's ID on the server.
        chart: String,
        /// The playfield to play it on, such as `ring` or `falling`, or the chart's own.
        #[serde(default)]
        playfield: Option<String>,
        /// The name of the judgment rules or preset to use, or the player's own.
        #[serde(default)]
        rules: Option<String>,
    },
    /// A stretch of a chart to practise, at a playback rate.
    Practice {
        /// The chart's ID on the server.
        chart: String,
        /// Where the stretch starts, in song seconds.
        from: f64,
        /// Where it ends, in song seconds, after `from`.
        to: f64,
        /// The playback rate, above zero, or the player's own.
        #[serde(default)]
        rate: Option<f64>,
    },
    /// The replay of one run.
    Replay {
        /// The replay's ID on the server.
        replay: String,
    },
    /// The details of one score.
    Score {
        /// The score's ID on the server.
        score: String,
    },
    /// A playlist, to open or follow.
    Playlist {
        /// The playlist's ID on the server.
        playlist: String,
    },
    /// A resource such as a skin or a template.
    Resource {
        /// The resource's ID on the server.
        resource: String,
    },
}

impl Link {
    /// The kind of link, as its path writes it.
    pub const fn kind(&self) -> &'static str {
        match self {
            Self::Song { .. } => "song",
            Self::Chart { .. } => "chart",
            Self::Play { .. } => "play",
            Self::Practice { .. } => "practice",
            Self::Replay { .. } => "replay",
            Self::Score { .. } => "score",
            Self::Playlist { .. } => "playlist",
            Self::Resource { .. } => "resource",
        }
    }

    /// The ID of what the link opens.
    pub fn id(&self) -> &str {
        match self {
            Self::Song { song: id }
            | Self::Chart { chart: id }
            | Self::Play { chart: id, .. }
            | Self::Practice { chart: id, .. }
            | Self::Replay { replay: id }
            | Self::Score { score: id }
            | Self::Playlist { playlist: id }
            | Self::Resource { resource: id } => id,
        }
    }

    /// The settings the query carries, in order.
    fn query(&self) -> Vec<(&'static str, String)> {
        match self {
            Self::Play { playfield, rules, .. } => [("playfield", playfield), ("rules", rules)]
                .into_iter()
                .filter_map(|(name, value)| value.clone().map(|value| (name, value)))
                .collect(),
            Self::Practice { from, to, rate, .. } => {
                let mut query = vec![("from", from.to_string()), ("to", to.to_string())];
                if let Some(rate) = rate {
                    query.push(("rate", rate.to_string()));
                }
                query
            }
            _ => Vec::new(),
        }
    }

    /// Checks the link's settings.
    fn check(&self) -> Result<(), ShareError> {
        if self.id().is_empty() {
            return Err(ShareError::MissingId);
        }
        if let Self::Practice { from, to, rate, .. } = *self {
            if !(from.is_finite() && from >= 0.0) {
                return Err(ShareError::BadValue("from"));
            }
            if !(to.is_finite() && to > from) {
                return Err(ShareError::BadValue("to"));
            }
            if rate.is_some_and(|rate| !(rate.is_finite() && rate > 0.0)) {
                return Err(ShareError::BadValue("rate"));
            }
        }
        Ok(())
    }
}

/// A share link read back.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Opened {
    /// The server the link points to: its host name, with its port when it has one.
    pub server: String,
    /// What to open.
    pub link: Link,
    /// Whether the address was an `urg://` one, which the client opens, rather than a web address.
    pub is_app: bool,
}

/// Why a share link could not be written or read.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum ShareError {
    /// The server must be a host name, with a port if needed, and nothing else.
    #[error("`{0}` is not a server host name")]
    BadServer(String),
    /// The address is not a share link: its scheme is not `https` or `urg`, or its path is not under `/s/`.
    #[error("not a share link")]
    NotShareLink,
    /// The path names no kind of link that URG knows.
    #[error("unknown kind of share link `{0}`")]
    UnknownKind(String),
    /// The link names nothing to open.
    #[error("the share link has no ID")]
    MissingId,
    /// A setting the link needs is missing.
    #[error("the share link has no `{0}`")]
    MissingValue(&'static str),
    /// A setting is not valid: a time that is not a finite number from 0, an end not after its start, or a rate
    /// that is not above zero.
    #[error("the share link's `{0}` is not valid")]
    BadValue(&'static str),
    /// A percent sign that is not followed by two hex digits, or text that is not UTF-8 once decoded.
    #[error("the share link is not percent-encoded properly")]
    BadEncoding,
}

/// The web address of `link` on `server`, which a browser opens.
///
/// # Errors
///
/// [`ShareError::BadServer`] when `server` is not a host name, and [`ShareError::MissingId`] or
/// [`ShareError::BadValue`] when the link's ID is empty or a setting is out of range.
pub fn web_address(server: &str, link: &Link) -> Result<String, ShareError> {
    address("https", server, link)
}

/// The `urg://` address of `link` on `server`, which opens the client where it is installed.
///
/// # Errors
///
/// The same as [`web_address`].
pub fn app_address(server: &str, link: &Link) -> Result<String, ShareError> {
    address(APP_SCHEME, server, link)
}

fn address(scheme: &str, server: &str, link: &Link) -> Result<String, ShareError> {
    let server = check_server(server)?;
    link.check()?;
    let mut text = format!("{scheme}://{server}/{PREFIX}/{}/", link.kind());
    encode_into(&mut text, link.id());
    for (index, (name, value)) in link.query().iter().enumerate() {
        text.push(if index == 0 { '?' } else { '&' });
        text.push_str(name);
        text.push('=');
        encode_into(&mut text, value);
    }
    Ok(text)
}

/// Reads a share link, web or `urg://`. Settings the link does not use are left out, so a newer client's link
/// still opens; a fragment is ignored.
///
/// # Errors
///
/// [`ShareError::NotShareLink`] for an address that is not a share link, [`ShareError::BadServer`] for one with no
/// proper host, [`ShareError::UnknownKind`] for a kind URG does not know, and the errors of [`web_address`] and
/// [`ShareError::MissingValue`] and [`ShareError::BadEncoding`] for its parts.
pub fn parse(address: &str) -> Result<Opened, ShareError> {
    let (scheme, rest) = address.split_once("://").ok_or(ShareError::NotShareLink)?;
    let is_app = if scheme.eq_ignore_ascii_case(APP_SCHEME) {
        true
    } else if scheme.eq_ignore_ascii_case("https") {
        false
    } else {
        return Err(ShareError::NotShareLink);
    };
    let rest = rest.split_once('#').map_or(rest, |(before, _)| before);
    let (rest, query) = rest.split_once('?').unwrap_or((rest, ""));
    let (server, path) = rest.split_once('/').ok_or(ShareError::NotShareLink)?;
    let server = check_server(server)?;
    let mut parts = path.split('/');
    if parts.next() != Some(PREFIX) {
        return Err(ShareError::NotShareLink);
    }
    let kind = parts.next().ok_or(ShareError::NotShareLink)?;
    let id = decode(parts.next().unwrap_or(""))?;
    if parts.any(|part| !part.is_empty()) {
        return Err(ShareError::NotShareLink);
    }
    let mut settings = Vec::new();
    for pair in query.split('&').filter(|pair| !pair.is_empty()) {
        let (name, value) = pair.split_once('=').unwrap_or((pair, ""));
        settings.push((decode(name)?, decode(value)?));
    }
    let setting = |name: &str| {
        settings
            .iter()
            .rev()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.clone())
    };
    let number = |name: &'static str| {
        setting(name)
            .map(|value| value.parse::<f64>().map_err(|_| ShareError::BadValue(name)))
            .transpose()
    };
    let link = match kind {
        "song" => Link::Song { song: id },
        "chart" => Link::Chart { chart: id },
        "play" => Link::Play {
            chart: id,
            playfield: setting("playfield"),
            rules: setting("rules"),
        },
        "practice" => Link::Practice {
            chart: id,
            from: number("from")?.ok_or(ShareError::MissingValue("from"))?,
            to: number("to")?.ok_or(ShareError::MissingValue("to"))?,
            rate: number("rate")?,
        },
        "replay" => Link::Replay { replay: id },
        "score" => Link::Score { score: id },
        "playlist" => Link::Playlist { playlist: id },
        "resource" => Link::Resource { resource: id },
        other => return Err(ShareError::UnknownKind(decode(other)?)),
    };
    link.check()?;
    Ok(Opened { server, link, is_app })
}

/// The server in lower case, as hosts compare, or [`ShareError::BadServer`] when it is not a host name with an
/// optional port as [`crate::host::is_host`] reads one (D347): no user, path, query or space.
fn check_server(server: &str) -> Result<String, ShareError> {
    let lower = server.to_ascii_lowercase();
    if !crate::host::is_host(&lower) {
        return Err(ShareError::BadServer(server.to_owned()));
    }
    Ok(lower)
}

/// Appends `text` percent-encoded, keeping only the characters RFC 3986 leaves unreserved.
pub(crate) fn encode_into(out: &mut String, text: &str) {
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~') {
            out.push(char::from(byte));
        } else {
            // Writing to a string cannot fail.
            let _ = write!(out, "%{byte:02X}");
        }
    }
}

pub(crate) fn decode(text: &str) -> Result<String, ShareError> {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' {
            let hex = bytes.get(index + 1..index + 3).ok_or(ShareError::BadEncoding)?;
            // `from_str_radix` also takes a leading sign, as in `%+F`, which is no percent escape.
            if !hex.iter().all(u8::is_ascii_hexdigit) {
                return Err(ShareError::BadEncoding);
            }
            let hex = std::str::from_utf8(hex).map_err(|_| ShareError::BadEncoding)?;
            out.push(u8::from_str_radix(hex, 16).map_err(|_| ShareError::BadEncoding)?);
            index += 3;
        } else {
            out.push(bytes[index]);
            index += 1;
        }
    }
    String::from_utf8(out).map_err(|_| ShareError::BadEncoding)
}

#[cfg(test)]
mod tests;
