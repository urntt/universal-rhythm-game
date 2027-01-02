//! Local play skins. The index is published last and never contains user-selected paths.

pub(crate) mod backup;

use std::collections::BTreeSet;
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use tempfile::NamedTempFile;
use urg_client::skins::{Book, Catalog, Context, ImportError, Skin};
use urg_library::local::File as Original;
use urg_resources::pack::{Folder, PLAY_LIMITS};

use crate::profile::{self, Issue, Profile};

const VERSION: u32 = 1;
const INDEX: &str = "index.json";
const LOCK: &str = "index.lock";

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("play skin operation failed: {self:?}")]
pub(super) enum Failure {
    Storage(Issue),
    TooLarge,
    Empty,
    Invalid,
    Interrupted,
}

impl From<Issue> for Failure {
    fn from(value: Issue) -> Self {
        Self::Storage(value)
    }
}

impl From<ImportError> for Failure {
    fn from(value: ImportError) -> Self {
        match value {
            ImportError::Pack(_) => Self::Invalid,
            ImportError::Empty => Self::Empty,
            ImportError::TooLarge | ImportError::Atlas(_) => Self::TooLarge,
        }
    }
}

type Result<T> = std::result::Result<T, Failure>;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Index {
    version: u32,
    ids: BTreeSet<String>,
    book: Book,
}

impl Default for Index {
    fn default() -> Self {
        Self {
            version: VERSION,
            ids: BTreeSet::new(),
            book: Book::default(),
        }
    }
}

