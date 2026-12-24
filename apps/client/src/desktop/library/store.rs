//! SQLite holds only the local index. A managed original is addressed by its digest, never by a chart path.

use std::collections::BTreeMap;
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context, Result, ensure};
use rusqlite::{Connection, OpenFlags, OptionalExtension, TransactionBehavior, params};
use tempfile::{NamedTempFile, TempPath};
use urg_client::backup::{MAX_RECORD, Original, encode_entry};
use urg_library::local::{Entry, File, Package};
use urg_wasm::Format;

use crate::song::Input;

const DATABASE: &str = "library.sqlite3";
const OBJECTS: &str = "originals";
const APPLICATION_ID: i32 = i32::from_be_bytes(*b"URG3");
const VERSION: i32 = 1;

#[derive(Clone)]
pub(crate) struct Store {
    root: PathBuf,
}

pub(crate) struct Staged {
    original: File,
    path: TempPath,
}

impl Store {
    pub fn new(root: &Path) -> Self {
        Self { root: root.to_owned() }
    }

    fn connect(&self, write: bool) -> Result<Connection> {
        let mode = if write {
            fs::create_dir_all(&self.root)?;
            OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_CREATE
        } else {
            OpenFlags::SQLITE_OPEN_READ_ONLY
        };
        // SQLite's Unix VFS applies NOFOLLOW to the entire path. macOS supplies /var/... as its temp
        // directory, but /var itself aliases /private/var. Resolve only the host-selected directory.
        // Leave the database component untouched so a link cannot redirect it outside that directory.
        #[cfg(unix)]
        let root = self.root.canonicalize()?;
        #[cfg(not(unix))]
        let root = &self.root;
        let path = root.join(DATABASE);
        match path.symlink_metadata() {
            Ok(meta) => ensure!(meta.is_file(), "expected a regular library database"),
            Err(error) if write && error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(error.into()),
        }
        let mut db = Connection::open_with_flags(path, mode | OpenFlags::SQLITE_OPEN_NOFOLLOW)?;
        db.busy_timeout(Duration::ZERO)?;
        db.pragma_update(None, "trusted_schema", false)?;
        let transaction = db.transaction_with_behavior(if write {
            TransactionBehavior::Immediate
        } else {
            TransactionBehavior::Deferred
        })?;
        let id: i32 = transaction.pragma_query_value(None, "application_id", |r| r.get(0))?;
        let version: i32 = transaction.pragma_query_value(None, "user_version", |r| r.get(0))?;
        if write && id == 0 && version == 0 {
            let count: i64 = transaction.query_row("SELECT count(*) FROM sqlite_schema", [], |r| r.get(0))?;
            ensure!(count == 0, "unrecognized library database");
            transaction
                .execute_batch("CREATE TABLE packages (id TEXT PRIMARY KEY NOT NULL, record TEXT NOT NULL) STRICT;")?;
            transaction.pragma_update(None, "application_id", APPLICATION_ID)?;
            transaction.pragma_update(None, "user_version", VERSION)?;
        } else {
            ensure!(
                id == APPLICATION_ID && version == VERSION,
                "unsupported library database"
            );
        }
        transaction.commit()?;
        Ok(db)
    }

    pub fn load(&self) -> Result<Vec<Entry>> {
        if let Err(error) = self.root.join(DATABASE).symlink_metadata() {
            if error.kind() == std::io::ErrorKind::NotFound {
                return Ok(Vec::new());
            }
            return Err(error.into());
        }
        read_all(&self.connect(false)?)
    }

