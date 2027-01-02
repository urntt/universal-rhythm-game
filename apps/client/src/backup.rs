//! Portable, offline backups for the desktop and browser players.
//!
//! Export and restore never interpret a chart filename as a host path. An archive contains a versioned
//! manifest, optional settings and library JSON, and immutable originals named by content digest. The
//! source application checks backups for corruption, not authenticity. Only restore from a trusted source.

mod export;
mod import;
mod merge;
mod preferences;
mod skins;

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};
use urg_library::local::Entry;
use urg_storage::backup::{Category, Entry as Item, Manifest};
use urg_urc::package::{PackageError, UnpackLimits};
use urg_urc::source::sha256_hex;

use crate::choices::CHOICES;

pub use export::{Export, Writer};
pub use import::{Chain, Snapshot};
pub use merge::{Merge, companion_files, merge, merge_with_companions};
pub use preferences::{Preferences, VerticalSync};
pub use skins::PlaySkins;

const FORMAT: &str = "urg-player-backup";
const VERSION: u32 = 1;
const HEADER: &str = "manifest.json";
const SETTINGS: &str = "settings.json";
const LIBRARY: &str = "library.json";
const ORIGINALS: &str = "originals/";
const PRESETS: &str = "play-skins/presets.json";
const PACKS: &str = "play-skins/files.json";
const PACK_FILES: &str = "play-skins/files/";
const MAX_HEADER: u64 = 8 * 1024 * 1024;
const MAX_INDEX: u64 = 32 * 1024 * 1024;
const MAX_SETTINGS: u64 = 64 * 1024;
/// Maximum number of archives to open together, including the full backup.
pub const MAX_CHAIN: usize = 128;

/// Maximum serialized size of a single card, also enforced by the native database.
pub const MAX_RECORD: usize = 4 * 1024 * 1024;

/// Independent backup and restore choices. A library-only archive never contains chart bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(deny_unknown_fields)]
pub struct Selection {
    /// Language, theme, controls and calibration.
    pub settings: bool,
    /// Cards, difficulty selection, visits, favorites, bookmarks and per-chart visual corrections.
    pub library: bool,
    /// Managed original files and their explicitly selected attachments.
    pub originals: bool,
    /// Personal play-skin presets, including references to unavailable packs.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub presets: bool,
    /// Local play-skin archives, independent of their assignments.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub packs: bool,
}

impl Selection {
    /// The original three choices. Skin data is opt-in on both hosts.
    pub const STANDARD: Self = Self {
        settings: true,
        library: true,
        originals: true,
        presets: false,
        packs: false,
    };

    /// Include every category currently persisted by the player.
    pub const ALL: Self = Self {
        presets: true,
        packs: true,
        ..Self::STANDARD
    };

    /// Whether at least one category was selected.
    pub fn any(self) -> bool {
        self.settings || self.library || self.originals || self.presets || self.packs
    }

    /// Restrict the selection to categories offered by a given archive.
    pub fn intersect(self, available: Self) -> Self {
        Self {
            settings: self.settings && available.settings,
            library: self.library && available.library,
            originals: self.originals && available.originals,
            presets: self.presets && available.presets,
            packs: self.packs && available.packs,
        }
    }

    fn categories(self) -> Vec<Category> {
        [
            (self.settings, Category::Settings),
            (self.library, Category::Library),
            (self.originals, Category::Charts),
            (self.presets || self.packs, Category::Skins),
        ]
        .into_iter()
        .filter_map(|(yes, category)| yes.then_some(category))
        .collect()
    }

    fn from_categories(categories: &[Category]) -> Result<Self, Error> {
        let result = Self {
            settings: categories.contains(&Category::Settings),
            library: categories.contains(&Category::Library),
            originals: categories.contains(&Category::Charts),
            presets: categories.contains(&Category::Skins),
            packs: categories.contains(&Category::Skins),
        };
        if !result.any() || result.categories() != categories {
            return Err(Error::Categories);
        }
        Ok(result)
    }
}

/// A managed original. Its SHA-256 digest is also its immutable storage key.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Original {
    /// Lowercase hexadecimal SHA-256 digest of the original bytes.
    pub hash: String,
    /// Exact byte count.
    pub bytes: u64,
}

impl Original {
    /// Whether this is a safe storage key for a bounded original.
    pub fn valid(&self) -> bool {
        digest(&self.hash) && self.bytes <= CHOICES.max_open_bytes()
    }

    fn item(&self) -> Item {
        Item {
            path: format!("{ORIGINALS}{}", self.hash),
            category: Category::Charts,
            hash: self.hash.clone(),
            bytes: self.bytes,
        }
    }
}

