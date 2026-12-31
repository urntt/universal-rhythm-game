use super::store::Store;
use crate::Sample;
use crate::reading::ReadControl;
use crate::song::Input;
use anyhow::{Context, Result};
use std::sync::Arc;
use tempfile::tempdir;
use urg_client::backup::Original;
use urg_library::local::Entry;
use urg_playback::Bookmarks;

fn loose() -> Input {
    Input {
        name: "maidata.txt".into(),
        bytes: Arc::from(b"&title=Test\n&inote_5=(120){4}1,2,E\n".as_slice()),
        attachments: vec![
            ("track.mp3".into(), Arc::from(b"original music".as_slice())),
            ("bg.png".into(), Arc::from(b"original cover".as_slice())),
        ],
        sample: None,
        format: None,
        level: None,
    }
}

fn describe(input: &Input) -> Result<Entry> {
    let chart = input.read(false)?;
    let doc = chart.document();
    let selected = doc.chart("remaster").unwrap_or(&doc.charts[0]);
    Ok(Entry::opened(
        input.package()?,
        doc,
        chart.format().name(),
        if input.sample.is_some() { "official" } else { "local" },
        &selected.id,
        0,
    )?)
}

#[test]
fn official_metadata_agrees_with_the_distributed_originals() -> Result<()> {
    let mut entries = Vec::new();
    for sample in [Sample::Adx, Sample::Pez] {
        let mut entry = describe(&Input::demo(sample))?;
        entry.last_opened = None;
        entries.push(entry);
    }
    let expected: Vec<Entry> = serde_json::from_str(include_str!("../../../official.json"))?;
    assert_eq!(entries, expected);
    Ok(())
}

#[test]
fn temporary_previews_store_no_files_and_collecting_keeps_exact_bytes() -> Result<()> {
    let root = tempdir()?;
    let store = Store::new(root.path());
    assert!(store.load()?.is_empty());
    assert_eq!(root.path().read_dir()?.count(), 0);
    let input = loose();
    let entry = describe(&input)?;
    let preview = store.change(&entry, |_| Ok(()))?;
    assert!(!preview.managed && !preview.card.favorite);
    assert_eq!(root.path().read_dir()?.count(), 1);
    assert!(store.reopen(&preview).is_err());
    let saved = store.collect(&preview, &input)?;
    assert!(saved.card.favorite && saved.managed);
    assert_eq!(store.collect(&preview, &input)?, saved);
    assert_eq!(root.path().join("originals").read_dir()?.count(), 3);
    let reopened = Store::new(root.path()).load()?;
    assert_eq!(reopened, [saved]);
    let read = store.reopen(&reopened[0])?;
    assert_eq!(read.package()?, input.package()?);
    assert_eq!(read.bytes, input.bytes);
    assert_eq!(read.read(false)?.document(), input.read(false)?.document());
    Ok(())
}

#[test]
fn cancelling_an_original_read_keeps_the_complete_record_available_for_retry() -> Result<()> {
    let root = tempdir()?;
    let store = Store::new(root.path());
    let input = loose();
    let entry = store.collect(&describe(&input)?, &input)?;
    let cancelled = ReadControl::default();
    cancelled.cancel();
    assert!(input.package_with(&cancelled).is_err());
    assert!(store.reopen_with(&entry, &cancelled).is_err());
    assert_eq!(store.reopen(&entry)?.package()?, entry.package);
    assert_eq!(store.load()?, [entry]);
    Ok(())
}

#[test]
fn replacing_the_same_path_notifies_the_worker_and_reads_fresh_bytes() -> Result<()> {
    use super::{Event, Library, Task};
    use crate::profile::Profile;
    use std::sync::mpsc;
    use std::time::{Duration, Instant};

    let root = tempdir()?;
    let path = root.path().join("notes.txt");
    std::fs::write(&path, b"first")?;
    let mut library = Library::load(&Profile::temporary())?;
    let (resume, gate) = mpsc::channel();
    let (report, observation) = mpsc::channel();
    let timeout = Duration::from_secs(10);
    let first = path.clone();
    library.spawn(Task::Files, move |control| {
        gate.recv_timeout(timeout)?;
        let read = Input::selected_with(&[first], control);
        report.send(read.is_err() && control.cancelled())?;
        anyhow::bail!("superseded error")
    })?;
    library.preview(std::slice::from_ref(&path))?;
    std::fs::write(&path, b"second")?;
    library.preview(&[path])?;
    resume.send(())?;
    assert!(observation.recv_timeout(timeout)?);
    let mut next = || -> Result<Event> {
        let until = Instant::now() + timeout;
        loop {
            if let Some((task, event)) = library.poll() {
                assert!(task == Task::Files);
                return event;
            }
            assert!(Instant::now() < until);
            std::thread::yield_now();
        }
    };
    assert!(matches!(next()?, Event::Cancelled));
    let Event::Identified(source, package) = next()? else {
        anyhow::bail!("expected the replacement");
    };
    assert_eq!(&*source.file.bytes, b"second");
    assert!(package.files[0].matches(b"second"));
    assert!(!library.busy());
    Ok(())
}

