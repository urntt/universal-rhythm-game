use std::fs;
use std::time::{Duration, Instant};

use input::Fields as Inputs;
use rusqlite::Connection;
use tempfile::tempdir;
use urg_client::diagnostics::Level;

use super::*;
use crate::editor::{Change, Destination, Edit};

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
    store::save_crash(&root, &crash(2)?)?;
    let kept = store::transact(&root, 2, &[], Some(Request::ClearHistory))?.context("clear reports")?;
    assert!(kept.history.rows.is_empty());
    assert_eq!(kept.records, records[1..]);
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
    assert_eq!(fields.edit(Edit::Insert("ignored")), Change::Unchanged);
    fields.begin(Field::Search);
    assert_eq!(fields.edit(Edit::Insert("声\n🌙音")), Change::Modified);
    fields.edit(Edit::Move {
        to: Destination::Previous,
        extend: false,
    });
    fields.edit(Edit::Delete(Destination::Previous));
    assert_eq!(fields.display(Field::Search, 10).text, "声│音");
    assert_eq!(fields.edit(Edit::Insert(&"字".repeat(255))), Change::TooLong);
    assert_eq!(fields.value(Field::Search), "声音");
    fields.edit(Edit::SelectAll);
    assert_eq!(fields.edit(Edit::Insert("graphics")), Change::Modified);
    fields.edit(Edit::Move {
        to: Destination::Start,
        extend: false,
    });
    fields.edit(Edit::Delete(Destination::Next));
    assert_eq!(fields.value(Field::Search), "raphics");
    fields.begin(Field::Description);
    assert_eq!(fields.edit(Edit::Insert("一\r\n二")), Change::Modified);
    assert_eq!(fields.display(Field::Description, 12).text, "一⏎二│");
    fields.edit(Edit::SelectAll);
    fields.edit(Edit::Delete(Destination::Next));
    assert_eq!(fields.value(Field::Description), "");
}

#[test]
fn long_composition_keeps_the_caret_visible_without_changing_the_draft() {
    let mut fields = Inputs::default();
    let field = Field::Description;
    fields.begin(field);
    assert_eq!(fields.edit(Edit::Insert("开头的一段文字🌙")), Change::Modified);
    fields.edit(Edit::Move {
        to: Destination::Previous,
        extend: false,
    });
    let preedit = "尚未提交的输入候选音";
    fields
        .editor
        .composing
        .update(preedit, Some((preedit.len(), preedit.len())));
    for budget in [8, 14, 21] {
        let visible = fields.display(field, budget).text;
        assert!(visible.contains("音│"), "{visible}");
        assert!(visible.chars().count() <= budget, "{visible}");
    }
    assert_eq!(fields.value(field), "开头的一段文字🌙");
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
        assert_eq!(fields.edit(Edit::Insert(invalid)), Change::Modified);
        assert!(fields.filter().is_none(), "{invalid}");
    }
    let mut fields = Inputs::default();
    fields.begin(Field::From);
    assert_eq!(fields.edit(Edit::Insert("1970-01-01")), Change::Modified);
    fields.begin(Field::Until);
    assert_eq!(fields.edit(Edit::Insert("1970-01-01T00:00:01Z")), Change::Modified);
    let valid = fields.filter().context("range")?;
    assert_eq!((valid.from, valid.to), (Some(0), Some(1000)));
    fields.edit(Edit::SelectAll);
    assert_eq!(fields.edit(Edit::Insert("1970-01-01 00:00")), Change::Modified);
    assert!(fields.filter().is_none());
    fields.edit(Edit::SelectAll);
    assert_eq!(fields.edit(Edit::Insert("1969-12-31")), Change::Modified);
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
    assert_eq!(logs.fields.edit(Edit::Insert("graphics")), Change::Modified);
    assert!(logs.dirty());
    assert!(logs.export(Export::Filtered).is_err());
    assert!(act(&mut logs, Command::Show(Mode::Preview)).is_err());
    act(&mut logs, Command::Apply)?;
    assert_eq!(logs.selected.len(), 501);
    assert!(!logs.export(Export::Filtered)?.contains("Preview loaded."));
    assert!(logs.export(Export::All)?.contains("Preview loaded."));
    act(&mut logs, Command::Show(Mode::Draft))?;
    act(&mut logs, Command::Edit(Field::Description))?;
    assert_eq!(
        logs.fields.edit(Edit::Insert("contact me at player@example.com\n测试")),
        Change::Modified
    );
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

