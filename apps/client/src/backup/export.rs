//! Deterministic archive output. Immutable originals are supplied one at a time after planning.

use std::collections::{BTreeMap, VecDeque};
use std::io::{Seek, Write};

use urg_storage::backup::plan_backup;
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipWriter};

use super::*;

/// An export plan ready to write to a new, empty destination.
pub struct Export {
    header: Vec<u8>,
    metadata: BTreeMap<String, Vec<u8>>,
    originals: Vec<Original>,
    packs: Vec<Original>,
    bytes: u64,
}

impl Export {
    /// Plan a full backup when `base` is empty, or the next incremental backup for an inspected chain.
    /// Entries describe the current index. Only retained objects are requested from the host.
    ///
    /// # Errors
    ///
    /// Rejects invalid records, unsupported choices, inconsistent bases or inventories exceeding the reader limits.
    pub fn plan(
        now: i64,
        selected: Selection,
        preferences: Option<&Preferences>,
        entries: &[Entry],
        base: &[Manifest],
    ) -> Result<Self, Error> {
        Self::plan_with_skins(now, selected, preferences, entries, base, &PlaySkins::default())
    }

    /// Plan an archive with optional presets and installed skin files, independently of the chart library.
    ///
    /// # Errors
    ///
    /// Returns the errors of [`Self::plan`] or rejects inconsistent preset and pack data.
    pub fn plan_with_skins(
        now: i64,
        selected: Selection,
        preferences: Option<&Preferences>,
        entries: &[Entry],
        base: &[Manifest],
        skins: &PlaySkins,
    ) -> Result<Self, Error> {
        if !selected.any() {
            return Err(Error::Categories);
        }
        if base.len() >= MAX_CHAIN {
            return Err(Error::Limit);
        }
        for manifest in base {
            validate_manifest(manifest)?;
        }
        let mut records = Vec::new();
        let mut metadata = BTreeMap::new();
        if selected.settings {
            let settings = preferences.filter(|settings| settings.valid()).ok_or(Error::Settings)?;
            metadata.insert(SETTINGS.to_owned(), serde_json::to_vec(settings)?);
        }
        if selected.library || selected.originals {
            validate_entries(entries)?;
        }
        if selected.library {
            let mut ordered: Vec<_> = entries.iter().collect();
            ordered.sort_unstable_by_key(|entry| &entry.card.id);
            let json = serde_json::to_vec(&ordered)?;
            if json.len() as u64 > MAX_INDEX {
                return Err(Error::Limit);
            }
            metadata.insert(LIBRARY.to_owned(), json);
        }
        skins.record(selected, base, &mut records, &mut metadata)?;
        for (path, data) in &metadata {
            records.push(Item {
                path: path.clone(),
                category: category(path)?,
                hash: sha256_hex(data),
                bytes: data.len() as u64,
            });
        }
        if selected.originals {
            let mut objects = BTreeMap::new();
            for entry in entries.iter().filter(|entry| entry.managed) {
                for file in &entry.package.files {
                    if objects
                        .insert(&file.hash, file.bytes)
                        .is_some_and(|old| old != file.bytes)
                    {
                        return Err(Error::Index);
                    }
                }
            }
            for (hash, bytes) in objects {
                records.push(
                    Original {
                        hash: hash.clone(),
                        bytes,
                    }
                    .item(),
                );
            }
        }
        let plan = plan_backup("pending", now, &records, &selected.categories(), base)?;
        let mut manifest = plan.manifest;
        manifest.id = identity(&manifest)?;
        validate_manifest(&manifest)?;
        let originals: Vec<_> = manifest
            .files
            .iter()
            .filter(|item| item.category == Category::Charts)
            .map(|item| Original {
                hash: item.hash.clone(),
                bytes: item.bytes,
            })
            .collect();
        let packs: Vec<_> = manifest
            .files
            .iter()
            .filter(|item| item.path.starts_with(PACK_FILES))
            .map(|item| Original {
                hash: item.hash.clone(),
                bytes: item.bytes,
            })
            .collect();
        metadata.retain(|path, _| manifest.files.iter().any(|file| &file.path == path));
        let header = serde_json::to_vec(&Header {
            format: FORMAT.into(),
            version: VERSION,
            manifest,
        })?;
        let total = plan.bytes.checked_add(header.len() as u64).ok_or(Error::Limit)?;
        let limits = limits();
        if total > limits.max_total_size
            || header.len() as u64 > MAX_HEADER
            || metadata.len() + originals.len() + packs.len() + 1 > limits.max_entries
        {
            return Err(Error::Limit);
        }
        Ok(Self {
            header,
            originals,
            packs,
            metadata,
            bytes: total,
        })
    }

    /// Uncompressed payload bytes, including the manifest but excluding ZIP headers.
    pub fn bytes(&self) -> u64 {
        self.bytes
    }

    /// Originals to supply, in order. Already-backed-up files and duplicates are omitted.
    pub fn originals(&self) -> &[Original] {
        &self.originals
    }

    /// Write the manifest and any changed metadata to a new ZIP.
    ///
    /// # Errors
    ///
    /// Returns an error if a ZIP entry cannot be written. Discard the incomplete destination.
    pub fn begin<W: Write + Seek>(self, destination: W) -> Result<Writer<W>, Error> {
        let mut writer = ZipWriter::new(destination);
        let options = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
        writer.start_file(HEADER, options)?;
        writer.write_all(&self.header)?;
        for (path, data) in self.metadata {
            writer.start_file(path, options)?;
            writer.write_all(&data)?;
        }
        Ok(Writer {
            zip: writer,
            remaining: self.originals.into(),
            packs: self.packs.into(),
        })
    }
}

/// Streaming ZIP export. Publish the destination only after [`Writer::finish`] succeeds.
pub struct Writer<W: Write + Seek> {
    zip: ZipWriter<W>,
    remaining: VecDeque<Original>,
    packs: VecDeque<Original>,
}

impl<W: Write + Seek> Writer<W> {
    /// The next expected original, or `None` when ready to finalize.
    pub fn next_original(&self) -> Option<&Original> {
        self.remaining.front()
    }

    /// The next skin archive to supply after all chart originals, or `None` while there are none pending.
    pub fn next_pack(&self) -> Option<&Original> {
        if self.remaining.is_empty() {
            self.packs.front()
        } else {
            None
        }
    }

    /// Check a complete original against the planned size and digest, then store it without recompression.
    ///
    /// # Errors
    ///
    /// Rejects a missing, extra or changed file. On I/O error discard the incomplete destination.
    pub fn append(&mut self, bytes: &[u8]) -> Result<(), Error> {
        let (queue, prefix) = if self.remaining.is_empty() {
            (&mut self.packs, PACK_FILES)
        } else {
            (&mut self.remaining, ORIGINALS)
        };
        let file = queue.front().ok_or(Error::Original)?;
        if file.bytes != bytes.len() as u64 || file.hash != sha256_hex(bytes) {
            return Err(Error::Integrity);
        }
        let options = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
        self.zip.start_file(format!("{prefix}{}", file.hash), options)?;
        self.zip.write_all(bytes)?;
        queue.pop_front();
        Ok(())
    }

    /// Finish the archive and return the destination.
    ///
    /// # Errors
    ///
    /// Returns an error if any original is missing or finalizing the ZIP failed.
    pub fn finish(self) -> Result<W, Error> {
        if !self.remaining.is_empty() || !self.packs.is_empty() {
            return Err(Error::Original);
        }
        Ok(self.zip.finish()?)
    }
}
