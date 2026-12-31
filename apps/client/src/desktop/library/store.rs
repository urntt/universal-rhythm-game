//! SQLite holds only the local index. A managed original is addressed by its digest, never by a chart path.

use std::collections::BTreeMap;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context, Result, ensure};
use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};
use tempfile::{Builder, NamedTempFile, TempPath};
use urg_client::backup::{MAX_RECORD, Original, encode_entry};
use urg_client::choices::CHOICES;
use urg_library::local::{Entry, File, Package};
use urg_urc::source::sha256_hex;
use urg_wasm::Format;

use crate::database::Schema;
use crate::reading::ReadControl;
use crate::song::Input;

const OBJECTS: &str = "originals";
const DATABASE: Schema = Schema {
    name: "library.sqlite3",
    id: i32::from_be_bytes(*b"URG3"),
    version: 1,
    create: "CREATE TABLE packages (id TEXT PRIMARY KEY NOT NULL, record TEXT NOT NULL) STRICT;",
};

#[derive(Clone)]
pub(crate) struct Store {
    root: PathBuf,
}

/// Complete, verified files. Commit the index in order with this window's other edits.
pub(crate) struct StoredOriginals {
    store: Store,
    entry: Entry,
}

impl StoredOriginals {
    pub fn collect(self) -> Result<Entry> {
        self.store.edit(&self.entry, |saved| {
            saved.managed = true;
            saved.card.favorite = true;
            Ok(())
        })
    }
}

pub(crate) struct Staged {
    original: File,
    path: TempPath,
    damaged: Option<Original>,
}

impl Store {
    pub fn new(root: &Path) -> Self {
        Self { root: root.to_owned() }
    }

    fn connect(&self, write: bool) -> Result<Connection> {
        DATABASE.connect(&self.root, write, Duration::ZERO)
    }

    pub fn load(&self) -> Result<Vec<Entry>> {
        if let Err(error) = self.root.join(DATABASE.name).symlink_metadata() {
            if error.kind() == std::io::ErrorKind::NotFound {
                return Ok(Vec::new());
            }
            return Err(error.into());
        }
        read_all(&self.connect(false)?)
    }

    /// A reserved SQLite write lock can still allow a committed, read-only snapshot.
    pub fn lookup(&self, id: &str) -> Result<Option<Entry>> {
        read_one(&self.connect(false)?, id)
    }

    /// An edit can outlive the row: another window may have removed the final mark and cleared history.
    /// In that case only the package description and the difficulty being edited are still authoritative.
    pub fn edit(&self, active: &Entry, update: impl FnOnce(&mut Entry) -> Result<()>) -> Result<Entry> {
        let missing = || {
            let mut card = active.card.clone();
            card.favorite = false;
            card.added_at = 0;
            Entry {
                card,
                package: active.package.clone(),
                ids: active.ids.clone(),
                selected: active.selected.clone(),
                last_opened: None,
                managed: false,
                marks: BTreeMap::new(),
                visual_offsets_ms: BTreeMap::new(),
                resume_seconds: BTreeMap::new(),
                view_overrides: BTreeMap::new(),
            }
        };
        self.write_change(&active.card.id, missing, update)
    }

    /// Re-read under the write lock so one window's visit cannot erase a bookmark added by another window.
    pub fn change(&self, seed: &Entry, update: impl FnOnce(&mut Entry) -> Result<()>) -> Result<Entry> {
        self.write_change(&seed.card.id, || seed.clone(), update)
    }

    fn write_change(
        &self,
        id: &str,
        missing: impl FnOnce() -> Entry,
        update: impl FnOnce(&mut Entry) -> Result<()>,
    ) -> Result<Entry> {
        let mut db = self.connect(true)?;
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let mut entry = read_one(&tx, id)?.unwrap_or_else(missing);
        update(&mut entry)?;
        ensure!(entry.card.id == id, "library key changed");
        write(&tx, &entry)?;
        tx.commit()?;
        Ok(entry)
    }

    /// A late pause must never recreate a visit after another window clears history or opens a new session.
    pub fn checkpoint(&self, seed: &Entry, visit: i64, position: Option<f64>) -> Result<Option<Entry>> {
        let mut db = self.connect(true)?;
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let Some(mut entry) = read_one(&tx, &seed.card.id)? else {
            return Ok(None);
        };
        if entry.last_opened != Some(visit) {
            return Ok(None);
        }
        super::set_progress(&mut entry, &seed.selected, position);
        write(&tx, &entry)?;
        tx.commit()?;
        Ok(Some(entry))
    }

    pub fn clear_recent(&self) -> Result<Vec<Entry>> {
        let mut db = self.connect(true)?;
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let mut kept = Vec::new();
        for mut entry in read_all(&tx)? {
            if entry.clear_recent() {
                write(&tx, &entry)?;
                kept.push(entry);
            } else {
                tx.execute("DELETE FROM packages WHERE id = ?1", [&entry.card.id])?;
            }
        }
        tx.commit()?;
        Ok(kept)
    }

