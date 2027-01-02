//! Cross the application boundary with real SQLite, profile files, ZIP archives and the worker.

use std::path::Path;
use std::time::{Duration, Instant};

use clap::Parser;
use tempfile::tempdir;

use super::*;
use crate::Options;
use crate::model::{Action, Model, Page, Setting};
use crate::ui::Ui;

fn load(path: &Path) -> Result<Model> {
    let mut options = Options::try_parse_from(["urg-player", "--language", "en", "--backups"])?;
    options.data_dir = Some(path.to_owned());
    let model = Model::load(&options)?;
    assert_eq!(model.page, Page::Backups);
    Ok(model)
}

pub(crate) fn drain(model: &mut Model) {
    let deadline = Instant::now() + Duration::from_secs(15);
    while model.library.busy() || model.backups.task().is_some() {
        model.poll();
        assert!(Instant::now() < deadline);
        std::thread::yield_now();
    }
}

fn run(model: &mut Model, task: Task, files: &[&Path]) -> Result<()> {
    model.start_backup(task, files.iter().map(|path| path.to_path_buf()).collect())?;
    if task != Task::Inspect {
        assert!(model.backups.writing());
    }
    drain(model);
    ensure!(model.backups.error.is_none(), "{:?}", model.backups.error);
    ensure!(model.backups.success.is_some());
    Ok(())
}

fn command(model: &mut Model, command: Command) -> Result<()> {
    model.apply(Action::Backup(command), false, None)
}

fn restore(model: &mut Model) -> Result<()> {
    command(model, Command::Arm)?;
    command(model, Command::Apply)?;
    drain(model);
    ensure!(model.backups.error.is_none(), "{:?}", model.backups.error);
    assert_eq!(model.backups.depth(), 0);
    Ok(())
}

fn full(root: &Path) -> Result<(Model, PathBuf)> {
    let path = root.join("maidata.txt");
    std::fs::write(&path, b"&title=Orbit\n&artist=Local\n&inote_5=(120){4}1,2,E\n")?;
    let mut model = load(&root.join("from"))?;
    model.open_and_wait(&[path])?;
    model.apply(Action::Mark, false, None)?;
    model.apply(Action::Favorite, false, None)?;
    drain(&mut model);
    assert!(model.library.favorite());
    model.apply(Action::Page(Page::Backups), false, None)?;
    model.apply(Action::Adjust(Setting::Theme), false, None)?;
    assert!(model.settings.light);
    let zip = root.join("full.zip");
    run(&mut model, Task::Export, &[&zip])?;
    Ok((model, zip))
}

#[test]
fn incremental_round_trip_reuses_the_full_original_and_requires_settings_opt_in() -> Result<()> {
    let temp = tempdir()?;
    let root = temp.path();
    let (mut source, zip) = full(root)?;
    let delta = root.join("delta.zip");
    source.apply(Action::Seek, false, Some(0.75))?;
    source.apply(Action::Mark, false, None)?;
    run(&mut source, Task::Inspect, &[&zip])?;
    assert_eq!(source.backups.summary.matched, 1);
    assert_eq!(source.backups.summary.bookmarks, 0);
    run(&mut source, Task::Increment, &[&delta])?;
    let mut dest = load(&root.join("to"))?;
    run(&mut dest, Task::Inspect, &[&delta, &zip])?;
    assert_eq!(dest.backups.depth(), 2);
    assert!(!dest.backups.selected.settings);
    assert_eq!(dest.backups.summary.bookmarks, 2);
    assert_eq!(dest.backups.summary.added, 1);
    assert_eq!(dest.backups.summary.originals, 1);
    assert!(command(&mut dest, Command::Apply).is_err());
    command(&mut dest, Command::Arm)?;
    command(&mut dest, Command::Cancel)?;
    assert!(!dest.backups.confirming);
    assert!(command(&mut dest, Command::Apply).is_err());
    restore(&mut dest)?;
    assert!(!dest.settings.light);
    let store = dest.library.backend().context("store")?;
    let entries = store.load()?;
    assert_eq!(entries, source.library.backend().context("store")?.load()?);
    assert_eq!(store.reopen(&entries[0])?.package()?, entries[0].package);
    run(&mut dest, Task::Inspect, &[&zip, &delta])?;
    assert_eq!(dest.backups.summary.matched, 1);
    assert_eq!(dest.backups.summary.bookmarks, 0);
    command(&mut dest, Command::Settings)?;
    restore(&mut dest)?;
    assert!(dest.settings.light);
    assert!(load(&root.join("to"))?.settings.light);
    assert_eq!(store.load()?, entries);
    Ok(())
}