#[test]
fn altered_originals_are_detected_and_never_overwritten() -> Result<()> {
    let root = tempdir()?;
    let store = Store::new(root.path());
    let input = loose();
    let entry = describe(&input)?;
    let saved = store.collect(&entry, &input)?;
    let hash = &entry.package.files[0].hash;
    let file = root.path().join("originals").join(hash);
    let corrupt = vec![0x7f; input.bytes.len()];
    std::fs::write(&file, &corrupt)?;
    assert!(store.reopen(&saved).is_err());
    assert!(store.collect(&saved, &input).is_err());
    assert_eq!(std::fs::read(&file)?, corrupt);
    std::fs::remove_file(file)?;
    assert!(store.reopen(&saved).is_err());
    assert!(store.collect(&entry, &input)?.managed);
    Ok(())
}

#[test]
fn a_late_change_to_one_repair_keeps_every_original_in_place() -> Result<()> {
    let root = tempdir()?;
    let store = Store::new(root.path());
    let input = loose();
    store.collect(&describe(&input)?, &input)?;
    let before = store.load()?;
    let dir = root.path().join("originals");
    let mut stages = Vec::new();
    let files = &before[0].package.files;
    for file in files {
        let (_, bytes) = input.files().find(|(name, _)| *name == file.name).context("original")?;
        let object = Original {
            hash: file.hash.clone(),
            bytes: file.bytes,
        };
        std::fs::write(dir.join(&file.hash), b"old")?;
        let damaged = store.inspect_object(&object)?;
        let stage = store.stage_object(&object, bytes, damaged)?.context("repair stage")?;
        stages.push(stage);
    }
    let last = &files.last().context("original")?.hash;
    std::fs::write(dir.join(last), b"new")?;
    assert!(store.restore(&before, &before, stages).is_err());
    assert_eq!(store.load()?, before);
    assert_eq!(dir.read_dir()?.count(), files.len());
    for file in files {
        let expected = if &file.hash == last { b"new" } else { b"old" };
        assert_eq!(std::fs::read(dir.join(&file.hash))?, expected);
    }
    Ok(())
}

#[test]
fn late_progress_cannot_recreate_a_removed_or_cleared_visit() -> Result<()> {
    let root = tempfile::tempdir()?;
    let store = Store::new(root.path());
    let mut row = describe(&loose())?;
    row.last_opened = Some(10);
    store.change(&row, |_| Ok(()))?;
    let saved = store.checkpoint(&row, 10, Some(0.5))?.context("visit")?;
    assert_eq!(saved.resume_position(0.0, 1.0), Some(0.5));
    assert!(store.clear_recent()?.is_empty());
    assert!(store.checkpoint(&row, 10, Some(0.6))?.is_none());
    assert!(store.load()?.is_empty());
    row.card.favorite = true;
    store.change(&row, |_| Ok(()))?;
    store.clear_recent()?;
    assert!(store.checkpoint(&row, 10, Some(0.7))?.is_none());
    let kept = store.lookup(&row.card.id)?.context("favorite")?;
    assert!(kept.resume_seconds.is_empty() && kept.card.favorite && kept.last_opened.is_none());
    Ok(())
}

#[test]
fn concurrent_windows_merge_history_bookmarks_and_collection_without_lost_updates() -> Result<()> {
    let root = tempdir()?;
    let first = Store::new(root.path());
    let second = Store::new(root.path());
    let input = loose();
    let seed = describe(&input)?;
    let mut marks = Bookmarks::new();
    marks.add(0.35, "cue")?;
    first.change(&seed, |entry| {
        entry.set_bookmarks(&marks);
        Ok(())
    })?;
    second.collect(&seed, &input)?;
    first.change(&seed, |entry| {
        entry.last_opened = Some(1300);
        Ok(())
    })?;
    let loaded = second.load()?.remove(0);
    assert_eq!(loaded.bookmarks()?, marks);
    assert!(loaded.card.favorite && loaded.managed);
    assert_eq!(loaded.last_opened, Some(1300));
    let mut other = loose();
    other.name = "another.txt".into();
    second.change(&describe(&other)?, |_| Ok(()))?;
    assert_eq!(first.load()?.len(), 2);
    let kept = first.clear_recent()?;
    assert_eq!(kept.len(), 1);
    assert_eq!(kept[0].last_opened, None);
    assert_eq!(kept[0].bookmarks()?, marks);
    assert!(second.reopen(&kept[0]).is_ok());
    Ok(())
}

#[test]
fn unexpected_databases_and_invalid_updates_cannot_replace_records() -> Result<()> {
    let root = tempdir()?;
    let store = Store::new(root.path());
    let entry = describe(&loose())?;
    store.change(&entry, |_| Ok(()))?;
    assert!(
        store
            .change(&entry, |bad| {
                bad.package.files[0].hash = "../somewhere".into();
                Ok(())
            })
            .is_err()
    );
    assert_eq!(store.load()?, std::slice::from_ref(&entry));
    let path = root.path().join("library.sqlite3");
    rusqlite::Connection::open(&path)?.pragma_update(None, "user_version", 999)?;
    let bytes = std::fs::read(&path)?;
    assert!(store.load().is_err());
    assert!(store.change(&entry, |_| Ok(())).is_err());
    assert_eq!(std::fs::read(&path)?, bytes);
    Ok(())
}

