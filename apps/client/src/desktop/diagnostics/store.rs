//! The logging database is deliberately separate from both settings and library backup chains.

use std::path::Path;
use std::time::Duration;

use anyhow::{Context, Result, ensure};
use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};
use urg_client::diagnostics::{Policy, RECORD_BYTES, Record};

use crate::database::Schema;

const DATABASE: Schema = Schema {
    name: "diagnostics.sqlite3",
    id: i32::from_be_bytes(*b"URGL"),
    version: 1,
    create: "
        CREATE TABLE settings (id INTEGER PRIMARY KEY CHECK (id = 1), policy TEXT NOT NULL) STRICT;
        CREATE TABLE events (id INTEGER PRIMARY KEY, at INTEGER NOT NULL, code TEXT NOT NULL) STRICT;
        CREATE INDEX by_time ON events (at, id);
        CREATE TABLE crashes (id INTEGER PRIMARY KEY, at INTEGER NOT NULL, report TEXT NOT NULL) STRICT;
        CREATE INDEX crash_time ON crashes (at, id);",
};

const TIMEOUT: Duration = Duration::from_millis(400);

#[derive(Debug, Default)]
pub(super) struct Snapshot {
    pub records: Vec<Record>,
    pub policy: Policy,
    pub skipped: usize,
    pub conflict: bool,
    pub unavailable: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Request {
    Read,
    Clear,
    Save { expected: Policy, next: Policy },
}

fn policy(db: &Connection) -> Result<Policy> {
    let value: Option<String> = db
        .query_row(
            "SELECT CASE WHEN length(CAST(policy AS BLOB)) <= 1024 THEN policy END FROM settings WHERE id=1",
            [],
            |row| row.get(0),
        )
        .optional()?;
    let parsed: Policy = value
        .as_deref()
        .map(serde_json::from_str)
        .transpose()?
        .unwrap_or_default();
    ensure!(parsed.valid(), "unknown recording policy");
    Ok(parsed)
}

fn read(db: &Connection, now: i64, policy: Policy) -> Result<Snapshot> {
    let mut snapshot = Snapshot {
        policy,
        ..Snapshot::default()
    };
    let mut statement = db.prepare(
        "SELECT at, CASE WHEN length(CAST(code AS BLOB)) <= ? THEN code END FROM events
         WHERE at >= ? ORDER BY at DESC, id DESC LIMIT ?",
    )?;
    let mut rows = statement.query(params![
        i64::try_from(RECORD_BYTES)?,
        policy.since(now),
        i64::try_from(policy.limit())?
    ])?;
    while let Some(row) = rows.next()? {
        let at = row.get(0)?;
        let code: Option<String> = row.get(1)?;
        if let Some(event) = code.as_deref().and_then(|text| serde_json::from_str(text).ok()) {
            snapshot.records.push(Record { at, event });
        } else {
            snapshot.skipped += 1;
        }
    }
    snapshot.records.reverse();
    Ok(snapshot)
}

/// Screenshot mode never creates the database or cleans up history.
pub(super) fn inspect(root: &Path, now: i64) -> Result<Snapshot> {
    if let Err(error) = root.join(DATABASE.name).symlink_metadata() {
        if error.kind() == std::io::ErrorKind::NotFound {
            return Ok(Snapshot::default());
        }
        return Err(error.into());
    }
    let mut db = DATABASE.connect(root, false, TIMEOUT)?;
    let tx = db.transaction()?;
    read(&tx, now, policy(&tx)?)
}

fn prune(db: &Connection, now: i64, policy: Policy) -> Result<()> {
    db.execute("DELETE FROM events WHERE at < ?1", [policy.since(now)])?;
    db.execute("DELETE FROM crashes WHERE at < ?1", [policy.crashes_since(now)])?;
    let count: i64 = db.query_row("SELECT count(*) FROM events", [], |r| r.get(0))?;
    let allowed = i64::try_from(policy.limit())?;
    if count > allowed {
        db.execute(
            "DELETE FROM events WHERE id IN (SELECT id FROM events ORDER BY at, id LIMIT ?)",
            [count - allowed],
        )?;
    }
    Ok(())
}

// All writers, including a second running player, consult the current policy inside the same
// transaction as the append. A stale settings screen must not undo a later opt-out.
pub(super) fn transact(root: &Path, now: i64, batch: &[Record], request: Option<Request>) -> Result<Option<Snapshot>> {
    let mut db = DATABASE.connect(root, true, TIMEOUT)?;
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let mut current = policy(&tx)?;
    if !batch.is_empty() {
        let mut insert = tx.prepare("INSERT INTO events(at, code) VALUES(?, ?)")?;
        for record in batch.iter().filter(|r| current.includes(r.event)) {
            insert.execute(params![record.at, serde_json::to_string(&record.event)?])?;
        }
    }
    let mut conflict = false;
    match request {
        Some(Request::Save { expected, next }) => {
            ensure!(next.valid(), "invalid recording policy");
            if current == expected {
                tx.execute(
                    "INSERT OR REPLACE INTO settings(id, policy) VALUES(1, ?)",
                    [serde_json::to_string(&next)?],
                )?;
                current = next;
            } else {
                conflict = true;
            }
        }
        Some(Request::Clear) => {
            tx.execute("DELETE FROM events", [])?;
        }
        _ => {}
    }
    prune(&tx, now, current)?;
    let mut output = request.map(|_| read(&tx, now, current)).transpose()?;
    if let Some(snapshot) = &mut output {
        snapshot.conflict = conflict;
    }
    tx.commit().context("could not commit local diagnostics")?;
    Ok(output)
}
