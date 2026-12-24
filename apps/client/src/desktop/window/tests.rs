//! Exercise actual app routing without creating a window or opening an OS dialog.

use anyhow::Context;
use clap::Parser;
use winit::event::TouchPhase::{Cancelled, Ended, Moved, Started};

use super::*;
use crate::Options;

const SMALL: [f32; 2] = [320.0, 280.0];

fn settings() -> Result<App> {
    let mut model = Model::new(&Options::try_parse_from(["urg-player", "--language", "en"])?)?;
    model.apply(Action::Page(Page::Settings), false, None)?;
    let mut app = App::new(model, [320, 280], false);
    app.ui.render(&mut app.model, SMALL)?;
    Ok(app)
}

fn control(app: &App, action: Action) -> Result<Hit> {
    app.ui
        .hits
        .iter()
        .find(|h| h.action == action)
        .copied()
        .context("visible control")
}

fn center(app: &App, key: Setting) -> Result<[f32; 2]> {
    let rect = control(app, Action::Adjust(key))?.area;
    Ok([rect.cx(), rect.cy()])
}

#[test]
fn dragging_up_from_a_button_scrolls_without_activating_it() -> Result<()> {
    let mut app = settings()?;
    let [x, y] = center(&app, Setting::Theme)?;
    app.touch(1, Started, [x, y]);
    app.touch(1, Moved, [x, y - 50.0]);
    app.touch(1, Ended, [x, y - 72.0]);
    assert_eq!(app.model.settings_scroll, 72.0);
    assert!(!app.model.settings.light);
    Ok(())
}

#[test]
fn tap_commits_only_on_release_and_only_for_the_first_finger() -> Result<()> {
    let mut app = settings()?;
    let pos = center(&app, Setting::Theme)?;
    app.touch(1, Started, pos);
    app.touch(2, Started, pos);
    app.touch(2, Ended, pos);
    assert!(!app.model.settings.light);
    app.touch(1, Ended, [pos[0] + 2.0, pos[1] - 3.0]);
    assert!(app.model.settings.light);
    assert!(app.ui.mouse.is_none());
    Ok(())
}

#[test]
fn cancelled_or_interrupted_contact_never_activates_a_button() -> Result<()> {
    let mut app = settings()?;
    let pos = center(&app, Setting::Theme)?;
    app.touch(5, Started, pos);
    app.touch(5, Cancelled, pos);
    assert!(!app.model.settings.light);
    app.touch(6, Started, pos);
    app.interrupted();
    app.touch(6, Ended, pos);
    assert!(!app.model.settings.light);
    Ok(())
}

#[test]
fn tab_reveals_offscreen_settings_in_both_directions() -> Result<()> {
    let mut app = settings()?;
    for reverse in [false, true] {
        app.modifiers = if reverse {
            ModifiersState::SHIFT
        } else {
            ModifiersState::empty()
        };
        let mut visited = Vec::new();
        app.ui.focus = None;
        for _ in 0..40 {
            app.key(KeyCode::Tab, false);
            app.ui.render(&mut app.model, SMALL)?;
            let focus = app.ui.focus.context("focus")?;
            control(&app, focus)?;
            if visited.contains(&focus) {
                break;
            }
            visited.push(focus);
        }
        assert!(visited.contains(&Action::Adjust(Setting::Density)));
        assert!(visited.contains(&Action::Adjust(Setting::Language)));
    }
    Ok(())
}

#[test]
fn vertical_motion_over_a_slider_does_not_change_the_volume() -> Result<()> {
    let mut app = settings()?;
    app.model.settings_scroll = 180.0;
    app.ui.render(&mut app.model, SMALL)?;
    let [x, y] = center(&app, Setting::Music)?;
    let volume = app.model.settings.controls.music;
    app.touch(1, Started, [x, y]);
    app.touch(1, Moved, [x - 2.0, y - 20.0]);
    app.touch(1, Ended, [x + 8.0, y - 35.0]);
    assert_eq!(app.model.settings_scroll, 215.0);
    assert_eq!(app.model.settings.controls.music, volume);
    Ok(())
}

