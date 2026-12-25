use std::fs;
use std::time::{Duration, Instant};

use input::Fields as Inputs;
use rusqlite::Connection;
use tempfile::tempdir;
use urg_client::diagnostics::Level;

use super::*;

#[test]
fn another_window_cannot_override_a_newer_opt_out() -> Result<()> {
    let dir = tempdir()?;
    let initial = Policy::default();
    let off = Policy { level: None, ..initial };
    let events = [Record {
        at: 1,
        event: Event::Started,
    }];
    store::transact(
        dir.path(),
        1,
        &events,
        Some(Request::Save {
            expected: initial,
            next: off,
        }),
    )?;
    let edit = Request::Save {
        expected: initial,
        next: Policy { days: 1, ..initial },
    };
    let result = store::transact(dir.path(), 2, &events, Some(edit))?.context("missing reply")?;
    assert!(result.conflict);
    assert_eq!(result.records, events);
    assert_eq!(result.policy, off);
    assert_eq!(store::inspect(dir.path(), 2)?.policy, off);
    Ok(())
}

fn record(at: i64, event: Event) -> Record {
    Record { at, event }
}

#[test]
fn retention_keeps_the_inclusive_edge_and_latest_records_in_insertion_order() -> Result<()> {
    let dir = tempdir()?;
    let p = Policy {
        days: 1,
        capacity: 1,
        ..Policy::default()
    };
    let now = 10_000_000_000;
    let edge = p.since(now);
    let items = [record(edge - 1, Event::Started), record(edge, Event::Loaded)];
    let change = Request::Save {
        expected: Policy::default(),
        next: p,
    };
    let kept = store::transact(dir.path(), now, &items, Some(change))?.context("settings")?;
    assert_eq!(kept.records, items[1..]);
    assert_eq!(kept.policy, p);
    let mut full = vec![record(now, Event::LibraryReady); p.limit()];
    full[0].event = Event::LoadFailed;
    full.push(record(now, Event::Converted));
    store::transact(dir.path(), now, &full, None)?;
    let read = store::inspect(dir.path(), now)?;
    assert_eq!(read.records, full[1..]);
    let db = Connection::open(dir.path().join("diagnostics.sqlite3"))?;
    let count: i64 = db.query_row("SELECT count(*) FROM events", [], |r| r.get(0))?;
    assert_eq!(count, i64::try_from(p.limit())?);
    Ok(())
}

#[test]
fn inspect_never_creates_or_prunes_and_clear_preserves_settings_and_other_data() -> Result<()> {
    let dir = tempdir()?;
    let root = dir.path().join("profile");
    assert!(store::inspect(&root, 100)?.records.is_empty());
    assert!(!root.exists());
    let p = Policy {
        level: Some(Level::Error),
        ..Policy::default()
    };
    store::transact(
        &root,
        1,
        &[],
        Some(Request::Save {
            expected: Policy::default(),
            next: p,
        }),
    )?;
    let records = [record(1, Event::Started), record(2, Event::BackupFailed)];
    store::transact(&root, 2, &records, None)?;
    assert!(store::inspect(&root, i64::MAX)?.records.is_empty());
    assert_eq!(store::inspect(&root, 2)?.records, records[1..]);
    let unrelated = root.join("settings.json");
    fs::write(&unrelated, b"test")?;
    let reply = store::transact(&root, 2, &records, Some(Request::Clear))?.context("clear")?;
    assert_eq!(reply.policy, p);
    assert!(reply.records.is_empty());
    assert!(store::inspect(&root, 2)?.records.is_empty());
    assert_eq!(fs::read(unrelated)?, b"test");
    Ok(())
}

#[test]
fn unknown_or_oversized_codes_are_skipped_and_invalid_policy_blocks_writes() -> Result<()> {
    let dir = tempdir()?;
    let events = [record(1, Event::Loaded)];
    store::transact(dir.path(), 1, &events, None)?;
    let db = Connection::open(dir.path().join("diagnostics.sqlite3"))?;
    for code in ["\"different\"".to_owned(), " ".repeat(256) + "\"started\""] {
        db.execute("INSERT INTO events(at, code) VALUES(2, ?)", [code])?;
    }
    let view = store::inspect(dir.path(), 2)?;
    assert_eq!((view.skipped, view.records.as_slice()), (2, &events[..]));
    db.execute("INSERT INTO settings VALUES(1,'{}')", [])?;
    assert!(store::transact(dir.path(), 3, &events, Some(Request::Clear)).is_err());
    assert_eq!(
        db.query_row("SELECT count(*) FROM events", [], |r| r.get::<_, i64>(0))?,
        3
    );
    Ok(())
}