    fn object_dir(&self, create: bool) -> Result<PathBuf> {
        let dir = self.root.join(OBJECTS);
        if create {
            fs::create_dir_all(&dir)?;
        }
        ensure!(dir.symlink_metadata()?.is_dir(), "invalid originals directory");
        Ok(dir)
    }

    #[cfg(test)]
    pub fn collect(&self, entry: &Entry, input: &Input) -> Result<Entry> {
        self.clone().store_originals(entry.clone(), input)?.collect()
    }

    /// Stage complete files before changing the index. A crash may leave an unreferenced immutable
    /// file, but never a partial favorite or an overwrite of an earlier original.
    pub fn store_originals(self, entry: Entry, input: &Input) -> Result<StoredOriginals> {
        encode_entry(&entry)?;
        let files: BTreeMap<_, _> = input.files().collect();
        ensure!(files.len() == entry.package.files.len(), "file selection changed");
        let mut staged = Vec::new();
        for file in &entry.package.files {
            let bytes = files.get(file.name.as_str()).context("missing original")?;
            ensure!(file.matches(bytes), "original has changed");
            if let Some(file) = self.stage(file, bytes, None)? {
                staged.push(file);
            }
        }
        self.publish(staged)?;
        Ok(StoredOriginals { store: self, entry })
    }

    fn stage(&self, file: &File, bytes: &[u8], damaged: Option<Original>) -> Result<Option<Staged>> {
        let dir = self.object_dir(true)?;
        let path = dir.join(&file.hash);
        if damaged.is_none() && path.try_exists()? {
            read_original(&dir, file, &ReadControl::default())?;
            return Ok(None);
        }
        let mut temp = NamedTempFile::new_in(&dir)?;
        temp.write_all(bytes)?;
        temp.as_file().sync_all()?;
        // Close the handle now. A large collection can contain more objects than the descriptor limit.
        Ok(Some(Staged {
            original: file.clone(),
            path: temp.into_temp_path(),
            damaged,
        }))
    }

    fn publish(&self, staged: Vec<Staged>) -> Result<()> {
        if staged.is_empty() {
            return Ok(());
        }
        let dir = self.object_dir(false)?;
        for item in &staged {
            if let Some(expected) = &item.damaged {
                ensure!(
                    self.inspect_file(&item.original)?.as_ref() == Some(expected),
                    "damaged original changed since preview"
                );
            }
        }
        for Staged {
            original,
            path,
            damaged,
        } in staged
        {
            let destination = dir.join(&original.hash);
            if damaged.is_some() {
                // Keep the directory before moving anything. Even if publication or the database
                // commit fails, dropping the staging files must never delete the displaced bytes.
                let kept = Builder::new().prefix("damaged-").tempdir_in(&dir)?.keep();
                fs::rename(&destination, kept.join(&original.hash))?;
            }
            if let Err(e) = path.persist_noclobber(destination) {
                if e.error.kind() != std::io::ErrorKind::AlreadyExists {
                    return Err(e.error.into());
                }
                read_original(&dir, &original, &ReadControl::default())?;
            }
        }
        Ok(())
    }

    pub fn export(&self, object: &Original) -> Result<Vec<u8>> {
        // The archive writer checks the digest before accepting the bytes.
        read_bounded(&self.object_dir(false)?, &object_file(object)?, &ReadControl::default())
    }

    pub fn stage_object(&self, object: &Original, bytes: &[u8], damaged: Option<Original>) -> Result<Option<Staged>> {
        let file = object_file(object)?;
        ensure!(file.matches(bytes), "backup original mismatch");
        ensure!(damaged.as_ref() != Some(object), "cannot replace an intact original");
        self.stage(&file, bytes, damaged)
    }

    pub fn inspect_object(&self, object: &Original) -> Result<Option<Original>> {
        self.inspect_file(&object_file(object)?)
    }

    /// Only a readable, bounded regular file can be identified as damaged. A permission error
    /// neither proves damage nor authorizes replacement.
    fn inspect_file(&self, file: &File) -> Result<Option<Original>> {
        let dir = self.root.join(OBJECTS);
        let Some(folder) = metadata(&dir)? else {
            return Ok(None);
        };
        ensure!(folder.is_dir(), "invalid originals directory");
        let path = dir.join(&file.hash);
        let Some(meta) = metadata(&path)? else {
            return Ok(None);
        };
        let bytes = meta.len();
        ensure!(
            meta.is_file() && bytes <= CHOICES.max_open_bytes(),
            "invalid stored original"
        );
        let contents = ReadControl::default().read(fs::File::open(&path)?, bytes)?;
        ensure!(contents.len() as u64 == bytes, "original size changed");
        Ok(Some(Original {
            hash: sha256_hex(&contents),
            bytes,
        }))
    }