#[test]
fn preview_counts_packages_that_need_originals_separately_from_the_files() -> Result<()> {
    let root = tempdir()?;
    let (mut source, zip) = full(root.path())?;
    source.apply(Action::Adjust(Setting::ChartOffset), false, Some(0.6))?;
    let delta = root.path().join("offset.zip");
    run(&mut source, Task::Inspect, &[&zip])?;
    let mut ui = Ui::default();
    let mut labels = |model: &mut Model| -> Result<Vec<String>> {
        ui.render(model, [1280.0, 800.0])?;
        Ok(ui.scene.words.iter().map(|word| word.value.clone()).collect())
    };
    let current = labels(&mut source)?;
    assert!(current.iter().any(|s| s == "0 new packages · 1 match"), "{current:?}");
    run(&mut source, Task::Increment, &[&delta])?;
    let mut dest = load(&root.path().join("to"))?;
    run(&mut dest, Task::Inspect, &[&delta, &zip])?;
    let both = labels(&mut dest)?;
    for line in [
        "1 new package · 0 matches",
        "+1 bookmark · 0 packages missing originals",
        "+1 chart offset",
    ] {
        assert!(both.iter().any(|s| s == line), "{both:?}");
    }
    assert!(both.iter().any(|s| s.starts_with("1 file · ")));
    command(&mut dest, Command::Originals)?;
    let index = labels(&mut dest)?;
    assert!(index.iter().any(|s| s == "+1 bookmark · 1 package missing originals"));
    dest.settings.language = crate::Language::Chinese;
    assert!(labels(&mut dest)?.iter().any(|s| s == "+1 个书签 · 1 个谱包待补原件"));
    dest.settings.language = crate::Language::English;
    restore(&mut dest)?;
    assert_eq!(
        dest.backups.success.as_deref(),
        Some("Restore complete · 1 package missing originals")
    );
    Ok(())
}

#[test]
fn restoring_library_and_originals_in_either_order_reconnects_verified_files() -> Result<()> {
    let root = tempdir()?;
    let (_, zip) = full(root.path())?;
    for library_first in [true, false] {
        let path = root.path().join(if library_first { "index" } else { "charts" });
        let mut dest = load(&path)?;
        let store = dest.library.backend().context("store")?;
        for (i, index) in [library_first, !library_first].into_iter().enumerate() {
            run(&mut dest, Task::Inspect, &[&zip])?;
            command(&mut dest, if index { Command::Originals } else { Command::Library })?;
            assert_eq!(dest.backups.summary.missing, usize::from(index && i == 0));
            restore(&mut dest)?;
            if i == 0 {
                assert_eq!(store.load()?.len(), usize::from(index));
                assert_eq!(path.join("originals").exists(), !index);
            }
        }
        let entries = store.load()?;
        assert_eq!(entries.len(), 1);
        assert!(entries[0].managed);
        assert!(store.reopen(&entries[0]).is_ok());
    }
    Ok(())
}

#[test]
fn restoring_a_loose_chart_reconnects_its_verified_local_media() -> Result<()> {
    let root = tempdir()?;
    let (source, zip) = full(root.path())?;
    let from = source.library.backend().context("source")?;
    let mut entry = from.load()?.remove(0);
    let mut input = from.reopen(&entry)?;
    input
        .attachments
        .push(("track.mp3".into(), Arc::from(b"retained music".as_slice())));
    entry.package = input.package()?;
    entry.card.id = entry.package.key()?;
    let path = root.path().join("with-media");
    let mut dest = load(&path)?;
    let store = dest.library.backend().context("destination")?;
    let saved = store.collect(&entry, &input)?;
    let chart = path.join("originals").join(&saved.package.files[0].hash);
    let music = path.join("originals").join(&saved.package.files[1].hash);
    let combined = root.path().join("combined.zip");
    run(&mut dest, Task::Export, &[&combined])?;
    std::fs::remove_file(&chart)?;
    run(&mut dest, Task::Inspect, &[&combined])?;
    command(&mut dest, Command::Originals)?;
    assert_eq!(dest.backups.summary.missing, 1);
    restore(&mut dest)?;
    assert!(!store.load()?[0].managed);

    // The other ZIP contains the chart alone. Do not import its extra library entry.
    run(&mut dest, Task::Inspect, &[&zip])?;
    command(&mut dest, Command::Library)?;
    assert_eq!(dest.backups.summary.originals, 1);
    command(&mut dest, Command::Arm)?;
    let media = std::fs::read(&music)?;
    std::fs::write(&music, vec![0u8; media.len()])?;
    command(&mut dest, Command::Apply)?;
    drain(&mut dest);
    assert!(dest.backups.error.is_some());
    assert!(!chart.exists() && !store.load()?[0].managed);
    std::fs::write(&music, media)?;

    run(&mut dest, Task::Inspect, &[&zip])?;
    command(&mut dest, Command::Library)?;
    restore(&mut dest)?;
    let entries = store.load()?;
    assert_eq!(entries.len(), 1);
    assert!(chart.is_file() && music.is_file());
    assert!(entries[0].managed, "all files of the package are now available");
    assert_eq!(store.reopen(&entries[0])?.package()?, saved.package);
    Ok(())
}

