//! Run logs for Universal Rhythm Game, as VISION's logs and diagnostic reports describe them.
//!
//! - [`Level`] is the five log levels, each of which includes the more severe ones, and [`default_level`] the
//!   level a build records by default.
//! - [`Filter`] picks the entries the log viewer shows, by level, module, time and text.
//! - [`Redactor`] hides the user name in file paths, e-mail addresses, the player's account names and values
//!   that look like passwords or tokens, before a line is written, shown or exported.
//! - [`report`] holds crash and diagnostic reports, to preview, trim and export before the player chooses to upload.
//! - [`feedback`] holds feedback drafts, with attachments that stay private while they may hold personal information.
//! - [`statistics`] keeps usage statistics off until the player agrees, and holds only what they may hold.
//! - [`retention`] lists the old logs and crash reports to delete under VISION's data retention policy.
//!
//! The host writes the log files; this crate decides what goes in them, so that every platform logs the same way.
//!
//! ```
//! use urg_logging::{Level, Redactor};
//!
//! assert!(Level::Info.includes(Level::Warn));
//! let mut redactor = Redactor::new();
//! redactor.hide("Shiro", "account");
//! assert_eq!(
//!     redactor.redact("signed in as Shiro, saved /home/shiro/urg/scores.json"),
//!     "signed in as <account>, saved /home/<user>/urg/scores.json",
//! );
//! ```

pub mod feedback;
pub mod report;
pub mod retention;
pub mod statistics;

use serde::{Deserialize, Serialize};

/// How much a log records. Each level includes the more severe ones.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Level {
    /// Errors and failures.
    Error,
    /// Unusual situations and compatibility fallbacks.
    Warn,
    /// Start-up, modules loading and what the app is doing.
    Info,
    /// Details for debugging.
    Debug,
    /// Every step.
    Trace,
}

impl Level {
    /// Whether a log at this level records an entry at `entry`.
    pub fn includes(self, entry: Level) -> bool {
        entry <= self
    }
}

/// The level a build records by default: `Info` for a release, `Debug` for a development build.
pub fn default_level(is_release: bool) -> Level {
    if is_release { Level::Info } else { Level::Debug }
}

/// One log entry.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    /// When it was written, in milliseconds since the Unix epoch.
    pub at: i64,
    /// How severe it is.
    pub level: Level,
    /// The module that wrote it, such as `audio` or `library::scan`.
    pub module: String,
    /// What it says.
    pub message: String,
}

/// Which entries the log viewer shows. An empty filter shows everything.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Filter {
    /// The most detailed level shown.
    pub level: Option<Level>,
    /// The modules shown, each with the modules under it: `library` also shows `library::scan`.
    pub modules: Vec<String>,
    /// Only entries at or after this time.
    pub from: Option<i64>,
    /// Only entries before this time.
    pub to: Option<i64>,
    /// Only entries whose module or message holds this text, ignoring case.
    pub text: Option<String>,
}

impl Filter {
    /// Whether the viewer shows `entry`.
    pub fn matches(&self, entry: &Entry) -> bool {
        self.level.is_none_or(|level| level.includes(entry.level))
            && (self.modules.is_empty() || self.modules.iter().any(|module| is_under(&entry.module, module)))
            && self.from.is_none_or(|from| entry.at >= from)
            && self.to.is_none_or(|to| entry.at < to)
            && self.text.as_deref().is_none_or(|text| {
                let text = text.to_lowercase();
                entry.module.to_lowercase().contains(&text) || entry.message.to_lowercase().contains(&text)
            })
    }
}

fn is_under(module: &str, parent: &str) -> bool {
    module == parent || module.strip_prefix(parent).is_some_and(|rest| rest.starts_with("::"))
}

/// Folders that hold a user name right after them. The Windows ones are matched ignoring case.
const HOME_FOLDERS: [&str; 3] = ["/home/", "/Users/", "/var/mobile/"];

/// Windows profile folders that belong to no one person.
const SHARED_PROFILES: [&str; 3] = ["public", "default", "all users"];

/// Keys whose values are hidden, ignoring case: `password=…`, `"token": "…"` and the like.
const SECRET_KEYS: [&str; 8] = [
    "password",
    "passwd",
    "token",
    "secret",
    "api_key",
    "apikey",
    "authorization",
    "session",
];