    pub fn restore(&self, previous: &[Entry], entries: &[Entry], staged: Vec<Staged>) -> Result<()> {
        let mut db = self.connect(true)?;
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        ensure!(read_all(&tx)? == previous, "library changed since preview");
        for entry in entries {
            let existing = previous.binary_search_by(|old| old.card.id.cmp(&entry.card.id));
            if existing.is_err() || existing.is_ok_and(|i| &previous[i] != entry) {
                write(&tx, entry)?;
            }
        }
        self.publish(staged)?;
        tx.commit()?;
        Ok(())
    }

    #[cfg(test)]
    pub fn reopen(&self, entry: &Entry) -> Result<Input> {
        self.reopen_with(entry, &ReadControl::default())
    }

    pub fn reopen_with(&self, entry: &Entry, control: &ReadControl) -> Result<Input> {
        encode_entry(entry)?;
        ensure!(entry.managed, "no retained original");
        let dir = self.object_dir(false)?;
        let mut files = entry.package.files.iter().map(|file| {
            let bytes = read_original(&dir, file, control)?;
            Ok((file.name.clone(), bytes))
        });
        let (name, bytes) = files.next().context("empty file selection")??;
        Ok(Input {
            name,
            bytes,
            attachments: files.collect::<Result<_>>()?,
            sample: None,
            format: Some(Format::parse(&entry.card.format)?),
            level: entry.package.selector.clone(),
        })
    }
}

impl Input {
    pub fn files(&self) -> impl Iterator<Item = (&str, &[u8])> {
        std::iter::once((self.name.as_str(), self.bytes.as_ref())).chain(
            self.attachments
                .iter()
                .map(|(name, bytes)| (name.as_str(), bytes.as_ref())),
        )
    }

    pub fn package(&self) -> Result<Package> {
        self.package_with(&ReadControl::default())
    }

    pub fn package_with(&self, control: &ReadControl) -> Result<Package> {
        let files = self
            .files()
            .map(|(name, bytes)| {
                control.check()?;
                File::try_describe(name, bytes, || control.check())
            })
            .collect::<Result<_>>()?;
        Ok(Package::new(files, self.level.clone())?)
    }
}

fn decode(id: &str, data: &str) -> Result<Entry> {
    ensure!(data.len() <= MAX_RECORD, "library record too large");
    let entry: Entry = serde_json::from_str(data)?;
    ensure!(entry.card.id == id, "library key mismatch");
    encode_entry(&entry)?;
    Ok(entry)
}

fn read_one(db: &Connection, id: &str) -> Result<Option<Entry>> {
    let row = db
        .query_row("SELECT record FROM packages WHERE id = ?1", [id], |r| {
            r.get::<_, String>(0)
        })
        .optional()?;
    row.as_deref().map(|data| decode(id, data)).transpose()
}

fn write(db: &Connection, entry: &Entry) -> Result<()> {
    let record = encode_entry(entry)?;
    db.execute(
        "INSERT INTO packages (id, record) VALUES (?1, ?2)
         ON CONFLICT(id) DO UPDATE SET record = excluded.record",
        params![entry.card.id, record],
    )?;
    Ok(())
}

fn read_all(db: &Connection) -> Result<Vec<Entry>> {
    let mut query = db.prepare("SELECT id, record FROM packages ORDER BY id")?;
    let mut rows = query.query([])?;
    let mut entries = Vec::new();
    while let Some(row) = rows.next()? {
        entries.push(decode(row.get_ref(0)?.as_str()?, row.get_ref(1)?.as_str()?)?);
    }
    Ok(entries)
}

fn object_file(object: &Original) -> Result<File> {
    ensure!(object.valid(), "invalid original");
    Ok(File {
        name: object.hash.clone(),
        hash: object.hash.clone(),
        bytes: object.bytes,
    })
}

fn metadata(path: &Path) -> Result<Option<fs::Metadata>> {
    match path.symlink_metadata() {
        Ok(metadata) => Ok(Some(metadata)),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error.into()),
    }
}

fn read_bounded(dir: &Path, file: &File, control: &ReadControl) -> Result<Vec<u8>> {
    control.check()?;
    let path = dir.join(&file.hash);
    let metadata = path.symlink_metadata()?;
    ensure!(
        metadata.is_file() && metadata.len() == file.bytes,
        "unexpected original size"
    );
    control.read(fs::File::open(path)?, file.bytes)
}

fn read_original(dir: &Path, file: &File, control: &ReadControl) -> Result<Arc<[u8]>> {
    let contents = read_bounded(dir, file, control)?;
    ensure!(
        contents.len() as u64 == file.bytes && File::try_describe(&file.name, &contents, || control.check())? == *file,
        "original no longer matches the index"
    );
    control.check()?;
    Ok(Arc::from(contents))
}