#[test]
fn an_existing_index_cannot_prove_that_originals_are_still_present() -> Result<()> {
    let root = tempdir()?;
    let (mut model, zip) = full(root.path())?;
    let store = model.library.backend().context("store")?;
    let entries = store.load()?;
    let file = &entries[0].package.files[0];
    let path = root.path().join("from/originals").join(&file.hash);
    std::fs::remove_file(&path)?;
    run(&mut model, Task::Inspect, &[&zip])?;
    assert_eq!(model.backups.summary.missing, 0);
    command(&mut model, Command::Originals)?;
    assert_eq!(model.backups.summary.missing, 1);
    assert_eq!(store.load()?, entries);
    restore(&mut model)?;
    assert!(!path.exists());
    let mut expected = entries.clone();
    expected[0].managed = false;
    assert_eq!(store.load()?, expected);
    run(&mut model, Task::Inspect, &[&zip])?;
    command(&mut model, Command::Library)?;
    restore(&mut model)?;
    assert_eq!(store.load()?, entries);
    assert_eq!(store.reopen(&entries[0])?.package()?, entries[0].package);
    Ok(())
}

#[test]
fn only_a_confirmed_restore_can_replace_and_preserve_a_damaged_original() -> Result<()> {
    for truncated in [false, true] {
        let root = tempdir()?;
        let (mut model, zip) = full(root.path())?;
        let store = model.library.backend().context("store")?;
        let entries = store.load()?;
        let file = &entries[0].package.files[0];
        let dir = root.path().join("from/originals");
        let path = dir.join(&file.hash);
        let saved = std::fs::read(&path)?;
        let mut damaged = saved.clone();
        damaged[0] ^= 1;
        if truncated {
            damaged.truncate(3);
        }
        std::fs::write(&path, &damaged)?;
        assert!(store.reopen(&entries[0]).is_err());
        run(&mut model, Task::Inspect, &[&zip])?;
        assert_eq!(model.backups.summary.missing, 0);
        assert_eq!(model.backups.summary.repairs, 1);
        let mut ui = Ui::default();
        ui.render(&mut model, [1280.0, 800.0])?;
        assert!(
            ui.scene
                .words
                .iter()
                .any(|s| s.value == "1 damaged file · Repair and keep old copies")
        );
        command(&mut model, Command::Arm)?;
        ui.render(&mut model, [1280.0, 800.0])?;
        assert!(
            ui.scene
                .words
                .iter()
                .any(|s| s.value == "Merge and repair? Damaged copies will be kept.")
        );
        model.settings.language = crate::Language::Chinese;
        ui.render(&mut model, [320.0, 280.0])?;
        assert!(ui.scene.words.iter().any(|s| s.value == "合并数据并修复原件？"));
        assert!(ui.scene.words.iter().any(|s| s.value == "将保留损坏副本。"));
        model.settings.language = crate::Language::English;
        command(&mut model, Command::Cancel)?;
        assert_eq!(std::fs::read(&path)?, damaged);
        assert_eq!(dir.read_dir()?.count(), 1);
        command(&mut model, Command::Originals)?;
        assert_eq!(model.backups.summary.missing, 1);
        assert_eq!(model.backups.summary.repairs, 0);
        restore(&mut model)?;
        assert!(!store.load()?[0].managed);
        assert_eq!(std::fs::read(&path)?, damaged);
        assert_eq!(dir.read_dir()?.count(), 1);

        run(&mut model, Task::Inspect, &[&zip])?;
        command(&mut model, Command::Library)?;
        restore(&mut model)?;
        assert_eq!(
            model.backups.success.as_deref(),
            Some("Restore complete · 1 damaged copy kept")
        );
        assert_eq!(store.load()?, entries);
        assert_eq!(store.reopen(&entries[0])?.package()?, entries[0].package);
        assert_eq!(std::fs::read(&path)?, saved);
        assert_eq!(dir.read_dir()?.count(), 2);
        let kept = dir
            .read_dir()?
            .collect::<std::io::Result<Vec<_>>>()?
            .into_iter()
            .find(|item| item.file_name().to_string_lossy().starts_with("damaged-"))
            .context("missing damaged copy")?;
        assert_eq!(std::fs::read(kept.path().join(&file.hash))?, damaged);
    }
    Ok(())
}