#[cfg(unix)]
#[test]
fn accepts_a_directory_alias_but_never_follows_a_database_symlink() -> Result<()> {
    use std::os::unix::fs::symlink;

    let root = tempdir()?;
    let physical = root.path().join("physical");
    let alias = root.path().join("alias");
    std::fs::create_dir(&physical)?;
    symlink(&physical, &alias)?;
    let store = Store::new(&alias.join("data"));
    let entry = describe(&loose())?;
    store.change(&entry, |_| Ok(()))?;
    assert_eq!(store.load()?, std::slice::from_ref(&entry));
    let data = physical.join("data");
    assert_eq!(Store::new(&data).load()?, std::slice::from_ref(&entry));
    let file = data.join("library.sqlite3");
    let original = std::fs::read(&file)?;
    let linked = root.path().join("linked");
    std::fs::create_dir(&linked)?;
    symlink(&file, linked.join("library.sqlite3"))?;
    let other = Store::new(&linked);
    assert!(other.load().is_err());
    assert!(other.change(&entry, |_| Ok(())).is_err());
    assert_eq!(std::fs::read(file)?, original);
    Ok(())
}

mod integration {
    use std::path::{Path, PathBuf};

    use anyhow::Context;
    use clap::Parser;

    use super::*;
    use crate::Options;
    use crate::library::{Command, Filter};
    use crate::model::{Action, Model, Page, Setting};

    fn load(root: &Path) -> Result<Model> {
        let mut options = Options::try_parse_from(["urg-player", "--language", "en"])?;
        options.data_dir = Some(root.to_owned());
        Model::load(&options)
    }

    fn browse(model: &mut Model, command: Command) -> Result<()> {
        model.apply(Action::Browse(command), false, None)
    }

    fn selected(model: &Model) -> Result<&Entry> {
        model.library.active().context("missing catalog entry")
    }

    fn index(model: &Model, format: &str) -> Result<usize> {
        model
            .library
            .entries
            .iter()
            .position(|e| e.card.format == format)
            .context("entry missing")
    }

    fn source(root: &Path) -> Result<PathBuf> {
        let chart = root.join("maidata.txt");
        std::fs::write(&chart, b"&title=Orbit\n&artist=Local\n&inote_5=(120){4}1,2,E\n")?;
        Ok(chart)
    }

    #[test]
    fn reopening_is_paused_and_resume_requires_a_matching_chart_and_visit() -> Result<()> {
        let temp = tempdir()?;
        let root = temp.path().join("library");
        let mut model = load(&root)?;
        let adx = index(&model, "adx")?;
        browse(&mut model, Command::Pick(adx, 4))?;
        model.wait_for_difficulty()?;
        model.library.checkpoint(Some(42.0))?;
        drop(model);
        let mut model = load(&root)?;
        for (format, level, expected) in [("adx", 3, None), ("pez", 0, None), ("adx", 4, Some(42.0))] {
            let card = index(&model, format)?;
            browse(&mut model, Command::Pick(card, level))?;
            model.wait_for_difficulty()?;
            assert_eq!(model.resume_position(), expected);
            assert!(!model.is_playing());
            let song = model.song.as_ref().context("song")?;
            assert_eq!(song.player.transport().position(0.0).position, song.player.start());
        }
        model.apply(Action::Resume, false, None)?;
        assert!(model.is_playing());
        assert_eq!(model.resume_position(), None);
        model.apply(Action::Page(Page::Library), false, None)?;
        let saved = selected(&model)?.resume_position(0.0, 200.0).context("progress")?;
        assert!(saved >= 42.0);
        model.library.clear_recent()?;
        assert!(selected(&model)?.resume_seconds.is_empty());
        Ok(())
    }

    #[test]
    fn a_stale_bookmark_key_protects_another_windows_label_and_replacement() -> Result<()> {
        let temp = tempdir()?;
        let root = temp.path().join("library");
        let path = source(temp.path())?;
        let mut first = load(&root)?;
        let mut second = load(&root)?;
        first.open_and_wait(std::slice::from_ref(&path))?;
        second.open_and_wait(std::slice::from_ref(&path))?;
        first.apply(Action::Mark, false, None)?;
        let seed = selected(&first)?.clone();
        let at = seed.bookmarks()?.list()[0].position;
        let store = Store::new(&root);
        let save = |position, label: &str| -> Result<Bookmarks> {
            let mut marks = Bookmarks::new();
            marks.add(position, label)?;
            store.edit(&seed, |row| {
                row.set_bookmarks(&marks);
                row.set_visual_offset_ms(-31)?;
                Ok(())
            })?;
            Ok(marks)
        };

        let named = save(at, "Intro")?;
        // This window still shows an empty timeline. Adding here must not rename the saved mark.
        second.apply(Action::Mark, false, None)?;
        assert_eq!(selected(&second)?.bookmarks()?, named);
        assert_eq!(store.load()?[0].bookmarks()?, named);

        // Now this window shows Intro. A nearby replacement is not the item selected for removal.
        let replacement = save(at + urg_playback::SAME_BOOKMARK / 2.0, "Revised")?;
        second.apply(Action::Mark, false, None)?;
        assert_eq!(selected(&second)?.bookmarks()?, replacement);
        assert_eq!(store.load()?[0].bookmarks()?, replacement);
        assert_eq!(second.library.chart_offset(), -31);
        second.apply(Action::Mark, false, None)?;
        assert!(store.load()?[0].bookmarks()?.list().is_empty());
        Ok(())
    }

