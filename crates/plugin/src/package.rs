//! Reading `.urp` plugin packages and unpacked plugin folders (D207).
//!
//! A package is a ZIP archive, or a folder with the same layout, whose `plugin.json` ([`MANIFEST_FILE`]) is a
//! [`Description`]: the [`Manifest`] and the [`Entry`] points to load, Lua scripts, WebAssembly modules or native
//! libraries for named platforms. Everything else, such as pictures and sounds, is the plugin's own resources.
//!
//! [`read_archive`] and [`read_folder`] read the description and list the files without running or unpacking
//! anything, within [`Limits`]; [`Contents::check`] lists what is wrong with the package, and
//! [`Contents::entries_for`] gives the entries to load on one platform. Native libraries load only where the host
//! allows them, never on the web.
//!
//! ```
//! use std::io::{Cursor, Write};
//! use urg_plugin::package::{Kind, Limits, read_archive};
//!
//! let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
//! let options = zip::write::SimpleFileOptions::default();
//! zip.start_file("plugin.json", options)?;
//! zip.write_all(br#"{"id": "notes", "version": "1.0.0", "entries": [{"kind": "lua", "path": "main.lua"}]}"#)?;
//! zip.start_file("main.lua", options)?;
//! zip.write_all(b"return {}")?;
//! let bytes = zip.finish()?.into_inner();
//!
//! let contents = read_archive(Cursor::new(bytes), Limits::default())?;
//! assert!(contents.check().is_empty());
//! assert_eq!(contents.entries_for("web", false)[0].kind, Kind::Lua);
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```

use std::collections::BTreeSet;
use std::fs;
use std::io::{Read, Seek};
use std::path::Path;

use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::Manifest;

/// The file in a package that describes it.
pub const MANIFEST_FILE: &str = "plugin.json";

/// The largest `plugin.json` read, in bytes.
pub const MAX_MANIFEST_SIZE: u64 = 1 << 20;

/// The platform name for the web, where native libraries never load.
pub const WEB: &str = "web";

/// How much of a package is read before it is refused, against archives built to exhaust memory or disk.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Limits {
    /// Maximum entries, including explicit directories and skipped names. The folder root does not count.
    pub max_files: usize,
    /// Maximum total size of regular files, including files skipped for nonportable names.
    pub max_total_size: u64,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            max_files: 10_000,
            max_total_size: 1 << 30,
        }
    }
}

/// What an entry point is.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    /// A Lua script, `.lua`.
    Lua,
    /// A WebAssembly module, `.wasm`.
    Wasm,
    /// A native library: `.dll` on Windows, `.dylib` on macOS and iOS, `.so` elsewhere.
    Native,
}

/// One entry point to load.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    /// What it is.
    pub kind: Kind,
    /// Where it is in the package, with `/` between folders.
    pub path: String,
    /// The platforms it is for, such as `windows-x86_64` or `web`, as [`platform`] names them; any when empty.
    /// A native library names the platforms it was built for.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub platforms: Vec<String>,
}

/// What `plugin.json` holds.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Description {
    /// What the plugin declares about itself.
    #[serde(flatten)]
    pub manifest: Manifest,
    /// What to load.
    #[serde(default)]
    pub entries: Vec<Entry>,
}

/// What a package holds, read without running or unpacking it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Contents {
    /// Its `plugin.json`.
    pub description: Description,
    /// Every file, sorted, with `/` between folders; `plugin.json` included.
    pub files: BTreeSet<String>,
    /// Files left out because their path leaves the package or, in a folder, because they are links.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub skipped: Vec<String>,
}

/// Something wrong with a package.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Error)]
#[serde(rename_all = "snake_case", tag = "kind")]
pub enum Problem {
    /// It has nothing to load.
    #[error("the plugin has nothing to load")]
    NoEntry,
    /// An entry's file is not in the package.
    #[error("entry {path} is not in the package")]
    MissingFile {
        /// The entry's path.
        path: String,
    },
    /// An entry's file does not end the way its kind does.
    #[error("entry {path} does not end the way its kind does")]
    Extension {
        /// The entry's path.
        path: String,
    },
    /// A native library names no platform it was built for, or the web.
    #[error("native library {path} names no platform, or names the web")]
    NativePlatform {
        /// The entry's path.
        path: String,
    },
    /// A file was left out, because its path leaves the package or it is a link.
    #[error("{path} was left out because its path leaves the package or it is a link")]
    Skipped {
        /// Its path.
        path: String,
    },
}

/// Errors from reading a package.
#[derive(Debug, Error)]
pub enum PackageError {
    /// The archive could not be read.
    #[error("cannot read the plugin package: {0}")]
    Zip(#[from] zip::result::ZipError),
    /// A file could not be read.
    #[error("cannot read the plugin package: {0}")]
    Io(#[from] std::io::Error),
    /// There is no `plugin.json`.
    #[error("the plugin package has no plugin.json")]
    NoManifest,
    /// `plugin.json` is larger than [`MAX_MANIFEST_SIZE`].
    #[error("plugin.json is larger than {MAX_MANIFEST_SIZE} bytes")]
    ManifestSize,
    /// `plugin.json` is not a description.
    #[error("invalid plugin.json: {0}")]
    Manifest(#[from] serde_json::Error),
    /// The package has more entries or bytes than [`Limits`] allow.
    #[error("the plugin package is larger than allowed")]
    TooLarge,
    /// Two files would be the same file when the package is extracted, or one would be a folder of the other;
    /// names that differ only in letter case count as the same (D379).
    #[error("`{0}` and `{1}` would be the same file in the plugin package")]
    ClashingFiles(String, String),
}

/// The name of the platform this runs on, `os-arch` as Rust names them, such as `linux-x86_64`, or [`WEB`] in a
/// browser.
pub fn platform() -> String {
    if cfg!(target_family = "wasm") {
        WEB.to_owned()
    } else {
        format!("{}-{}", std::env::consts::OS, std::env::consts::ARCH)
    }
}

// A metadata check alone cannot bound reads when the manifest is still being edited.
fn read_manifest(reader: impl Read, size: u64) -> Result<Vec<u8>, PackageError> {
    if size > MAX_MANIFEST_SIZE {
        return Err(PackageError::ManifestSize);
    }
    let mut bytes = Vec::new();
    reader.take(size + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MAX_MANIFEST_SIZE {
        return Err(PackageError::ManifestSize);
    }
    if bytes.len() as u64 != size {
        return Err(
            std::io::Error::new(std::io::ErrorKind::InvalidData, "plugin.json size changed during read").into(),
        );
    }
    Ok(bytes)
}

/// Reads a `.urp` package without unpacking it.
///
/// # Errors
///
/// [`PackageError`] when the archive cannot be read, is larger than `limits` allow, or its `plugin.json` is missing,
/// too large or not a description.
pub fn read_archive<R: Read + Seek>(reader: R, limits: Limits) -> Result<Contents, PackageError> {
    let mut archive = zip::ZipArchive::new(reader)?;
    if archive.len() > limits.max_files {
        return Err(PackageError::TooLarge);
    }
    let mut files = BTreeSet::new();
    let mut skipped = Vec::new();
    let mut names: Vec<String> = Vec::new();
    let mut remaining = limits.max_total_size;
    let mut manifest = None;
    for index in 0..archive.len() {
        let file = archive.by_index(index)?;
        if file.is_dir() || file.name().ends_with('\\') {
            continue;
        }
        remaining = remaining.checked_sub(file.size()).ok_or(PackageError::TooLarge)?;
        // Read unmarked UTF-8 as written. Do not guess a legacy encoding for a packaged asset (D383).
        let raw = std::str::from_utf8(file.name_raw()).ok();
        let path = raw.and_then(|name| urg_archive::read_name(name).ok());
        let Some(path) = path.filter(|_| !file.is_symlink()) else {
            skipped.push(raw.unwrap_or(file.name()).to_owned());
            continue;
        };
        let path = path.into_owned();
        names.push(path.clone());
        if path == MANIFEST_FILE {
            let size = file.size();
            manifest = Some(read_manifest(file, size)?);
        }
        files.insert(path);
    }
    if let Some((first, second)) = urg_archive::first_conflict(names.iter().map(String::as_str)) {
        return Err(PackageError::ClashingFiles(first.to_owned(), second.to_owned()));
    }
    finish(manifest, files, skipped)
}

/// Reads an unpacked plugin folder with the same layout as a package. Links are not followed.
///
/// # Errors
///
/// [`PackageError`] when the folder cannot be read, is larger than `limits` allow, or its `plugin.json` is missing,
/// too large or not a description.
pub fn read_folder(folder: &Path, limits: Limits) -> Result<Contents, PackageError> {
    let mut files = BTreeSet::new();
    let mut skipped = Vec::new();
    let mut remaining = limits.max_total_size;
    let mut entries = limits.max_files;
    let mut manifest_size = None;
    let mut pending = vec![String::new()];
    while let Some(prefix) = pending.pop() {
        // Count entries before retaining names. Sorting the final sets keeps output independent of traversal.
        for item in fs::read_dir(folder.join(&prefix))? {
            let item = item?;
            entries = entries.checked_sub(1).ok_or(PackageError::TooLarge)?;
            let kind = item.file_type()?;
            let size = if kind.is_file() { item.metadata()?.len() } else { 0 };
            remaining = remaining.checked_sub(size).ok_or(PackageError::TooLarge)?;
            let raw = item.file_name();
            let name = raw.to_string_lossy().into_owned();
            let path = if prefix.is_empty() {
                name
            } else {
                format!("{prefix}/{name}")
            };
            if (!kind.is_dir() && !kind.is_file()) || raw.to_str().is_none() || urg_archive::check_path(&path).is_err()
            {
                skipped.push(path);
            } else if kind.is_dir() {
                pending.push(path);
            } else {
                if path == MANIFEST_FILE {
                    manifest_size = Some(size);
                }
                files.insert(path);
            }
        }
    }
    if let Some((first, second)) = urg_archive::first_conflict(files.iter().map(String::as_str)) {
        return Err(PackageError::ClashingFiles(first.to_owned(), second.to_owned()));
    }
    let manifest = manifest_size
        .map(|size| read_manifest(fs::File::open(folder.join(MANIFEST_FILE))?, size))
        .transpose()?;
    skipped.sort();
    finish(manifest, files, skipped)
}

fn finish(manifest: Option<Vec<u8>>, files: BTreeSet<String>, skipped: Vec<String>) -> Result<Contents, PackageError> {
    let bytes = manifest.ok_or(PackageError::NoManifest)?;
    Ok(Contents {
        description: serde_json::from_slice(&bytes)?,
        files,
        skipped,
    })
}

fn native_extension(platform: &str) -> &'static str {
    match platform.split('-').next() {
        Some("windows") => "dll",
        Some("macos" | "ios") => "dylib",
        _ => "so",
    }
}

impl Contents {
    /// Everything wrong with the package, entry by entry and then the skipped files; none for one that can be
    /// installed. Whether its manifest's dependencies and permissions can be met is [`crate::check`]'s part.
    pub fn check(&self) -> Vec<Problem> {
        let mut problems = Vec::new();
        if self.description.entries.is_empty() {
            problems.push(Problem::NoEntry);
        }
        for entry in &self.description.entries {
            let path = || entry.path.clone();
            if !self.files.contains(&entry.path) {
                problems.push(Problem::MissingFile { path: path() });
            }
            let extension = entry
                .path
                .rsplit_once('.')
                .map(|(_, extension)| extension.to_ascii_lowercase());
            let fits = match entry.kind {
                Kind::Lua => extension.as_deref() == Some("lua"),
                Kind::Wasm => extension.as_deref() == Some("wasm"),
                Kind::Native => {
                    if entry.platforms.is_empty() || entry.platforms.iter().any(|platform| platform == WEB) {
                        problems.push(Problem::NativePlatform { path: path() });
                    }
                    entry
                        .platforms
                        .iter()
                        .filter(|platform| *platform != WEB)
                        .all(|platform| extension.as_deref() == Some(native_extension(platform)))
                }
            };
            if !fits {
                problems.push(Problem::Extension { path: path() });
            }
        }
        problems.extend(self.skipped.iter().map(|path| Problem::Skipped { path: path.clone() }));
        problems
    }

    /// The entries to load on `platform`, in the order listed: those for any platform or naming this one. Native
    /// libraries are left out unless `allows_native`, and always on the web.
    pub fn entries_for(&self, platform: &str, allows_native: bool) -> Vec<&Entry> {
        self.description
            .entries
            .iter()
            .filter(|entry| entry.platforms.is_empty() || entry.platforms.iter().any(|name| name == platform))
            .filter(|entry| entry.kind != Kind::Native || (allows_native && platform != WEB))
            .collect()
    }
}

#[cfg(test)]
mod tests;