#[test]
fn a_horizontal_drag_captures_the_slider_until_release() -> Result<()> {
    let mut app = settings()?;
    app.model.settings_scroll = 180.0;
    app.ui.render(&mut app.model, SMALL)?;
    let hit = control(&app, Action::Adjust(Setting::Music))?;
    let [x, y] = center(&app, Setting::Music)?;
    app.touch(1, Started, [x, y]);
    app.touch(1, Moved, [hit.area.x - 10.0, y]);
    assert_eq!(app.model.settings.controls.music, 0.0);
    app.touch(1, Ended, [hit.area.right() + 20.0, y + 90.0]);
    assert_eq!(app.model.settings.controls.music, 1.0);
    assert_eq!(app.model.settings_scroll, 180.0);
    app.touch(2, Started, [x, y]);
    app.touch(2, Ended, [x, y]);
    assert_eq!(app.model.settings.controls.music, 0.5);
    Ok(())
}

#[test]
fn a_swipe_that_returns_to_its_start_is_not_a_tap() -> Result<()> {
    let mut app = settings()?;
    let [x, y] = center(&app, Setting::Theme)?;
    app.touch(1, Started, [x, y]);
    app.touch(1, Moved, [x, y - 22.0]);
    app.touch(1, Ended, [x, y]);
    assert_eq!(app.model.settings_scroll, 0.0);
    app.touch(2, Started, [x, y]);
    app.touch(2, Moved, [x + 50.0, y]);
    app.touch(2, Ended, [x, y]);
    assert!(!app.model.settings.light);
    Ok(())
}

#[test]
fn a_tap_cannot_activate_a_replacement_button() -> Result<()> {
    let mut app = settings()?;
    let pos = center(&app, Setting::Theme)?;
    app.touch(1, Started, pos);
    app.model.settings_scroll = 48.0;
    app.ui.render(&mut app.model, SMALL)?;
    let auto = app.model.settings.auto;
    app.touch(1, Ended, pos);
    assert_eq!(app.model.settings.auto, auto);
    assert!(!app.model.settings.light);
    Ok(())
}

#[test]
fn the_keyboard_can_reach_both_scroll_extremes() -> Result<()> {
    let mut app = settings()?;
    app.key(KeyCode::End, false);
    assert_eq!(app.model.settings_scroll, app.ui.scroll_limit);
    app.key(KeyCode::Home, false);
    assert_eq!(app.model.settings_scroll, 0.0);
    Ok(())
}

#[test]
fn a_scrub_is_live_from_first_contact_and_never_switches_controls() -> Result<()> {
    let model = Model::new(&Options::try_parse_from(["urg-player", "--demo", "adx"])?)?;
    let mut app = App::new(model, [800, 500], false);
    app.ui.render(&mut app.model, [800.0, 500.0])?;
    let timeline = control(&app, Action::Seek)?.area;
    let at = |app: &App| -> Result<f64> {
        Ok(app
            .model
            .song
            .as_ref()
            .context("song")?
            .player
            .transport()
            .position(app.model.audible())
            .position)
    };
    let [start, end] = app.model.timeline;
    app.touch(1, Started, [timeline.cx(), timeline.cy()]);
    assert!((at(&app)? - (start + end) / 2.0).abs() < 0.001);
    app.touch(1, Moved, [timeline.x - 25.0, timeline.cy() - 80.0]);
    assert_eq!(at(&app)?, start);
    app.touch(1, Ended, [timeline.right() + 25.0, 0.0]);
    assert_eq!(at(&app)?, end);
    assert_eq!(app.model.page, Page::Player);
    assert!(!app.model.is_playing());
    Ok(())
}

#[test]
fn a_vertical_swipe_can_start_in_the_converter() -> Result<()> {
    let model = Model::new(&Options::try_parse_from(["urg-player", "--convert"])?)?;
    let mut app = App::new(model, [320, 280], false);
    app.ui.render(&mut app.model, SMALL)?;
    let pos = [120.0, 230.0];
    app.touch(7, Started, pos);
    app.touch(7, Ended, [pos[0], pos[1] - 65.0]);
    assert_eq!(app.model.studio.scroll, 65.0);
    assert!(app.model.studio.task().is_none());
    assert!(app.model.studio.input.is_none());
    Ok(())
}
