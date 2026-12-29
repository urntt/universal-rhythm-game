//! Pointer events and key presses can arrive after navigation but before the next redraw.

use super::*;

#[test]
fn a_touch_before_the_next_draw_cannot_change_a_setting_from_the_previous_page() -> Result<()> {
    let mut app = settings()?;
    let position = center(&app, Setting::Theme)?;
    app.key(KeyCode::KeyK, false);
    assert_eq!(app.model.page, Page::Calibration);
    app.touch(1, Started, position);
    app.touch(1, Ended, position);
    assert!(!app.model.settings.light);
    assert_eq!(app.model.page, Page::Calibration);
    // Returning to the old page re-enables its controls only after layout.
    app.key(KeyCode::Escape, false);
    assert_eq!(app.model.page, Page::Settings);
    app.ui.render(&mut app.model, SMALL)?;
    let position = center(&app, Setting::Theme)?;
    app.touch(2, Started, position);
    app.touch(2, Ended, position);
    assert!(app.model.settings.light);
    Ok(())
}

#[test]
fn tab_before_redraw_follows_the_destination_and_never_revives_the_previous_pointer_targets() -> Result<()> {
    for (code, page) in [
        (KeyCode::KeyK, Page::Calibration),
        (KeyCode::KeyL, Page::Diagnostics),
        (KeyCode::KeyB, Page::Backups),
    ] {
        let mut shown = settings()?;
        let mut early = settings()?;
        let position = center(&early, Setting::Theme)?;
        shown.key(code, false);
        early.key(code, false);
        assert_eq!(early.model.page, page);
        shown.ui.render(&mut shown.model, SMALL)?;
        for modifiers in [ModifiersState::SHIFT, ModifiersState::SHIFT, ModifiersState::empty()] {
            shown.modifiers = modifiers;
            early.modifiers = modifiers;
            shown.key(KeyCode::Tab, false);
            early.key(KeyCode::Tab, false);
            assert!(shown.ui.focus.is_some());
            assert_eq!(early.ui.focus, shown.ui.focus, "{page:?}");
            assert!(early.ui.hit(position).is_none());
        }
        early.ui.render(&mut early.model, SMALL)?;
        shown.ui.render(&mut shown.model, SMALL)?;
        assert_eq!(early.ui.focus, shown.ui.focus);
        control(&early, early.ui.focus.context("destination focus")?)?;
    }
    Ok(())
}

#[test]
fn changing_log_views_or_cancelling_confirmation_retires_their_controls_immediately() -> Result<()> {
    let mut app = settings()?;
    app.key(KeyCode::KeyL, false);
    app.dispatch(Action::Log(Log::Show(LogMode::Settings)), false, None);
    let size = [1180.0, 960.0];
    app.ui.render(&mut app.model, size)?;
    let show = Action::Log(Log::Show(LogMode::Clear));
    let button = control(&app, show)?.area;
    let point = [button.cx(), button.cy()];
    app.ui.mouse = Some(point);
    app.press(false);
    assert_eq!(app.model.logs.mode, LogMode::Clear);
    assert!(app.ui.hit(point).is_none());
    app.ui.render(&mut app.model, size)?;
    let action = Action::Log(Log::Clear);
    let confirm = control(&app, action)?.area;
    app.interrupted();
    assert_eq!(app.model.logs.mode, LogMode::Settings);
    assert!(app.ui.hit([confirm.cx(), confirm.cy()]).is_none());
    app.ui.render(&mut app.model, size)?;
    control(&app, show)?;
    Ok(())
}

#[test]
fn a_second_enter_cancels_log_deletion_and_tab_can_reach_confirm() -> Result<()> {
    let mut app = settings()?;
    app.key(KeyCode::KeyL, false);
    for (from, request, confirm) in [
        (LogMode::Settings, LogMode::Clear, Log::Clear),
        (LogMode::History, LogMode::ClearHistory, Log::ClearHistory),
    ] {
        let cancel = Action::Log(Log::Show(from));
        app.dispatch(cancel, false, None);
        app.dispatch(Action::Log(Log::Show(request)), false, None);
        assert_eq!(app.ui.focus, Some(cancel));
        app.key(KeyCode::Enter, true);
        assert_eq!(app.model.logs.mode, request);
        app.key(KeyCode::Enter, false);
        assert_eq!(app.model.logs.mode, from);

        app.dispatch(Action::Log(Log::Show(request)), false, None);
        app.ui.render(&mut app.model, SMALL)?;
        let button = control(&app, cancel)?.area;
        let erase = control(&app, Action::Log(confirm))?.area;
        assert_eq!(button.y, erase.y);
        assert!(button.right() < erase.x);
        app.key(KeyCode::Tab, false);
        assert_eq!(app.ui.focus, Some(Action::Log(confirm)));
        app.key(KeyCode::Escape, false);
        assert_eq!(app.model.logs.mode, from);
        assert_ne!(app.ui.focus, Some(Action::Log(confirm)));
    }
    Ok(())
}

