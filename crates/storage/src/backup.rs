//! Planning offline backups and restores, as VISION's offline backup and restore describes them: full and
//! incremental backups with no account or cloud sync, of the kinds of data the player picks, restored in full or in
//! part on this device or another.
//!
//! The host lists its data files as [`Entry`] values, each with the [`Category`] it belongs to and a content hash.
//! [`plan_backup`] compares them with the backups made so far and says what to copy: everything in the picked
//! categories for a full backup, and only what changed since the last backup for an incremental one. The host
//! copies those files and saves the [`Manifest`] the plan gives with them. A full backup and the incremental ones
//! made after it form a chain; [`restore`] reads a chain and says which file to take from which backup, leaving
//! out the categories the player did not pick and the files that are already the same on this device.
//!
//! ```
//! use urg_storage::backup::{Category, Entry, plan_backup, restore};
//!
//! let entry = |path: &str, category, hash: &str| Entry {
//!     path: path.to_owned(),
//!     category,
//!     hash: hash.to_owned(),
//!     bytes: 10,
//! };
//! let files = vec![entry("scores.json", Category::Scores, "a"), entry("settings.json", Category::Settings, "b")];
//! let full = plan_backup("one", 100, &files, &[Category::Scores, Category::Settings], &[]).unwrap();
//! assert_eq!(full.copy, ["scores.json", "settings.json"]);
//!
//! // Only the scores changed, so the next backup copies only them.
//! let files = vec![entry("scores.json", Category::Scores, "c"), entry("settings.json", Category::Settings, "b")];
//! let chain = [full.manifest];
//! let next = plan_backup("two", 200, &files, &[Category::Scores, Category::Settings], &chain).unwrap();
//! assert_eq!(next.copy, ["scores.json"]);
//!
//! // On a new device, restore only the scores.
//! let chain = [chain[0].clone(), next.manifest];
//! let steps = restore(&chain, &[Category::Scores], &[]).unwrap();
//! assert_eq!(steps[0].backup, "two");
//! ```

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use thiserror::Error;

/// A kind of data that can be backed up and restored on its own, one for each item of VISION's list.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Category {
    /// App settings and device settings, such as calibration.
    Settings,
    /// Play results and statistics.
    Scores,
    /// The library index, favorites and playlists, without the chart files they point to.
    Library,
    /// Chart files and their assets.
    Charts,
    /// Input replays and video recordings.
    Recordings,
    /// Skins, templates and plugins.
    Skins,
    /// Chart editor projects and their version history.
    Projects,
}

impl Category {
    /// Every category, in the order of VISION's list.
    pub const ALL: [Self; 7] = [
        Self::Settings,
        Self::Scores,
        Self::Library,
        Self::Charts,
        Self::Recordings,
        Self::Skins,
        Self::Projects,
    ];
}

/// One data file as the host sees it now.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    /// The file's path relative to the data folder, with `/` between folders. It names the file in every backup,
    /// so it must not depend on the device.
    pub path: String,
    /// What kind of data the file holds.
    pub category: Category,
    /// A hash of the file's content: two files with the same hash count as the same.
    pub hash: String,
    /// The file's size in bytes.
    pub bytes: u64,
}

/// What one backup holds, saved with its files.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Manifest {
    /// The host's ID for the backup.
    pub id: String,
    /// When it was made, in milliseconds since the Unix epoch.
    pub created_at: i64,
    /// The backup this one adds to, or `None` for a full backup.
    pub base: Option<String>,
    /// The categories it covers. An incremental backup carries the rest over from the backups before it.
    pub categories: Vec<Category>,
    /// The files copied into this backup.
    pub files: Vec<Entry>,
    /// The paths, in the categories it covers, that the backups before it held and the data folder no longer has.
    pub removed: Vec<String>,
}

/// What [`plan_backup`] decided.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Plan {
    /// The paths to copy into the new backup, sorted.
    pub copy: Vec<String>,
    /// The bytes to copy.
    pub bytes: u64,
    /// The new backup's manifest, to save once the files are copied.
    pub manifest: Manifest,
}

/// One file to restore.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Step {
    /// The file to restore, and where it goes in the data folder.
    pub entry: Entry,
    /// The ID of the backup in the chain that holds the file.
    pub backup: String,
}

/// Why backups cannot be planned or restored.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum BackupError {
    /// A restore was asked of no backups.
    #[error("there are no backups to restore from")]
    EmptyChain,
    /// The first backup of a chain adds to another one.
    #[error("backup `{0}` adds to another backup, so it cannot start a chain")]
    NotFull(String),
    /// A backup in the chain does not add to the one before it.
    #[error("backup `{id}` adds to `{base}`, not to `{previous}` before it")]
    BrokenChain {
        /// The backup that does not fit.
        id: String,
        /// The backup it says it adds to.
        base: String,
        /// The backup before it in the chain.
        previous: String,
    },
    /// A full backup in the middle of a chain.
    #[error("backup `{0}` is a full backup in the middle of a chain")]
    FullInChain(String),
    /// Two files share a path.
    #[error("two files have the path `{0}`")]
    DuplicatePath(String),
    /// An incremental backup covers a category its chain has never backed up, which could not be restored in full.
    #[error("the backups so far do not cover {0:?}; make a full backup to add it")]
    NewCategory(Category),
}