    #[test]
    fn retain_explicitly_then_reopen_permanent_original_after_unstar_and_clear() -> Result<()> {
        let temp = tempdir()?;
        let root = temp.path().join("library");
        let path = source(temp.path())?;
        let mut first = load(&root)?;
        first.open_and_wait(std::slice::from_ref(&path))?;
        assert_eq!(selected(&first)?.card.title, "Orbit");
        assert!(!root.join("originals").exists());
        first.apply(Action::Mark, false, None)?;
        first.apply(Action::Favorite, false, None)?;
        assert!(first.library.writing());
        first.wait_for_library();
        assert!(first.library.favorite());
        assert!(selected(&first)?.managed);
        first.apply(Action::Favorite, false, None)?;
        assert!(!first.library.favorite());
        assert_eq!(
            std::fs::read(&path)?,
            first.song.as_ref().context("song")?.input.bytes.as_ref()
        );
        first.apply(Action::Page(Page::Library), false, None)?;
        browse(&mut first, Command::Confirm)?;
        assert!(selected(&first)?.last_opened.is_some());
        browse(&mut first, Command::Clear)?;
        browse(&mut first, Command::Confirm)?;
        assert!(selected(&first)?.last_opened.is_none());
        drop(first);
        let mut next = load(&root)?;
        let card = index(&next, "simai")?;
        assert!(!next.library.needs_files(card));
        assert!(next.library.entries[card].last_opened.is_none());
        browse(&mut next, Command::Pick(card, 0))?;
        next.wait_for_library();
        assert_eq!(next.page, Page::Player);
        assert_eq!(next.song.as_ref().context("song")?.player.bookmarks().list().len(), 1);
        assert!(selected(&next)?.last_opened.is_some());
        assert!(!next.library.favorite());
        Ok(())
    }

    #[test]
    fn reselect_requires_same_bytes_and_cleared_previews_do_not_resurrect() -> Result<()> {
        let root = tempdir()?;
        let path = source(root.path())?;
        let mut first = load(root.path())?;
        first.open_and_wait(std::slice::from_ref(&path))?;
        let mut next = load(root.path())?;
        let card = index(&next, "simai")?;
        assert!(next.library.needs_files(card));
        let other = root.path().join("other.txt");
        std::fs::copy(&path, &other)?;
        next.reselect(card, 0, &[other])?;
        next.wait_for_library();
        assert!(next.notice.is_some());
        assert_eq!(next.page, Page::Library);
        next.reselect(card, 0, &[path])?;
        next.wait_for_library();
        assert_eq!(next.page, Page::Player);
        next.library.clear_recent()?;
        assert_eq!(load(root.path())?.library.entries.len(), 2);
        next.apply(Action::Mark, false, None)?;
        assert!(selected(&next)?.last_opened.is_none());
        assert!(!root.path().join("originals").exists());
        Ok(())
    }

    #[test]
    fn selecting_a_level_restores_its_own_marks_even_when_another_window_switched() -> Result<()> {
        let root = tempdir()?;
        let mut first = load(root.path())?;
        let card = index(&first, "adx")?;
        browse(&mut first, Command::Pick(card, 2))?;
        first.wait_for_library();
        let level = selected(&first)?.selected.clone();
        let mut other = load(root.path())?;
        let second = index(&other, "adx")?;
        browse(&mut other, Command::Pick(second, 0))?;
        other.wait_for_library();
        first.apply(Action::Mark, false, None)?;
        let mut latest = load(root.path())?;
        let card = index(&latest, "adx")?;
        let entry = &latest.library.entries[card];
        assert_eq!(entry.selected, entry.ids[0]);
        assert_eq!(entry.marks[&level].len(), 1);
        assert!(entry.bookmarks()?.list().is_empty());
        browse(&mut latest, Command::Pick(card, 2))?;
        latest.wait_for_library();
        assert_eq!(latest.song.as_ref().context("song")?.player.bookmarks().list().len(), 1);
        latest.apply(Action::Mark, false, None)?;
        assert!(selected(&latest)?.marks.is_empty());
        latest.apply(Action::Favorite, false, None)?;
        assert!(latest.library.favorite());
        assert!(!root.path().join("originals").exists());
        latest.apply(Action::Page(Page::Library), false, None)?;
        browse(&mut latest, Command::Filter)?;
        assert_eq!(latest.library.browser.filter, Filter::Favorites);
        assert_eq!(latest.library.browser.hits.len(), 1);
        assert_eq!(latest.library.browser.hits[0].card, card);
        Ok(())
    }

    #[test]
    fn independent_difficulty_settings_follow_the_displayed_source_and_survive_a_history_clear() -> Result<()> {
        use crate::model::Speed;
        let root = tempdir()?;
        let mut model = load(root.path())?;
        let card = index(&model, "adx")?;
        browse(&mut model, Command::Pick(card, 4))?;
        model.wait_for_difficulty()?;
        let speed = Setting::NoteSpeed;
        let touches = Setting::TouchLine;
        assert_eq!(model.local_scope(speed), Some(false));
        model.apply(Action::Scope(speed), false, None)?;
        assert_eq!(model.local_scope(speed), Some(true));
        assert_eq!(model.speed(Speed::Lines), model.settings.scroll);
        model.set_speed(Speed::Lines, 1.25)?;
        model.apply(Action::Scope(touches), false, None)?;
        model.apply(Action::Adjust(touches), false, None)?;
        model.set_speed(Speed::Lines, 1.5)?;
        assert_eq!(model.speed(Speed::Lines), 1.5);
        assert_eq!(model.settings.scroll, 1.0);
        assert!(model.view_settings().touch_line && !model.settings.touch_line);
        model.library.clear_recent()?;
        drop(model);
        let mut model = load(root.path())?;
        let card = index(&model, "adx")?;
        browse(&mut model, Command::Pick(card, 3))?;
        model.wait_for_difficulty()?;
        assert_eq!(model.speed(Speed::Lines), 1.0);
        assert!(!model.view_settings().touch_line);
        model.set_speed(Speed::Lines, 1.75)?;
        let card = index(&model, "adx")?;
        browse(&mut model, Command::Pick(card, 4))?;
        model.wait_for_difficulty()?;
        assert_eq!(model.speed(Speed::Lines), 1.5);
        model.apply(Action::Scope(speed), false, None)?;
        assert_eq!(model.speed(Speed::Lines), 1.75);
        assert_eq!(model.local_scope(speed), Some(false));
        assert!(model.view_settings().touch_line);
        assert_eq!(model.local_scope(touches), Some(true));
        Ok(())
    }

