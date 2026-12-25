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
const SECRET_KEYS: [&str; 13] = [
    "password",
    "passwd",
    "token",
    "secret",
    "apikey",
    "authorization",
    "session",
    "sessionid",
    "accesstoken",
    "refreshtoken",
    "idtoken",
    "clientsecret",
    "privatekey",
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
        // A custom account name can coincide with a key or part of a path. Find credentials on
        // the original input before replacing any words that we need to recognize them.
        let text = hide_secret_values(text);
        let text = hide_home_folders(&text);
        let mut text = hide_emails(&text);
        for (secret, label) in &self.secrets {
            text = replace_outside(&text, secret, &format!("<{label}>"), &labels);
        }
        text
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
    while let Some((after, windows)) = next_home_folder(rest) {
        out.push_str(&rest[..after]);
        let name_end = after + name_end(&rest[after..]);
        let name = &rest[after..name_end];
        let shared = windows && SHARED_PROFILES.iter().any(|profile| name.eq_ignore_ascii_case(profile));
        if shared || name.is_empty() {
            out.push_str(name);
        } else {
            out.push_str("<user>");
        }
        rest = &rest[name_end..];
    }
    out.push_str(rest);
    out
}

/// Index of the next profile name and whether it has a Windows prefix. Stop at the first
/// match rather than rescanning the tail for each possible root on every path in a stack.
fn next_home_folder(text: &str) -> Option<(usize, bool)> {
    text.match_indices(['/', ':']).find_map(|(at, delimiter)| {
        if delimiter == "/" {
            return HOME_FOLDERS
                .iter()
                .find(|folder| text[at..].starts_with(**folder))
                .map(|folder| (at + folder.len(), false));
        }
        // JSON strings often have doubled backslashes. Keep the original spelling.
        let rest = &text[at + 1..];
        let root = rest.trim_start_matches(['/', '\\']);
        if root.len() == rest.len() || !root.get(..5)?.eq_ignore_ascii_case("users") {
            return None;
        }
        let path = &root[5..];
        let name = path.trim_start_matches(['/', '\\']);
        (name.len() < path.len()).then_some((text.len() - name.len(), true))
    })
}

fn is_email_local(c: char) -> bool {
    is_email_domain(c) || matches!(c, '_' | '%' | '+')
}

fn is_email_domain(c: char) -> bool {
    // Cover decomposed accents as well as precomposed letters, without normalizing the original
    // bytes. The offsets are used to copy unrelated text on either side of the address.
    c.is_alphanumeric() || matches!(c, '.' | '-' | '\u{0300}'..='\u{036f}')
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

/// Return the first unescaped matching quote, or the end of a truncated line.
fn quoted_length(value: &str, quote: char) -> usize {
    let mut escaped = false;
    for (at, c) in value.char_indices() {
        if matches!(c, '\r' | '\n') || (!escaped && c == quote) {
            return at;
        }
        escaped = !escaped && c == '\\';
    }
    value.len()
}

fn key_before(text: &str) -> &str {
    let key = text.trim_end_matches([' ', '\t', '"', '\'']);
    key.rsplit(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '-' | '_')))
        .next()
        .unwrap_or_default()
}

fn sensitive(key: &str) -> bool {
    // Match whole components, so "access_token" and "X-Api-Key" qualify, but "tokens" does not.
    let mut previous = "";
    for part in key.split(['-', '_']) {
        if SECRET_KEYS.contains(&part) || (part == "key" && matches!(previous, "api" | "private")) {
            return true;
        }
        previous = part;
    }
    false
}

fn hide_secret_values(text: &str) -> String {
    let lower = text.to_ascii_lowercase();
    let mut hidden: Vec<(usize, usize)> = Vec::new();
    for (at, delimiter) in lower.match_indices(['=', ':']) {
        if hidden.last().is_some_and(|&(_, end)| at < end) {
            continue;
        }
        let key = key_before(&lower[..at]);
        let cookie = delimiter == ":" && matches!(key, "cookie" | "set-cookie");
        if !cookie && !sensitive(key) {
            continue;
        }
        let mut rest = lower[at + 1..].trim_start_matches([' ', '\t']);
        let length = if cookie {
            // Cookie values can contain several unrelated key/value pairs.
            rest.find(['\r', '\n']).unwrap_or(rest.len())
        } else if let Some(quote @ ('"' | '\'')) = rest.chars().next() {
            rest = &rest[1..];
            quoted_length(rest, quote)
        } else {
            if key.ends_with("authorization")
                && let Some((scheme, value)) = rest.split_once([' ', '\t'])
                && matches!(scheme, "bearer" | "basic")
            {
                rest = value.trim_start_matches([' ', '\t']);
            }
            rest.find(ends_value).unwrap_or(rest.len())
        };
        if length > 0 {
            let start = text.len() - rest.len();
            hidden.push((start, start + length));
        }
    }
    for (at, _) in lower.match_indices("bearer") {
        let after = &lower[at + "bearer".len()..];
        let value = after.trim_start_matches([' ', '\t']);
        if value.len() == after.len() || lower[..at].ends_with(|c: char| c.is_ascii_alphanumeric()) {
            continue;
        }
        let start = text.len() - value.len();
        let end = value.find(ends_value).map_or(text.len(), |end| start + end);
        if end > start {
            hidden.push((start, end));
        }
    }
    hidden.sort_unstable();
    let mut out = String::with_capacity(text.len());
    let mut copied = 0;
    for (start, end) in hidden {
        if start >= copied {
            out.push_str(&text[copied..start]);
            out.push_str("<redacted>");
        }
        copied = copied.max(end);
    }
    out.push_str(&text[copied..]);
    out
}

#[cfg(test)]
mod tests;