#[test]
fn resizing_invalidates_hit_regions_until_the_new_layout_is_drawn() -> Result<()> {
    let mut app = settings()?;
    let old = center(&app, Setting::Theme)?;
    assert!(app.ui.scroll_limit > 0.0);
    let large = LogicalSize::new(1180.0, 800.0);
    app.touch(1, Started, old);
    app.resized(large);
    app.touch(1, Ended, old);
    assert!(!app.model.settings.light);
    app.ui.mouse = Some(old);
    app.press(false);
    assert!(!app.model.settings.light, "mouse hit a button from the old layout");
    app.touch(2, Started, old);
    app.touch(2, Ended, old);
    assert!(!app.model.settings.light, "touch hit a button from the old layout");
    assert_eq!(app.ui.scroll_limit, 0.0);
    app.ui.render(&mut app.model, large.into())?;
    let new = center(&app, Setting::Theme)?;
    assert_ne!(new, old);
    app.touch(3, Started, new);
    app.touch(3, Ended, new);
    assert!(app.model.settings.light);
    Ok(())
}

#[test]
fn tab_between_resize_and_redraw_uses_the_latest_logical_dimensions() -> Result<()> {
    let mut app = settings()?;
    let mut shown = settings()?;
    let old = center(&app, Setting::Theme)?;
    app.resized(LogicalSize::new(720.0, 400.0));
    let target = LogicalSize::new(1024.0, 640.0);
    app.resized(target);
    shown.ui.render(&mut shown.model, target.into())?;
    for modifiers in [ModifiersState::SHIFT, ModifiersState::SHIFT, ModifiersState::empty()] {
        for window in [&mut app, &mut shown] {
            window.modifiers = modifiers;
            window.key(KeyCode::Tab, false);
        }
        assert_eq!(app.ui.scene.size, shown.ui.scene.size);
        assert_eq!(app.ui.focus, shown.ui.focus);
        assert!(app.ui.hit(old).is_none());
        assert!(app.ui.hits.is_empty());
    }
    app.ui.render(&mut app.model, target.into())?;
    control(&app, app.ui.focus.context("focused after resizing")?)?;
    Ok(())
}

#[test]
fn input_before_a_resize_frame_cannot_scroll_to_the_top_or_blur_a_keyboard_choice() -> Result<()> {
    let mut app = settings()?;
    let old = center(&app, Setting::Theme)?;
    app.scroll(80.0);
    let offset = app.model.settings_scroll;
    assert!(offset > 0.0);
    app.resized(LogicalSize::new(340.0, 300.0));
    app.scroll(36.0);
    assert_eq!(app.model.settings_scroll, offset);
    app.key(KeyCode::Tab, false);
    let choice = app.ui.focus.context("new keyboard selection")?;
    app.touch(2, Started, old);
    assert!(app.finger.is_none());
    app.ui.mouse = Some(old);
    app.press(false);
    assert_eq!(app.ui.focus, Some(choice));
    app.ui.render(&mut app.model, [340.0, 300.0])?;
    app.scroll(36.0);
    assert!(app.ui.focus.is_none());
    Ok(())
}

#[test]
fn a_zero_sized_window_defers_the_last_animation_frame_until_restored() -> Result<()> {
    let mut app = settings()?;
    app.advancing = true;
    assert!(app.wants_animation_frame());
    for size in [[0.0, 280.0], [320.0, 0.0], [0.0, 0.0]] {
        app.resized(size.into());
        assert!(!app.wants_animation_frame(), "invisible viewport {size:?}");
    }
    app.resized(SMALL.into());
    assert!(app.wants_animation_frame());
    app.hidden = true;
    assert!(!app.wants_animation_frame());
    app.hidden = false;
    app.advancing = false;
    assert!(!app.wants_animation_frame());
    Ok(())
}

#[test]
fn focus_loss_invalidates_the_displayed_controls_until_the_next_frame() -> Result<()> {
    let mut app = settings()?;
    let old = center(&app, Setting::Theme)?;
    app.touch(1, Started, old);
    app.interrupted();
    app.touch(1, Ended, old);
    assert!(!app.model.settings.light);
    app.ui.mouse = Some(old);
    app.press(false);
    assert!(!app.model.settings.light);
    app.ui.render(&mut app.model, SMALL)?;
    let point = center(&app, Setting::Theme)?;
    app.touch(2, Started, point);
    app.touch(2, Ended, point);
    assert!(app.model.settings.light);
    Ok(())
}
