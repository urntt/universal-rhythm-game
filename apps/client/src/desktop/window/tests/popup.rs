//! The Mixer & sync and View options panels over the player (D826).

use super::*;
use crate::model::{Popup, Speed};

const SIZE: [f32; 2] = [1280.0, 800.0];

fn player() -> Result<App> {
    let model = Model::new(&Options::try_parse_from([
        "urg-player",
        "--demo",
        "adx",
        "--language",
        "en",
    ])?)?;
    let mut app = App::new(model, [1280, 800]);
    app.ui.render(&mut app.model, SIZE)?;
    Ok(app)
}

fn tap(app: &mut App, id: u64, action: Action) -> Result<()> {
    app.ui.render(&mut app.model, SIZE)?;
    let area = control(app, action)?.area;
    app.touch(id, Started, [area.cx(), area.cy()]);
    app.touch(id, Ended, [area.cx(), area.cy()]);
    app.ui.render(&mut app.model, SIZE)
}

fn shows(app: &App, word: &str) -> bool {
    app.ui.scene.words.iter().any(|w| w.value == word)
}

#[test]
fn the_panels_open_over_the_playing_chart_and_close_without_stopping_it() -> Result<()> {
    let mut app = player()?;
    app.key(KeyCode::Space, false);
    assert!(app.model.is_playing());
    tap(&mut app, 1, Action::Popup(Popup::View))?;
    assert_eq!(app.model.popup, Some(Popup::View));
    for word in ["View options", "Zoom timeline", "Ring speed"] {
        assert!(shows(&app, word), "{word}");
    }
    // The shortcut button follows the last conversion choice, regardless of the number of view settings.
    app.scroll(app.ui.scroll_limit);
    app.ui.render(&mut app.model, SIZE)?;
    for word in ["Touches on the line", "Slide → Falling", "Replace path", "Shortcuts"] {
        assert!(shows(&app, word), "{word}");
    }
    control(&app, Action::Shortcuts)?;
    assert!(app.model.is_playing(), "opening the panel leaves the chart playing");
    // On the right, as the user chose, leaving the ring of a 1280-pixel window in view (D829).
    let card = control(&app, Action::CloseMenu)?.area;
    assert_eq!(card.right(), SIZE[0] - 18.0);
    assert!(card.x >= SIZE[0] * 0.5 + 0.29 * SIZE[1], "{card:?}");
    // A notice moves off the card rather than cover its controls.
    app.model.tell("A notice");
    app.ui.render(&mut app.model, SIZE)?;
    let card = control(&app, Action::CloseMenu)?.area;
    let notice = control(&app, Action::DismissNotice)?.area;
    let overlap = notice.intersection(card);
    assert!(overlap.w <= 0.0 || overlap.h <= 0.0, "{notice:?} {card:?}");
    // A click beside the card closes the panel and nothing under it.
    app.touch(2, Started, [8.0, 400.0]);
    app.touch(2, Ended, [8.0, 400.0]);
    assert_eq!(app.model.popup, None);
    assert_eq!(app.model.page, Page::Player);
    assert!(app.model.is_playing());
    // M opens the other panel, and Esc closes it.
    app.key(KeyCode::KeyM, false);
    assert_eq!(app.model.popup, Some(Popup::Mixer));
    app.ui.render(&mut app.model, SIZE)?;
    for word in [
        "Mixer & sync",
        "Music",
        "Hit sounds",
        "Timing guide",
        "Visual offset",
        "Timing calibration",
    ] {
        assert!(shows(&app, word), "{word}");
    }
    app.key(KeyCode::Escape, false);
    assert_eq!(app.model.popup, None);
    assert!(app.model.is_playing());
    // Its own button closes it too, and opening one panel closes the other.
    tap(&mut app, 3, Action::Popup(Popup::Mixer))?;
    tap(&mut app, 4, Action::Popup(Popup::Mixer))?;
    assert_eq!(app.model.popup, None);
    app.key(KeyCode::KeyM, false);
    app.ui.render(&mut app.model, SIZE)?;
    app.model.apply(Action::Popup(Popup::View), false, None)?;
    assert_eq!(app.model.popup, Some(Popup::View));
    Ok(())
}