#[test]
fn originals_only_backup_checks_damage_again_before_publishing() -> Result<()> {
    let root = tempdir()?;
    let (mut model, _) = full(root.path())?;
    command(&mut model, Command::Library)?;
    command(&mut model, Command::Settings)?;
    let zip = root.path().join("originals.zip");
    run(&mut model, Task::Export, &[&zip])?;
    let store = model.library.backend().context("store")?;
    let entries = store.load()?;
    let dir = root.path().join("from/originals");
    let path = dir.join(&entries[0].package.files[0].hash);
    let saved = std::fs::read(&path)?;
    for changed in [b"new".as_slice(), saved.as_slice()] {
        std::fs::write(&path, b"old")?;
        run(&mut model, Task::Inspect, &[&zip])?;
        assert!(!model.backups.available().library);
        assert_eq!(model.backups.summary.repairs, 1);
        command(&mut model, Command::Arm)?;
        std::fs::write(&path, changed)?;
        command(&mut model, Command::Apply)?;
        drain(&mut model);
        assert!(model.backups.error.is_some());
        assert_eq!(std::fs::read(&path)?, changed);
        assert_eq!(dir.read_dir()?.count(), 1);
        assert_eq!(store.load()?, entries);
    }
    std::fs::write(&path, b"old")?;
    run(&mut model, Task::Inspect, &[&zip])?;
    restore(&mut model)?;
    assert_eq!(std::fs::read(&path)?, saved);
    assert_eq!(dir.read_dir()?.count(), 2);
    Ok(())
}

#[test]
fn an_unreadable_or_non_regular_original_does_not_authorize_replacement() -> Result<()> {
    let root = tempdir()?;
    let (mut model, zip) = full(root.path())?;
    let store = model.library.backend().context("store")?;
    let entries = store.load()?;
    let dir = root.path().join("from/originals");
    let path = dir.join(&entries[0].package.files[0].hash);
    std::fs::remove_file(&path)?;
    let mut reject = || -> Result<()> {
        model.start_backup(Task::Inspect, vec![zip.clone()])?;
        drain(&mut model);
        assert_eq!(
            model.backups.error.as_deref(),
            Some("Check local originals and read permissions.")
        );
        assert_eq!(model.backups.depth(), 0);
        assert_eq!(store.load()?, entries);
        assert_eq!(dir.read_dir()?.count(), 1);
        Ok(())
    };
    #[cfg(unix)]
    {
        let source = root.path().join("maidata.txt");
        std::os::unix::fs::symlink(&source, &path)?;
        reject()?;
        assert_eq!(std::fs::read_link(&path)?, source);
        std::fs::remove_file(&path)?;
        std::fs::File::create(&path)?.set_len(urg_client::choices::CHOICES.max_open_bytes() + 1)?;
        reject()?;
        std::fs::remove_file(&path)?;
    }
    std::fs::create_dir(&path)?;
    reject()?;
    assert!(path.is_dir());
    Ok(())
}

#[test]
fn a_returned_original_invalidates_a_preview_that_would_require_reselection() -> Result<()> {
    let root = tempdir()?;
    let (mut model, zip) = full(root.path())?;
    let store = model.library.backend().context("store")?;
    let entries = store.load()?;
    let file = &entries[0].package.files[0];
    let path = root.path().join("from/originals").join(&file.hash);
    let saved = std::fs::read(&path)?;
    std::fs::remove_file(&path)?;
    run(&mut model, Task::Inspect, &[&zip])?;
    command(&mut model, Command::Originals)?;
    assert_eq!(model.backups.summary.missing, 1);
    command(&mut model, Command::Arm)?;
    std::fs::write(&path, saved)?;
    command(&mut model, Command::Apply)?;
    drain(&mut model);
    assert!(model.backups.error.is_some());
    assert_eq!(store.load()?, entries);
    assert!(store.reopen(&entries[0]).is_ok());
    Ok(())
}

#[test]
fn a_failed_save_keeps_the_previous_archive_and_inspected_chain() -> Result<()> {
    let root = tempdir()?;
    let (mut model, zip) = full(root.path())?;
    let original = std::fs::read(&zip)?;
    run(&mut model, Task::Inspect, &[&zip])?;
    model.start_backup(Task::Increment, vec![zip.clone()])?;
    drain(&mut model);
    assert!(model.backups.error.is_some());
    assert_eq!(model.backups.depth(), 1);
    assert_eq!(std::fs::read(&zip)?, original);
    let delta = root.path().join("delta.zip");
    run(&mut model, Task::Increment, &[&delta])?;
    assert_eq!(model.backups.depth(), 0);
    model.start_backup(Task::Inspect, vec![delta])?;
    drain(&mut model);
    assert!(model.backups.error.is_some());
    assert_eq!(model.backups.depth(), 0);
    Ok(())
}

