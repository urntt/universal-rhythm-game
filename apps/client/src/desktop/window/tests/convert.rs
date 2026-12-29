//! Keyboard and pointer navigation through asynchronous conversion work.

use super::*;
use crate::convert::{Choice, FileKind, Side, Task};

fn conversion() -> Result<App> {
    let options = Options::try_parse_from(["urg-player", "--convert", "--demo", "adx", "--language", "en"])?;
    let mut model = Model::new(&options)?;
    model.studio.finish()?;
    let mut app = App::new(model, [320, 280]);
    app.ui.focus = Some(Action::Convert(Command::Run));
    app.ui.render(&mut app.model, SMALL)?;
    control(&app, Action::Convert(Command::Run))?;
    Ok(app)
}

#[test]
fn keyboard_conversion_reaches_preview_save_and_reports_after_background_work() -> Result<()> {
    let mut app = conversion()?;
    app.key(KeyCode::Enter, false);
    assert_eq!(app.model.studio.task(), Some(Task::Converting));
    app.ui.render(&mut app.model, SMALL)?;
    assert!(!app.ui.hits.iter().any(|hit| matches!(hit.action, Action::Convert(_))));
    app.key(KeyCode::Enter, false);
    assert!(app.model.notice.is_none());
    app.model.studio.finish()?;
    app.ui.render(&mut app.model, SMALL)?;
    let preview = Action::Convert(Command::Preview(Preview::File));
    assert_eq!(app.ui.focus, Some(preview));
    control(&app, preview)?;

    let dir = tempfile::tempdir()?;
    for kind in [FileKind::Chart, FileKind::Json, FileKind::Html] {
        app.key(KeyCode::Tab, false);
        app.ui.render(&mut app.model, SMALL)?;
        let save = Action::Convert(Command::Save(kind));
        assert_eq!(app.ui.focus, Some(save));
        control(&app, save)?;
        let product = app.model.studio.product.as_ref().context("output")?;
        let path = dir.path().join(kind.name(product));
        app.model.studio.save(kind, path.clone())?;
        app.ui.render(&mut app.model, SMALL)?;
        app.model.studio.finish()?;
        app.ui.render(&mut app.model, SMALL)?;
        assert!(path.is_file());
        assert_eq!(app.ui.focus, Some(save));
        control(&app, save)?;
    }
    app.key(KeyCode::Tab, false);
    app.ui.render(&mut app.model, SMALL)?;
    let unpack = Action::Convert(Command::Unpack(Side::Output));
    assert_eq!(app.ui.focus, Some(unpack));
    control(&app, unpack)?;
    Ok(())
}

#[test]
fn leaving_an_output_preview_returns_to_the_same_conversion_control() -> Result<()> {
    let mut app = conversion()?;
    app.key(KeyCode::Enter, false);
    app.model.studio.finish()?;
    app.ui.render(&mut app.model, SMALL)?;
    let product = app.model.studio.product.clone().context("output")?;
    for (kind, back) in [
        (Preview::File, KeyCode::Escape),
        (Preview::Start, KeyCode::KeyC),
        (Preview::End, KeyCode::Escape),
    ] {
        let action = Action::Convert(Command::Preview(kind));
        app.ui.focus = Some(action);
        app.ui.render(&mut app.model, SMALL)?;
        control(&app, action)?;
        app.key(KeyCode::Enter, false);
        drain(&mut app);
        assert_eq!(app.model.page, Page::Player);
        app.ui.render(&mut app.model, SMALL)?;
        app.key(back, false);
        assert_eq!(app.model.page, Page::Convert);
        app.ui.render(&mut app.model, SMALL)?;
        assert_eq!(app.ui.focus, Some(action));
        control(&app, action)?;
        assert!(Arc::ptr_eq(
            &product,
            app.model.studio.product.as_ref().context("lost output")?
        ));
    }
    // Leaving the converter normally must not create a back-and-forth cycle.
    app.key(KeyCode::Escape, false);
    app.key(KeyCode::Escape, false);
    assert_eq!(app.model.page, Page::Player);
    app.key(KeyCode::Escape, false);
    assert_eq!(app.model.page, Page::Library);
    Ok(())
}

#[test]
fn pointer_preview_returns_without_focus_and_opening_another_file_forgets_it() -> Result<()> {
    let mut app = conversion()?;
    app.key(KeyCode::Enter, false);
    app.model.studio.finish()?;
    let preview = Action::Convert(Command::Preview(Preview::File));
    app.ui.render(&mut app.model, SMALL)?;
    app.pointer_action(preview, false, None);
    drain(&mut app);
    assert_eq!(app.model.page, Page::Player);
    app.key(KeyCode::Escape, false);
    assert_eq!(app.model.page, Page::Convert);
    assert_eq!(app.ui.focus, None);
    app.pointer_action(preview, false, None);
    drain(&mut app);
    let dir = tempfile::tempdir()?;
    let other = dir.path().join("maidata.txt");
    std::fs::write(&other, "&title=Other\n&inote_5=(120){4}1,2,E\n")?;
    app.selected(&[other]);
    drain(&mut app);
    assert_eq!(app.model.song.as_ref().context("new chart")?.input.name, "maidata.txt");
    app.key(KeyCode::Escape, false);
    assert_eq!(app.model.page, Page::Library);
    Ok(())
}

