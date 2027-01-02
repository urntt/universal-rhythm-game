//! File I/O for backup workers. No archive provides a local output path.

use std::collections::BTreeMap;
use std::fs::File;
use std::io::BufReader;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result, ensure};
use tempfile::NamedTempFile;
use urg_client::backup::{Chain, Export, Merge, Original, Selection, Snapshot, companion_files, merge_with_companions};
use urg_library::local::Entry;
use urg_storage::backup::Manifest;

use crate::library::Store;
use crate::model::Settings;
use crate::skins::Backup;

#[derive(Debug, thiserror::Error)]
#[error("could not inspect a local original")]
pub(super) struct UnreadableOriginal;

#[derive(Debug, Clone, Copy, Default)]
pub struct Summary {
    pub added: usize,
    pub matched: usize,
    pub missing: usize,
    pub bookmarks: usize,
    pub offsets: usize,
    pub originals: usize,
    pub repairs: usize,
    pub bytes: u64,
    pub presets: usize,
    pub packs: usize,
    pub pack_bytes: u64,
}

pub(super) struct Review {
    paths: Vec<PathBuf>,
    skins: Option<Backup>,
    pub manifests: Vec<Manifest>,
    pub available: Selection,
    pub current: Settings,
    pub snapshot: Snapshot,
    local: Vec<Entry>,
    companions: Vec<Original>,
    copies: BTreeMap<String, LocalCopy>,
    summaries: [Summary; 4],
}

pub struct Restored {
    pub entries: Option<Vec<Entry>>,
    pub skins: bool,
    pub settings: Option<(Settings, Settings)>,
    pub summary: Summary,
}

fn open(paths: &[PathBuf]) -> Result<Chain<BufReader<File>>> {
    ensure!(paths.len() <= urg_client::backup::MAX_CHAIN, "too many backup files");
    let readers = paths
        .iter()
        .map(|path| {
            ensure!(path.is_file(), "choose a backup file");
            Ok(BufReader::new(File::open(path)?))
        })
        .collect::<Result<Vec<_>>>()?;
    Ok(Chain::open(readers)?)
}

fn bytes(objects: &[Original]) -> Result<u64> {
    objects.iter().try_fold(0_u64, |size, object| {
        size.checked_add(object.bytes).context("size overflow")
    })
}

#[derive(PartialEq, Eq)]
enum LocalCopy {
    Missing,
    Verified(Original),
    Damaged(Original),
}

fn referenced(entries: &[Entry]) -> impl Iterator<Item = (&String, u64)> {
    entries
        .iter()
        .filter(|entry| entry.managed)
        .flat_map(|entry| &entry.package.files)
        .map(|file| (&file.hash, file.bytes))
}

// An originals-only restore may install files without their index. Check only referenced digests.
fn inventory(snapshot: &Snapshot, companions: &[Original], store: &Store) -> Result<BTreeMap<String, LocalCopy>> {
    let mut candidates = BTreeMap::new();
    let entries = snapshot.entries.as_deref().unwrap_or_default();
    let files = snapshot
        .originals
        .iter()
        .chain(companions)
        .map(|file| (&file.hash, file.bytes));
    for (hash, bytes) in referenced(entries).chain(files) {
        if let Some(previous) = candidates.insert(hash, bytes) {
            ensure!(previous == bytes, "inconsistent original size");
        }
    }
    let mut copies = BTreeMap::new();
    for (hash, bytes) in candidates {
        let object = Original {
            hash: hash.clone(),
            bytes,
        };
        let copy = match store.inspect_object(&object).context(UnreadableOriginal)? {
            None => LocalCopy::Missing,
            Some(actual) if actual.hash != object.hash => LocalCopy::Damaged(actual),
            Some(actual) => {
                ensure!(actual.bytes == bytes, "inconsistent original size");
                LocalCopy::Verified(actual)
            }
        };
        copies.insert(object.hash, copy);
    }
    Ok(copies)
}

impl Review {
    pub fn inspect(paths: Vec<PathBuf>, store: &Store, current: Settings, skins: Option<Backup>) -> Result<Self> {
        let mut chain = open(&paths)?;
        let available = chain.available();
        let snapshot = chain.snapshot(available)?;
        let local = if available.library || available.originals {
            store.load()?
        } else {
            Vec::new()
        };
        let companions = companion_files(&local, &snapshot.originals)?;
        let copies = inventory(&snapshot, &companions, store)?;
        let mut review = Self {
            paths,
            skins,
            manifests: chain.manifests().to_vec(),
            available,
            current,
            snapshot,
            local,
            companions,
            copies,
            summaries: [Summary::default(); 4],
        };
        // Checking a large index can be expensive. Cache each valid preview on the worker so
        // subsequent toggles on the UI thread only select a result. Settings never change the index.
        for i in 1..=3 {
            let pick = Selection {
                settings: false,
                library: i & 1 != 0,
                originals: i & 2 != 0,
                ..Selection::default()
            };
            if pick.intersect(available) == pick {
                review.summaries[i] = review.describe(pick, &review.candidate(pick)?)?;
            }
        }
        Ok(review)
    }

