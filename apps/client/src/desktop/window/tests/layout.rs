//! Interactive layout preparation must not take ownership of the live transport.

use super::*;
use crate::song::Song;
use crate::{Field, Language};

fn preview() -> Result<App> {
    let mut app = selection::library()?;
    let root = tempfile::tempdir()?;
    app.selected(&[selection::chart(root.path(), "View")?]);
    drain(&mut app);
    assert_eq!(app.model.page, Page::Player);
    Ok(app)
}

fn song(app: &App) -> Result<&Song> {
    app.model.song.as_ref().context("preview")
}

#[test]
fn uncached_layout_waits_for_publication_and_keeps_seeks_made_while_loading() -> Result<()> {
    let mut app = preview()?;
    app.key(KeyCode::KeyV, false);
    assert_eq!(song(&app)?.player.view().field(), PlayfieldKind::Ring);
    app.dispatch(Action::Seek, false, Some(0.75));
    let position = song(&app)?.player.transport().position(app.model.audible());
    assert!(position.position > 0.0);
    let until = Instant::now() + Duration::from_secs(10);
    while song(&app)?.player.view().field() != PlayfieldKind::Lines {
        app.poll_model();
        assert!(Instant::now() < until);
        std::thread::yield_now();
    }
    assert_eq!(song(&app)?.player.transport().position(app.model.audible()), position);
    assert!(!app.model.is_playing());
    assert!(song(&app)?.player.view().report().is_some());
    app.key(KeyCode::KeyV, false);
    assert_eq!(song(&app)?.player.view().field(), PlayfieldKind::Ring);
    app.key(KeyCode::KeyV, false);
    assert_eq!(song(&app)?.player.view().field(), PlayfieldKind::Lines);
    Ok(())
}

#[test]
fn pending_layout_is_visible_beside_the_active_view_in_small_windows() -> Result<()> {
    let mut app = preview()?;
    let target = Action::Switch(Field::Lines);
    app.dispatch(target, false, None);
    for (language, label) in [(Language::English, "Loading"), (Language::Chinese, "准备中")] {
        app.model.settings.language = language;
        for (size, expected) in [(SMALL, "…"), ([960.0, 640.0], label)] {
            for focus in [None, Some(Action::Seek), Some(target)] {
                app.ui.focus = focus;
                app.ui.render(&mut app.model, size)?;
                control(&app, Action::Switch(Field::Ring))?;
                let area = control(&app, target)?.area;
                let center = [area.cx(), area.cy()];
                assert_eq!(app.ui.hit(center).map(|hit| hit.action), Some(target));
                assert!(
                    app.ui
                        .scene
                        .words
                        .iter()
                        .any(|word| { word.value == expected && area.contains([word.area.cx(), word.area.cy()]) })
                );
            }
        }
    }
    Ok(())
}

#[test]
fn repeated_shortcuts_and_pointer_choices_change_only_the_requested_target() -> Result<()> {
    let mut app = preview()?;
    app.key(KeyCode::KeyV, false);
    app.dispatch(Action::Switch(Field::Lines), false, None);
    assert_eq!(app.model.requested_layout(), Some(Field::Lines));
    app.key(KeyCode::KeyV, false);
    assert_eq!(app.model.requested_layout(), None);
    assert!(app.model.layout_busy());
    app.model.wait_for_layout();
    assert_eq!(song(&app)?.player.view().field(), PlayfieldKind::Ring);
    app.key(KeyCode::KeyV, false);
    app.dispatch(Action::Switch(Field::Ring), false, None);
    assert!(app.model.requested_layout().is_none());
    app.key(KeyCode::KeyV, false);
    app.model.wait_for_layout();
    assert_eq!(song(&app)?.player.view().field(), PlayfieldKind::Lines);
    assert!(app.model.requested_layout().is_none());
    Ok(())
}

#[test]
fn completed_layout_does_not_navigate_away_from_settings_or_restart_playback() -> Result<()> {
    let mut app = preview()?;
    app.key(KeyCode::KeyV, false);
    app.key(KeyCode::KeyM, false);
    assert_eq!(app.model.page, Page::Settings);
    app.ui.render(&mut app.model, SMALL)?;
    app.key(KeyCode::Tab, false);
    let focus = app.ui.focus.context("focus in settings")?;
    let until = Instant::now() + Duration::from_secs(10);
    while app.model.layout_busy() {
        app.poll_model();
        assert!(Instant::now() < until);
        std::thread::yield_now();
    }
    assert_eq!(app.model.page, Page::Settings);
    assert_eq!(app.ui.focus, Some(focus));
    app.key(KeyCode::Escape, false);
    assert!(app.ui.focus.is_none());
    assert_eq!(app.model.page, Page::Settings);
    app.key(KeyCode::Escape, false);
    assert_eq!(app.model.page, Page::Player);
    assert!(!app.model.is_playing());
    assert_eq!(song(&app)?.player.view().field(), PlayfieldKind::Lines);
    Ok(())
}

#[test]
fn installing_another_difficulty_retires_the_old_result_and_accepts_a_fresh_request() -> Result<()> {
    let mut app = selection::library()?;
    let root = tempfile::tempdir()?;
    let path = root.path().join("levels.txt");
    std::fs::write(&path, b"&title=Views\n&inote_4=(120){4}1,E\n&inote_5=(120){4}2,3,4,E\n")?;
    app.selected(&[path]);
    drain(&mut app);
    let first = song(&app)?.player.id().to_owned();
    app.key(KeyCode::KeyV, false);
    app.key(KeyCode::KeyD, false);
    drain(&mut app);
    assert_ne!(song(&app)?.player.id(), first);
    assert!(app.model.requested_layout().is_none());
    app.model.wait_for_layout();
    assert_eq!(song(&app)?.player.view().field(), PlayfieldKind::Ring);
    app.key(KeyCode::KeyV, false);
    app.key(KeyCode::KeyD, false);
    drain(&mut app);
    assert_eq!(song(&app)?.player.id(), first);
    let count = song(&app)?.player.view().notes().spans().len();
    app.key(KeyCode::KeyV, false);
    assert_eq!(app.model.requested_layout(), Some(Field::Lines));
    app.model.wait_for_layout();
    let song = song(&app)?;
    assert_eq!(song.player.id(), first);
    assert_eq!(song.player.view().field(), PlayfieldKind::Lines);
    assert_eq!(song.player.view().notes().spans().len(), count);
    assert_eq!(song.density, song.player.view().notes().density(song.bucket));
    Ok(())
}

#[test]
fn a_paused_layout_can_finish_on_its_first_notification_without_another_tick() -> Result<()> {
    let mut app = preview()?;
    let (send, wakeups) = std::sync::mpsc::channel();
    app.model.wake_on_completion(crate::worker::Wake::Test(send));
    app.key(KeyCode::KeyV, false);
    wakeups.recv_timeout(Duration::from_secs(10))?;
    assert!(app.model.layout_busy());
    assert_eq!(song(&app)?.player.view().field(), PlayfieldKind::Ring);
    app.poll_model();
    assert!(!app.model.layout_busy());
    assert_eq!(song(&app)?.player.view().field(), PlayfieldKind::Lines);
    app.key(KeyCode::KeyV, false);
    assert_eq!(song(&app)?.player.view().field(), PlayfieldKind::Ring);
    assert!(!app.model.layout_busy());
    assert!(wakeups.try_recv().is_err());
    Ok(())
}