#[test]
fn grouped_audio_controls_stay_above_the_toolbar_and_scroll_into_reach() -> Result<()> {
    use urg_library::local::HitGroup;
    let mut app = player()?;
    let open = Action::Popup(Popup::Mixer);
    let trigger = control(&app, open)?.area;
    tap(&mut app, 1, open)?;
    let card = control(&app, Action::CloseMenu)?.area;
    assert!(card.bottom() <= trigger.y, "{card:?} and {trigger:?}");
    app.scroll(app.ui.scroll_limit);
    app.ui.render(&mut app.model, SIZE)?;
    for group in HitGroup::ALL {
        let action = Setting::HitLevel(group);
        let slider = control(&app, Action::Adjust(action))?;
        assert!(slider.fraction(slider.area.cx()).is_some());
        control(&app, Action::Scope(action))?;
    }
    let level = Setting::HitLevel(HitGroup::Touch);
    tap(&mut app, 2, Action::Scope(level))?;
    let slider = control(&app, Action::Adjust(level))?.area;
    let point = [slider.x + 0.75 * slider.w, slider.cy()];
    app.touch(3, Started, point);
    app.touch(3, Ended, point);
    assert_eq!(app.model.view_settings().hit_levels.get(HitGroup::Touch), Some(150));
    assert_eq!(app.model.settings.hit_levels.get(HitGroup::Touch), None);
    tap(&mut app, 4, open)?;
    assert_eq!(app.model.popup, None);
    Ok(())
}

#[test]
fn the_panel_rows_are_the_settings_rows_and_change_the_same_values() -> Result<()> {
    let mut app = player()?;
    tap(&mut app, 1, Action::Popup(Popup::Mixer))?;
    let slider = control(&app, Action::Adjust(Setting::Music))?.area;
    app.touch(2, Started, [slider.right() - 1.0, slider.cy()]);
    app.touch(2, Ended, [slider.right() - 1.0, slider.cy()]);
    assert!(app.model.settings.controls.music > 0.99);
    assert_eq!(app.model.popup, Some(Popup::Mixer), "a slider leaves the panel open");
    // The calibration button leaves the player for its page and takes the panel with it.
    tap(&mut app, 3, Action::Page(Page::Calibration))?;
    assert_eq!(app.model.page, Page::Calibration);
    assert_eq!(app.model.popup, None);
    app.model.apply(Action::Page(Page::Player), false, None)?;
    // A typed note speed keeps its field while the panel is open.
    tap(&mut app, 4, Action::Popup(Popup::View))?;
    tap(&mut app, 5, Action::EditSpeed(Speed::Ring))?;
    assert_eq!(app.ui.focus, Some(Action::EditSpeed(Speed::Ring)));
    type_in(&mut app, "8.5");
    app.keyboard(KeyCode::Enter, None, false);
    assert_eq!(app.model.settings.ring_speed, 8.5);
    assert_eq!(app.model.popup, Some(Popup::View));
    // The zoom row is a list, like the web player's, while the zoom button steps.
    tap(&mut app, 6, Action::Adjust(Setting::Zoom))?;
    assert!(app.model.menu.is_some());
    for word in ["1×", "2×", "4×", "8×", "16×"] {
        assert!(shows(&app, word), "{word}");
    }
    tap(&mut app, 7, Action::Pick(2))?;
    assert_eq!(app.model.zoom, 4.0);
    assert_eq!(app.model.popup, Some(Popup::View));
    app.model.apply(Action::Zoom, false, None)?;
    assert_eq!(app.model.zoom, 8.0);
    app.model.apply(Action::Zoom, true, None)?;
    assert_eq!(app.model.zoom, 4.0);
    Ok(())
}