#[test]
fn a_failed_reread_shows_the_error_instead_of_scrolling_back_to_the_reader() -> Result<()> {
    let mut app = conversion()?;
    app.ui.focus = Some(Action::Convert(Command::Change(Choice::Reader)));
    app.ui.render(&mut app.model, SMALL)?;
    app.key(KeyCode::ArrowLeft, false);
    app.ui.render(&mut app.model, SMALL)?;
    app.model.studio.finish()?;
    app.ui.render(&mut app.model, SMALL)?;
    assert!(app.model.studio.error.is_some());
    assert_eq!(app.ui.focus, None);
    assert!(app.ui.scene.words.iter().any(|word| word.value == "Could not finish"));
    Ok(())
}

#[test]
fn finishing_before_redraw_only_selects_preview_for_keyboard_conversion() -> Result<()> {
    for keyboard in [false, true] {
        let mut app = conversion()?;
        if keyboard {
            app.key(KeyCode::Enter, false);
        } else {
            app.pointer_action(Action::Convert(Command::Run), false, None);
        }
        app.model.studio.finish()?;
        app.ui.render(&mut app.model, [1180.0, 795.0])?;
        let preview = Action::Convert(Command::Preview(Preview::File));
        assert_eq!(app.ui.focus, keyboard.then_some(preview));
        control(&app, preview)?;
    }
    Ok(())
}

#[test]
fn completed_conversion_respects_keyboard_navigation_during_the_job() -> Result<()> {
    let mut app = conversion()?;
    app.key(KeyCode::Enter, false);
    app.ui.render(&mut app.model, SMALL)?;
    app.key(KeyCode::Tab, false);
    let header = app.ui.focus.context("navigation")?;
    assert_eq!(header, Action::OpenPreview);
    app.model.studio.finish()?;
    app.ui.render(&mut app.model, SMALL)?;
    assert_eq!(app.ui.focus, Some(header));
    control(&app, header)?;
    Ok(())
}

#[test]
fn rereading_a_package_keeps_the_restore_choice_in_reach() -> Result<()> {
    let mut app = conversion()?;
    let restore = Action::Convert(Command::Change(Choice::Restore));
    app.ui.focus = Some(restore);
    app.ui.render(&mut app.model, SMALL)?;
    control(&app, restore)?;
    app.key(KeyCode::Enter, false);
    app.ui.render(&mut app.model, SMALL)?;
    app.model.studio.finish()?;
    app.ui.render(&mut app.model, SMALL)?;
    assert!(app.model.studio.restore);
    assert_eq!(app.ui.focus, Some(restore));
    control(&app, restore)?;
    Ok(())
}

fn lane_mapping() -> Result<App> {
    let options = Options::try_parse_from(["urg-player", "--convert", "--demo", "pez", "--language", "en"])?;
    let mut model = Model::new(&options)?;
    model.studio.finish()?;
    let mut app = App::new(model, [320, 280]);
    app.dispatch(Action::Convert(Command::Change(Choice::Advanced)), false, None);
    app.ui.focus = Some(Action::Convert(Command::Change(Choice::Width)));
    app.ui.render(&mut app.model, SMALL)?;
    Ok(app)
}

fn width(app: &App) -> Result<&str> {
    Ok(&app.model.studio.loaded.as_ref().context("form")?.form.width)
}

#[test]
fn an_incomplete_lane_width_reopens_mapping_details_without_starting_a_conversion() -> Result<()> {
    let mut app = lane_mapping()?;
    let edit = Action::Convert(Command::EditWidth);
    app.keyboard(KeyCode::Tab, None, false);
    assert_eq!(app.ui.focus, Some(edit));
    app.keyboard(KeyCode::Enter, None, false);
    app.keyboard(KeyCode::Digit1, Some("1"), false);
    app.keyboard(KeyCode::KeyE, Some("e"), false);
    app.keyboard(KeyCode::Enter, None, false);
    assert!(app.model.studio.width_editor.is_none());
    assert_eq!(width(&app)?, "1e");
    app.dispatch(Action::Convert(Command::Change(Choice::Advanced)), false, None);
    app.dispatch(Action::Convert(Command::Run), false, None);
    assert!(app.model.studio.task().is_none());
    assert!(app.model.studio.product.is_none());
    assert!(
        app.model
            .notice
            .as_ref()
            .is_some_and(|(text, _)| text.contains("positive lane width"))
    );
    assert_eq!(app.ui.focus, Some(edit));
    app.ui.render(&mut app.model, SMALL)?;
    control(&app, edit)?;
    assert!(app.ui.ime_target().is_some());
    assert_eq!(width(&app)?, "1e");
    app.keyboard(KeyCode::Digit2, Some("2"), false);
    assert!(app.model.notice.is_none());
    app.keyboard(KeyCode::Tab, None, false);
    assert_eq!(app.ui.focus, Some(Action::Convert(Command::Change(Choice::Drags))));
    assert_eq!(width(&app)?, "1e2");
    app.dispatch(Action::Convert(Command::Run), false, None);
    assert_eq!(app.model.studio.task(), Some(Task::Converting));
    app.model.studio.finish()?;
    assert!(app.model.studio.product.is_some());
    Ok(())
}