/// Hides private data in log text.
#[derive(Debug, Clone, Default)]
pub struct Redactor {
    /// Exact strings to hide and their labels, longest first.
    secrets: Vec<(String, String)>,
}

impl Redactor {
    /// A redactor that hides user names in paths, e-mail addresses and secret values.
    pub fn new() -> Self {
        Self::default()
    }

    /// Also hides every `secret`, such as an account name or a server address, as `<label>`. Strings shorter than
    /// three characters are not hidden, since they would hide parts of ordinary words.
    pub fn hide(&mut self, secret: &str, label: &str) {
        if secret.chars().count() < 3 || self.secrets.iter().any(|(known, _)| known == secret) {
            return;
        }
        self.secrets.push((secret.to_owned(), label.to_owned()));
        self.secrets.sort_by_key(|(secret, _)| std::cmp::Reverse(secret.len()));
    }

    /// `text` with private data replaced by `<user>`, `<email>`, `<redacted>` or the labels given to
    /// [`Redactor::hide`].
    pub fn redact(&self, text: &str) -> String {
        // Labels already in the text are left alone, so that a name such as `user` does not turn `<user>` into
        // `<<account>>` when a redacted line is redacted again.
        let mut labels: Vec<String> = ["user", "email", "redacted"]
            .iter()
            .map(|label| format!("<{label}>"))
            .collect();
        labels.extend(self.secrets.iter().map(|(_, label)| format!("<{label}>")));
        let mut text = text.to_owned();
        for (secret, label) in &self.secrets {
            text = replace_outside(&text, secret, &format!("<{label}>"), &labels);
        }
        let text = hide_home_folders(&text);
        let text = hide_emails(&text);
        hide_secret_values(&text)
    }
}

/// `text` with each `secret` outside the `labels` replaced by `label`.
fn replace_outside(text: &str, secret: &str, label: &str, labels: &[String]) -> String {
    let mut out = String::with_capacity(text.len());
    let mut plain = 0;
    let mut index = 0;
    while index < text.len() {
        if let Some(found) = labels.iter().find(|known| text[index..].starts_with(known.as_str())) {
            out.push_str(&text[plain..index].replace(secret, label));
            out.push_str(found);
            index += found.len();
            plain = index;
        } else {
            index += text[index..].chars().next().map_or(1, char::len_utf8);
        }
    }
    out.push_str(&text[plain..].replace(secret, label));
    out
}

/// Whether `c` ends a user name in a path, which may hold spaces, as `C:\Users\Bob Smith\` does.
fn ends_name(c: char) -> bool {
    matches!(
        c,
        '/' | '\\' | '"' | '\'' | '<' | '>' | '|' | ',' | ';' | ')' | ']' | '\n' | '\r' | '\t'
    )
}

/// Where the user name that starts `text` ends. A name followed by a path separator may hold spaces; a name at the
/// end of a path stops at the first space, so that the words after the path stay.
fn name_end(text: &str) -> usize {
    let end = text.find(ends_name).unwrap_or(text.len());
    if text[end..].starts_with(['/', '\\']) {
        end
    } else {
        text[..end].find(char::is_whitespace).unwrap_or(end)
    }
}

fn hide_home_folders(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while !rest.is_empty() {
        let (before, after) = match next_home_folder(rest) {
            Some(found) => found,
            None => {
                out.push_str(rest);
                break;
            }
        };
        out.push_str(&rest[..before]);
        let name_end = after + name_end(&rest[after..]);
        let name = &rest[after..name_end];
        out.push_str(&rest[before..after]);
        if name.is_empty() || name.starts_with('<') || SHARED_PROFILES.contains(&name.to_lowercase().as_str()) {
            out.push_str(name);
        } else {
            out.push_str("<user>");
        }
        rest = &rest[name_end..];
    }
    out
}

/// The first home folder in `text`: where it starts and where the user name after it starts.
fn next_home_folder(text: &str) -> Option<(usize, usize)> {
    let unix = HOME_FOLDERS
        .iter()
        .filter_map(|folder| text.find(folder).map(|at| (at, at + folder.len())));
    let lower = text.to_ascii_lowercase();
    let windows = [":\\users\\", ":/users/"].into_iter().filter_map(|folder| {
        lower
            .find(folder)
            .map(|at| (drive_start(&lower, at), at + folder.len()))
    });
    unix.chain(windows).min()
}

