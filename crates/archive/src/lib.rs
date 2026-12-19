//! Relative file names shared by ZIP readers, writers and hosts extracting their contents.
//!
//! Decode the name in the encoding of the particular format first. [`read_name`] then accepts both common
//! separators. When writing, require [`check_path`] instead. Run [`first_conflict`] on the normalized **file**
//! names, including the manifest, before creating any files.
//!
//! ```
//! use urg_archive::{check_path, first_conflict, read_name};
//!
//! let name = read_name(r"art\tap.png")?;
//! assert_eq!(name, "art/tap.png");
//! assert!(check_path(r"art\tap.png").is_err());
//! assert_eq!(first_conflict(["art", &name]), Some(("art", "art/tap.png")));
//! assert_eq!(first_conflict(["art", "art.png"]), None);
//! # Ok::<(), urg_archive::PathError>(())
//! ```
//!
//! These are lexical checks. The host still enforces extraction limits, rejects links and checks the target file
//! system's restrictions, including device names and additional Unicode equivalences.

use std::borrow::Cow;
use std::collections::BTreeMap;
use std::fmt;
use std::ops::Bound::{Included, Unbounded};

/// Why a stored relative path cannot name a file inside a package.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PathError {
    /// There is no file name.
    Empty,
    /// The path contains a NUL character.
    Null,
    /// A path to write contains a backslash.
    Backslash,
    /// The path begins at a root or drive.
    Absolute,
    /// A colon can introduce a drive prefix or a file stream on Windows.
    Colon,
    /// A component is empty, the current directory or a parent directory.
    Component,
}

impl PathError {
    /// A short explanation that can follow the offending file name.
    pub const fn reason(self) -> &'static str {
        match self {
            Self::Empty => "is empty",
            Self::Null => "contains a null character",
            Self::Backslash => "uses `\\`; use `/` as the separator",
            Self::Absolute => "is absolute",
            Self::Colon => "contains a colon",
            Self::Component => "has an empty, `.` or `..` part",
        }
    }
}

impl fmt::Display for PathError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.reason())
    }
}

impl std::error::Error for PathError {}

/// Checks a relative file path in a manifest or an archive to write. Use `/` between components.
///
/// # Errors
///
/// Returns a [`PathError`] for a path that cannot be used as a relative file name.
pub fn check_path(path: &str) -> Result<(), PathError> {
    if path.is_empty() {
        return Err(PathError::Empty);
    }
    if path.contains('\0') {
        return Err(PathError::Null);
    }
    if path.contains('\\') {
        return Err(PathError::Backslash);
    }
    if path.starts_with('/') || path.as_bytes().get(1) == Some(&b':') {
        return Err(PathError::Absolute);
    }
    if path.contains(':') {
        return Err(PathError::Colon);
    }
    if path.split('/').any(|part| matches!(part, "" | "." | "..")) {
        return Err(PathError::Component);
    }
    Ok(())
}

/// Reads a decoded ZIP entry name, including Windows archives with backslashes. A directory keeps its final
/// slash so callers can omit it from [`first_conflict`]. Names already using only `/` incur no allocation.
///
/// # Errors
///
/// Returns a [`PathError`] when the name would be invalid after changing the separators.
pub fn read_name(raw: &str) -> Result<Cow<'_, str>, PathError> {
    let name = if raw.contains('\\') {
        Cow::Owned(raw.replace('\\', "/"))
    } else {
        Cow::Borrowed(raw)
    };
    check_path(name.strip_suffix('/').unwrap_or(&name))?;
    Ok(name)
}

/// Finds the first file that duplicates an earlier file or needs one of the two to be a directory of the other.
/// Returns the earlier spelling followed by the new one. Pass normalized, checked paths, without directories.
///
/// The comparison uses Unicode lowercase on every platform. Memory is linear in the combined length of the
/// names, even for a file thousands of folders deep.
pub fn first_conflict<'a>(names: impl IntoIterator<Item = &'a str>) -> Option<(&'a str, &'a str)> {
    // A trailing slash makes a component boundary part of the key: "a/" prefixes "a/b/" but not "a.txt/".
    // Until the first conflict no accepted key is a prefix of another. A prefix of the new key can therefore
    // only be its immediate predecessor, and any descendants start at its immediate successor.
    let mut files = BTreeMap::<String, &'a str>::new();
    for name in names {
        let mut key = name.to_lowercase();
        key.push('/');
        let bound = Included(key.as_str());
        if let Some((previous, &file)) = files.range::<str, _>((Unbounded, bound)).next_back()
            && key.starts_with(previous)
        {
            return Some((file, name));
        }
        if let Some((next, &file)) = files.range::<str, _>((bound, Unbounded)).next()
            && next.starts_with(&key)
        {
            return Some((file, name));
        }
        files.insert(key, name);
    }
    None
}

#[cfg(test)]
mod tests;