#[test]
fn the_panel_moves_the_keyboard_focus_onto_its_own_controls() -> Result<()> {
    let mut app = player()?;
    app.ui.focus = Some(Action::Toggle);
    tap(&mut app, 1, Action::Popup(Popup::View))?;
    assert_eq!(app.ui.focus, None);
    app.key(KeyCode::Tab, false);
    app.ui.render(&mut app.model, SIZE)?;
    let focus = app.ui.focus.context("a focused control")?;
    let card = control(&app, Action::CloseMenu)?.area;
    let area = app
        .ui
        .hits
        .iter()
        .rev()
        .find(|hit| hit.action == focus)
        .context("the focused control")?
        .area;
    assert!(card.contains([area.cx(), area.cy()]), "{focus:?} is on the panel");
    Ok(())
}

#[test]
fn view_section_jumps_move_focus_and_follow_the_live_window_size() -> Result<()> {
    let mut app = player()?;
    tap(&mut app, 1, Action::Popup(Popup::View))?;
    tap(&mut app, 2, Action::Sections)?;
    assert!(shows(&app, "Ring mapping"));
    tap(&mut app, 3, Action::Pick(2))?;
    control(&app, Action::Adjust(Setting::RingFlicks))?;
    assert!(app.model.popup_scroll > 0.0);
    for size in [[320.0, 280.0], SIZE] {
        app.ui.render(&mut app.model, size)?;
        for (key, first) in [(KeyCode::End, Setting::LineFade), (KeyCode::Home, Setting::Zoom)] {
            let menu = control(&app, Action::Sections)?.area;
            // The backdrop dismisses the panel too. Its hot area covers the entire window.
            let close = app
                .ui
                .hits
                .iter()
                .rev()
                .find(|hit| hit.action == Action::Popup(Popup::View))
                .context("close button")?
                .area;
            assert!(menu.right() <= close.x);
            app.ui.focus = Some(Action::Sections);
            app.key(KeyCode::Enter, false);
            app.key(key, false);
            app.key(KeyCode::Enter, false);
            app.ui.render(&mut app.model, size)?;
            let focus = app.ui.focus.context("section focus")?;
            assert!(
                focus == Action::Scope(first) || focus == Action::Adjust(first),
                "{focus:?}"
            );
            control(&app, focus)?;
            assert_eq!(app.model.popup, Some(Popup::View));
            assert_eq!(app.model.popup_scroll == 0.0, first == Setting::Zoom);
        }
    }
    Ok(())
}

#[test]
fn a_short_window_scrolls_the_panel_and_keeps_hidden_rows_from_taking_clicks() -> Result<()> {
    let size = [480.0, 360.0];
    let mut app = player()?;
    app.model.apply(Action::Popup(Popup::View), false, None)?;
    app.ui.render(&mut app.model, size)?;
    let card = control(&app, Action::CloseMenu)?.area;
    assert!(card.bottom() <= size[1], "{card:?}");
    assert!(app.ui.scroll_limit > 0.0);
    // The last row starts out of view: a click where it would be lands outside the card and closes the panel.
    assert!(control(&app, Action::Adjust(Setting::TouchLine)).is_err());
    for hit in app.ui.hits.iter().filter(|hit| matches!(hit.action, Action::Adjust(_))) {
        assert!(hit.area.y >= card.y && hit.area.bottom() <= card.bottom(), "{hit:?}");
    }
    // The wheel scrolls the panel instead of stepping the chart.
    let position = |app: &App| -> Result<f64> {
        let song = app.model.song.as_ref().context("song")?;
        Ok(song.player.transport().position(app.model.audible()).position)
    };
    let before = position(&app)?;
    app.scroll(app.ui.scroll_limit + 1.0);
    app.ui.render(&mut app.model, size)?;
    assert_eq!(app.model.popup_scroll, app.ui.scroll_limit);
    control(&app, Action::Adjust(Setting::TouchLine))?;
    assert!(control(&app, Action::Adjust(Setting::Zoom)).is_err());
    assert_eq!(position(&app)?, before, "the chart stays where it was");
    // Tab reaches a row scrolled out of view and scrolls it back in.
    app.ui.focus = Some(Action::Adjust(Setting::Auto));
    app.ui.render(&mut app.model, size)?;
    assert_eq!(app.ui.focus, Some(Action::Adjust(Setting::Auto)));
    control(&app, Action::Adjust(Setting::Auto))?;
    // Closing and opening it again starts from the top.
    app.model.apply(Action::Popup(Popup::View), false, None)?;
    app.model.apply(Action::Popup(Popup::View), false, None)?;
    assert_eq!(app.model.popup_scroll, 0.0);
    Ok(())
}