#[test]
fn never_initialize_an_unrelated_database_or_directory() -> Result<()> {
    let dir = tempdir()?;
    let other = dir.path().join("diagnostics.sqlite3");
    let db = Connection::open(&other)?;
    db.execute("CREATE TABLE other (name TEXT)", [])?;
    assert!(store::transact(dir.path(), 1, &[], None).is_err());
    let names: String = db.query_row("SELECT group_concat(name) FROM sqlite_schema", [], |r| r.get(0))?;
    assert_eq!(names, "other");
    db.pragma_update(None, "application_id", 123)?;
    assert!(store::inspect(dir.path(), 1).is_err());
    let folder = tempdir()?;
    fs::create_dir(folder.path().join("diagnostics.sqlite3"))?;
    assert!(store::transact(folder.path(), 1, &[], None).is_err());
    Ok(())
}

fn wait(recorder: &mut Recorder) -> Result<Snapshot> {
    let start = Instant::now();
    loop {
        if let Some(view) = recorder.poll() {
            return Ok(view);
        }
        ensure!(start.elapsed() < Duration::from_secs(10), "writer timed out");
        std::thread::sleep(Duration::from_millis(1));
    }
}

#[test]
fn writer_barriers_preserve_event_order_and_shutdown_flushes_remaining_work() -> Result<()> {
    let dir = tempdir()?;
    let mut writer = Recorder::start(Some(dir.path().to_owned()))?;
    for _ in 0..80 {
        writer.record(Event::Loaded);
    }
    writer.request(Request::Read)?;
    assert!(writer.request(Request::Clear).is_err());
    writer.record(Event::Restored);
    let first = wait(&mut writer)?;
    assert_eq!(first.records.len(), 80);
    assert!(first.records.iter().all(|r| r.event == Event::Loaded));
    writer.record(Event::BackupReady);
    drop(writer);
    let records = store::inspect(dir.path(), now())?.records;
    assert_eq!(records.len(), 82);
    assert_eq!(records[80].event, Event::Restored);
    assert_eq!(records[81].event, Event::BackupReady);
    Ok(())
}

#[test]
fn temporary_logging_is_bounded_and_never_resumes_when_disk_policy_is_unknown() -> Result<()> {
    let mut memory = Recorder::start(None)?;
    for _ in 0..25 {
        for _ in 0..100 {
            memory.record(Event::Loaded);
        }
        memory.request(Request::Read)?;
        assert!(wait(&mut memory)?.records.len() <= 2048);
    }
    memory.request(Request::Clear)?;
    assert!(wait(&mut memory)?.records.is_empty());

    let dir = tempdir()?;
    let path = dir.path().join("diagnostics.sqlite3");
    fs::write(&path, b"do not modify")?;
    let mut broken = Recorder::start(Some(dir.path().to_owned()))?;
    broken.record(Event::LoadFailed);
    broken.request(Request::Read)?;
    let snapshot = wait(&mut broken)?;
    assert!(snapshot.unavailable);
    assert_eq!(snapshot.policy.level, None);
    assert!(snapshot.records.is_empty());
    assert_eq!(fs::read(path)?, b"do not modify");
    Ok(())
}

#[test]
fn text_edits_keep_unicode_boundaries_and_reject_whole_oversized_pastes() {
    let mut fields = Inputs::default();
    assert!(!fields.insert("ignored"));
    fields.begin(Field::Search);
    assert!(fields.insert("声\n🌙音"));
    fields.shift(false, false, false);
    fields.shift(false, false, true);
    assert_eq!(fields.display(Field::Search, 10), "声│音");
    assert!(!fields.insert(&"字".repeat(255)));
    assert_eq!(fields.value(Field::Search), "声音");
    fields.editor.selected = true;
    assert!(fields.insert("graphics"));
    fields.shift(false, true, false);
    fields.shift(true, false, true);
    assert_eq!(fields.value(Field::Search), "raphics");
    fields.begin(Field::Description);
    assert!(fields.insert("一\r\n二"));
    assert_eq!(fields.display(Field::Description, 12), "一↵二│");
    fields.editor.selected = true;
    fields.shift(true, false, true);
    assert_eq!(fields.value(Field::Description), "");
}