fn export_viewer() -> Result<Viewer> {
    let mut logs = Viewer::default();
    logs.enter()?;
    logs.accept(Snapshot {
        records: vec![record(0, Event::Loaded), record(1, Event::OutputLost)],
        ..Snapshot::default()
    });
    Ok(logs)
}

#[test]
fn a_pending_filter_hides_both_exports_until_applied() -> Result<()> {
    let mut logs = export_viewer()?;
    logs.change(Command::Edit(Field::Search), false, "Gl")?;
    assert_eq!(logs.fields.edit(Edit::Insert("audio")), Change::Modified);
    assert!(logs.export(Export::Filtered).is_err());
    assert!(logs.export(Export::All).is_err());
    logs.change(Command::Apply, false, "Gl")?;
    let filtered = logs.export(Export::Filtered)?;
    assert!(filtered.contains("Audio output unavailable.") && !filtered.contains("Preview loaded."));
    assert!(logs.export(Export::All)?.contains("Preview loaded."));
    Ok(())
}

#[test]
fn withdrawn_log_buttons_cannot_export_from_settings_or_a_report() -> Result<()> {
    let mut logs = export_viewer()?;
    for mode in [Mode::Settings, Mode::Runtime, Mode::Draft, Mode::Preview] {
        logs.change(Command::Show(mode), false, "Gl")?;
        for target in [Export::All, Export::Filtered] {
            assert!(logs.export(target).is_err(), "{target:?} in {mode:?}");
        }
    }
    logs.change(Command::Show(Mode::Events), false, "Gl")?;
    assert!(logs.export(Export::Filtered).is_ok());
    Ok(())
}

#[test]
fn refreshing_logs_retires_both_exports_before_the_reply_arrives() -> Result<()> {
    let mut logs = export_viewer()?;
    logs.start(&Profile::temporary())?;
    logs.change(Command::Refresh, false, "Gl")?;
    assert!(logs.busy());
    for target in [Export::All, Export::Filtered] {
        assert!(logs.export(target).is_err(), "{target:?}");
    }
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
    assert!(save_text(&path, "").is_err());
    save_text(&path, &long)?;
    assert!(save_text(&path, "replacement").is_err());
    assert_eq!(fs::read_to_string(path)?, long);
    assert_eq!(fs::read_dir(dir.path())?.count(), 1);
    Ok(())
}

fn crash(at: i64) -> Result<Crash> {
    let frame = urg_client::diagnostics::Frame::native("apps/client/src/desktop/window.rs", 16, 42);
    Crash::native(at, urg_client::diagnostics::Cause::Graphics, Renderer::Dx12, frame).context("native report")
}

#[test]
fn a_main_thread_panic_saves_only_program_frames_and_notifies_the_next_start_once() -> Result<()> {
    const CHILD: &str = "URG_FAULT_TEST_CHILD";
    const SECRET: &str = "deliberately-private-message";
    // The panic hook is process-global. Isolate it even under a multi-threaded cargo test run.
    if std::env::var_os(CHILD).is_some() {
        let profile = tempdir()?;
        let root = profile.path();
        fault::renderer("Vulkan · Sensitive device");
        fault::guard(Some(root), || {
            let handled = std::panic::catch_unwind(|| panic!("{SECRET}"));
            assert!(handled.is_err());
            Ok(())
        })?;
        assert!(!root.join("diagnostics.sqlite3").exists());
        let result = std::panic::catch_unwind(|| fault::guard(Some(root), || panic!("{SECRET}")));
        assert!(result.is_err());
        let seen = store::inspect(root, now())?;
        let entry = seen.history.rows.first().context("missing crash")?;
        let text = entry.report(true, true).to_text();
        assert!(text.contains("main player thread") && text.contains("Vulkan"));
        assert!(!text.contains(SECRET) && !text.contains("Sensitive device"));
        let db = fs::read(root.join("diagnostics.sqlite3"))?;
        assert!(!db.windows(SECRET.len()).any(|v| v == SECRET.as_bytes()));
        let check = || store::transact(root, now(), &[], Some(Request::Startup))?.context("startup");
        assert!(check()?.notice);
        assert!(!check()?.notice);
        assert_eq!(store::inspect(root, now())?.history.rows.len(), 1);
        return Ok(());
    }
    let name = "diagnostics::tests::a_main_thread_panic_saves_only_program_frames_and_notifies_the_next_start_once";
    let child = std::process::Command::new(std::env::current_exe()?)
        .args(["--exact", name, "--nocapture"])
        .env(CHILD, "1")
        .output()?;
    let stdout = String::from_utf8_lossy(&child.stdout);
    let stderr = String::from_utf8_lossy(&child.stderr);
    assert!(
        child.status.success() && stdout.contains("1 passed"),
        "{stdout} {stderr}"
    );
    assert!(stderr.contains("player stopped unexpectedly"));
    assert!(!stderr.contains(SECRET));
    Ok(())
}

