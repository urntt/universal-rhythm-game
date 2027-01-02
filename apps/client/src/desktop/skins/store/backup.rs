//! Offline transfers keep the index snapshot separate from the loaded atlas and sample buffers.

use anyhow::{Result, ensure};
use urg_client::backup::{Original, PlaySkins, Selection};

use super::{
    Catalog, Failure, INDEX, Index, LOCK, PathBuf, Store, checked_directory, fs, original, profile, stage_copy,
    verified,
};

pub(crate) struct Backup {
    root: PathBuf,
    index: Index,
    previous: Option<Vec<u8>>,
}

impl Store {
    pub(crate) fn backup(&self) -> Option<Backup> {
        Some(Backup {
            root: self.root.clone()?,
            index: self.index.clone(),
            previous: self.previous.clone(),
        })
    }
}

impl Backup {
    pub(crate) fn check(&self) -> Result<()> {
        checked_directory(&self.root)?;
        let bytes = profile::read(&self.root.join(INDEX)).map_err(Failure::from)?;
        ensure!(bytes == self.previous, "play skins changed since preview");
        Ok(())
    }

    pub(crate) fn read(&self, hash: &str) -> Result<Vec<u8>> {
        ensure!(self.index.ids.contains(hash), "unknown skin pack");
        Ok(verified(&original(&self.root, hash)?, hash)?)
    }

    pub(crate) fn inventory(&self, selected: Selection) -> Result<PlaySkins> {
        self.check()?;
        let packs = if selected.packs {
            let mut files = Vec::new();
            for hash in &self.index.ids {
                // Check even the originals that an incremental export will reuse.
                files.push(Original {
                    hash: hash.clone(),
                    bytes: self.read(hash)?.len() as u64,
                });
            }
            Some(files)
        } else {
            None
        };
        Ok(PlaySkins {
            presets: selected.presets.then(|| self.index.book.clone()),
            packs,
        })
    }

    /// Validate the combined catalog before publishing any files. Keep the skin lock through
    /// the library transaction so a stale SQLite preview can be rolled back without losing edits.
    pub(crate) fn restore<T>(
        &self,
        skins: PlaySkins,
        mut read: impl FnMut(&str) -> Result<Vec<u8>>,
        commit_library: impl FnOnce() -> Result<T>,
    ) -> Result<T> {
        self.check()?;
        let _lock = profile::claim(&self.root, LOCK).map_err(Failure::from)?;
        self.check()?;
        let mut index = self.index.clone();
        if let Some(book) = skins.presets {
            index.book = book;
        }
        let mut pending = Vec::new();
        if let Some(files) = skins.packs {
            let mut catalog = Catalog::default();
            for hash in &index.ids {
                if files.binary_search_by(|file| file.hash.cmp(hash)).is_ok() {
                    continue;
                }
                let path = original(&self.root, hash)?;
                if path.try_exists()? {
                    catalog.install(&verified(&path, hash)?)?;
                }
            }
            for file in files {
                let hash = file.hash;
                let data = read(&hash)?;
                ensure!(catalog.install(&data)?.id == hash, "unexpected skin pack");
                let existing = !index.ids.insert(hash.clone());
                let path = original(&self.root, &hash)?;
                if let Some(staged) = stage_copy(&self.root, &path, &hash, &data, existing)? {
                    pending.push((hash, staged));
                }
            }
        }
        let next = serde_json::to_vec(&index)?;
        ensure!(next.len() as u64 <= profile::LIMIT, "skin index too large");
        let mut published = false;
        let mut created = Vec::new();
        let result = (|| {
            for (hash, staged) in pending {
                if let Some(path) = staged.publish()? {
                    created.push((hash, path));
                }
            }
            profile::replace(&self.root, INDEX, self.previous.as_deref(), &next).map_err(Failure::from)?;
            published = true;
            commit_library()
        })();
        if result.is_err() {
            if published {
                if let Some(before) = &self.previous {
                    profile::replace(&self.root, INDEX, Some(&next), before).map_err(Failure::from)?;
                } else {
                    let path = self.root.join(INDEX);
                    ensure!(
                        profile::read(&path).map_err(Failure::from)? == Some(next),
                        "index changed"
                    );
                    fs::remove_file(path)?;
                }
            }
            // A repaired, already indexed original is also valid under the old index.
            for (hash, path) in created {
                if !self.index.ids.contains(&hash) {
                    super::remove_copy(&path, &hash)?;
                }
            }
        }
        result
    }
}