fn is_id(id: &str) -> bool {
    id.len() == 64 && id.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

fn checked_directory(path: &Path) -> Result<()> {
    match path.symlink_metadata() {
        Ok(metadata) if metadata.is_dir() => Ok(()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        _ => Err(Issue::Read.into()),
    }
}

fn read_archive(path: &Path) -> Result<Vec<u8>> {
    read_bounded(path, PLAY_LIMITS.max_total_size)
}

fn read_bounded(path: &Path, limit: u64) -> Result<Vec<u8>> {
    let metadata = path.symlink_metadata().map_err(|_| Issue::Read)?;
    if !metadata.is_file() {
        return Err(Issue::Read.into());
    }
    if metadata.len() > limit {
        return Err(Failure::TooLarge);
    }
    let mut data = Vec::new();
    File::open(path)
        .and_then(|file| file.take(limit + 1).read_to_end(&mut data))
        .map_err(|_| Issue::Read)?;
    if data.len() as u64 > limit {
        return Err(Failure::TooLarge);
    }
    Ok(data)
}

fn folder(path: &Path) -> Result<Vec<u8>> {
    checked_directory(path)?;
    let label = path
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or(Failure::Invalid)?;
    let root = path.canonicalize().map_err(|_| Issue::Read)?;
    let mut pending = vec![root.clone()];
    let mut files = Vec::new();
    let mut listing = Vec::new();
    let mut directories = 0;
    while let Some(dir) = pending.pop() {
        checked_directory(&dir)?;
        if !dir.canonicalize().map_err(|_| Issue::Read)?.starts_with(&root) {
            return Err(Failure::Invalid);
        }
        for entry in fs::read_dir(&dir).map_err(|_| Issue::Read)? {
            let item = entry.map_err(|_| Issue::Read)?.path();
            let metadata = item.symlink_metadata().map_err(|_| Issue::Read)?;
            if metadata.is_dir() {
                directories += 1;
                if directories > PLAY_LIMITS.max_files {
                    return Err(Failure::TooLarge);
                }
                pending.push(item);
            } else if metadata.is_file() {
                if files.len() >= PLAY_LIMITS.max_files {
                    return Err(Failure::TooLarge);
                }
                let relative = item.strip_prefix(&root).map_err(|_| Failure::Invalid)?;
                let name = relative
                    .to_str()
                    .ok_or(Failure::Invalid)?
                    .replace(std::path::MAIN_SEPARATOR, "/");
                listing.push((name, metadata.len()));
                files.push((item, metadata.len()));
            }
        }
    }
    let mut copy = Folder::new(label, listing).map_err(folder_error)?;
    while let Some(index) = copy.next_file() {
        let (path, size) = &files[index];
        if !path.canonicalize().map_err(|_| Issue::Read)?.starts_with(&root) {
            return Err(Failure::Invalid);
        }
        copy.append(&read_bounded(path, *size)?).map_err(folder_error)?;
    }
    copy.finish().map_err(folder_error)
}

fn folder_error(error: urg_resources::pack::Error) -> Failure {
    match error {
        urg_resources::pack::Error::Archive(urg_resources::urs::PackError::TooLarge) => Failure::TooLarge,
        _ => Failure::Invalid,
    }
}

// Never build a path from a display name or from an unvalidated preset reference.
fn original(root: &Path, id: &str) -> Result<PathBuf> {
    if !is_id(id) {
        return Err(Issue::Invalid.into());
    }
    Ok(root.join(format!("{id}.pack")))
}

fn verified(path: &Path, id: &str) -> Result<Vec<u8>> {
    let data = read_archive(path)?;
    if Original::describe("skin", &data).hash != id {
        return Err(Issue::Invalid.into());
    }
    Ok(data)
}

#[derive(Debug, Default, Clone)]
pub(super) struct Store {
    root: Option<PathBuf>,
    previous: Option<Vec<u8>>,
    index: Index,
    loaded: bool,
    pub catalog: Catalog,
    pub ready: Option<Arc<Skin>>,
    pub missing: BTreeSet<String>,
    pub warning: Option<Failure>,
    pub installed: Option<String>,
}

pub(super) enum Change {
    Refresh,
    Install { path: PathBuf, directory: bool },
    Remove(String),
    Edit(Book),
}

impl Store {
    pub fn open(profile: &Profile) -> Result<Self> {
        if profile.safe_mode() {
            return Ok(Self::default());
        }
        let Some(root) = profile.root() else {
            return Ok(Self::default());
        };
        let root = root.join("play-skins");
        checked_directory(&root)?;
        let previous = profile::read(&root.join(INDEX))?;
        let index = match &previous {
            None => Index::default(),
            Some(bytes) => serde_json::from_slice(bytes).map_err(|_| Issue::Invalid)?,
        };
        if index.version != VERSION || !index.ids.iter().all(|id| is_id(id)) {
            return Err(Issue::Invalid.into());
        }
        Ok(Self {
            root: Some(root),
            previous,
            index,
            ..Self::default()
        })
    }

    pub fn book(&self) -> &Book {
        &self.index.book
    }

    pub fn empty(&self) -> bool {
        self.index.ids.is_empty() && self.book().presets.is_empty()
    }

    fn restore(&mut self) -> Result<()> {
        if let Some(root) = &self.root {
            checked_directory(root)?;
            for id in &self.index.ids {
                let data = verified(&original(root, id)?, id);
                if data.and_then(|bytes| Ok(self.catalog.install(&bytes)?)).is_err() {
                    self.missing.insert(id.clone());
                }
            }
        }
        self.loaded = true;
        Ok(())
    }

    /// Create a complete candidate on a worker. Only a successful save replaces the live composition.
    pub fn changed(mut self, context: &Context, change: Change) -> Result<Self> {
        if !self.loaded {
            self.restore()?;
        }
        self.installed = None;
        self.warning = None;
        let mut add = None;
        let mut remove = None;
        let save = !matches!(change, Change::Refresh);
        match change {
            Change::Refresh => {}
            Change::Install { path, directory } => {
                let data = if directory {
                    folder(&path)?
                } else {
                    read_archive(&path)?
                };
                let id = self.catalog.install(&data)?.id;
                self.missing.remove(&id);
                let existing = !self.index.ids.insert(id.clone());
                self.installed = Some(id.clone());
                add = Some((id, data, existing));
            }
            Change::Remove(id) => {
                if !self.index.ids.remove(&id) {
                    return Err(Failure::Invalid);
                }
                self.catalog.remove(&id);
                self.missing.remove(&id);
                remove = Some(id);
            }
            Change::Edit(book) => self.index.book = book,
        }
        let profile = self.book().profile(context);
        self.ready = if profile.mix == Default::default() {
            None
        } else {
            Some(self.catalog.prepare(&profile).map_err(|_| Failure::TooLarge)?)
        };
        if save && self.root.is_some() {
            self.commit(add, remove)?;
        }
        Ok(self)
    }

    fn commit(&mut self, add: Option<(String, Vec<u8>, bool)>, remove: Option<String>) -> Result<()> {
        let Some(root) = &self.root else { return Ok(()) };
        let next = serde_json::to_vec(&self.index).map_err(|_| Issue::Invalid)?;
        if next.len() as u64 > profile::LIMIT {
            return Err(Failure::TooLarge);
        }
        checked_directory(root)?;
        let _lock = profile::claim(root, LOCK)?;
        if profile::read(&root.join(INDEX))? != self.previous {
            return Err(Issue::Conflict.into());
        }
        let mut created = None;
        if let Some((id, data, existing)) = add {
            let path = original(root, &id)?;
            if let Some(staged) = stage_copy(root, &path, &id, &data, existing)? {
                created = staged.publish()?;
            }
        }
        if let Err(error) = profile::replace(root, INDEX, self.previous.as_deref(), &next) {
            if let Some(path) = created {
                fs::remove_file(path).map_err(|_| Issue::Write)?;
            }
            return Err(error.into());
        }
        self.previous = Some(next);
        if let Some(id) = remove {
            let path = original(root, &id)?;
            // The new index is already durable. A locked or substituted file cannot roll it back.
            if let Err(error) = remove_copy(&path, &id) {
                self.warning = Some(error);
            }
        }
        Ok(())
    }
}

struct StagedCopy {
    file: NamedTempFile,
    path: PathBuf,
    repair: bool,
}

impl StagedCopy {
    fn publish(self) -> Result<Option<PathBuf>> {
        if self.repair {
            self.file.persist(&self.path).map_err(|_| Issue::Write)?;
            Ok(None)
        } else {
            self.file.persist_noclobber(&self.path).map_err(|_| Issue::Write)?;
            Ok(Some(self.path))
        }
    }
}

fn stage_copy(root: &Path, path: &Path, id: &str, data: &[u8], existing: bool) -> Result<Option<StagedCopy>> {
    let repair = match path.symlink_metadata() {
        Ok(metadata) if metadata.is_file() => {
            // A damaged cached copy may be repaired only with the exact original.
            if verified(path, id).is_ok() {
                return Ok(None);
            }
            if !existing {
                return Err(Issue::Conflict.into());
            }
            true
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => false,
        _ => return Err(Issue::Write.into()),
    };
    let mut file = NamedTempFile::new_in(root).map_err(|_| Issue::Write)?;
    file.write_all(data)
        .and_then(|_| file.as_file().sync_all())
        .map_err(|_| Issue::Write)?;
    Ok(Some(StagedCopy {
        file,
        path: path.to_owned(),
        repair,
    }))
}

fn remove_copy(path: &Path, id: &str) -> Result<()> {
    if !path.try_exists().map_err(|_| Issue::Read)? {
        return Ok(());
    }
    verified(path, id)?;
    fs::remove_file(path).map_err(|_| Issue::Write)?;
    Ok(())
}