#[test]
fn crash_age_pages_and_clear_are_independent_of_recording_and_log_retention() -> Result<()> {
    let dir = tempdir()?;
    let root = dir.path();
    let at = 10_000_000_000;
    let initial = Policy::default();
    let off = Policy {
        level: None,
        crash_days: 1,
        ..initial
    };
    let events = [record(at, Event::LoadFailed)];
    store::transact(
        root,
        at,
        &events,
        Some(Request::Save {
            expected: initial,
            next: off,
        }),
    )?;
    let boundary = off.crashes_since(at);
    store::save_crash(root, &crash(boundary - 1)?)?;
    store::save_crash(root, &crash(boundary)?)?;
    for i in 0..CRASH_PAGE {
        store::save_crash(root, &crash(at - i64::try_from(CRASH_PAGE - i)?)?)?;
    }
    let read = |request| store::transact(root, at, &events, Some(request))?.context("query");
    let snapshot = read(Request::Read)?;
    assert_eq!(snapshot.records, events);
    assert_eq!(snapshot.history.count, CRASH_PAGE + 1);
    assert_eq!(snapshot.history.rows.len(), CRASH_PAGE);
    assert_eq!(snapshot.history.rows[0].at(), at - 1);
    let older = read(Request::History(CRASH_PAGE))?;
    assert!(older.history_only && older.records.is_empty());
    assert_eq!(older.history.rows, vec![crash(boundary)?]);
    let cleared = read(Request::Clear)?;
    assert!(cleared.records.is_empty());
    assert_eq!(cleared.history.count, CRASH_PAGE + 1);
    let reports = read(Request::ClearHistory)?;
    assert!(reports.history.rows.is_empty());
    assert_eq!(reports.policy, off);
    assert!(!read(Request::Startup)?.notice);
    Ok(())
}

#[test]
fn reject_mismatched_crash_times_and_invalid_or_excessive_rows() -> Result<()> {
    let dir = tempdir()?;
    store::save_crash(dir.path(), &crash(1)?)?;
    let db = Connection::open(dir.path().join("diagnostics.sqlite3"))?;
    for row in [crash(2)?.encode()?, "{}".to_owned(), " ".repeat(10_000)] {
        db.execute("INSERT INTO crashes(at, report) VALUES (1, ?)", [row])?;
    }
    let seen = store::inspect(dir.path(), 2)?;
    assert_eq!(seen.history.rows, vec![crash(1)?]);
    assert_eq!(seen.history.skipped, 3);
    Ok(())
}

#[test]
fn clearing_local_history_requires_moving_off_the_original_button() -> Result<()> {
    use crate::model::Action;
    use crate::ui::Ui;
    use crate::{Language, Options};
    use clap::Parser;

    let dir = tempdir()?;
    store::save_crash(dir.path(), &crash(1)?)?;
    let mut model = Model::new(&Options::try_parse_from(["urg-player", "--language", "en"])?)?;
    model.apply(Action::Page(Page::Diagnostics), false, None)?;
    model.logs.accept(store::inspect(dir.path(), 2)?);
    let mut ui = Ui::default();
    let area = |view: &Ui, cmd| {
        view.hits
            .iter()
            .find(|h| h.action == Action::Log(cmd))
            .map(|h| h.area)
            .with_context(|| format!("visible button {cmd:?}"))
    };
    for (page, confirmation, erase) in [
        (Mode::Settings, Mode::Clear, Command::Clear),
        (Mode::History, Mode::ClearHistory, Command::ClearHistory),
    ] {
        for language in [Language::English, Language::Chinese] {
            model.settings.language = language;
            for size in [[320.0, 280.0], [540.0, 350.0], [1180.0, 960.0]] {
                model.logs.change(Command::Show(page), false, "OpenGL")?;
                model.logs.scroll = f32::MAX;
                ui.render(&mut model, size)?;
                let request = Command::Show(confirmation);
                let original = area(&ui, request)?;
                model.logs.change(request, false, "OpenGL")?;
                ui.render(&mut model, size)?;
                let confirm = area(&ui, erase)?;
                let overlap = original.intersection(confirm);
                assert!(
                    overlap.w == 0.0 || overlap.h == 0.0,
                    "{page:?} {size:?} {original:?} {confirm:?}"
                );
                let cancel = area(&ui, Command::Show(page))?;
                assert!(cancel.right() < confirm.x);
                assert!(original.right() < confirm.x);
                assert_eq!(cancel.y, confirm.y);
            }
        }
    }
    Ok(())
}