#[test]
fn tampered_archive_or_concurrent_catalog_write_does_not_publish_staged_content() -> Result<()> {
    let root = tempdir()?;
    let (_, zip) = full(root.path())?;
    for tamper in [false, true] {
        let path = root.path().join(if tamper { "file" } else { "db" });
        let mut model = load(&path)?;
        let store = model.library.backend().context("store")?;
        run(&mut model, Task::Inspect, &[&zip])?;
        if tamper {
            let mut bytes = std::fs::read(&zip)?;
            let pos = bytes
                .windows(6)
                .position(|w| w == b"&title")
                .context("stored original")?;
            bytes[pos] = b'x';
            std::fs::write(&zip, bytes)?;
        } else {
            load(&path)?.open_and_wait(&[root.path().join("maidata.txt")])?;
        }
        let before = store.load()?;
        command(&mut model, Command::Arm)?;
        command(&mut model, Command::Apply)?;
        drain(&mut model);
        assert!(model.backups.error.is_some());
        assert_eq!(store.load()?, before);
        let dir = path.join("originals");
        assert!(!dir.exists() || dir.read_dir()?.count() == 0);
    }
    Ok(())
}

#[test]
fn backup_file_choosers_and_category_edits_follow_the_active_task() -> Result<()> {
    use Command::*;
    let root = tempdir()?;
    let (_, zip) = full(root.path())?;
    let mut model = load(&root.path().join("to"))?;
    assert!(model.can_backup(Inspect) && model.can_backup(Export));
    assert!(!model.can_backup(Increment));
    model.start_backup(Task::Inspect, vec![zip])?;
    for command in [
        Settings, Originals, Library, Inspect, Export, Close, Increment, Arm, Apply, Cancel,
    ] {
        assert!(!model.can_backup(command), "{command:?}");
    }
    drain(&mut model);
    assert!(!model.can_backup(Inspect) && !model.can_backup(Export));
    assert!(model.can_backup(Increment) && model.can_backup(Arm));
    assert!(!model.can_backup(Apply) && !model.can_backup(Cancel));
    command(&mut model, Arm)?;
    assert!(model.can_backup(Apply) && model.can_backup(Cancel));
    assert!(!model.can_backup(Increment) && !model.can_backup(Arm));
    command(&mut model, Settings)?;
    assert!(model.can_backup(Arm));
    assert!(!model.can_backup(Apply));
    Ok(())
}

#[test]
fn settings_only_backup_needs_an_explicit_choice_and_rejects_a_stale_profile() -> Result<()> {
    let root = tempdir()?;
    let mut source = load(&root.path().join("from"))?;
    source.apply(Action::Adjust(Setting::Theme), false, None)?;
    command(&mut source, Command::Library)?;
    command(&mut source, Command::Originals)?;
    let zip = root.path().join("settings.zip");
    run(&mut source, Task::Export, &[&zip])?;
    let to = root.path().join("to");
    let mut target = load(&to)?;
    run(&mut target, Task::Inspect, &[&zip])?;
    assert!(!target.backups.selected.any());
    assert!(target.can_backup(Command::Settings));
    assert!(!target.can_backup(Command::Library));
    assert!(!target.can_backup(Command::Originals));
    assert!(!target.can_backup(Command::Arm));
    assert!(command(&mut target, Command::Arm).is_err());
    assert!(command(&mut target, Command::Library).is_err());
    command(&mut target, Command::Settings)?;
    command(&mut target, Command::Arm)?;
    let mut other = load(&to)?;
    other.apply(Action::Adjust(Setting::Monitor), false, None)?;
    assert_eq!(other.profile.flush(), Ok(()));
    assert!(command(&mut target, Command::Apply).is_err());
    assert!(!load(&to)?.settings.light);
    assert_eq!(load(&to)?.settings.monitor, other.settings.monitor);
    let mut current = load(&to)?;
    run(&mut current, Task::Inspect, &[&zip])?;
    command(&mut current, Command::Settings)?;
    restore(&mut current)?;
    assert!(current.settings.light);
    assert!(!to.join("library.sqlite3").exists());
    Ok(())
}

pub(crate) fn backup_review(root: &Path) -> Result<Model> {
    let (_, zip) = full(root)?;
    let mut model = load(&root.join("to"))?;
    run(&mut model, Task::Inspect, &[&zip])?;
    Ok(model)
}

