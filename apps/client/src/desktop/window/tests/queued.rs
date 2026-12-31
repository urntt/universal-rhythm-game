//! Selections made in the header or by dropping files while conversion controls are disabled.

use super::selection::chart;
use super::*;
use crate::convert::{FileKind, Side, Task};

fn converter() -> Result<App> {
    let model = Model::new(&Options::try_parse_from([
        "urg-player",
        "--convert",
        "--language",
        "en",
    ])?)?;
    Ok(App::new(model, [320, 280]))
}

pub(super) fn finish(app: &mut App) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while app.model.studio.task().is_some() {
        app.poll_model();
        assert!(Instant::now() < deadline);
        std::thread::yield_now();
    }
}

pub(super) fn source(app: &App) -> Result<&str> {
    Ok(&app.model.studio.input.as_ref().context("conversion input")?.name)
}

pub(super) fn converted(dir: &std::path::Path) -> Result<App> {
    let mut app = converter()?;
    app.selected(&[chart(dir, "Source")?]);
    finish(&mut app);
    app.model.studio.run()?;
    finish(&mut app);
    app.model.studio.product.as_ref().context("output")?;
    Ok(app)
}

#[test]
fn the_last_selection_waits_for_validation_and_can_replace_an_unreadable_file() -> Result<()> {
    let mut app = converter()?;
    let dir = tempfile::tempdir()?;
    app.selected(&[chart(dir.path(), "First")?]);
    app.selected(&[dir.path().join("not-present.txt")]);
    app.selected(&[chart(dir.path(), "Last")?]);
    assert_eq!(app.model.studio.task(), Some(Task::Opening));
    assert!(app.model.studio.input.is_none());
    let deadline = Instant::now() + Duration::from_secs(10);
    while app.model.studio.task() == Some(Task::Opening) {
        app.poll_model();
        assert!(Instant::now() < deadline);
        std::thread::yield_now();
    }
    assert_eq!(app.model.studio.task(), Some(Task::Reading));
    assert_eq!(source(&app)?, "First.txt");
    for (size, status) in [(SMALL, "Queued"), ([1280.0, 800.0], "Reading… · Next chart queued")] {
        app.ui.render(&mut app.model, size)?;
        assert!(app.ui.scene.words.iter().any(|word| word.value == status));
    }
    app.key(KeyCode::Tab, false);
    let focus = app.ui.focus.context("header")?;
    finish(&mut app);
    assert_eq!(app.ui.focus, Some(focus));
    assert!(app.model.studio.queued_input.is_none());
    assert_eq!(source(&app)?, "Last.txt");
    assert!(app.model.studio.loaded.is_some());
    assert!(app.model.notice.is_none());
    Ok(())
}

#[test]
fn navigation_discards_a_waiting_selection_without_interfering_with_validation() -> Result<()> {
    let mut app = converter()?;
    let dir = tempfile::tempdir()?;
    app.selected(&[chart(dir.path(), "First")?]);
    app.selected(&[chart(dir.path(), "Late")?]);
    app.dispatch(Action::Page(Page::Library), false, None);
    app.dispatch(Action::Page(Page::Convert), false, None);
    finish(&mut app);
    assert_eq!(source(&app)?, "First.txt");
    assert!(app.model.studio.loaded.is_some());
    assert!(app.model.notice.is_none());
    Ok(())
}

#[test]
fn a_drop_during_conversion_is_validated_after_the_old_worker_finishes() -> Result<()> {
    let mut app = converter()?;
    let dir = tempfile::tempdir()?;
    app.selected(&[chart(dir.path(), "First")?]);
    finish(&mut app);
    app.model.studio.run()?;
    let now = Instant::now();
    app.dropped_file(chart(dir.path(), "Second")?, now);
    app.poll_drop(now + DROP_WINDOW);
    finish(&mut app);
    assert_eq!(source(&app)?, "Second.txt");
    assert!(app.model.studio.product.is_none());
    assert!(app.model.studio.loaded.is_some());
    Ok(())
}

