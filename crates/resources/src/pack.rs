//! Local play-skin import. No archive entries are extracted and no external paths are opened.
//!
//! The caller owns the original archive or selected folder. Only files named by recognised play
//! assets are read. Image and audio decoders must separately bound their decoded output.

use std::collections::{BTreeMap, BTreeSet};
use std::io::{Read, Seek};

use serde::Serialize;
use thiserror::Error;

use crate::bundle::{self, Index};
use crate::mix::{Problem, Slot};
use crate::urs::{self, Limits, Look, MAX_DESCRIPTION_SIZE, PackError};
use crate::{conversion::Part, phira};

mod folder;
mod ring;
pub use folder::Folder;
#[cfg(test)]
mod tests;

/// Limits on local play imports. Large chart packs and installers are not play skins.
pub const PLAY_LIMITS: Limits = Limits {
    max_files: 4096,
    max_total_size: 128 << 20,
};

/// Maximum size in bytes of any one encoded play asset.
pub const MAX_ASSET_SIZE: u64 = 32 << 20;

/// Format identified from the selected files, not from the archive extension.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Format {
    /// Native URG resource pack.
    Urs,
    /// Phira play resource pack.
    Phira,
    /// MajdataPlay play-skin directory layout.
    Majdata,
    /// AstroDX skin manifest.
    AstroDx,
}

/// Metadata for a local play pack. Third-party credits must stay with the pack.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Metadata {
    /// Original format.
    pub format: Format,
    /// Display name, blank if the host needs to supply a local name.
    pub name: String,
    /// Author or designer as declared.
    pub author: String,
    /// Licence if declared.
    pub license: Option<String>,
}

/// Drawing and playback parameters for a single file. Coordinates are top-left based.
#[derive(Debug, Clone, PartialEq)]
pub struct Asset {
    /// Intrinsic appearance or sound level before user multipliers.
    pub look: Look,
    /// Explicit pixels per unit, if provided by the format.
    pub pixels_per_unit: Option<f64>,
    /// Top and bottom borders of a stretchable image, in pixels.
    pub borders: [f64; 2],
}

impl From<Look> for Asset {
    fn from(look: Look) -> Self {
        Self {
            look,
            pixels_per_unit: None,
            borders: [0.0; 2],
        }
    }
}

impl Asset {
    fn path(&self) -> Result<&str, Problem> {
        let path = self
            .look
            .image
            .as_deref()
            .or(self.look.sound.as_deref())
            .ok_or(Problem::Invalid)?;
        urg_archive::check_path(path).map_err(|_| Problem::Invalid)?;
        Ok(path)
    }
}

/// A pack ready for bounded media decoding. The same file may provide multiple independent slots.
#[derive(Debug, Clone)]
pub struct Pack {
    /// Original display and attribution data.
    pub metadata: Metadata,
    /// Phira animation, hold and particle settings, if applicable.
    pub phira: Option<phira::Info>,
    /// Count of unsafe entry names and links ignored before detection.
    pub skipped: usize,
    entries: BTreeMap<Slot, Result<Asset, Problem>>,
    // Background compositions share the encoded media with the playing preview.
    files: BTreeMap<String, std::sync::Arc<[u8]>>,
}

