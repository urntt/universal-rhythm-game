//! Difficulty selection uses the same cancellable queue as other preview requests.

use super::*;

fn preview() -> Result<App> {
    let mut app = selection::library()?;
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("levels.txt");
    std::fs::write(
        &path,
        b"&title=Levels\n&inote_3=(120){4}1,E\n&inote_4=(120){4}2,3,E\n&inote_5=(120){4}4,5,6,E\n",
    )?;
    app.selected(&[path]);
    drain(&mut app);
    assert_eq!(level(&app)?, "advanced");
    Ok(app)
}

fn level(app: &App) -> Result<&str> {
    let id = app.model.song.as_ref().context("current song")?.player.id();
    assert_eq!(app.model.library.active().context("recent entry")?.selected, id);
    Ok(id)
}

#[test]
fn repeated_requests_cycle_from_the_pending_choice_and_only_update_history_on_success() -> Result<()> {
    let mut app = preview()?;
    app.key(KeyCode::KeyD, false);
    assert!(app.model.library.opening());
    assert_eq!(level(&app)?, "advanced");
    app.key(KeyCode::KeyD, true);
    app.key(KeyCode::KeyD, false);
    assert_eq!(level(&app)?, "advanced");
    drain(&mut app);
    assert_eq!(level(&app)?, "master");
    app.modifiers = ModifiersState::SHIFT;
    app.key(KeyCode::KeyD, false);
    app.modifiers = ModifiersState::empty();
    assert_eq!(level(&app)?, "master");
    drain(&mut app);
    assert_eq!(level(&app)?, "expert");
    Ok(())
}

#[test]
fn revisiting_the_current_level_or_pressing_escape_keeps_the_current_transport() -> Result<()> {
    let mut app = preview()?;
    app.dispatch(Action::Seek, false, Some(0.37));
    let at = |app: &App| -> Result<_> {
        let song = app.model.song.as_ref().context("active song")?;
        Ok(song.player.transport().position(app.model.audible()))
    };
    let before = at(&app)?;
    for cancel in [false, true] {
        app.key(KeyCode::KeyD, false);
        if cancel {
            app.key(KeyCode::Escape, false);
        } else {
            app.dispatch(Action::Difficulty, true, None);
        }
        assert!(!app.model.library.opening());
        drain(&mut app);
        assert_eq!(app.model.page, Page::Player);
        assert_eq!(level(&app)?, "advanced");
        assert_eq!(at(&app)?, before);
    }
    Ok(())
}

#[test]
fn leaving_the_player_or_opening_another_file_supersedes_the_difficulty() -> Result<()> {
    let mut app = preview()?;
    app.key(KeyCode::KeyD, false);
    // On the player M opens the mixer panel (D826), so leave through the settings button.
    app.dispatch(Action::Page(Page::Settings), false, None);
    drain(&mut app);
    assert_eq!(app.model.page, Page::Settings);
    assert_eq!(level(&app)?, "advanced");
    app.dispatch(Action::Page(Page::Player), false, None);
    app.key(KeyCode::KeyD, false);
    let dir = tempfile::tempdir()?;
    app.selected(&[selection::chart(dir.path(), "Later")?]);
    drain(&mut app);
    assert_eq!(app.model.song.as_ref().context("other song")?.title(), "Later");
    let entry = app
        .model
        .library
        .entries
        .iter()
        .find(|entry| entry.card.title == "Levels")
        .context("first song")?;
    assert_eq!(entry.selected, "advanced");
    Ok(())
}

#[test]
fn a_pending_level_stays_reachable_and_focus_survives_installation() -> Result<()> {
    let mut app = preview()?;
    app.ui.focus = Some(Action::Difficulty);
    // Enter opens the list of difficulties (D794). The next one is picked from it.
    app.key(KeyCode::Enter, false);
    assert_eq!(app.model.menu.map(|menu| menu.owner), Some(Action::Difficulty));
    app.key(KeyCode::ArrowDown, false);
    app.key(KeyCode::Enter, false);
    assert!(app.model.menu.is_none());
    for size in [SMALL, [960.0, 640.0]] {
        app.ui.render(&mut app.model, size)?;
        let badge = control(&app, Action::Difficulty)?.area;
        assert_eq!(
            app.ui.hit([badge.cx(), badge.cy()]).map(|hit| hit.action),
            Some(Action::Difficulty)
        );
        assert!(app.ui.scene.words.iter().any(|text| {
            text.value.contains("Expert")
                && text.value.contains('…')
                && badge.contains([text.area.cx(), text.area.cy()])
        }));
    }
    drain(&mut app);
    assert_eq!(app.ui.focus, Some(Action::Difficulty));
    assert_eq!(level(&app)?, "expert");
    Ok(())
}