#[test]
fn utc_bounds_check_real_calendar_times_and_order() -> Result<()> {
    for invalid in [
        "2024-02-30",
        "2001-02-29",
        "1970-01-01 24:00",
        "2010-10-01T23:60",
        "2024/01/02",
        "2025-+1-02",
        "2024-11-01 01:01:60",
        "2026-日-12",
    ] {
        let mut fields = Inputs::default();
        fields.begin(Field::From);
        assert!(fields.insert(invalid));
        assert!(fields.filter().is_none(), "{invalid}");
    }
    let mut fields = Inputs::default();
    fields.begin(Field::From);
    assert!(fields.insert("1970-01-01"));
    fields.begin(Field::Until);
    assert!(fields.insert("1970-01-01T00:00:01Z"));
    let valid = fields.filter().context("range")?;
    assert_eq!((valid.from, valid.to), (Some(0), Some(1000)));
    fields.editor.selected = true;
    assert!(fields.insert("1970-01-01 00:00"));
    assert!(fields.filter().is_none());
    fields.editor.selected = true;
    assert!(fields.insert("1969-12-31"));
    assert!(fields.filter().is_none());
    Ok(())
}

#[test]
fn previews_require_applied_filters_and_export_exactly_the_reviewed_selection() -> Result<()> {
    let mut logs = Viewer::default();
    logs.enter()?;
    logs.accept(Snapshot {
        records: (0..502)
            .map(|i| record(i, if i == 1 { Event::Loaded } else { Event::Fallback }))
            .collect(),
        ..Snapshot::default()
    });
    let act = |logs: &mut Viewer, action| logs.change(action, false, "Vulkan · Private device");
    act(&mut logs, Command::Edit(Field::Search))?;
    assert!(logs.fields.insert("graphics"));
    assert!(logs.dirty());
    assert!(logs.export(Export::Filtered).is_err());
    assert!(act(&mut logs, Command::Show(Mode::Preview)).is_err());
    act(&mut logs, Command::Apply)?;
    assert_eq!(logs.selected.len(), 501);
    assert!(!logs.export(Export::Filtered)?.contains("Preview loaded."));
    assert!(logs.export(Export::All)?.contains("Preview loaded."));
    act(&mut logs, Command::Show(Mode::Draft))?;
    act(&mut logs, Command::Edit(Field::Description))?;
    assert!(logs.fields.insert("contact me at player@example.com\n测试"));
    act(&mut logs, Command::Show(Mode::Preview))?;
    let text = logs.export(Export::Report)?;
    assert_eq!(text, logs.preview);
    assert!(text.contains("Vulkan") && text.contains("测试"));
    assert!(!text.contains("Private device") && !text.contains("player@example.com"));
    assert_eq!(text.matches("compatibility renderer").count(), 500);
    act(&mut logs, Command::Show(Mode::Draft))?;
    assert!(logs.export(Export::Report).is_err());
    act(&mut logs, Command::Environment)?;
    act(&mut logs, Command::Log)?;
    act(&mut logs, Command::Show(Mode::Preview))?;
    assert!(!logs.preview.contains("[environment]") && !logs.preview.contains("[log]"));
    logs.reset();
    assert!(logs.fields.draft.description.is_empty() && logs.preview.is_empty());
    Ok(())
}

#[test]
fn report_wrapping_never_elides_content_and_local_exports_never_replace_files() -> Result<()> {
    use crate::ui::diagnostics::review_lines;
    let long = "WW 诊断  音符🛠".repeat(375);
    for width in [284.0, 480.0, 810.0] {
        let lines = review_lines(&long, width);
        assert!(lines.len() > 4);
        assert_eq!(lines.concat(), long);
        assert_eq!(review_lines("A\n\n  B\n", width), ["A", "", "  B"]);
    }
    let dir = tempdir()?;
    let path = dir.path().join(Export::Report.name());
    assert!(Export::Report.save(&path, "").is_err());
    Export::Report.save(&path, &long)?;
    assert!(Export::Report.save(&path, "replacement").is_err());
    assert_eq!(fs::read_to_string(path)?, long);
    assert_eq!(fs::read_dir(dir.path())?.count(), 1);
    Ok(())
}
