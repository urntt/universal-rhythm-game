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
fn a_music_warning_shares_the_track_slot_and_leaves_the_view_switch_reachable() -> Result<()> {
    use crate::scene::Layer;
    let mut app = preview()?;
    let target = Action::Switch(Field::Lines);
    app.dispatch(target, false, None);
    for (language, music, chart) in [
        (Language::English, "No music", "Chart ready"),
        (Language::Chinese, "音乐不可用", "仍可看谱"),
    ] {
        app.model.settings.language = language;
        for size in [SMALL, [320.0, 720.0], [960.0, 280.0], [940.0, 500.0]] {
            app.ui.focus = Some(target);
            app.ui.render(&mut app.model, size)?;
            let card = control(&app, Action::DismissNotice)?.area;
            assert_eq!(
                app.ui
                    .hits
                    .iter()
                    .filter(|hit| hit.action == Action::DismissNotice)
                    .count(),
                1
            );
            for other in app.ui.hits.iter().filter(|hit| hit.action != Action::DismissNotice) {
                let overlap = card.intersection(other.area);
                assert_eq!(overlap.w * overlap.h, 0.0, "{:?} at {size:?}", other.action);
            }
            let game = app
                .ui
                .scene
                .layers
                .iter()
                .find_map(|layer| match layer {
                    Layer::Stage(rect, _) => Some(*rect),
                    _ => None,
                })
                .context("game")?;
            if size == [940.0, 500.0] {
                assert!(card.right() < game.cx() - game.h / 2.0);
            } else {
                let overlap = card.intersection(game);
                assert_eq!(overlap.w * overlap.h, 0.0, "{size:?}");
            }
            if size == SMALL {
                for expected in [music, chart] {
                    assert!(
                        app.ui
                            .scene
                            .words
                            .iter()
                            .any(|word| word.value == expected && card.contains([word.area.cx(), word.area.cy()])),
                        "{expected}"
                    );
                }
            }
            let switch = control(&app, target)?.area;
            assert_eq!(
                app.ui.hit([switch.cx(), switch.cy()]).map(|hit| hit.action),
                Some(target)
            );
        }
    }
    Ok(())
}

#[test]
fn dismissing_a_music_warning_restores_the_title_without_moving_controls() -> Result<()> {
    for touch in [true, false] {
        let mut app = preview()?;
        app.ui.focus = Some(Action::Seek);
        app.ui.render(&mut app.model, SMALL)?;
        let card = control(&app, Action::DismissNotice)?.area;
        let at = [card.cx(), card.cy()];
        let view = control(&app, Action::Switch(Field::Lines))?.area;
        assert!(!app.ui.scene.words.iter().any(|w| w.value == "View"));
        if touch {
            app.touch(4, Started, at);
            app.touch(4, Ended, at);
        } else {
            app.ui.mouse = Some(at);
            app.press(false);
        }
        assert!(app.model.notice.is_none());
        assert_eq!(app.ui.focus, Some(Action::Seek));
        app.ui.render(&mut app.model, SMALL)?;
        let after = control(&app, Action::Switch(Field::Lines))?.area;
        assert_eq!([view.cx(), view.cy()], [after.cx(), after.cy()]);
        assert!(app.ui.scene.words.iter().any(|w| w.value == "View"));
        assert!(app.ui.hit(at).is_none());
    }
    Ok(())
}

#[test]
fn all_skipped_media_remain_readable_in_diagnostics_after_dismissal() -> Result<()> {
    let mut app = selection::library()?;
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/samples/rpe/features");
    app.model.open_and_wait(&[root.join("chart.json")])?;
    app.ui.render(&mut app.model, SMALL)?;
    for expected in ["No music", "No artwork", "Chart ready"] {
        assert!(app.ui.scene.words.iter().any(|w| w.value == expected), "{expected}");
    }
    let song = app.model.song.as_mut().context("RPE")?;
    song.movie = Some(crate::movie::Movie::new(std::sync::Arc::from(&b"bad"[..]), false));
    song.issues.video = Some(crate::movie::Issue::Timeout);
    let details = song.issues.message(Language::English).context("combined warning")?;
    let (message, expiry) = app.model.notice.as_mut().context("media warning")?;
    *message = details;
    let original_expiry = expiry.at;
    app.model.settings.video = false;
    app.ui.render(&mut app.model, SMALL)?;
    let (remaining, expiry) = app.model.notice.as_mut().context("other media")?;
    assert!(remaining.contains("Artwork") && !remaining.contains("Video"));
    assert_eq!(expiry.at, original_expiry);
    expiry.at = 0.0;
    app.model.poll();
    assert!(app.model.notice.is_none());
    app.model.page = Page::Diagnostics;
    for (language, expected) in [
        (
            Language::English,
            "Music unavailable. Chart preview still works. Artwork unavailable.",
        ),
        (Language::Chinese, "音乐不可用，仍可看谱。曲绘不可用。"),
    ] {
        app.model.settings.language = language;
        app.ui.render(&mut app.model, [1280.0, 980.0])?;
        let labels = app.ui.scene.words.iter().map(|w| w.value.as_str()).collect::<String>();
        assert!(labels.replace(' ', "").contains(&expected.replace(' ', "")), "{labels}");
        assert!(!labels.contains("chart.json"));
    }
    Ok(())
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
    app.dispatch(Action::Page(Page::Settings), false, None);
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