/// The plan for a new backup of the `files` in `categories`, with the ID `id` and the time `now`. With an empty
/// `chain` it is a full backup of every such file. With the chain of backups made so far, from its full backup
/// on, it is an incremental backup that copies only the files that are new or changed (in content or category)
/// since the chain's state
/// and lists those that were removed; files in other categories are carried over as the chain has them.
///
/// # Errors
///
/// Returns a [`BackupError`] when two files share a path, when `chain` is not a full backup followed by the
/// incremental ones that add to it, or when an incremental backup would cover a category the chain has never
/// backed up.
pub fn plan_backup(
    id: &str,
    now: i64,
    files: &[Entry],
    categories: &[Category],
    chain: &[Manifest],
) -> Result<Plan, BackupError> {
    let picked = |category: &Category| categories.contains(category);
    let current = by_path(files.iter().filter(|entry| picked(&entry.category)))?;
    let (base, before) = match chain.last() {
        None => (None, BTreeMap::new()),
        Some(last) => {
            let covered = covered(chain);
            if let Some(&category) = categories.iter().find(|category| !covered.contains(category)) {
                return Err(BackupError::NewCategory(category));
            }
            let state = state(chain)?;
            let before = state
                .into_iter()
                .filter(|(_, (entry, _))| picked(&entry.category))
                .map(|(path, (entry, _))| (path, entry))
                .collect();
            (Some(last.id.clone()), before)
        }
    };
    let copied: Vec<Entry> = current
        .values()
        .filter(|entry| {
            before
                .get(&entry.path)
                .is_none_or(|old: &Entry| old.hash != entry.hash || old.category != entry.category)
        })
        .map(|&entry| entry.clone())
        .collect();
    let removed: Vec<String> = before
        .keys()
        .filter(|path| !current.contains_key(path.as_str()))
        .cloned()
        .collect();
    let mut categories = categories.to_vec();
    categories.sort_unstable();
    categories.dedup();
    Ok(Plan {
        copy: copied.iter().map(|entry| entry.path.clone()).collect(),
        bytes: copied.iter().map(|entry| entry.bytes).sum(),
        manifest: Manifest {
            id: id.to_owned(),
            created_at: now,
            base,
            categories,
            files: copied,
            removed,
        },
    })
}

/// The files to restore from `chain`, a full backup and the incremental backups after it, in order: the latest
/// version of every file in `categories`, each from the backup that holds it, sorted by path. Files that `local`,
/// the data folder as it is, already has with the same hash are left out, and so is every file of the categories
/// not picked, so that restoring only the scores and the library index keeps this device's calibration.
///
/// # Errors
///
/// Returns a [`BackupError`] for an empty chain, one that is not a full backup followed by the incremental ones
/// that add to it, or two files with one path.
pub fn restore(chain: &[Manifest], categories: &[Category], local: &[Entry]) -> Result<Vec<Step>, BackupError> {
    let state = state(chain)?;
    let local = by_path(local.iter())?;
    Ok(state
        .into_values()
        .filter(|(entry, _)| categories.contains(&entry.category))
        .filter(|(entry, _)| {
            local
                .get(entry.path.as_str())
                .is_none_or(|have| have.hash != entry.hash)
        })
        .map(|(entry, backup)| Step { entry, backup })
        .collect())
}

/// Whether an automatic backup is due at `now`, when the last one was made at `last` (`None` for never) and they
/// run every `every` milliseconds. A clock set back before the last backup makes one due too, so that a wrong
/// clock cannot stop backups for good.
pub fn is_due(last: Option<i64>, every: i64, now: i64) -> bool {
    last.is_none_or(|last| now < last || now.saturating_sub(last) >= every)
}

/// Every file `chain` holds after its last backup, by path, with the ID of the backup that holds it.
fn state(chain: &[Manifest]) -> Result<BTreeMap<String, (Entry, String)>, BackupError> {
    let Some(first) = chain.first() else {
        return Err(BackupError::EmptyChain);
    };
    if first.base.is_some() {
        return Err(BackupError::NotFull(first.id.clone()));
    }
    let mut state: BTreeMap<String, (Entry, String)> = BTreeMap::new();
    for (index, manifest) in chain.iter().enumerate() {
        if index > 0 {
            let previous = &chain[index - 1].id;
            match &manifest.base {
                None => return Err(BackupError::FullInChain(manifest.id.clone())),
                Some(base) if base != previous => {
                    return Err(BackupError::BrokenChain {
                        id: manifest.id.clone(),
                        base: base.clone(),
                        previous: previous.clone(),
                    });
                }
                Some(_) => {}
            }
        }
        by_path(manifest.files.iter())?;
        for path in &manifest.removed {
            state.remove(path);
        }
        for entry in &manifest.files {
            state.insert(entry.path.clone(), (entry.clone(), manifest.id.clone()));
        }
    }
    Ok(state)
}

/// The categories a chain covers: those of its full backup, since an incremental one may not add any.
fn covered(chain: &[Manifest]) -> Vec<Category> {
    chain.first().map(|full| full.categories.clone()).unwrap_or_default()
}

fn by_path<'a>(entries: impl Iterator<Item = &'a Entry>) -> Result<BTreeMap<&'a str, &'a Entry>, BackupError> {
    let mut map = BTreeMap::new();
    for entry in entries {
        if map.insert(entry.path.as_str(), entry).is_some() {
            return Err(BackupError::DuplicatePath(entry.path.clone()));
        }
    }
    Ok(map)
}

#[cfg(test)]
mod tests;
