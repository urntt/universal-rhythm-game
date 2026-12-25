//! Shared local SQLite open policy. Only initialize empty databases under the selected profile.

use std::fs;
use std::path::Path;
use std::time::Duration;

use anyhow::{Result, ensure};
use rusqlite::{Connection, OpenFlags, TransactionBehavior};

pub(super) struct Schema {
    pub name: &'static str,
    pub id: i32,
    pub version: i32,
    pub create: &'static str,
}

impl Schema {
    pub fn connect(&self, root: &Path, write: bool, timeout: Duration) -> Result<Connection> {
        let mode = if write {
            fs::create_dir_all(root)?;
            OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_CREATE
        } else {
            OpenFlags::SQLITE_OPEN_READ_ONLY
        };
        // SQLite's Unix VFS applies NOFOLLOW to the entire path. macOS supplies /var/... as its temp
        // directory, but /var itself aliases /private/var. Resolve only the host-selected directory.
        // Leave the database component untouched so a link cannot redirect it outside that directory.
        #[cfg(unix)]
        let root = root.canonicalize()?;
        let path = root.join(self.name);
        match path.symlink_metadata() {
            Ok(meta) => ensure!(meta.is_file(), "expected a regular player database"),
            Err(error) if write && error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(error.into()),
        }
        let mut db = Connection::open_with_flags(path, mode | OpenFlags::SQLITE_OPEN_NOFOLLOW)?;
        db.busy_timeout(timeout)?;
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
            ensure!(count == 0, "unrecognized player database");
            transaction.execute_batch(self.create)?;
            transaction.pragma_update(None, "application_id", self.id)?;
            transaction.pragma_update(None, "user_version", self.version)?;
        } else {
            ensure!(id == self.id && version == self.version, "unsupported player database");
        }
        transaction.commit()?;
        Ok(db)
    }
}