#[test]
fn small_window_tab_and_double_click_cannot_skip_restore_confirmation() -> Result<()> {
    let root = tempdir()?;
    let mut model = backup_review(root.path())?;
    let mut ui = Ui::default();
    for size in [[320.0, 280.0], [390.0, 844.0], [1280.0, 800.0]] {
        ui.render(&mut model, size)?;
        let mut visited = Vec::new();
        for _ in 0..25 {
            ui.tab(false);
            ui.render(&mut model, size)?;
            let action = ui.focus.context("missing focus")?;
            if visited.contains(&action) {
                break;
            }
            visited.push(action);
            assert!(ui.hits.iter().any(|hit| hit.action == action));
        }
        for action in [
            Command::Library,
            Command::Originals,
            Command::Settings,
            Command::Increment,
            Command::Arm,
        ] {
            assert!(visited.contains(&Action::Backup(action)), "{action:?}");
        }
        let trigger = ui
            .hits
            .iter()
            .find(|h| h.action == Action::Backup(Command::Arm))
            .context("restore")?
            .area;
        ui.focus = None;
        command(&mut model, Command::Arm)?;
        ui.render(&mut model, size)?;
        let next = ui.hit([trigger.cx(), trigger.cy()]).map(|hit| hit.action);
        assert_ne!(next, Some(Action::Backup(Command::Apply)));
        command(&mut model, Command::Cancel)?;
        ui.render(&mut model, size)?;
        assert!(!model.backups.confirming);
    }
    Ok(())
}

#[test]
fn library_only_increment_rejects_a_broken_original_that_would_be_carried_forward() -> Result<()> {
    let root = tempdir()?;
    let (mut model, zip) = full(root.path())?;
    run(&mut model, Task::Inspect, &[&zip])?;
    command(&mut model, Command::Originals)?;
    let mut bytes = std::fs::read(&zip)?;
    let pos = bytes
        .windows(6)
        .position(|w| w == b"&title")
        .context("stored original")?;
    bytes[pos] = b'x';
    std::fs::write(&zip, bytes)?;
    let delta = root.path().join("unsafe.zip");
    model.start_backup(Task::Increment, vec![delta.clone()])?;
    drain(&mut model);
    assert!(model.backups.error.is_some());
    assert!(!delta.exists());
    Ok(())
}

#[test]
fn settings_conflict_after_index_commit_reports_both_outcomes() -> Result<()> {
    let root = tempdir()?;
    let (_, zip) = full(root.path())?;
    let to = root.path().join("to");
    let mut target = load(&to)?;
    run(&mut target, Task::Inspect, &[&zip])?;
    command(&mut target, Command::Settings)?;
    command(&mut target, Command::Arm)?;
    command(&mut target, Command::Apply)?;
    let mut other = load(&to)?;
    other.apply(Action::Adjust(Setting::Monitor), false, None)?;
    assert_eq!(other.profile.flush(), Ok(()));
    drain(&mut target);
    let message = target.backups.error.context("conflict")?;
    assert!(message.contains("Library merged") && message.contains("Settings changed"));
    let current = load(&to)?;
    assert_eq!(current.settings.monitor, other.settings.monitor);
    assert!(!current.settings.light);
    assert_eq!(current.library.backend().context("store")?.load()?.len(), 1);
    Ok(())
}

#[test]
fn restoring_preferences_keeps_decoder_and_renderer_overrides_for_this_run() -> Result<()> {
    use crate::gpu::Backend;

    let root = tempdir()?;
    let (_, zip) = full(root.path())?;
    let target = root.path().join("to");
    let mut options = Options::try_parse_from([
        "urg-player",
        "--backups",
        "--no-video",
        "--renderer",
        "metal",
        "--compatibility",
    ])?;
    options.data_dir = Some(target.clone());
    let mut model = Model::load(&options)?;
    run(&mut model, Task::Inspect, &[&zip])?;
    command(&mut model, Command::Settings)?;
    restore(&mut model)?;
    assert!(model.settings.light);
    assert!(!model.settings.video);
    assert!(model.settings.compatibility);
    assert_eq!(model.settings.renderer, Backend::Metal);
    let fresh = load(&target)?.settings;
    assert!(fresh.video);
    assert!(!fresh.compatibility);
    assert_eq!(fresh.renderer, Backend::Auto);
    assert!(fresh.light);
    Ok(())
}