/// Problems discovered before committing a backup or restore.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// An archive cannot be read.
    #[error("invalid backup container")]
    Archive(#[from] PackageError),
    /// A ZIP could not be written.
    #[error("cannot write the backup archive")]
    Zip(#[from] zip::result::ZipError),
    /// An I/O operation failed.
    #[error("backup I/O failed")]
    Io(#[from] std::io::Error),
    /// A JSON document is malformed.
    #[error("invalid backup metadata")]
    Json(#[from] serde_json::Error),
    /// The backup chain violates the common planner's rules.
    #[error("invalid backup chain")]
    Plan(#[from] urg_storage::backup::BackupError),
    /// This is not a supported player backup.
    #[error("unknown backup format or version")]
    Version,
    /// No category was picked or the full backup lacks a selected category.
    #[error("invalid or unavailable backup categories")]
    Categories,
    /// Exceeds the supported file count, chain length or byte budget.
    #[error("backup exceeds the supported limits")]
    Limit,
    /// A backup has no unique predecessor or there are multiple possible continuations.
    #[error("select a full backup and its consecutive increments")]
    Chain,
    /// A checksum, size or file inventory does not match.
    #[error("backup contents differ from the manifest")]
    Integrity,
    /// A record is invalid or two records disagree about the same content.
    #[error("invalid library entry in backup")]
    Index,
    /// A preference falls outside the supported choices.
    #[error("invalid player preferences")]
    Settings,
    /// Invalid or excessive play-skin inventory or preset metadata.
    #[error("invalid play-skin backup")]
    Skins,
    /// The writer was given an omitted, repeated or out-of-order original.
    #[error("missing or unexpected backup original")]
    Original,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Header {
    format: String,
    version: u32,
    manifest: Manifest,
}

fn limits() -> UnpackLimits {
    UnpackLimits {
        max_entry_size: CHOICES.max_open_bytes(),
        ..UnpackLimits::default()
    }
}

// The ID covers the timestamp, base, categories, ordered file inventory and removals. Compute it from the
// same compact representation on both hosts, excluding the ID itself.
fn identity(manifest: &Manifest) -> Result<String, Error> {
    let mut canonical = manifest.clone();
    canonical.id.clear();
    Ok(sha256_hex(&serde_json::to_vec(&canonical)?))
}

fn digest(hash: &str) -> bool {
    hash.len() == 64 && hash.bytes().all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}

fn category(path: &str) -> Result<Category, Error> {
    match path {
        SETTINGS => Ok(Category::Settings),
        LIBRARY => Ok(Category::Library),
        PRESETS | PACKS => Ok(Category::Skins),
        _ if path.strip_prefix(PACK_FILES).is_some_and(digest) => Ok(Category::Skins),
        _ if path.strip_prefix(ORIGINALS).is_some_and(digest) => Ok(Category::Charts),
        _ => Err(Error::Integrity),
    }
}

fn validate_manifest(manifest: &Manifest) -> Result<(), Error> {
    Selection::from_categories(&manifest.categories)?;
    if manifest.id != identity(manifest)? {
        return Err(Error::Integrity);
    }
    for file in &manifest.files {
        if !digest(&file.hash) || category(&file.path)? != file.category {
            return Err(Error::Integrity);
        }
        let max = match file.category {
            Category::Settings => MAX_SETTINGS,
            Category::Library => MAX_INDEX,
            Category::Skins if matches!(file.path.as_str(), PRESETS | PACKS) => MAX_SETTINGS,
            Category::Skins if file.path.strip_prefix(PACK_FILES) == Some(&file.hash) => skins::MAX_PACK_SIZE,
            Category::Charts if file.path.strip_prefix(ORIGINALS) == Some(&file.hash) => CHOICES.max_open_bytes(),
            _ => return Err(Error::Integrity),
        };
        if file.bytes > max {
            return Err(Error::Limit);
        }
    }
    for path in &manifest.removed {
        // Settings and the index are singletons, even when reset or empty.
        if category(path)? != Category::Charts && !path.starts_with(PACK_FILES) {
            return Err(Error::Integrity);
        }
    }
    Ok(())
}

/// Encode a single validated record for the native or browser catalog.
///
/// # Errors
///
/// Returns an error for malformed metadata, unknown formats, or a selection too large to reopen.
pub fn encode_entry(entry: &Entry) -> Result<String, Error> {
    entry.check().map_err(|_| Error::Index)?;
    let range = -CHOICES.offset_limit_ms..=CHOICES.offset_limit_ms;
    if !entry.visual_offsets_ms.values().all(|ms| range.contains(ms))
        || entry.view_overrides.values().any(|p| {
            !p.ring_speed.is_none_or(|v| CHOICES.ring_speed.contains(v))
                || !p.touch_speed.is_none_or(|v| CHOICES.ring_speed.contains(v))
                || !p.scroll.is_none_or(|v| CHOICES.scroll.contains(v))
                || !p.appear_rate.is_none_or(|v| CHOICES.appear_rate.contains(v))
                || !p
                    .slide_fade_ms
                    .is_none_or(|v| CHOICES.slide_fade_ms.contains(f64::from(v)))
        })
    {
        return Err(Error::Index);
    }
    urg_wasm::Format::parse(&entry.card.format).map_err(|_| Error::Index)?;
    let encoded = serde_json::to_string(entry)?;
    if entry
        .package
        .bytes()
        .is_none_or(|bytes| bytes > CHOICES.max_open_bytes())
        || encoded.len() > MAX_RECORD
    {
        return Err(Error::Limit);
    }
    Ok(encoded)
}

fn validate_entries(entries: &[Entry]) -> Result<(), Error> {
    let mut keys = BTreeSet::new();
    for entry in entries {
        encode_entry(entry)?;
        if !keys.insert(&entry.card.id) {
            return Err(Error::Index);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests;
