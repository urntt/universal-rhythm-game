//! The logging database is deliberately separate from both settings and library backup chains.

use std::path::Path;
use std::time::Duration;

use anyhow::{Context, Result, ensure};
use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};
use urg_client::diagnostics::{CRASH_BYTES, CRASH_PAGE, Crash, Policy, RECORD_BYTES, Record};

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
pub(super) struct History {
    pub rows: Vec<Crash>,
    pub offset: usize,
    pub count: usize,
    pub skipped: usize,
}

#[derive(Debug, Default)]
pub(super) struct Snapshot {
    pub history: History,
    pub history_only: bool,
    pub startup: bool,
    pub notice: bool,
    pub records: Vec<Record>,
    pub policy: Policy,
    pub skipped: usize,
    pub conflict: bool,
    pub unavailable: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Request {
    Startup,
    Read,
    History(usize),
    Clear,
    ClearHistory,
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

fn history(db: &Connection, now: i64, policy: Policy, offset: usize) -> Result<History> {
    let since = policy.crashes_since(now);
    let count: i64 = db.query_row("SELECT count(*) FROM crashes WHERE at >= ?", [since], |r| r.get(0))?;
    let count = usize::try_from(count)?;
    let offset = offset.min(count.saturating_sub(1) / CRASH_PAGE * CRASH_PAGE);
    let mut page = History {
        count,
        offset,
        ..History::default()
    };
    let mut statement = db.prepare(
        "SELECT at, CASE WHEN length(CAST(report AS BLOB)) <= ? THEN report END FROM crashes
         WHERE at >= ? ORDER BY at DESC, id DESC LIMIT ? OFFSET ?",
    )?;
    let mut rows = statement.query(params![
        i64::try_from(CRASH_BYTES)?,
        since,
        i64::try_from(CRASH_PAGE)?,
        i64::try_from(offset)?
    ])?;
    while let Some(row) = rows.next()? {
        let at: i64 = row.get(0)?;
        let text: Option<String> = row.get(1)?;
        if let Some(crash) = text.as_deref().and_then(Crash::decode)
            && !crash.web()
            && crash.at() == at
        {
            page.rows.push(crash);
        } else {
            page.skipped += 1;
        }
    }
    Ok(page)
}

fn read(db: &Connection, now: i64, policy: Policy) -> Result<Snapshot> {
    let mut snapshot = Snapshot {
        history: history(db, now, policy, 0)?,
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

// Keep the notification separate so opening the read-only viewer cannot acknowledge a crash.
// The original v1 database already reserves the crashes table. Create this optional marker only
// when a failure occurs, and never save the report or event data twice.
pub(super) fn save_crash(root: &Path, crash: &Crash) -> Result<()> {
    ensure!(!crash.web(), "expected desktop crash");
    let mut db = DATABASE.connect(root, true, TIMEOUT)?;
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let settings = policy(&tx)?;
    tx.execute(
        "INSERT INTO crashes(at, report) VALUES(?, ?)",
        params![crash.at(), crash.encode()?],
    )?;
    let key = tx.last_insert_rowid();
    tx.execute_batch(
        "CREATE TABLE IF NOT EXISTS notice (id INTEGER PRIMARY KEY CHECK(id=1), crash INTEGER NOT NULL) STRICT;",
    )?;
    tx.execute("INSERT OR REPLACE INTO notice(id, crash) VALUES(1, ?)", [key])?;
    prune(&tx, crash.at(), settings)?;
    tx.commit()?;
    Ok(())
}

fn take_notice(db: &Connection) -> Result<bool> {
    let exists: bool = db.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE type='table' AND name='notice')",
        [],
        |r| r.get(0),
    )?;
    if !exists {
        return Ok(false);
    }
    let present: bool = db.query_row(
        "SELECT EXISTS(SELECT 1 FROM notice JOIN crashes ON crashes.id=notice.crash)",
        [],
        |r| r.get(0),
    )?;
    db.execute("DELETE FROM notice", [])?;
    Ok(present)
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
        Some(Request::ClearHistory) => {
            tx.execute("DELETE FROM crashes", [])?;
            take_notice(&tx)?;
        }
        _ => {}
    }
    prune(&tx, now, current)?;
    let mut output = match request {
        Some(Request::Startup) => Some(Snapshot {
            startup: true,
            notice: take_notice(&tx)?,
            ..Snapshot::default()
        }),
        Some(Request::History(offset)) => Some(Snapshot {
            history: history(&tx, now, current, offset)?,
            history_only: true,
            ..Snapshot::default()
        }),
        Some(_) => Some(read(&tx, now, current)?),
        None => None,
    };
    if let Some(snapshot) = &mut output {
        snapshot.conflict = conflict;
    }
    tx.commit().context("could not commit local diagnostics")?;
    Ok(output)
}