#[test]
fn the_paused_player_shows_the_same_help_for_keyboard_and_mouse_then_goes_idle() -> Result<()> {
    let mut app = player()?;
    let play = control(&app, Action::Toggle)?.area;
    app.ui.mouse = Some([play.cx(), play.cy()]);
    app.ui.render(&mut app.model, SIZE)?;
    assert!(app.ui.feedback.wake_at().is_some());
    assert!(!shows(&app, "Play · Space"));
    app.model.origin -= std::time::Duration::from_millis(500);
    app.ui.render(&mut app.model, SIZE)?;
    assert!(shows(&app, "Play · Space"));
    assert!(app.ui.feedback.wake_at().is_none());
    assert!(!app.ui.feedback.animating());
    app.ui.mouse = None;
    app.ui.focus = Some(Action::Toggle);
    app.ui.feedback.keyboard = true;
    app.ui.render(&mut app.model, SIZE)?;
    assert!(!shows(&app, "Play · Space"));
    app.model.origin -= std::time::Duration::from_millis(400);
    app.ui.render(&mut app.model, SIZE)?;
    assert!(shows(&app, "Play · Space"));
    app.ui.feedback.held = true;
    app.ui.render(&mut app.model, SIZE)?;
    assert!(!shows(&app, "Play · Space"));
    assert!(!app.model.is_playing());
    Ok(())
}

#[test]
fn the_chart_moves_beside_an_open_panel_and_back_and_the_hud_stays() -> Result<()> {
    let mut app = player()?;
    let words = |app: &App| -> Vec<_> { app.ui.scene.words.iter().map(|w| (w.value.clone(), w.bounds)).collect() };
    app.ui.render(&mut app.model, SIZE)?;
    let before = stage(&app)?;
    let title = words(&app)
        .into_iter()
        .find(|(value, _)| value == "Unary")
        .context("the title")?;
    tap(&mut app, 1, Action::Popup(Popup::View))?;
    assert_eq!(stage(&app)?, before);
    assert!(app.ui.feedback.animating());
    app.model.origin -= std::time::Duration::from_millis(300);
    app.ui.render(&mut app.model, SIZE)?;
    let beside = stage(&app)?;
    let card = control(&app, Action::CloseMenu)?.area;
    assert!(beside.right() <= card.x, "{beside:?} {card:?}");
    assert_eq!((beside.x, beside.y, beside.h), (before.x, before.y, before.h));
    // The ring keeps its size: the chart is still as wide as it is tall.
    assert!(beside.w >= beside.h, "{beside:?}");
    let still = words(&app)
        .into_iter()
        .find(|(value, _)| value == "Unary")
        .context("the title")?;
    assert_eq!(still.1, title.1, "the HUD does not move");
    app.key(KeyCode::Escape, false);
    app.ui.render(&mut app.model, SIZE)?;
    assert_eq!(stage(&app)?, beside);
    app.model.origin -= std::time::Duration::from_millis(300);
    app.ui.render(&mut app.model, SIZE)?;
    assert_eq!(stage(&app)?, before);
    assert!(!app.model.is_playing());
    app.model.settings.reduce_motion = true;
    tap(&mut app, 2, Action::Popup(Popup::View))?;
    assert_eq!(stage(&app)?, beside);
    assert!(!app.ui.feedback.animating());
    Ok(())
}

