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
