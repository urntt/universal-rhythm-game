//! Validate an entire backup chain before resolving any original. Never extract archive paths to disk.

use std::collections::BTreeMap;
use std::io::{Read, Seek};

use urg_storage::backup::restore;
use urg_urc::package::ArchiveFiles;

use super::*;

/// Validated metadata and a list of the originals to verify before publishing the restored index.
#[derive(Debug, Serialize)]
pub struct Snapshot {
    /// Shared settings when selected.
    pub preferences: Option<Preferences>,
    /// A complete index when selected. The receiving host reconciles the managed flag with available originals.
    pub entries: Option<Vec<Entry>>,
    /// The latest version of each retained object when selected.
    pub originals: Vec<Original>,
}

/// A full backup and optional subsequent increments. Lookups resolve only to files declared in their manifest.
pub struct Chain<R> {
    manifests: Vec<Manifest>,
    archives: BTreeMap<String, ArchiveFiles<R>>,
    sources: BTreeMap<String, (Item, String)>,
    available: Selection,
}

impl<R: Read + Seek> Chain<R> {
    /// Open a set of archives in any order. Verify versions, chain structure, manifest IDs and exact inventories.
    /// Content digests are checked when reading the metadata and each original.
    ///
    /// # Errors
    ///
    /// Rejects incomplete or branched chains, redundant archives, unlisted files and invalid paths.
    pub fn open(readers: impl IntoIterator<Item = R>) -> Result<Self, Error> {
        let mut links = BTreeMap::new();
        let mut archives = BTreeMap::new();
        for reader in readers {
            if links.len() >= MAX_CHAIN {
                return Err(Error::Limit);
            }
            let mut archive = ArchiveFiles::open(reader, limits())?;
            let header: Header = serde_json::from_slice(&archive.read_limited(HEADER, MAX_HEADER)?)?;
            if header.format != FORMAT || header.version != VERSION {
                return Err(Error::Version);
            }
            let manifest = header.manifest;
            validate_manifest(&manifest)?;
            let mut names: BTreeSet<_> = archive.names().into_iter().collect();
            if !names.remove(HEADER) || !manifest.files.iter().all(|file| names.remove(&file.path)) || !names.is_empty()
            {
                return Err(Error::Integrity);
            }
            if archives.insert(manifest.id.clone(), archive).is_some()
                || links.insert(manifest.base.clone(), manifest).is_some()
            {
                return Err(Error::Chain);
            }
        }
        let mut manifests = Vec::new();
        let mut previous = None;
        while let Some(link) = links.remove(&previous) {
            previous = Some(link.id.clone());
            manifests.push(link);
        }
        if !links.is_empty() {
            return Err(Error::Chain);
        }
        let full = manifests.first().ok_or(Error::Chain)?;
        let available = Selection::from_categories(&full.categories)?;
        let mut sources = BTreeMap::new();
        for step in restore(&manifests, &full.categories, &[])? {
            sources.insert(step.entry.path.clone(), (step.entry, step.backup));
        }
        if available.settings != sources.contains_key(SETTINGS) || available.library != sources.contains_key(LIBRARY) {
            return Err(Error::Integrity);
        }
        Ok(Self {
            manifests,
            archives,
            sources,
            available,
        })
    }

    /// Manifests in chronological chain order for planning another increment.
    pub fn manifests(&self) -> &[Manifest] {
        &self.manifests
    }

    /// Categories in the full backup, including any updated by subsequent increments.
    pub fn available(&self) -> Selection {
        self.available
    }

    /// Decode the selected metadata after verifying it. No chart bytes are read or retained here.
    ///
    /// # Errors
    ///
    /// Rejects unavailable categories, invalid preferences, inconsistent records or damaged metadata.
    pub fn snapshot(&mut self, selected: Selection) -> Result<Snapshot, Error> {
        if !selected.any() || selected.intersect(self.available) != selected {
            return Err(Error::Categories);
        }
        let preferences = if selected.settings {
            let prefs: Preferences = serde_json::from_slice(&self.read(SETTINGS)?)?;
            if !prefs.valid() {
                return Err(Error::Settings);
            }
            Some(prefs)
        } else {
            None
        };
        let entries = if selected.library {
            let entries: Vec<Entry> = serde_json::from_slice(&self.read(LIBRARY)?)?;
            validate_entries(&entries)?;
            Some(entries)
        } else {
            None
        };
        let originals = if selected.originals {
            self.sources
                .values()
                .filter(|(file, _)| file.category == Category::Charts)
                .map(|(file, _)| Original {
                    hash: file.hash.clone(),
                    bytes: file.bytes,
                })
                .collect()
        } else {
            Vec::new()
        };
        Ok(Snapshot {
            preferences,
            entries,
            originals,
        })
    }

    /// Validate all metadata and every current original, including categories an increment would inherit.
    /// Originals are checked one at a time, without retaining the entire archive in memory.
    ///
    /// # Errors
    ///
    /// Reports an unreadable, corrupt or incomplete backup before another link can be added.
    pub fn verify(&mut self) -> Result<(), Error> {
        for file in self.snapshot(self.available)?.originals {
            self.original(&file.hash)?;
        }
        Ok(())
    }

    /// Read one complete original, bounded by the declared length and checked against its digest.
    ///
    /// # Errors
    ///
    /// Returns an error when a file is absent, damaged or inconsistent with its manifest.
    pub fn original(&mut self, hash: &str) -> Result<Vec<u8>, Error> {
        if !digest(hash) {
            return Err(Error::Original);
        }
        self.read(&format!("{ORIGINALS}{hash}"))
    }

    fn read(&mut self, path: &str) -> Result<Vec<u8>, Error> {
        let (file, source) = self.sources.get(path).ok_or(Error::Original)?;
        let archive = self.archives.get_mut(source).ok_or(Error::Chain)?;
        let data = archive.read_limited(path, file.bytes)?;
        if file.bytes != data.len() as u64 || file.hash != sha256_hex(&data) {
            return Err(Error::Integrity);
        }
        Ok(data)
    }
}