#[test]
fn safe_mode_exports_saved_preferences_and_refuses_to_restore_them_before_library_changes() -> Result<()> {
    let root = tempdir()?;
    let (_, zip) = full(root.path())?;
    let folder = root.path().join("safe");
    let mut options = Options::try_parse_from(["urg-player", "--safe-mode", "--backups"])?;
    options.data_dir = Some(folder.clone());
    let mut safe = Model::load(&options)?;
    assert!(!safe.profile.settings().light);
    safe.apply(Action::Adjust(Setting::Theme), false, None)?;
    assert!(safe.settings.light);
    let outgoing = root.path().join("original.zip");
    run(&mut safe, Task::Export, &[&outgoing])?;
    run(&mut safe, Task::Inspect, &[&zip])?;
    command(&mut safe, Command::Settings)?;
    assert!(safe.restore_protected());
    assert!(!safe.can_backup(Command::Arm));
    assert!(safe.can_backup(Command::Increment));
    let mut ui = Ui::default();
    ui.render(&mut safe, [1000.0, 740.0])?;
    assert!(!ui.hits.iter().any(|hit| hit.action == Action::Backup(Command::Arm)));
    command(&mut safe, Command::Arm)?;
    assert!(command(&mut safe, Command::Apply).is_err());
    assert!(!safe.library.writing());
    assert!(safe.library.backend().context("store")?.load()?.is_empty());
    command(&mut safe, Command::Settings)?;
    restore(&mut safe)?;
    assert_eq!(safe.library.backend().context("store")?.load()?.len(), 1);
    assert!(!folder.join("settings.json").exists());

    let mut normal = load(&root.path().join("normal"))?;
    normal.apply(Action::Adjust(Setting::Theme), false, None)?;
    run(&mut normal, Task::Inspect, &[&outgoing])?;
    command(&mut normal, Command::Settings)?;
    restore(&mut normal)?;
    assert!(!normal.settings.light);
    assert!(normal.settings.layers.contacts);
    Ok(())
}

#[test]
fn portable_preferences_neither_expose_nor_replace_local_output_tuning() -> Result<()> {
    use crate::profile::devices::{Buffer, Tuning};
    use std::io::Read;
    use urg_client::audio::OutputKey;

    let temp = tempdir()?;
    let file = temp.path().join("preferences.zip");
    let key = OutputKey::from_identifier("private-source");
    let own = OutputKey::from_identifier("private-destination");
    let a = Tuning {
        audio_ms: 474,
        hitsound_ms: -230,
        voices: 11,
        channels: urg_audio::devices::ChannelMix {
            mono: true,
            pairs: [0, 60, 50, 40],
        },
        sample_rate: Some(88200),
        buffer: Some(Buffer::Fixed(96)),
    };
    let b = Tuning {
        audio_ms: -87,
        hitsound_ms: 152,
        voices: 46,
        channels: urg_audio::devices::ChannelMix {
            mono: false,
            pairs: [80, 0, 0, 30],
        },
        sample_rate: Some(48000),
        buffer: Some(Buffer::LowLatency),
    };

    let mut source = load(&temp.path().join("from"))?;
    source.apply(Action::Adjust(Setting::Theme), false, None)?;
    source.profile.set_tuning(key, a, Instant::now()).unwrap();
    source.apply(Action::Adjust(Setting::MusicLoading), true, None)?;
    source.apply(Action::Adjust(Setting::MusicCache), true, None)?;
    command(&mut source, Command::Library)?;
    command(&mut source, Command::Originals)?;
    run(&mut source, Task::Export, &[&file])?;
    let mut archive = zip::ZipArchive::new(std::fs::File::open(&file)?)?;
    assert!(!archive.is_empty());
    for index in 0..archive.len() {
        let mut bytes = Vec::new();
        archive.by_index(index)?.read_to_end(&mut bytes)?;
        let text = String::from_utf8_lossy(&bytes);
        assert!(!text.contains(&String::from(key)) && !text.contains("device_audio"));
        assert!(!text.contains("sample_rate") && !text.contains("buffer_frames"));
        assert!(!text.contains("music_loading") && !text.contains("cache_mib"));
        assert!(!text.contains("hitsound_ms") && !text.contains("private-source"));
    }
    let to = temp.path().join("to");
    let mut target = load(&to)?;
    target.profile.set_tuning(own, b, Instant::now()).unwrap();
    target.apply(Action::Adjust(Setting::MusicLoading), false, None)?;
    target.apply(Action::Adjust(Setting::MusicCache), false, None)?;
    let local = target.settings.music_loading;
    assert_ne!(local, source.settings.music_loading);
    target.profile.flush().unwrap();
    run(&mut target, Task::Inspect, &[&file])?;
    command(&mut target, Command::Settings)?;
    restore(&mut target)?;
    for result in [target, load(&to)?] {
        assert!(result.settings.light);
        assert_eq!(result.profile.tuning(Some(key)), Tuning::default());
        assert_eq!(result.profile.tuning(Some(own)), b);
        assert_eq!(result.settings.music_loading, local);
    }
    Ok(())
}