#[test]
fn crash_diagnostics_bind_the_original_report_and_restore_the_other_draft() -> Result<()> {
    let dir = tempdir()?;
    store::save_crash(dir.path(), &crash(2)?)?;
    let log = [record(1, Event::Loaded), record(3, Event::Converted)];
    store::transact(dir.path(), 3, &log, None)?;
    let mut viewer = Viewer::default();
    viewer.enter()?;
    viewer.accept(store::inspect(dir.path(), 3)?);
    viewer.fields.draft.description = "preserve unrelated draft".into();
    let action = |v: &mut Viewer, cmd| v.change(cmd, false, "Vulkan");
    assert!(action(&mut viewer, Command::ClearHistory).is_err());
    action(&mut viewer, Command::Show(Mode::History))?;
    action(&mut viewer, Command::Inspect(0))?;
    let original = viewer.export(Export::Crash)?;
    assert!(original.contains("window.rs") && original.contains("Dx12"));
    assert!(viewer.fields.draft.description.is_empty());
    action(&mut viewer, Command::Environment)?;
    action(&mut viewer, Command::Stack)?;
    let reduced = viewer.export(Export::Crash)?;
    assert!(!reduced.contains("[environment]") && !reduced.contains("[stack]"));
    action(&mut viewer, Command::Show(Mode::Draft))?;
    assert_eq!(viewer.attachable(), 1);
    assert!(!viewer.fields.draft.log);
    action(&mut viewer, Command::Log)?;
    action(&mut viewer, Command::Show(Mode::Preview))?;
    let text = viewer.export(Export::Report)?;
    assert!(text.contains("Preview loaded."));
    assert!(!text.contains("preserve unrelated") && !text.contains("Conversion completed."));
    action(&mut viewer, Command::Show(Mode::History))?;
    assert_eq!(viewer.fields.draft.description, "preserve unrelated draft");
    action(&mut viewer, Command::Inspect(0))?;
    assert_eq!(viewer.export(Export::Crash)?, original);
    Ok(())
}

#[test]
fn runtime_export_is_independent_and_never_contains_hardware_details() -> Result<()> {
    let mut viewer = Viewer::default();
    viewer.fields.draft.steps = "private draft".into();
    viewer.change(Command::Show(Mode::Runtime), false, "Metal · private model")?;
    let text = viewer.export(Export::Runtime)?;
    assert!(text.contains("renderer: Metal"));
    assert!(!text.contains("private") && !text.contains("[log]"));
    viewer.change(Command::Show(Mode::Events), false, "")?;
    assert!(viewer.export(Export::Runtime).is_err());
    Ok(())
}

#[test]
fn history_navigation_and_unuploaded_state_remain_reachable_in_a_small_window() -> Result<()> {
    use crate::ui::{Ui, diagnostics::back};
    use clap::Parser;

    let dir = tempdir()?;
    store::save_crash(dir.path(), &crash(123)?)?;
    let mut model = Model::new(&crate::Options::try_parse_from(["urg-player", "--language", "en"])?)?;
    let mut ui = Ui::default();
    model.apply(crate::model::Action::Page(Page::Diagnostics), false, None)?;
    model.logs.accept(store::inspect(dir.path(), 124)?);
    let small = [320.0, 280.0];
    let mut choose = |model: &mut Model, command| -> Result<()> {
        let action = crate::model::Action::Log(command);
        ui.focus = Some(action);
        ui.render(model, small)?;
        assert!(ui.hits.iter().any(|h| h.action == action), "{command:?}");
        ui.focus = None;
        model.apply(action, false, None)
    };
    choose(&mut model, Command::Show(Mode::History))?;
    choose(&mut model, Command::Inspect(0))?;
    choose(&mut model, Command::Show(Mode::Draft))?;
    choose(&mut model, Command::Show(Mode::Preview))?;
    for expected in [Mode::Draft, Mode::Crash, Mode::History, Mode::Events] {
        model.apply(back(&model.logs), false, None)?;
        assert_eq!(model.logs.mode, expected);
        ui.render(&mut model, small)?;
        if expected == Mode::Crash {
            assert!(ui.scene.words.iter().any(|w| w.value.contains("Not uploaded")));
        }
    }
    Ok(())
}