#[test]
fn changing_width_retires_only_its_own_error_and_only_after_composition() -> Result<()> {
    let mut app = lane_mapping()?;
    let run = Action::Convert(Command::Run);
    let preset = Action::Convert(Command::Change(Choice::Width));
    app.dispatch(Action::Convert(Command::EditWidth), false, None);
    app.ime(Ime::Commit("1e".into()));
    app.dispatch(run, false, None);
    let error = app.model.notice.clone().context("width error")?;
    app.ime(Ime::Preedit("2".into(), None));
    assert_eq!(app.model.notice.as_ref(), Some(&error));
    app.ime(Ime::Commit("2".into()));
    assert!(app.model.notice.is_none());
    app.keyboard(KeyCode::Backspace, None, false);
    app.dispatch(run, false, None);
    assert!(app.model.notice.is_some());
    app.dispatch(preset, false, None);
    assert!(app.model.notice.is_none());
    app.dispatch(Action::Convert(Command::EditWidth), false, None);
    app.model.tell("A newer message");
    app.ime(Ime::Commit("5".into()));
    app.keyboard(KeyCode::Escape, None, false);
    assert!(app.model.notice.is_some_and(|(text, _)| text == "A newer message"));
    Ok(())
}

#[test]
fn pointer_editing_an_exact_width_cancels_the_obsolete_preview_on_commit_only() -> Result<()> {
    let mut app = lane_mapping()?;
    app.dispatch(Action::Convert(Command::Run), false, None);
    app.model.studio.finish()?;
    app.ui.render(&mut app.model, SMALL)?;
    app.dispatch(Action::Convert(Command::Preview(Preview::File)), false, None);
    assert!(app.model.library.opening());
    let edit = Action::Convert(Command::EditWidth);
    app.ui.focus = Some(edit);
    app.ui.render(&mut app.model, SMALL)?;
    let field = control(&app, edit)?.area;
    let point = [field.x + 2.0, field.cy()];
    app.touch(3, Started, point);
    app.touch(3, Ended, point);
    app.ime(Ime::Preedit("142".into(), None));
    app.keyboard(KeyCode::Enter, None, false);
    assert_eq!(width(&app)?, "");
    assert!(app.model.library.opening());
    assert!(app.model.studio.product.is_some());
    app.ime(Ime::Commit("142.75".into()));
    assert_eq!(width(&app)?, "142.75");
    assert!(!app.model.library.opening());
    assert!(app.model.studio.product.is_none());
    assert!(app.ui.hits.is_empty());
    app.ui.render(&mut app.model, [1280.0, 800.0])?;
    let field = control(&app, edit)?.area;
    app.ui.mouse = Some([field.x + 2.0, field.cy()]);
    app.press(false);
    app.end_drag();
    app.keyboard(KeyCode::Delete, None, false);
    assert_eq!(width(&app)?, "42.75");
    app.modifiers = ModifiersState::CONTROL;
    app.keyboard(KeyCode::KeyA, None, false);
    app.modifiers = ModifiersState::empty();
    app.ime(Ime::Commit("1".repeat(129)));
    assert_eq!(width(&app)?, "42.75");
    app.keyboard(KeyCode::Backspace, None, false);
    assert_eq!(width(&app)?, "");
    app.keyboard(KeyCode::Escape, None, false);
    assert!(app.model.studio.width_editor.is_none());
    assert_eq!(app.model.page, Page::Convert);
    Ok(())
}

#[test]
fn a_completed_preview_never_keeps_the_width_editor_active_over_the_player() -> Result<()> {
    let mut app = lane_mapping()?;
    app.dispatch(Action::Convert(Command::Run), false, None);
    app.model.studio.finish()?;
    app.dispatch(Action::Convert(Command::Preview(Preview::File)), false, None);
    app.dispatch(Action::Convert(Command::EditWidth), false, None);
    assert!(app.model.studio.width_editor.is_some());
    drain(&mut app);
    assert_eq!(app.model.page, Page::Player);
    app.keyboard(KeyCode::KeyC, Some("c"), false);
    assert_eq!(app.model.page, Page::Convert);
    assert_eq!(width(&app)?, "");
    Ok(())
}