fn skin_backup(root: &Path) -> Result<(PathBuf, String, Vec<u8>)> {
    use crate::skins::tests::{finish, open, pack};

    let (model, _) = full(root)?;
    drop(model);
    let folder = root.join("from");
    let mut player = open(&folder)?;
    let path = root.join("user.zip");
    let bytes = pack(&path, [30, 70, 120, 255])?;
    player.skins.install(path);
    finish(&mut player)?;
    let id = player.skins.last_install().context("installed")?.to_owned();
    player.skin_action(crate::skins::Command::Apply, None);
    finish(&mut player)?;
    assert!(player.skins.ready().is_some());
    drop(player);

    let mut source = load(&folder)?;
    assert_eq!(source.backups.selected, Selection::STANDARD);
    command(&mut source, Command::Presets)?;
    command(&mut source, Command::Packs)?;
    let backup = root.join("with-skins.zip");
    run(&mut source, Task::Export, &[&backup])?;
    Ok((backup, id, bytes))
}

#[test]
fn skin_restore_keeps_unselected_presets_packs_and_other_local_files() -> Result<()> {
    use crate::skins::tests::{finish, open, pack};

    let dir = tempdir()?;
    let (backup, id, bytes) = skin_backup(dir.path())?;
    let folder = dir.path().join("to");
    let mut active = open(&folder)?;
    let other = dir.path().join("other.zip");
    let unrelated = pack(&other, [200, 120, 70, 255])?;
    active.skins.install(other);
    finish(&mut active)?;
    let saved = active.skins.last_install().context("local")?.to_owned();
    active.apply(Action::Page(Page::Backups), false, None)?;
    let skins = folder.join("play-skins");
    let copy = skins.join(format!("{id}.pack"));
    let verified = skins.join(format!("{saved}.pack"));
    for pick in [Command::Presets, Command::Packs] {
        run(&mut active, Task::Inspect, &[&backup])?;
        assert!(!active.backups.selected.presets && !active.backups.selected.packs);
        command(&mut active, Command::Library)?;
        command(&mut active, Command::Originals)?;
        command(&mut active, pick)?;
        let summary = active.backups.summary;
        assert_eq!(summary.presets, usize::from(pick == Command::Presets));
        assert_eq!(summary.packs, usize::from(pick == Command::Packs));
        restore(&mut active)?;
        finish(&mut active)?;
        assert_eq!(std::fs::read(&verified)?, unrelated);
        assert_eq!(copy.exists(), pick == Command::Packs);
    }
    assert_eq!(std::fs::read(&copy)?, bytes);
    let expected = active.skins.ready().context("active skin")?;
    assert!(expected.pixels().is_some());
    drop(active);
    let player = open(&folder)?;
    assert_eq!(
        player.skins.ready().context("reopened skin")?.pixels(),
        expected.pixels()
    );
    Ok(())
}

#[test]
fn a_late_library_conflict_rolls_back_the_new_skin_index_and_new_archives() -> Result<()> {
    let dir = tempdir()?;
    let (backup, id, _) = skin_backup(dir.path())?;
    let folder = dir.path().join("to");
    let mut target = load(&folder)?;
    run(&mut target, Task::Inspect, &[&backup])?;
    command(&mut target, Command::Presets)?;
    command(&mut target, Command::Packs)?;
    let mut other = load(&folder)?;
    let loose = dir.path().join("later.maidata.txt");
    std::fs::write(&loose, b"&title=Later\n&inote_5=(120){4}2,3,E\n")?;
    other.open_and_wait(&[loose])?;
    drain(&mut other);
    let store = other.library.backend().context("library")?;
    let before = store.load()?;
    assert_eq!(before.len(), 1);
    command(&mut target, Command::Arm)?;
    command(&mut target, Command::Apply)?;
    drain(&mut target);
    assert!(target.backups.error.is_some());
    let skins = folder.join("play-skins");
    assert!(skins.join("index.lock").is_file());
    assert!(!skins.join("index.json").exists());
    assert!(!skins.join(format!("{id}.pack")).exists());
    assert_eq!(store.load()?, before);
    Ok(())
}

#[test]
fn concurrent_skin_changes_block_restore_before_any_library_write() -> Result<()> {
    use crate::skins::tests::{finish, open, pack};

    let dir = tempdir()?;
    let (backup, _, _) = skin_backup(dir.path())?;
    let folder = dir.path().join("to");
    let mut target = load(&folder)?;
    run(&mut target, Task::Inspect, &[&backup])?;
    command(&mut target, Command::Presets)?;
    let other_file = dir.path().join("other.zip");
    pack(&other_file, [200, 120, 70, 255])?;
    let mut other = open(&folder)?;
    other.skins.install(other_file);
    finish(&mut other)?;
    let path = folder.join("play-skins/index.json");
    let before = std::fs::read(&path)?;
    let store = target.library.backend().context("library")?;
    let existing = store.load()?;
    command(&mut target, Command::Arm)?;
    command(&mut target, Command::Apply)?;
    drain(&mut target);
    assert!(target.backups.error.is_some());
    assert_eq!(std::fs::read(&path)?, before);
    assert_eq!(store.load()?, existing);
    Ok(())
}