    /// Re-read under the write lock so one window's visit cannot erase a bookmark added by another window.
    pub fn change(&self, seed: &Entry, update: impl FnOnce(&mut Entry) -> Result<()>) -> Result<Entry> {
        let mut db = self.connect(true)?;
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let row = tx
            .query_row("SELECT record FROM packages WHERE id = ?1", [&seed.card.id], |r| {
                r.get::<_, String>(0)
            })
            .optional()?;
        let mut entry = match row {
            Some(row) => decode(&seed.card.id, &row)?,
            None => seed.clone(),
        };
        update(&mut entry)?;
        ensure!(entry.card.id == seed.card.id, "library key changed");
        write(&tx, &entry)?;
        tx.commit()?;
        Ok(entry)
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

    /// Only called on explicit collection. Stage complete files before changing the index. A crash may leave
    /// an unreferenced immutable file, but never a partial favorite or an overwrite of an earlier original.
    pub fn collect(&self, entry: &Entry, input: &Input) -> Result<Entry> {
        encode_entry(entry)?;
        let files: BTreeMap<_, _> = input.files().collect();
        ensure!(files.len() == entry.package.files.len(), "file selection changed");
        let mut staged = Vec::new();
        for file in &entry.package.files {
            let bytes = files.get(file.name.as_str()).context("missing original")?;
            ensure!(file.matches(bytes), "original has changed");
            if let Some(file) = self.stage(file, bytes)? {
                staged.push(file);
            }
        }
        self.publish(staged)?;
        self.change(entry, |saved| {
            saved.managed = true;
            saved.card.favorite = true;
            Ok(())
        })
    }

    fn stage(&self, file: &File, bytes: &[u8]) -> Result<Option<Staged>> {
        let dir = self.object_dir(true)?;
        let path = dir.join(&file.hash);
        if path.try_exists()? {
            read_original(&dir, file)?;
            return Ok(None);
        }
        let mut temp = NamedTempFile::new_in(&dir)?;
        temp.write_all(bytes)?;
        temp.as_file().sync_all()?;
        // Close the handle now. A large collection can contain more objects than the descriptor limit.
        Ok(Some(Staged {
            original: file.clone(),
            path: temp.into_temp_path(),
        }))
    }

    fn publish(&self, staged: Vec<Staged>) -> Result<()> {
        if staged.is_empty() {
            return Ok(());
        }
        let dir = self.object_dir(false)?;
        for Staged { original, path } in staged {
            if let Err(e) = path.persist_noclobber(dir.join(&original.hash)) {
                if e.error.kind() != std::io::ErrorKind::AlreadyExists {
                    return Err(e.error.into());
                }
                read_original(&dir, &original)?;
            }
        }
        Ok(())
    }

    pub fn export(&self, object: &Original) -> Result<Vec<u8>> {
        // The archive writer checks the digest before accepting the bytes.
        read_bounded(&self.object_dir(false)?, &object_file(object)?)
    }

    pub fn stage_object(&self, object: &Original, bytes: &[u8]) -> Result<Option<Staged>> {
        let file = object_file(object)?;
        ensure!(file.matches(bytes), "backup original mismatch");
        self.stage(&file, bytes)
    }

    pub fn available(&self, object: &Original) -> Result<bool> {
        let file = object_file(object)?;
        if !self.root.join(OBJECTS).try_exists()? {
            return Ok(false);
        }
        let dir = self.object_dir(false)?;
        if !dir.join(&file.hash).try_exists()? {
            return Ok(false);
        }
        read_original(&dir, &file)?;
        Ok(true)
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

    pub fn reopen(&self, entry: &Entry) -> Result<Input> {
        encode_entry(entry)?;
        ensure!(entry.managed, "no retained original");
        let dir = self.object_dir(false)?;
        let mut files = entry.package.files.iter().map(|file| {
            let bytes = read_original(&dir, file)?;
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
        let files = self.files().map(|(name, bytes)| File::describe(name, bytes)).collect();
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

fn read_bounded(dir: &Path, file: &File) -> Result<Vec<u8>> {
    let path = dir.join(&file.hash);
    let metadata = path.symlink_metadata()?;
    ensure!(
        metadata.is_file() && metadata.len() == file.bytes,
        "unexpected original size"
    );
    let mut contents = Vec::new();
    fs::File::open(path)?.take(file.bytes + 1).read_to_end(&mut contents)?;
    Ok(contents)
}

fn read_original(dir: &Path, file: &File) -> Result<Arc<[u8]>> {
    let contents = read_bounded(dir, file)?;
    ensure!(file.matches(&contents), "original no longer matches the index");
    Ok(Arc::from(contents))
}
