//! Interactive file opens cross the worker boundary even when the source is a tiny chart.

use super::selection::{chart, library};
use super::*;

fn active(app: &App) -> Result<&str> {
    Ok(&app.model.song.as_ref().context("active chart")?.input.name)
}

#[test]
fn selecting_files_defers_the_first_preview_and_history_until_publication() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut app = library()?;
    let entries = app.model.library.entries.len();
    app.selected(&[chart(dir.path(), "First")?]);
    assert_eq!(app.model.page, Page::Library);
    assert!(app.model.song.is_none());
    assert_eq!(app.model.library.entries.len(), entries);
    assert!(app.model.library.busy());
    app.ui.render(&mut app.model, [960.0, 640.0])?;
    assert!(app.ui.scene.words.iter().any(|label| label.value == "Opening…"));
    for size in [SMALL, [960.0, 640.0]] {
        app.ui.render(&mut app.model, size)?;
        control(&app, Action::Open)?;
        control(&app, Action::Page(Page::Settings))?;
    }
    drain(&mut app);
    assert_eq!(active(&app)?, "First.txt");
    assert_eq!(app.model.library.entries.len(), entries + 1);
    Ok(())
}

#[test]
fn navigation_during_a_read_leaves_the_old_preview_and_history_untouched() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut app = library()?;
    app.selected(&[chart(dir.path(), "Playing")?]);
    drain(&mut app);
    let entries = app.model.library.entries.clone();
    app.selected(&[chart(dir.path(), "Abandoned")?]);
    app.dispatch(Action::Page(Page::Settings), false, None);
    drain(&mut app);
    assert_eq!(app.model.page, Page::Settings);
    assert_eq!(active(&app)?, "Playing.txt");
    assert_eq!(app.model.library.entries, entries);
    app.key(KeyCode::Escape, false);
    assert_eq!(app.model.page, Page::Player);
    Ok(())
}

#[test]
fn the_next_drop_supersedes_the_previous_open_before_all_attachments_arrive() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut app = library()?;
    let now = Instant::now();
    app.selected(&[chart(dir.path(), "Stale")?]);
    app.dropped_file(chart(dir.path(), "New")?, now);
    drain(&mut app);
    assert!(app.model.song.is_none());
    app.dropped_file(chart(dir.path(), "Second")?, now + DROP_WINDOW / 2);
    app.poll_drop(now + DROP_WINDOW * 2);
    drain(&mut app);
    assert_eq!(app.model.page, Page::Library);
    assert!(
        app.model
            .notice
            .as_ref()
            .is_some_and(|(s, _)| s.contains("Choose one chart"))
    );
    assert!(app.model.library.active().is_none());
    Ok(())
}

#[test]
fn a_failed_replacement_preserves_keyboard_focus_and_retry_discards_the_stale_error() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut app = library()?;
    app.selected(&[chart(dir.path(), "Previous")?]);
    drain(&mut app);
    app.ui.focus = Some(Action::Open);
    let gone = dir.path().join("moved.txt");
    app.selected(std::slice::from_ref(&gone));
    assert!(app.model.library.busy());
    drain(&mut app);
    assert_eq!(active(&app)?, "Previous.txt");
    assert_eq!(app.ui.focus, Some(Action::Open));
    let error = &app.model.notice.as_ref().context("read error")?.0;
    assert!(error.contains("Choose one chart"));
    assert!(!error.contains("moved.txt"));
    app.selected(&[gone]);
    app.selected(&[chart(dir.path(), "Ignored")?]);
    app.selected(&[chart(dir.path(), "Final")?]);
    drain(&mut app);
    assert_eq!(active(&app)?, "Final.txt");
    assert_eq!(app.ui.focus, None);
    assert!(
        !app.model
            .library
            .entries
            .iter()
            .any(|entry| entry.card.title == "Ignored")
    );
    assert!(
        !app.model
            .notice
            .as_ref()
            .is_some_and(|(s, _)| s.contains("Choose one chart"))
    );
    Ok(())
}