/// Failure to recognise or index a whole skin. Invalid individual parts are reported by [`Pack::asset`].
#[derive(Debug, Error)]
pub enum Error {
    /// Invalid archive or URG description.
    #[error(transparent)]
    Archive(#[from] PackError),
    /// Invalid Phira description.
    #[error(transparent)]
    Phira(#[from] phira::PackError),
    /// No recognised pack in the root or a single wrapper directory.
    #[error("no supported play skin found")]
    Unknown,
    /// Selecting more than one pack at once would silently lose choices.
    #[error("select one skin at a time")]
    Multiple,
    /// The manifest is invalid or its version is unsupported.
    #[error("invalid or unsupported skin description")]
    Description,
    /// The selected files have changed, or an import has not reached the last requested file.
    #[error("incomplete or changed skin folder")]
    Incomplete,
}

type Entries = BTreeMap<Slot, Result<Asset, Problem>>;

impl Pack {
    /// Number of encoded bytes held in memory, counting shared files only once.
    pub fn encoded_size(&self) -> u64 {
        self.files.values().map(|data| data.len() as u64).sum()
    }

    /// Read a ZIP, URS or ADX skin without extracting its contents.
    ///
    /// # Errors
    ///
    /// Fails on an unrecognised, ambiguous, damaged or oversized archive or manifest.
    pub fn read<R: Read + Seek>(reader: R) -> Result<Self, Error> {
        let (index, mut archive) = bundle::open(reader, PLAY_LIMITS)?;
        Self::load(index, |index, limit| bundle::bytes(&mut archive, index, limit))
    }

    /// Read regular files supplied by a local folder picker, using paths relative to the selected folder.
    /// Hosts must exclude links and limit reads before allocating the original file buffers.
    ///
    /// # Errors
    ///
    /// As for [`Self::read`]. Names are checked before using any file, including the manifest.
    pub fn from_files(mut files: Vec<(String, Vec<u8>)>) -> Result<Self, Error> {
        let mut index = Index::default();
        for (i, (name, bytes)) in files.iter().enumerate() {
            index.add(PLAY_LIMITS, i, name, bytes.len() as u64, true)?;
        }
        index.check()?;
        Self::load(index, |i, limit| {
            if files[i].1.len() as u64 > limit {
                return Err(PackError::TooLarge);
            }
            Ok(std::mem::take(&mut files[i].1))
        })
    }

    /// All identified slots, including declared assets that are missing or unusable.
    pub fn slots(&self) -> impl Iterator<Item = Slot> + '_ {
        self.entries.keys().copied()
    }

    /// Get the exact encoded file and intrinsic configuration, without making any fallback choice.
    ///
    /// # Errors
    ///
    /// Returns the specific problem with this asset, or [`Problem::Missing`] if absent.
    pub fn asset(&self, slot: Slot) -> Result<(&Asset, &[u8]), Problem> {
        self.shared_asset(slot).map(|(asset, bytes)| (asset, bytes.as_ref()))
    }

    /// Share the encoded data with an audio decoder without copying the original recording.
    ///
    /// # Errors
    ///
    /// Returns the same exact slot errors as [`Self::asset`].
    pub fn shared_asset(&self, slot: Slot) -> Result<(&Asset, &std::sync::Arc<[u8]>), Problem> {
        let entry = self
            .entries
            .get(&slot)
            .ok_or(Problem::Missing)?
            .as_ref()
            .map_err(|e| *e)?;
        let bytes = self.files.get(entry.path()?).ok_or(Problem::Missing)?;
        Ok((entry, bytes))
    }

    fn load(index: Index, mut read: impl FnMut(usize, u64) -> Result<Vec<u8>, PackError>) -> Result<Self, Error> {
        let (root, format) = detect(&index)?;
        let names: BTreeMap<_, _> = index
            .files
            .iter()
            .filter_map(|(path, i)| path.strip_prefix(root).map(|path| (path, *i)))
            .collect();
        let description = match format.manifest() {
            Some(name) => read(*names.get(name).ok_or(Error::Unknown)?, MAX_DESCRIPTION_SIZE)?,
            None => Vec::new(),
        };
        let mut pack = Self::describe(format, &names, root, &description)?;
        pack.skipped = index.skipped.len();
        // Bound *actual* bytes as well as declared sizes, and read each path exactly once.
        let mut remaining = PLAY_LIMITS.max_total_size;
        let mut failed = BTreeSet::new();
        for entry in pack.entries.values_mut() {
            let Ok(asset) = entry else { continue };
            let Ok(path) = asset.path() else {
                *entry = Err(Problem::Invalid);
                continue;
            };
            let Some(&i) = names.get(path) else {
                *entry = Err(Problem::Missing);
                continue;
            };
            if pack.files.contains_key(path) {
                continue;
            }
            if failed.contains(path) {
                *entry = Err(Problem::Invalid);
                continue;
            }
            match read(i, MAX_ASSET_SIZE.min(remaining)) {
                Ok(bytes) if !bytes.is_empty() => {
                    remaining -= bytes.len() as u64;
                    pack.files.insert(path.to_owned(), bytes.into());
                }
                _ => {
                    failed.insert(path.to_owned());
                    *entry = Err(Problem::Invalid);
                }
            }
        }
        Ok(pack)
    }

    fn describe(format: Format, names: &BTreeMap<&str, usize>, root: &str, description: &[u8]) -> Result<Self, Error> {
        match format {
            Format::Urs => Self::urs(names, description),
            Format::Phira => Self::phira(names, description),
            Format::AstroDx => ring::astro(names, description),
            Format::Majdata => Ok(ring::majdata(names, root.trim_end_matches('/'))),
        }
    }

    fn new(format: Format, name: String, author: String, license: Option<String>) -> Self {
        Self {
            metadata: Metadata {
                format,
                name,
                author,
                license,
            },
            phira: None,
            skipped: 0,
            entries: Entries::new(),
            files: BTreeMap::new(),
        }
    }

    fn urs(names: &BTreeMap<&str, usize>, bytes: &[u8]) -> Result<Self, Error> {
        let contents = urs::Contents {
            description: serde_json::from_slice(bytes).map_err(PackError::Description)?,
            files: names.keys().map(|path| (*path).to_owned()).collect(),
            skipped: Vec::new(),
        };
        let problems = contents.check();
        let d = contents.description;
        let mut pack = Self::new(Format::Urs, d.name, d.author, d.license);
        for (part, look) in d.parts {
            pack.entries.insert(Slot::normal(part), Ok(look.into()));
        }
        for issue in problems {
            match issue {
                urs::Problem::Format { .. } | urs::Problem::Name => return Err(Error::Description),
                urs::Problem::WrongKind { part } | urs::Problem::Look { part } => {
                    pack.entries.insert(Slot::normal(part), Err(Problem::Invalid));
                }
                // File presence is checked per slot below. Menu and HUD are not play sprites.
                _ => {}
            }
        }
        Ok(pack)
    }

    fn phira(names: &BTreeMap<&str, usize>, bytes: &[u8]) -> Result<Self, Error> {
        let info = phira::Info::parse(bytes)?;
        let mut pack = Self::new(Format::Phira, info.name.clone(), info.author.clone(), None);
        for (slot, path) in phira::assets(names.keys().copied()) {
            let mut look = if slot.part.is_sound() {
                Look::sound(path)
            } else {
                Look::image(path)
            };
            if slot.part == Part::HitEffect {
                look.scale = info.hit_fx_scale;
            }
            pack.entries.insert(slot, Ok(look.into()));
        }
        pack.phira = Some(info);
        Ok(pack)
    }
}

impl Format {
    fn manifest(self) -> Option<&'static str> {
        match self {
            Format::Urs => Some(urs::DESCRIPTION_FILE),
            Format::Phira => Some(phira::INFO_FILE),
            Format::AstroDx => Some(ring::MANIFEST),
            Format::Majdata => None,
        }
    }
}

fn detect(index: &Index) -> Result<(&str, Format), Error> {
    let mut found = None;
    let mut folders = BTreeSet::new();
    for name in index.files.keys() {
        let (root, base) = name.split_at(name.rfind('/').map_or(0, |i| i + 1));
        if root.starts_with("__MACOSX/") || root.matches('/').count() > 1 {
            continue;
        }
        let format = match base {
            urs::DESCRIPTION_FILE => Format::Urs,
            phira::INFO_FILE => Format::Phira,
            ring::MANIFEST => Format::AstroDx,
            _ => continue,
        };
        if found.replace((root, format)).is_some() {
            return Err(Error::Multiple);
        }
    }
    if let Some(choice) = found {
        return Ok(choice);
    }
    // A manifest is authoritative. Never merge loose sprites from unrelated sibling folders.
    for path in index.files.keys() {
        if let Some(root) = ring::majdata_root(path) {
            folders.insert(root);
        }
    }
    match folders.len() {
        0 => Err(Error::Unknown),
        1 => Ok((folders.first().copied().ok_or(Error::Unknown)?, Format::Majdata)),
        _ => Err(Error::Multiple),
    }
}