#[test]
fn a_difficulty_request_supersedes_a_drop_and_a_later_touch_cannot_seek_the_new_chart() -> Result<()> {
    let mut app = preview()?;
    let now = Instant::now();
    let dir = tempfile::tempdir()?;
    app.dropped_file(selection::chart(dir.path(), "Stale")?, now);
    app.key(KeyCode::KeyD, false);
    app.poll_drop(now + DROP_WINDOW);
    assert!(app.files.is_empty() && app.dropped.is_none());
    app.model.notice = None;
    app.ui.render(&mut app.model, SMALL)?;
    let seek = control(&app, Action::Seek)?.area;
    let at = [seek.cx(), seek.cy()];
    app.touch(9, Started, at);
    assert!(app.finger.is_some());
    drain(&mut app);
    assert_eq!(level(&app)?, "expert");
    assert!(app.finger.is_none());
    app.touch(9, Ended, at);
    let song = app.model.song.as_ref().context("new chart")?;
    assert_eq!(song.player.transport().position(0.0).position, song.player.start());
    Ok(())
}

#[test]
fn a_failed_request_keeps_the_current_level_and_a_later_choice_still_works() -> Result<()> {
    let mut app = preview()?;
    app.dispatch(Action::Seek, false, Some(0.37));
    let original = app.model.song.as_ref().context("current")?;
    let at = original.player.transport().position(0.0);
    let source = original.difficulty("private-missing-id");
    app.model.library.difficulty(
        1,
        source,
        app.model.library.active().context("active")?.package.clone(),
        urg_client::audio::Loading::default(),
    )?;
    drain(&mut app);
    assert_eq!(level(&app)?, "advanced");
    assert_eq!(
        app.model
            .song
            .as_ref()
            .context("same")?
            .player
            .transport()
            .position(0.0),
        at
    );
    let notice = &app.model.notice.as_ref().context("failure")?.0;
    assert!(notice.contains("switch difficulty") && !notice.contains("private"));
    app.key(KeyCode::KeyD, false);
    drain(&mut app);
    assert_eq!(level(&app)?, "expert");
    Ok(())
}

#[test]
fn quick_selections_skip_the_extra_frame_and_repeated_input_never_extends_the_deadline() -> Result<()> {
    let mut app = preview()?;
    app.key(KeyCode::KeyD, false);
    let first = app.loading_frame.context("deferred drawing")?;
    app.key(KeyCode::KeyD, false);
    assert_eq!(app.loading_frame, Some(first));
    assert_eq!(app.poll_loading(first - LOADING_FRAME_DELAY), Some(first));
    assert_eq!(app.poll_loading(first), None);
    assert_eq!(app.loading_frame, None);
    assert_eq!(app.model.library.pending_difficulty(), Some(2));
    app.ui.render(&mut app.model, SMALL)?;
    assert!(app.ui.scene.words.iter().any(|label| label.value.contains("… Master")));
    drain(&mut app);
    assert_eq!(level(&app)?, "master");

    app.key(KeyCode::KeyD, false);
    assert!(app.loading_frame.is_some());
    drain(&mut app);
    assert_eq!(app.loading_frame, None);
    assert_eq!(level(&app)?, "advanced");
    Ok(())
}

#[test]
fn cancellation_seeking_and_playing_never_wait_for_a_loading_frame() -> Result<()> {
    let mut app = preview()?;
    app.key(KeyCode::KeyV, false);
    assert!(app.loading_frame.is_some());
    app.key(KeyCode::KeyV, false);
    assert!(app.loading_frame.is_none());
    app.key(KeyCode::KeyD, false);
    app.key(KeyCode::Escape, false);
    assert!(app.loading_frame.is_none());
    app.key(KeyCode::KeyD, false);
    app.dispatch(Action::Seek, false, Some(0.25));
    assert!(app.loading_frame.is_none());
    app.key(KeyCode::Escape, false);
    let at = app.model.audible();
    app.model.song.as_mut().context("active")?.player.play(at);
    app.key(KeyCode::KeyD, false);
    assert!(app.model.is_playing());
    assert!(app.loading_frame.is_none());
    app.key(KeyCode::Escape, false);
    drain(&mut app);
    assert_eq!(level(&app)?, "advanced");
    Ok(())
}