#[test]
fn a_repeat_open_remembers_the_selected_difficulty() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut app = library()?;
    let path = chart(dir.path(), "Multiple")?;
    std::fs::write(&path, b"&title=Multiple\n&inote_4=(120){4}1,E\n&inote_5=(120){4}2,E\n")?;
    app.selected(std::slice::from_ref(&path));
    drain(&mut app);
    app.dispatch(Action::Difficulty, false, None);
    drain(&mut app);
    let id = app.model.song.as_ref().context("song")?.player.id().to_owned();
    app.selected(&[chart(dir.path(), "Other")?]);
    drain(&mut app);
    app.selected(&[path]);
    assert_eq!(active(&app)?, "Other.txt");
    drain(&mut app);
    assert_eq!(app.model.song.as_ref().context("reopened")?.player.id(), id);
    Ok(())
}

#[test]
fn escape_can_cancel_a_drop_even_before_the_attachments_have_settled() -> Result<()> {
    let mut app = library()?;
    let dir = tempfile::tempdir()?;
    let now = Instant::now();
    app.dropped_file(chart(dir.path(), "Dropped")?, now);
    app.key(KeyCode::Escape, false);
    app.poll_drop(now + DROP_WINDOW);
    drain(&mut app);
    assert!(app.model.library.active().is_none());
    assert_eq!(app.model.page, Page::Library);
    Ok(())
}

// No artwork or audio jobs are active on the empty settings page. Its first update
// consumes the identified input and starts scene preparation, even for a tiny file.
fn prepare(path: PathBuf) -> Result<App> {
    let mut app = settings()?;
    app.selected(&[path]);
    let deadline = Instant::now() + Duration::from_secs(10);
    while app.model.poll() == Update::Idle {
        assert!(Instant::now() < deadline);
        std::thread::yield_now();
    }
    assert!(app.model.library.opening());
    assert_eq!(app.model.page, Page::Settings);
    assert!(app.model.song.is_none());
    Ok(app)
}

#[test]
fn escape_discards_the_prepared_song_and_queued_choice_without_leaving_the_page() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut app = prepare(chart(dir.path(), "Prepared")?)?;
    app.selected(&[chart(dir.path(), "Queued")?]);
    app.ui.focus = Some(Action::Open);
    app.key(KeyCode::Escape, false);
    assert!(!app.model.library.opening());
    drain(&mut app);
    assert!(app.model.library.active().is_none());
    assert_eq!(app.model.page, Page::Settings);
    assert_eq!(app.ui.focus, Some(Action::Open));
    assert!(app.model.notice.is_none());
    Ok(())
}

#[test]
fn an_audio_loading_change_during_preparation_applies_to_the_new_player() -> Result<()> {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets/songs/unary/Unary.pez");
    let mut app = prepare(path)?;
    for _ in 0..2 {
        app.dispatch(Action::Adjust(Setting::MusicLoading), false, None);
    }
    drain(&mut app);
    assert_eq!(active(&app)?, "Unary.pez");
    let song = app.model.song.as_ref().context("player")?;
    assert_eq!(
        song.audio.as_ref().context("music")?.status(),
        urg_client::audio::LoadStatus::Cached
    );
    Ok(())
}

#[test]
fn a_failed_parse_does_not_replace_the_playing_song_or_its_keyboard_return_point() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut app = library()?;
    app.selected(&[chart(dir.path(), "Previous")?]);
    drain(&mut app);
    let entries = app.model.library.entries.clone();
    app.output_return = Some(OutputReturn::Pointer);
    let invalid = dir.path().join("invalid.pez");
    std::fs::write(&invalid, b"not a chart")?;
    app.selected(&[invalid]);
    drain(&mut app);
    assert_eq!(active(&app)?, "Previous.txt");
    assert_eq!(app.model.library.entries, entries);
    app.key(KeyCode::Escape, false);
    assert_eq!(app.model.page, Page::Convert);
    Ok(())
}

#[test]
fn an_oversize_selection_reports_the_shared_limit_in_the_current_language() -> Result<()> {
    use urg_client::choices::CHOICES;

    let dir = tempfile::tempdir()?;
    let path = dir.path().join("oversized.txt");
    std::fs::File::create(&path)?.set_len(CHOICES.max_open_bytes() + 1)?;
    let mut app = library()?;
    for (language, expected) in [
        (crate::Language::English, "Choose files totaling at most"),
        (crate::Language::Chinese, "所选文件合计不能超过"),
    ] {
        app.model.settings.language = language;
        app.selected(std::slice::from_ref(&path));
        drain(&mut app);
        let text = &app.model.notice.as_ref().context("over-limit error")?.0;
        assert_eq!(text, &format!("{expected} {} MiB", CHOICES.max_open_mib));
        assert!(app.model.song.is_none());
    }
    Ok(())
}
