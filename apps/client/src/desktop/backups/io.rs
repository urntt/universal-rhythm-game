//! File I/O for backup workers. No archive provides a local output path.

use std::collections::BTreeMap;
use std::fs::File;
use std::io::BufReader;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result, ensure};
use tempfile::NamedTempFile;
use urg_client::backup::{Chain, Export, Merge, Original, Selection, Snapshot, merge};
use urg_library::local::Entry;
use urg_storage::backup::Manifest;

use crate::library::Store;
use crate::model::Settings;

#[derive(Debug, Clone, Copy, Default)]
pub struct Summary {
    pub added: usize,
    pub matched: usize,
    pub missing: usize,
    pub bookmarks: usize,
    pub originals: usize,
    pub bytes: u64,
}

pub(super) struct Review {
    paths: Vec<PathBuf>,
    pub manifests: Vec<Manifest>,
    pub available: Selection,
    pub current: Settings,
    pub snapshot: Snapshot,
    local: Vec<Entry>,
    retained: Vec<Original>,
    summaries: [Summary; 4],
}

pub struct Restored {
    pub entries: Option<Vec<Entry>>,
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

impl Review {
    pub fn inspect(paths: Vec<PathBuf>, store: &Store, current: Settings) -> Result<Self> {
        let mut chain = open(&paths)?;
        let available = chain.available();
        let snapshot = chain.snapshot(available)?;
        let local = if available.library || available.originals {
            store.load()?
        } else {
            Vec::new()
        };
        // A previous charts-only restore might have installed originals before their index was available.
        // Check only referenced content digests. Never enumerate unrelated files.
        let mut candidates = BTreeMap::new();
        for entry in snapshot
            .entries
            .as_deref()
            .unwrap_or_default()
            .iter()
            .filter(|entry| entry.managed)
        {
            for file in &entry.package.files {
                candidates.insert(file.hash.clone(), file.bytes);
            }
        }
        let mut retained = Vec::new();
        for (hash, bytes) in candidates {
            let object = Original { hash, bytes };
            if store.available(&object)? {
                retained.push(object);
            }
        }
        let mut review = Self {
            paths,
            manifests: chain.manifests().to_vec(),
            available,
            current,
            snapshot,
            local,
            retained,
            summaries: [Summary::default(); 4],
        };
        // Checking a large index can be expensive. Cache each valid preview on the worker so
        // subsequent toggles on the UI thread only select a result. Settings never change the index.
        for i in 1..=3 {
            let pick = Selection {
                settings: false,
                library: i & 1 != 0,
                originals: i & 2 != 0,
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
        let mut originals = if selected.library {
            self.retained.clone()
        } else {
            Vec::new()
        };
        if selected.originals {
            originals.extend_from_slice(&self.snapshot.originals);
        }
        Ok(merge(&self.local, entries, &originals)?)
    }

    fn describe(&self, selected: Selection, result: &Merge) -> Result<Summary> {
        Ok(Summary {
            added: result.added,
            matched: result.matched,
            missing: result.missing,
            bookmarks: result.bookmarks,
            originals: if selected.originals {
                self.snapshot.originals.len()
            } else {
                0
            },
            bytes: if selected.originals {
                bytes(&self.snapshot.originals)?
            } else {
                0
            },
        })
    }

    pub fn summary(&self, selected: Selection) -> Result<Summary> {
        ensure!(selected.intersect(self.available) == selected, "category not present");
        Ok(self.summaries[usize::from(selected.library) | (usize::from(selected.originals) << 1)])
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
        let entries = if selected.library || selected.originals {
            let candidate = self.candidate(selected)?;
            let mut staged = Vec::new();
            if selected.library {
                for object in &self.retained {
                    ensure!(store.available(object)?, "an original disappeared since preview");
                }
            }
            // Do not publish any of the staged files until every selected content digest has matched.
            for object in &snapshot.originals {
                let bytes = chain.original(&object.hash)?;
                if let Some(item) = store.stage_object(object, &bytes)? {
                    staged.push(item);
                }
            }
            store.restore(&self.local, &candidate.entries, staged)?;
            Some(candidate.entries)
        } else {
            None
        };
        Ok(Restored {
            entries,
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
        // Do not build an increment on damaged content that unchanged items would have to reuse.
        let mut chain = review.reopen()?;
        // Unselected categories are carried forward too. A library-only increment must not
        // give a damaged collection of originals the appearance of a verified new backup.
        let snapshot = chain.snapshot(review.available)?;
        for object in snapshot.originals {
            chain.original(&object.hash)?;
        }
    }
    let manifests = base.map_or(&[][..], |review| review.manifests.as_slice());
    let plan = Export::plan(now, selected, Some(&settings), &index, manifests)?;
    let mut file = NamedTempFile::new_in(parent)?;
    let mut writer = plan.begin(file.as_file_mut())?;
    while let Some(original) = writer.next_original() {
        let bytes = store.export(original)?;
        writer.append(&bytes)?;
    }
    writer.finish()?.sync_all()?;
    let len = file.as_file().metadata()?.len();
    file.persist_noclobber(destination).map_err(|error| error.error)?;
    Ok(len)
}