/// Where a Windows path whose `:` is at `colon` starts: at its drive letter, or at the `:` when the character before
/// it is not one, which may take more than a byte.
fn drive_start(text: &str, colon: usize) -> usize {
    match text.as_bytes()[..colon].last() {
        Some(letter) if letter.is_ascii_alphabetic() => colon - 1,
        _ => colon,
    }
}

fn is_email_local(c: char) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '%' | '+' | '-')
}

fn is_email_domain(c: char) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, '.' | '-')
}

fn hide_emails(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut copied = 0;
    for (at, _) in text.match_indices('@') {
        if at < copied {
            continue;
        }
        // The address starts after the last character that cannot be in one, which may take more than a byte.
        let start = text[copied..at]
            .char_indices()
            .rfind(|&(_, c)| !is_email_local(c))
            .map_or(copied, |(end, c)| copied + end + c.len_utf8());
        let domain_end = text[at + 1..]
            .find(|c: char| !is_email_domain(c))
            .map_or(text.len(), |end| at + 1 + end);
        let domain = text[at + 1..domain_end].trim_end_matches('.');
        let domain_end = at + 1 + domain.len();
        let is_email = start < at
            && domain.contains('.')
            && !domain.starts_with('.')
            && domain
                .rsplit('.')
                .next()
                .is_some_and(|top| top.len() >= 2 && top.chars().all(char::is_alphabetic));
        if is_email {
            out.push_str(&text[copied..start]);
            out.push_str("<email>");
            copied = domain_end;
        }
    }
    out.push_str(&text[copied..]);
    out
}

/// Whether `c` ends a secret value.
fn ends_value(c: char) -> bool {
    matches!(c, '&' | ',' | ';' | '"' | '\'' | '}' | ')' | ']') || c.is_whitespace()
}

fn hide_secret_values(text: &str) -> String {
    let lower = text.to_ascii_lowercase();
    let mut hidden: Vec<(usize, usize)> = Vec::new();
    for key in SECRET_KEYS {
        for (at, _) in lower.match_indices(key) {
            // The key may be part of a longer one joined by `_`, such as `access_token` or `password_hash`, but not
            // of another word, such as `tokens` or `obsession`.
            let mut index = at + key.len();
            let is_word = |c: char| c.is_ascii_alphanumeric();
            if lower[..at].chars().next_back().is_some_and(is_word) || lower[index..].starts_with(is_word) {
                continue;
            }
            index += lower[index..]
                .find(|c: char| !(is_word(c) || c == '_'))
                .unwrap_or(lower.len() - index);
            let bytes = lower.as_bytes();
            let skip_quotes_and_spaces = |mut index: usize| {
                while index < bytes.len() && matches!(bytes[index], b' ' | b'"' | b'\'') {
                    index += 1;
                }
                index
            };
            let after_key = skip_quotes_and_spaces(index);
            if after_key >= bytes.len() || !matches!(bytes[after_key], b'=' | b':') {
                continue;
            }
            let mut start = skip_quotes_and_spaces(after_key + 1);
            if lower[start..].starts_with("bearer ") || lower[start..].starts_with("basic ") {
                start += lower[start..].find(' ').map_or(0, |space| space + 1);
            }
            let end = text[start..].find(ends_value).map_or(text.len(), |end| start + end);
            if end > start {
                hidden.push((start, end));
            }
        }
    }
    for (at, _) in lower.match_indices("bearer ") {
        let start = at + "bearer ".len();
        let end = text[start..].find(ends_value).map_or(text.len(), |end| start + end);
        if end > start {
            hidden.push((start, end));
        }
    }
    hidden.sort_unstable();
    let mut out = String::with_capacity(text.len());
    let mut copied = 0;
    for (start, end) in hidden {
        if start < copied {
            continue;
        }
        out.push_str(&text[copied..start]);
        out.push_str("<redacted>");
        copied = end;
    }
    out.push_str(&text[copied..]);
    out
}

#[cfg(test)]
mod tests;