    #[test]
    fn two_windows_keep_chart_offsets_separate_and_preserve_the_latest_selection() -> Result<()> {
        let root = tempdir()?;
        let mut first = load(root.path())?;
        let card = index(&first, "adx")?;
        browse(&mut first, Command::Pick(card, 2))?;
        first.wait_for_library();
        let mut second = load(root.path())?;
        let card = index(&second, "adx")?;
        browse(&mut second, Command::Pick(card, 0))?;
        second.wait_for_library();

        let action = Action::Adjust(Setting::ChartOffset);
        first.apply(Action::Adjust(Setting::Offset), false, Some(0.48))?;
        first.apply(action, false, Some(0.6))?;
        assert_eq!(first.visual_offset_ms(), 80);
        assert_eq!(second.visual_offset_ms(), 0);
        second.apply(action, false, Some(0.45))?;
        first.apply(Action::Mark, false, None)?;
        first.library.clear_recent()?;
        let mut latest = load(root.path())?;
        let card = index(&latest, "adx")?;
        let entry = &latest.library.entries[card];
        assert_eq!(entry.selected, entry.ids[0]);
        assert_eq!(entry.visual_offset_ms(), -50);
        assert_eq!(entry.visual_offsets_ms[&entry.ids[2]], 100);
        assert!(entry.last_opened.is_none());
        browse(&mut latest, Command::Pick(card, 2))?;
        latest.wait_for_library();
        assert_eq!(latest.library.chart_offset(), 100);
        latest.apply(Action::ResetChartOffset, false, None)?;
        latest.apply(Action::Difficulty, false, None)?;
        latest.wait_for_difficulty()?;
        assert_eq!(latest.library.chart_offset(), 0);
        let mut next = load(root.path())?;
        let card = index(&next, "adx")?;
        browse(&mut next, Command::Pick(card, 0))?;
        next.wait_for_library();
        assert_eq!(next.library.chart_offset(), -50);
        assert_eq!(selected(&next)?.visual_offsets_ms.len(), 1);
        Ok(())
    }

    #[test]
    fn editing_after_another_window_cleared_a_preview_never_restores_old_data() -> Result<()> {
        for (action, builtin) in [
            (Some(Action::Mark), false),
            (Some(Action::Adjust(Setting::ChartOffset)), false),
            (Some(Action::Favorite), false),
            (Some(Action::Favorite), true),
            (None, false),
        ] {
            let root = tempdir()?;
            let input = source(root.path())?;
            let open = || -> Result<Model> {
                let mut model = load(root.path())?;
                if builtin {
                    let card = index(&model, "adx")?;
                    browse(&mut model, Command::Pick(card, 0))?;
                    model.wait_for_library();
                } else {
                    model.open_and_wait(std::slice::from_ref(&input))?;
                }
                Ok(model)
            };
            let mut first = open()?;
            first.apply(Action::Adjust(Setting::ChartOffset), false, Some(0.7))?;
            first.apply(Action::Mark, false, None)?;

            let mut second = open()?;
            second.apply(Action::ResetChartOffset, false, None)?;
            second.apply(Action::Mark, false, None)?;
            second.library.clear_recent()?;
            assert!(Store::new(root.path()).load()?.is_empty());

            let Some(action) = action else {
                first.open_and_wait(std::slice::from_ref(&input))?;
                let entry = selected(&first)?;
                assert!(entry.last_opened.is_some());
                assert!(entry.marks.is_empty() && entry.visual_offsets_ms.is_empty());
                assert_eq!(Store::new(root.path()).load()?, std::slice::from_ref(entry));
                continue;
            };
            first.apply(Action::Step(1), false, None)?;
            first.apply(action, false, Some(0.6))?;
            first.wait_for_library();
            let expected = if action == Action::Adjust(Setting::ChartOffset) {
                100
            } else {
                0
            };
            let records = Store::new(root.path()).load()?;
            let stored = records.first().context("edited row")?;
            for entry in [stored, selected(&first)?] {
                assert_eq!(entry.last_opened, None);
                assert_eq!(entry.card.favorite, action == Action::Favorite);
                assert_eq!(entry.managed, action == Action::Favorite && !builtin);
                assert_eq!(entry.visual_offset_ms(), expected);
                assert_eq!(entry.bookmarks()?.list().len(), usize::from(action == Action::Mark));
            }
            let player = &first.song.as_ref().context("song")?.player;
            assert_eq!(*player.bookmarks(), stored.bookmarks()?);
        }
        Ok(())
    }

