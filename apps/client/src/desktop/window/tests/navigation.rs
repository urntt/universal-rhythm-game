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