    fn candidate(&self, selected: Selection) -> Result<Merge> {
        ensure!(selected.intersect(self.available) == selected, "category not present");
        let entries = if selected.library {
            self.snapshot.entries.as_deref().context("missing library")?
        } else {
            &[]
        };
        // Do not reconnect unrelated entries through files only listed in an unselected category.
        let mut retained = BTreeMap::new();
        for (hash, _) in referenced(entries) {
            if let Some(LocalCopy::Verified(file)) = self.copies.get(hash) {
                retained.insert(hash, file);
            }
        }
        let mut originals: Vec<_> = retained.into_values().cloned().collect();
        let mut verified = Vec::new();
        if selected.originals {
            originals.extend_from_slice(&self.snapshot.originals);
            for file in &self.companions {
                if let Some(LocalCopy::Verified(copy)) = self.copies.get(&file.hash) {
                    verified.push(copy.clone());
                }
            }
        }
        Ok(merge_with_companions(&self.local, entries, &originals, &verified)?)
    }

    fn damaged(&self, object: &Original) -> Option<&Original> {
        match self.copies.get(&object.hash) {
            Some(LocalCopy::Damaged(actual)) => Some(actual),
            _ => None,
        }
    }

    fn describe(&self, selected: Selection, result: &Merge) -> Result<Summary> {
        let files = if selected.originals {
            self.snapshot.originals.as_slice()
        } else {
            &[]
        };
        Ok(Summary {
            added: result.added,
            matched: result.matched,
            missing: result.missing,
            bookmarks: result.bookmarks,
            offsets: result.offsets,
            originals: files.len(),
            repairs: files.iter().filter(|file| self.damaged(file).is_some()).count(),
            bytes: bytes(files)?,
            ..Summary::default()
        })
    }

    pub fn summary(&self, selected: Selection) -> Result<Summary> {
        ensure!(selected.intersect(self.available) == selected, "category not present");
        let mut summary = self.summaries[usize::from(selected.library) | (usize::from(selected.originals) << 1)];
        if selected.presets {
            let book = self.snapshot.skins.presets.as_ref().context("missing presets")?;
            summary.presets = book.presets.len();
        }
        if selected.packs {
            let files = self.snapshot.skins.packs.as_deref().context("missing skin files")?;
            summary.packs = files.len();
            summary.pack_bytes = bytes(files)?;
        }
        Ok(summary)
    }

    /// Check the files again after confirmation. Swapping a file in the meantime invalidates the preview.
    fn reopen(&self) -> Result<Chain<BufReader<File>>> {
        let chain = open(&self.paths)?;
        ensure!(chain.manifests() == self.manifests, "backup changed since preview");
        Ok(chain)
    }

    pub fn restore(&self, store: &Store, selected: Selection) -> Result<Restored> {
        let mut chain = self.reopen()?;
        let snapshot = chain.snapshot(selected)?;
        let settings = snapshot
            .preferences
            .as_ref()
            .map(|incoming| {
                self.current
                    .importing(incoming)
                    .map(|settings| (self.current, settings))
            })
            .transpose()?;
        let summary = self.summary(selected)?;
        let mut staged = Vec::new();
        let entries = if selected.library || selected.originals {
            let candidate = self.candidate(selected)?;
            let companions = if selected.originals {
                self.companions.as_slice()
            } else {
                &[]
            };
            for (hash, copy) in inventory(&snapshot, companions, store)? {
                ensure!(self.copies.get(&hash) == Some(&copy), "originals changed since preview");
            }
            // Do not publish any of the staged files until every selected content digest has matched.
            for object in &snapshot.originals {
                let bytes = chain.original(&object.hash)?;
                if let Some(item) = store.stage_object(object, &bytes, self.damaged(object).cloned())? {
                    staged.push(item);
                }
            }
            Some(candidate.entries)
        } else {
            None
        };
        let apply = || {
            if let Some(entries) = &entries {
                store.restore(&self.local, entries, staged)?;
            }
            Ok(())
        };
        let skins = selected.presets || selected.packs;
        if skins {
            self.skins.as_ref().context("skins unavailable")?.restore(
                snapshot.skins,
                |hash| Ok(chain.pack(hash)?),
                apply,
            )?;
        } else {
            apply()?;
        }
        Ok(Restored {
            entries,
            skins,
            settings,
            summary,
        })
    }
}

pub(super) fn export(
    destination: &Path,
    store: &Store,
    current: Settings,
    selected: Selection,
    base: Option<&Review>,
    skins: Option<&Backup>,
) -> Result<u64> {
    ensure!(!destination.try_exists()?, "select a new destination");
    let parent = destination
        .parent()
        .filter(|path| !path.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let index = if selected.library || selected.originals {
        store.load()?
    } else {
        Vec::new()
    };
    let now = i64::try_from(SystemTime::now().duration_since(UNIX_EPOCH)?.as_millis())?;
    let settings = current.portable()?;
    if let Some(review) = base {
        review.reopen()?.verify()?;
    }
    let manifests = base.map_or(&[][..], |review| review.manifests.as_slice());
    let media = if selected.presets || selected.packs {
        Some(skins.context("skins unavailable")?)
    } else {
        None
    };
    let inventory = media
        .map(|source| source.inventory(selected))
        .transpose()?
        .unwrap_or_default();
    let plan = Export::plan_with_skins(now, selected, Some(&settings), &index, manifests, &inventory)?;
    let mut file = NamedTempFile::new_in(parent)?;
    let mut writer = plan.begin(file.as_file_mut())?;
    while let Some(original) = writer.next_original() {
        let bytes = store.export(original)?;
        writer.append(&bytes)?;
    }
    if let Some(source) = media {
        while let Some(pack) = writer.next_pack() {
            let bytes = source.read(&pack.hash)?;
            writer.append(&bytes)?;
        }
        source.check()?;
    }
    writer.finish()?.sync_all()?;
    let len = file.as_file().metadata()?.len();
    file.persist_noclobber(destination).map_err(|error| error.error)?;
    Ok(len)
}