    #[test]
    fn difficulty_requests_queued_behind_collect_retain_the_originals_and_latest_personal_data() -> Result<()> {
        let root = tempdir()?;
        let path = root.path().join("levels.txt");
        std::fs::write(
            &path,
            b"&inote_3=(120){4}1,E\n&inote_4=(120){4}2,E\n&inote_5=(120){4}3,E\n",
        )?;
        let mut model = load(root.path())?;
        model.open_and_wait(std::slice::from_ref(&path))?;
        model.apply(Action::Favorite, false, None)?;
        assert!(model.library.writing());
        for _ in 0..2 {
            model.apply(Action::Difficulty, false, None)?;
        }
        assert!(model.library.writing());
        assert_eq!(model.library.pending_difficulty(), Some(2));
        assert_eq!(selected(&model)?.selected, "advanced");
        model.apply(Action::Mark, false, None)?;
        model.wait_for_difficulty()?;
        let active = selected(&model)?;
        assert_eq!(active.selected, "master");
        assert!(active.managed && active.card.favorite);
        assert_eq!(active.marks["advanced"].len(), 1);
        assert!(active.bookmarks()?.list().is_empty());
        let store = Store::new(root.path());
        assert_eq!(store.load()?, std::slice::from_ref(active));
        assert_eq!(&*store.reopen(active)?.bytes, std::fs::read(&path)?);
        Ok(())
    }

    #[test]
    fn a_locked_visit_reads_committed_marks_and_offsets_for_the_open_difficulty() -> Result<()> {
        let root = tempdir()?;
        let path = root.path().join("levels.txt");
        std::fs::write(&path, b"&inote_3=(120){4}1,E\n&inote_5=(120){4}3,E\n")?;
        let mut player = load(root.path())?;
        player.open_and_wait(std::slice::from_ref(&path))?;
        let seed = selected(&player)?.clone();
        let mut marks = Bookmarks::new();
        marks.add(0.125, "Pickup")?;
        let store = Store::new(root.path());
        let committed = store.edit(&seed, |entry| {
            entry.set_bookmarks(&marks);
            entry.set_visual_offset_ms(-31)?;
            entry.selected = entry.ids[1].clone();
            entry.set_visual_offset_ms(46)?;
            entry.last_opened = None;
            Ok(())
        })?;
        assert_ne!(seed.selected, committed.selected);
        let mut db = rusqlite::Connection::open(root.path().join("library.sqlite3"))?;
        let writer = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        writer.execute("DELETE FROM packages", [])?;
        player.open_and_wait(std::slice::from_ref(&path))?;
        assert!(
            player
                .notice
                .as_ref()
                .is_some_and(|(msg, _)| msg.contains("Recent item not saved"))
        );
        assert_eq!(selected(&player)?.selected, seed.selected);
        assert_eq!(*player.song.as_ref().context("song")?.player.bookmarks(), marks);
        assert_eq!(player.visual_offset_ms(), -31);
        assert!(!player.library.temporary());
        assert_eq!(store.load()?, std::slice::from_ref(&committed));
        writer.rollback()?;

        player.apply(Action::Mark, false, None)?;
        let saved = store.load()?.pop().context("edited row")?;
        assert_eq!(saved.selected, committed.selected);
        assert_eq!(saved.visual_offsets_ms, committed.visual_offsets_ms);
        assert_eq!(saved.marks[&seed.selected].len(), 2);
        assert_eq!(saved.marks[&seed.selected][1].label, "Pickup");
        assert_eq!(saved.last_opened, None);
        Ok(())
    }

    #[test]
    fn a_locked_visit_does_not_restore_personal_data_cleared_by_another_window() -> Result<()> {
        let root = tempdir()?;
        let path = source(root.path())?;
        let mut player = load(root.path())?;
        player.open_and_wait(std::slice::from_ref(&path))?;
        player.apply(Action::Mark, false, None)?;
        player.apply(Action::Adjust(Setting::ChartOffset), false, Some(0.7))?;
        let store = Store::new(root.path());
        store.edit(selected(&player)?, |entry| {
            entry.set_bookmarks(&Bookmarks::new());
            entry.set_visual_offset_ms(0)?;
            Ok(())
        })?;
        assert!(store.clear_recent()?.is_empty());
        let mut db = rusqlite::Connection::open(root.path().join("library.sqlite3"))?;
        let writer = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        player.open_and_wait(std::slice::from_ref(&path))?;
        assert!(
            player
                .notice
                .as_ref()
                .is_some_and(|(msg, _)| msg.contains("Recent item not saved"))
        );
        assert!(
            player
                .song
                .as_ref()
                .context("song")?
                .player
                .bookmarks()
                .list()
                .is_empty()
        );
        assert_eq!(player.visual_offset_ms(), 0);
        assert!(store.load()?.is_empty());
        writer.rollback()?;
        player.open_and_wait(&[path])?;
        assert!(store.load()?[0].last_opened.is_some());
        Ok(())
    }