#[test]
fn saving_finishes_before_a_new_selection_and_a_failed_save_keeps_the_output() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut app = converted(dir.path())?;
    let destination = dir.path().join("saved.pez");
    std::fs::write(&destination, b"untouched")?;
    let next = chart(dir.path(), "Next")?;
    app.model.studio.save(FileKind::Chart, destination.clone())?;
    app.selected(std::slice::from_ref(&next));
    finish(&mut app);
    assert_eq!(std::fs::read(destination)?, b"untouched");
    assert_eq!(source(&app)?, "Source.txt");
    assert!(app.model.studio.error.is_some());
    let output = app.model.studio.product.as_ref().context("retry")?.file.bytes.clone();
    let other = dir.path().join("retry.pez");
    app.model.studio.save(FileKind::Chart, other.clone())?;
    app.selected(&[next]);
    finish(&mut app);
    assert_eq!(std::fs::read(other)?, output.as_ref());
    assert_eq!(source(&app)?, "Next.txt");
    assert!(app.model.studio.error.is_none());
    assert!(
        app.model
            .notice
            .as_ref()
            .is_some_and(|(text, _)| text.contains("Saved"))
    );
    Ok(())
}

#[test]
fn a_failed_extraction_keeps_the_product_even_when_a_drop_is_waiting_for_attachments() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut app = converted(dir.path())?;
    let occupied = dir.path().join("occupied");
    std::fs::create_dir(&occupied)?;
    let existing = occupied.join("old");
    std::fs::write(&existing, b"keep")?;
    app.model.studio.unpack(Side::Output, occupied)?;
    let now = Instant::now();
    app.dropped_file(chart(dir.path(), "Later")?, now);
    finish(&mut app);
    app.poll_drop(now + DROP_WINDOW);
    assert!(app.model.studio.error.is_some());
    assert!(app.model.studio.product.is_some());
    assert_eq!(source(&app)?, "Source.txt");
    assert_eq!(std::fs::read(existing)?, b"keep");
    assert!(
        app.model
            .notice
            .as_ref()
            .is_some_and(|(text, _)| text.contains("retry"))
    );
    Ok(())
}

#[test]
fn a_drop_supersedes_the_queued_picker_even_before_the_last_attachment_arrives() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut app = converter()?;
    app.selected(&[chart(dir.path(), "First")?]);
    app.selected(&[chart(dir.path(), "Queued")?]);
    let now = Instant::now();
    app.dropped_file(chart(dir.path(), "Dropped")?, now);
    finish(&mut app);
    assert_eq!(source(&app)?, "First.txt");
    app.poll_drop(now + DROP_WINDOW);
    finish(&mut app);
    assert_eq!(source(&app)?, "Dropped.txt");
    Ok(())
}

#[test]
fn a_queued_file_that_disappears_leaves_the_previous_input_available() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut app = converter()?;
    app.selected(&[chart(dir.path(), "First")?]);
    let path = chart(dir.path(), "Removed")?;
    app.selected(std::slice::from_ref(&path));
    std::fs::rename(path, dir.path().join("moved.txt"))?;
    finish(&mut app);
    assert_eq!(source(&app)?, "First.txt");
    assert!(app.model.studio.loaded.is_some());
    assert!(
        app.model
            .notice
            .as_ref()
            .is_some_and(|(text, _)| text.contains("Choose one chart"))
    );
    Ok(())
}

#[test]
fn extracting_finishes_before_opening_the_queued_input() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut app = converted(dir.path())?;
    let dest = dir.path().join("contents");
    std::fs::create_dir(&dest)?;
    app.model.studio.unpack(Side::Output, dest.clone())?;
    app.selected(&[chart(dir.path(), "Later")?]);
    finish(&mut app);
    assert!(std::fs::read_dir(dest)?.next().is_some());
    assert_eq!(source(&app)?, "Later.txt");
    assert!(
        app.model
            .notice
            .as_ref()
            .is_some_and(|(text, _)| text.contains("Extracted"))
    );
    Ok(())
}

