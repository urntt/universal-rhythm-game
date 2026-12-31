//! Keep the converter usable while the written chart is being prepared for preview.

use std::sync::Arc;

use super::queued::{converted, finish, source};
use super::selection::chart;
use super::*;
use crate::convert::{FileKind, Product};

const PREVIEW: Action = Action::Convert(Command::Preview(Preview::File));

fn product(app: &App) -> Result<&Arc<Product>> {
    app.model.studio.product.as_ref().context("converted output")
}

#[test]
fn switching_pages_while_preparing_an_output_keeps_the_converter_and_history() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut app = converted(dir.path())?;
    let output = product(&app)?.clone();
    let history = app.model.library.entries.clone();
    app.pointer_action(PREVIEW, false, None);
    assert_eq!(app.model.page, Page::Convert);
    assert!(app.model.library.opening());
    app.ui.render(&mut app.model, [1280.0, 800.0])?;
    control(&app, Action::Convert(Command::Save(FileKind::Chart)))?;
    app.dispatch(Action::Page(Page::Settings), false, None);
    drain(&mut app);
    assert_eq!(app.model.page, Page::Settings);
    assert!(app.model.song.is_none());
    assert_eq!(app.model.library.entries, history);
    app.key(KeyCode::KeyC, false);
    assert!(Arc::ptr_eq(product(&app)?, &output));
    assert!(app.output_return.is_none());
    Ok(())
}

#[test]
fn escape_cancels_the_pending_preview_and_a_retry_remembers_the_activating_button() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut app = converted(dir.path())?;
    app.ui.focus = Some(PREVIEW);
    app.key(KeyCode::Enter, false);
    app.key(KeyCode::Escape, false);
    drain(&mut app);
    assert_eq!(app.model.page, Page::Convert);
    assert!(app.model.library.active().is_none());
    assert_eq!(app.ui.focus, Some(PREVIEW));
    app.key(KeyCode::Enter, false);
    app.ui.render(&mut app.model, SMALL)?;
    app.key(KeyCode::Tab, false);
    assert_ne!(app.ui.focus, Some(PREVIEW));
    drain(&mut app);
    assert_eq!(app.model.page, Page::Player);
    app.key(KeyCode::Escape, false);
    assert_eq!(app.model.page, Page::Convert);
    assert_eq!(app.ui.focus, Some(PREVIEW));
    Ok(())
}

#[test]
fn choosing_a_different_input_supersedes_the_output_without_an_intermediate_visit() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut app = converted(dir.path())?;
    app.dispatch(PREVIEW, false, None);
    app.selected(&[chart(dir.path(), "New")?]);
    finish(&mut app);
    drain(&mut app);
    assert_eq!(app.model.page, Page::Convert);
    assert_eq!(source(&app)?, "New.txt");
    assert!(app.model.studio.product.is_none());
    assert!(app.model.library.active().is_none());
    Ok(())
}

#[test]
fn saving_while_opening_an_output_leaves_the_result_visible_in_the_converter() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut app = converted(dir.path())?;
    let destination = dir.path().join("Saved.pez");
    app.dispatch(PREVIEW, false, None);
    app.model.studio.save(FileKind::Chart, destination.clone())?;
    drain(&mut app);
    finish(&mut app);
    assert_eq!(app.model.page, Page::Convert);
    assert_eq!(std::fs::read(destination)?, product(&app)?.file.bytes.as_ref());
    assert!(app.model.saved_message().is_some());
    assert!(app.model.song.is_none());
    Ok(())
}

#[test]
fn a_damaged_preview_preserves_the_report_and_shows_a_localized_retry_hint() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut app = converted(dir.path())?;
    let output = app.model.studio.product.as_mut().context("output")?;
    Arc::get_mut(output).context("sole owner")?.file.bytes = Arc::from(b"damaged".as_slice());
    app.ui.focus = Some(PREVIEW);
    app.key(KeyCode::Enter, false);
    drain(&mut app);
    assert_eq!(app.model.page, Page::Convert);
    assert!(app.model.song.is_none());
    assert!(app.model.library.active().is_none());
    assert!(app.model.notice.as_ref().is_some_and(|(s, _)| s.contains("report")));
    assert_eq!(app.ui.focus, Some(PREVIEW));
    assert!(app.output_return.is_none());
    assert!(app.pending_preview_focus.is_none());
    assert!(!product(&app)?.comparisons().is_empty());
    Ok(())
}

#[test]
fn changing_the_output_invalidates_the_preview_but_expanding_options_does_not() -> Result<()> {
    use crate::convert::Choice;

    let dir = tempfile::tempdir()?;
    let mut app = converted(dir.path())?;
    app.dispatch(PREVIEW, false, None);
    app.dispatch(Action::Convert(Command::Change(Choice::Advanced)), false, None);
    assert!(app.model.library.opening());
    assert!(app.model.studio.product.is_some());
    app.dispatch(Action::Convert(Command::Change(Choice::Policy)), false, None);
    drain(&mut app);
    assert!(app.model.song.is_none());
    assert_eq!(app.model.page, Page::Convert);
    assert!(app.model.studio.product.is_none());
    Ok(())
}

#[test]
fn the_latest_preview_remembers_its_own_activation_instead_of_the_earlier_one() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut app = converted(dir.path())?;
    app.ui.focus = Some(PREVIEW);
    app.key(KeyCode::Enter, false);
    app.pointer_action(Action::Convert(Command::Preview(Preview::Start)), false, None);
    drain(&mut app);
    assert_eq!(app.model.page, Page::Player);
    app.key(KeyCode::Escape, false);
    assert_eq!(app.model.page, Page::Convert);
    assert!(app.ui.focus.is_none());
    Ok(())
}

#[test]
fn failed_extraction_during_preview_keeps_the_error_and_does_not_visit_the_chart() -> Result<()> {
    use crate::convert::Side;

    let dir = tempfile::tempdir()?;
    let mut app = converted(dir.path())?;
    let before = product(&app)?.clone();
    app.ui.focus = Some(PREVIEW);
    app.key(KeyCode::Enter, false);
    app.model.studio.unpack(Side::Output, dir.path().to_path_buf())?;
    finish(&mut app);
    drain(&mut app);
    assert_eq!(app.model.page, Page::Convert);
    assert!(app.model.studio.error.is_some());
    assert!(Arc::ptr_eq(product(&app)?, &before));
    assert!(app.model.library.active().is_none());
    assert!(app.output_return.is_none());
    assert!(app.pending_preview_focus.is_none());
    Ok(())
}