    #[test]
    fn an_exclusive_lock_keeps_the_last_preview_until_an_edit_can_be_retried() -> Result<()> {
        let root = tempdir()?;
        let path = source(root.path())?;
        let mut player = load(root.path())?;
        player.open_and_wait(std::slice::from_ref(&path))?;
        player.apply(Action::Mark, false, None)?;
        player.apply(Action::Adjust(Setting::ChartOffset), false, Some(0.6))?;
        let saved = selected(&player)?.clone();
        let mut db = rusqlite::Connection::open(root.path().join("library.sqlite3"))?;
        let writer = db.transaction_with_behavior(rusqlite::TransactionBehavior::Exclusive)?;
        let store = Store::new(root.path());
        assert!(store.lookup(&saved.card.id).is_err());
        player.open_and_wait(&[path])?;
        assert!(
            player
                .notice
                .as_ref()
                .is_some_and(|(msg, _)| msg.contains("Recent item not saved"))
        );
        assert_eq!(
            *player.song.as_ref().context("song")?.player.bookmarks(),
            saved.bookmarks()?
        );
        assert_eq!(player.visual_offset_ms(), 100);
        player.apply(Action::Mark, false, None)?;
        assert!(
            player
                .notice
                .as_ref()
                .is_some_and(|(msg, _)| msg.contains("Bookmark not saved"))
        );
        assert_eq!(selected(&player)?.bookmarks()?, saved.bookmarks()?);
        writer.rollback()?;
        assert_eq!(store.load()?, [saved]);
        player.apply(Action::Mark, false, None)?;
        assert!(store.load()?[0].bookmarks()?.list().is_empty());
        Ok(())
    }

    #[test]
    fn an_external_index_writer_prevents_a_false_favorite_and_the_stored_files_can_be_retried() -> Result<()> {
        let root = tempdir()?;
        let path = source(root.path())?;
        let mut model = load(root.path())?;
        model.open_and_wait(std::slice::from_ref(&path))?;
        let before = selected(&model)?.clone();
        let mut db = rusqlite::Connection::open(root.path().join("library.sqlite3"))?;
        let writer = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        model.apply(Action::Favorite, false, None)?;
        model.wait_for_library();
        let notice = &model.notice.as_ref().context("collection error")?.0;
        assert!(notice.contains("Could not save"));
        assert_eq!(selected(&model)?, &before);
        writer.rollback()?;
        let store = Store::new(root.path());
        assert_eq!(store.load()?, std::slice::from_ref(&before));
        let original = root.path().join("originals").join(&before.package.files[0].hash);
        assert_eq!(std::fs::read(&original)?, std::fs::read(&path)?);
        model.apply(Action::Favorite, false, None)?;
        model.wait_for_library();
        assert!(model.library.favorite());
        assert_eq!(store.load()?, std::slice::from_ref(selected(&model)?));
        assert_eq!(store.reopen(selected(&model)?)?.package()?, before.package);
        Ok(())
    }

    #[test]
    fn index_failure_does_not_destroy_the_existing_file_or_disable_preview() -> Result<()> {
        let root = tempdir()?;
        let db = root.path().join("library.sqlite3");
        std::fs::write(&db, b"unrelated file")?;
        let mut model = load(root.path())?;
        assert!(model.library.issue);
        model.open_and_wait(&[source(root.path())?])?;
        model.apply(Action::Mark, false, None)?;
        model.apply(Action::Favorite, false, None)?;
        assert!(!model.library.favorite());
        assert_eq!(model.page, Page::Player);
        assert_eq!(std::fs::read(db)?, b"unrelated file");
        Ok(())
    }

    fn saved_pair(root: &Path) -> Result<(Model, usize, usize)> {
        let mut first = load(root)?;
        for title in ["First", "Second"] {
            let path = root.join(format!("{title}.txt"));
            std::fs::write(&path, format!("&title={title}\n&inote_5=(120){{4}}1,2,E\n"))?;
            first.open_and_wait(&[path])?;
            first.apply(Action::Favorite, false, None)?;
            first.wait_for_library();
            assert!(first.library.favorite());
        }
        drop(first);
        let model = load(root)?;
        let card = |name: &str| {
            model
                .library
                .entries
                .iter()
                .position(|entry| entry.card.title == name)
                .context("saved chart")
        };
        let (one, two) = (card("First")?, card("Second")?);
        Ok((model, one, two))
    }

    #[test]
    fn a_later_saved_pick_supersedes_the_pending_reopen() -> Result<()> {
        let root = tempdir()?;
        let (mut model, first, second) = saved_pair(root.path())?;
        browse(&mut model, Command::Pick(first, 0))?;
        browse(&mut model, Command::Pick(first, 0))?;
        browse(&mut model, Command::Pick(second, 0))?;
        model.wait_for_library();
        assert_eq!(selected(&model)?.card.title, "Second");
        assert!(model.library.favorite());
        Ok(())
    }

    #[test]
    fn choosing_a_sample_waits_for_the_originals_and_keeps_the_requested_level() -> Result<()> {
        let root = tempdir()?;
        let mut model = load(root.path())?;
        let path = source(root.path())?;
        model.open_and_wait(&[path])?;
        let original = selected(&model)?.card.id.clone();
        model.apply(Action::Favorite, false, None)?;
        model.apply(Action::Page(Page::Library), false, None)?;
        let adx = index(&model, "adx")?;
        browse(&mut model, Command::Pick(adx, 4))?;
        browse(&mut model, Command::Pick(adx, 0))?;
        assert!(model.library.writing() && model.library.opening());
        assert_eq!(model.page, Page::Library);
        assert_eq!(selected(&model)?.card.id, original);
        model.wait_for_difficulty()?;
        let player = &model.song.as_ref().context("sample")?.player;
        assert_eq!(player.id(), "basic");
        assert_eq!(player.transport().position(0.0).position, player.start());
        let rows = Store::new(root.path()).load()?;
        assert!(
            rows.iter()
                .any(|e| e.card.id == original && e.managed && e.card.favorite)
        );
        assert!(
            rows.iter()
                .any(|e| e.card.format == "adx" && e.selected == "basic" && !e.managed)
        );
        Ok(())
    }

