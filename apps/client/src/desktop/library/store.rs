//! SQLite holds only the local index. A managed original is addressed by its digest, never by a chart path.

use std::collections::BTreeMap;
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context, Result, ensure};
use rusqlite::{Connection, OpenFlags, OptionalExtension, TransactionBehavior, params};
use tempfile::NamedTempFile;
use urg_library::local::{Entry, File, Package};
use urg_wasm::Format;

use crate::song::Input;
use urg_client::choices::CHOICES;

const DATABASE: &str = "library.sqlite3";
const OBJECTS: &str = "originals";
const APPLICATION_ID: i32 = i32::from_be_bytes(*b"URG3");
const VERSION: i32 = 1;
const RECORD_LIMIT: usize = 4 * 1024 * 1024;

#[derive(Clone)]
pub(super) struct Store {
    root: PathBuf,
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
        let path = self.root.join(DATABASE);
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
        if !self.root.join(DATABASE).try_exists()? {
            return Ok(Vec::new());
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
        validate(entry)?;
        let files: BTreeMap<_, _> = input.files().collect();
        ensure!(files.len() == entry.package.files.len(), "file selection changed");
        let dir = self.object_dir(true)?;
        for file in &entry.package.files {
            let bytes = files.get(file.name.as_str()).context("missing original")?;
            ensure!(file.matches(bytes), "original has changed");
            let path = dir.join(&file.hash);
            if path.try_exists()? {
                read_original(&dir, file)?;
                continue;
            }
            let mut temp = NamedTempFile::new_in(&dir)?;
            temp.write_all(bytes)?;
            temp.as_file().sync_all()?;
            if let Err(e) = temp.persist_noclobber(&path) {
                if e.error.kind() != std::io::ErrorKind::AlreadyExists {
                    return Err(e.error.into());
                }
                read_original(&dir, file)?;
            }
        }
        self.change(entry, |saved| {
            saved.managed = true;
            saved.card.favorite = true;
            Ok(())
        })
    }

    pub fn reopen(&self, entry: &Entry) -> Result<Input> {
        validate(entry)?;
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

fn validate(entry: &Entry) -> Result<()> {
    entry.check()?;
    Format::parse(&entry.card.format)?;
    ensure!(
        entry.package.bytes().is_some_and(|n| n <= CHOICES.max_open_bytes()),
        "selection exceeds {} MiB",
        CHOICES.max_open_mib
    );
    Ok(())
}

fn decode(id: &str, data: &str) -> Result<Entry> {
    ensure!(data.len() <= RECORD_LIMIT, "library record too large");
    let entry: Entry = serde_json::from_str(data)?;
    ensure!(entry.card.id == id, "library key mismatch");
    validate(&entry)?;
    Ok(entry)
}

fn write(db: &Connection, entry: &Entry) -> Result<()> {
    validate(entry)?;
    let record = serde_json::to_string(entry)?;
    ensure!(record.len() <= RECORD_LIMIT, "library record too large");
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

fn read_original(dir: &Path, file: &File) -> Result<Arc<[u8]>> {
    let path = dir.join(&file.hash);
    let metadata = path.symlink_metadata()?;
    ensure!(
        metadata.is_file() && metadata.len() == file.bytes,
        "unexpected original size"
    );
    let mut contents = Vec::new();
    fs::File::open(path)?.take(file.bytes + 1).read_to_end(&mut contents)?;
    ensure!(file.matches(&contents), "original no longer matches the index");
    Ok(Arc::from(contents))
}