#[test]
fn play_skins_preserve_quick_playback_and_route_back_to_paused_settings() -> Result<()> {
    use crate::skins::{Command as Skin, Tab};

    let mut app = player()?;
    app.key(KeyCode::Space, false);
    tap(&mut app, 1, Action::Popup(Popup::View))?;
    tap(&mut app, 2, Action::Popup(Popup::Skins))?;
    assert!(app.model.is_playing());
    assert!(shows(&app, "Play skins"));
    tap(&mut app, 3, Action::Skin(Skin::Show(Tab::Presets)))?;
    tap(&mut app, 4, Action::Skin(Skin::EditName))?;
    assert_eq!(app.input_action(), Some(Action::Skin(Skin::EditName)));
    app.ime(Ime::Preedit("ye".into(), Some((2, 2))));
    app.ui.render(&mut app.model, SIZE)?;
    assert!(app.ui.ime_target().is_some());
    app.ime(Ime::Commit("夜".into()));
    type_in(&mut app, " 2");
    assert_eq!(app.model.skins.name, "夜 2");
    app.keyboard(KeyCode::Enter, None, false);
    assert!(app.model.skins.busy());
    let deadline = Instant::now() + Duration::from_secs(10);
    while app.model.skins.busy() {
        app.poll_model();
        anyhow::ensure!(Instant::now() < deadline);
        std::thread::yield_now();
    }
    assert!(app.input_action().is_none());
    assert_eq!(app.model.skin_current(), "Global · 夜 2");
    assert!(app.model.is_playing());
    app.key(KeyCode::Escape, false);
    assert_eq!(app.model.popup, None);
    app.dispatch(Action::Page(Page::Settings), false, None);
    app.ui.render(&mut app.model, SIZE)?;
    app.scroll(app.ui.scroll_limit);
    app.ui.render(&mut app.model, SIZE)?;
    let scroll = app.model.settings_scroll;
    tap(&mut app, 5, Action::Popup(Popup::Skins))?;
    assert_eq!(app.model.page, Page::Player);
    assert!(!app.model.is_playing());
    assert_eq!(app.model.popup, Some(Popup::Skins));
    app.key(KeyCode::Escape, false);
    app.ui.render(&mut app.model, SIZE)?;
    assert_eq!(app.model.page, Page::Settings);
    assert_eq!(app.model.settings_scroll, scroll);
    assert!(!app.model.is_playing());
    Ok(())
}

#[test]
fn a_long_skin_list_exposes_every_choice_in_a_small_window_without_moving_the_chart() -> Result<()> {
    use crate::skins::Command as Skin;
    use urg_resources::skin::Component;

    let mut app = player()?;
    app.dispatch(Action::Popup(Popup::Skins), false, None);
    let owner = Action::Skin(Skin::Scale(Component::Effects));
    app.ui.focus = Some(owner);
    app.ui.render(&mut app.model, SMALL)?;
    control(&app, owner)?;
    app.key(KeyCode::Enter, false);
    let mut found = std::collections::BTreeSet::new();
    let scroll = app.model.popup_scroll;
    app.key(KeyCode::Home, false);
    for id in 1..=180 {
        app.ui.render(&mut app.model, SMALL)?;
        let mut forward = None;
        for hit in &app.ui.hits {
            match hit.action {
                Action::Pick(i) => {
                    assert!(hit.area.y >= 0.0 && hit.area.bottom() <= SMALL[1], "{hit:?}");
                    found.insert(i);
                }
                Action::MenuPage(amount) if amount > 0 => forward = Some(hit.area),
                _ => {}
            }
        }
        let Some(area) = forward else { break };
        let point = [area.cx(), area.cy()];
        app.touch(id, Started, point);
        app.touch(id, Ended, point);
    }
    assert_eq!(found, (0..=175).collect());
    app.key(KeyCode::End, false);
    app.ui.render(&mut app.model, SMALL)?;
    control(&app, Action::Pick(175))?;
    app.scroll(-20.0);
    assert_eq!(app.model.menu.context("menu")?.selected, 174);
    assert_eq!(app.model.popup_scroll, scroll);
    app.key(KeyCode::Escape, false);
    assert!(app.model.menu.is_none());
    assert_eq!(app.model.popup, Some(Popup::Skins));
    Ok(())
}