    #[test]
    fn a_queued_pick_preserves_an_in_progress_save_and_opens_the_requested_card() -> Result<()> {
        let root = tempdir()?;
        let (mut model, _, _) = saved_pair(root.path())?;
        model.open_and_wait(&[source(root.path())?])?;
        model.apply(Action::Favorite, false, None)?;
        assert!(model.library.writing());
        model.apply(Action::Page(Page::Library), false, None)?;
        let card = model
            .library
            .entries
            .iter()
            .position(|entry| entry.card.title == "Second")
            .context("second chart")?;
        browse(&mut model, Command::Pick(card, 0))?;
        assert!(model.library.writing());
        model.wait_for_library();
        assert_eq!(selected(&model)?.card.title, "Second");
        let saved = load(root.path())?;
        assert!(
            saved
                .library
                .entries
                .iter()
                .any(|e| e.card.title == "Orbit" && e.managed)
        );
        Ok(())
    }

    #[test]
    fn leaving_the_library_discards_the_waiting_read_and_its_replacement() -> Result<()> {
        let root = tempdir()?;
        let (mut model, first, second) = saved_pair(root.path())?;
        browse(&mut model, Command::Pick(first, 0))?;
        browse(&mut model, Command::Pick(second, 0))?;
        model.apply(Action::Page(Page::Convert), false, None)?;
        model.wait_for_library();
        assert_eq!(model.page, Page::Convert);
        assert!(model.song.is_none());
        assert!(model.studio.input.is_none());
        Ok(())
    }

    #[test]
    fn an_invalid_new_file_cannot_reactivate_a_pending_library_selection() -> Result<()> {
        let root = tempdir()?;
        let (mut model, first, _) = saved_pair(root.path())?;
        browse(&mut model, Command::Pick(first, 0))?;
        assert!(model.open_and_wait(&[root.path().join("missing.txt")]).is_err());
        model.wait_for_library();
        assert_eq!(model.page, Page::Library);
        assert!(model.song.is_none());
        browse(&mut model, Command::Pick(first, 0))?;
        model.wait_for_library();
        assert_eq!(selected(&model)?.card.title, "First");
        Ok(())
    }

    #[test]
    fn another_page_cancels_late_reopen_without_losing_the_saved_card() -> Result<()> {
        let root = tempdir()?;
        let mut first = load(root.path())?;
        first.open_and_wait(&[source(root.path())?])?;
        first.apply(Action::Favorite, false, None)?;
        first.wait_for_library();
        let mut model = load(root.path())?;
        let card = index(&model, "simai")?;
        browse(&mut model, Command::Pick(card, 0))?;
        model.apply(Action::Page(Page::Settings), false, None)?;
        model.wait_for_library();
        assert_eq!(model.page, Page::Settings);
        assert!(model.song.is_none());
        assert!(model.library.entries[card].card.favorite);
        Ok(())
    }
}

#[test]
fn a_late_collection_result_keeps_newer_bookmarks_and_history() -> Result<()> {
    let mut library = super::Library::load(&crate::profile::Profile::temporary())?;
    let root = tempdir()?;
    let store = Store::new(root.path());
    let input = loose();
    let seed = describe(&input)?;
    let early = store.clone().store_originals(seed.clone(), &input)?;
    assert!(store.load()?.is_empty());
    // A bookmark update can finish between publishing the original files and accepting the result.
    let mut later = store.edit(&seed, |entry| {
        entry.last_opened = Some(50);
        let mut marks = Bookmarks::new();
        marks.add(0.25, "intro")?;
        entry.set_bookmarks(&marks);
        entry.set_visual_offset_ms(-13)?;
        Ok(())
    })?;
    assert!(!later.managed && !later.card.favorite);
    library.active = Some(later.clone());
    library.insert(later.clone());
    library.collected(early)?;
    later.managed = true;
    later.card.favorite = true;
    assert_eq!(library.active(), Some(&later));
    assert!(library.entries.contains(&later));
    assert_eq!(store.load()?, [later]);
    Ok(())
}

#[test]
fn both_phases_signal_before_the_window_accepts_the_selection() -> Result<()> {
    use super::{Event, Library, Task};
    use crate::profile::Profile;
    use crate::worker::Wake;
    use std::sync::mpsc;
    use std::time::Duration;

    let mut library = Library::load(&Profile::temporary())?;
    let (sender, receiver) = mpsc::channel();
    library.wake = Wake::Test(sender);
    let root = tempdir()?;
    let path = root.path().join("chart.txt");
    std::fs::write(&path, b"&inote_5=(120){4}1,E\n")?;
    let timeout = Duration::from_secs(10);
    library.preview(&[path])?;
    receiver.recv_timeout(timeout)?;
    let (task, result) = library.poll().context("reading must be complete")?;
    assert!(task == Task::Files);
    let Event::Identified(source, package) = result? else {
        anyhow::bail!("expected a package");
    };
    library.prepare(task, *source, package, Default::default())?;
    receiver.recv_timeout(timeout)?;
    // The wake-up carries no authority to install a chart. Cancellation wins even after publication.
    library.cancel_open();
    let (_, result) = library.poll().context("preparation must be complete")?;
    assert!(matches!(result?, Event::Cancelled));
    assert!(!library.busy() && library.active().is_none());
    Ok(())
}