#[test]
fn a_selection_keeps_the_current_product_until_the_files_have_been_read() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut app = converted(dir.path())?;
    let next = chart(dir.path(), "New")?;
    let product = app.model.studio.product.as_ref().context("previous chart")?.clone();
    app.selected(&[next]);
    assert_eq!(source(&app)?, "Source.txt");
    assert!(std::sync::Arc::ptr_eq(
        &product,
        app.model.studio.product.as_ref().context("previous product")?
    ));
    app.ui.render(&mut app.model, SMALL)?;
    assert!(!app.ui.hits.iter().any(|hit| matches!(hit.action, Action::Convert(_))));
    app.dispatch(Action::Page(Page::Settings), false, None);
    assert_eq!(app.model.page, Page::Settings);
    finish(&mut app);
    assert_eq!(app.model.page, Page::Settings);
    app.key(KeyCode::KeyC, false);
    assert_eq!(source(&app)?, "New.txt");
    assert!(app.model.studio.loaded.is_some());
    assert!(app.model.studio.product.is_none());
    Ok(())
}

#[test]
fn a_missing_attachment_preserves_the_saved_result_and_allows_another_save() -> Result<()> {
    use crate::convert::Done;
    let dir = tempfile::tempdir()?;
    let mut app = converted(dir.path())?;
    let dest = dir.path().join("before.pez");
    app.model.studio.save(FileKind::Chart, dest.clone())?;
    finish(&mut app);
    app.selected(&[chart(dir.path(), "New")?, dir.path().join("missing.ogg")]);
    assert!(app.model.studio.task().is_some());
    assert!(app.model.notice.is_none());
    finish(&mut app);
    assert_eq!(source(&app)?, "Source.txt");
    assert!(app.model.studio.loaded.is_some());
    assert!(matches!(app.model.studio.done, Some(Done::Saved)));
    assert!(app.model.studio.error.is_none());
    assert!(
        app.model
            .notice
            .as_ref()
            .is_some_and(|(msg, _)| msg.contains("Choose one chart"))
    );
    let second = dir.path().join("again.pez");
    app.model.studio.save(FileKind::Chart, second.clone())?;
    finish(&mut app);
    assert_eq!(std::fs::read(dest)?, std::fs::read(second)?);
    Ok(())
}

#[test]
fn choosing_another_file_while_reading_suppresses_the_obsolete_file_error() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut app = converter()?;
    app.selected(&[dir.path().join("missing.pez")]);
    app.selected(&[chart(dir.path(), "Latest")?]);
    finish(&mut app);
    assert_eq!(source(&app)?, "Latest.txt");
    assert!(app.model.studio.loaded.is_some());
    assert!(app.model.notice.is_none());
    Ok(())
}

#[test]
fn a_readable_file_with_a_broken_chart_becomes_the_input_for_reader_retry() -> Result<()> {
    use crate::convert::Choice;
    let dir = tempfile::tempdir()?;
    let mut app = converted(dir.path())?;
    let broken = dir.path().join("damaged.pez");
    std::fs::write(&broken, b"incomplete")?;
    app.selected(&[broken]);
    assert_eq!(source(&app)?, "Source.txt");
    finish(&mut app);
    assert_eq!(source(&app)?, "damaged.pez");
    assert!(app.model.studio.loaded.is_none());
    assert!(app.model.studio.error.is_some());
    assert!(app.model.studio.product.is_none());
    app.model.studio.change(Choice::Reader, false, None)?;
    finish(&mut app);
    assert!(
        app.model
            .studio
            .input
            .as_ref()
            .context("retained input")?
            .format
            .is_some()
    );
    Ok(())
}
