//! The built-in packages must also be replaceable without ever opening the wrong song.

use super::*;
use crate::Sample;

fn pick(app: &App, sample: Sample, level: usize) -> Result<Action> {
    let library = &app.model.library;
    let card = library
        .entries
        .iter()
        .position(|e| library.sample(&e.card.id) == Some(sample))
        .context("sample")?;
    Ok(Action::Browse(Browse::Pick(card, level)))
}

#[test]
fn only_the_last_sample_reaches_the_history_even_when_the_catalog_is_reordered() -> Result<()> {
    let mut app = library()?;
    let adx = pick(&app, Sample::Adx, 0)?;
    let pez = pick(&app, Sample::Pez, 0)?;
    app.pointer_action(adx, false, None);
    assert!(app.model.library.opening());
    assert_eq!(app.model.page, Page::Library);
    assert!(app.model.song.is_none());
    app.pointer_action(pez, false, None);
    assert!(app.model.library.active().is_none());
    app.model.library.entries.reverse();
    drain(&mut app);
    assert_eq!(app.model.page, Page::Player);
    let song = app.model.song.as_ref().context("last choice")?;
    assert_eq!(song.input.sample, Some(Sample::Pez));
    let library = &app.model.library;
    let active = library.active().context("entry")?;
    assert_eq!(library.sample(&active.card.id), Some(Sample::Pez));
    assert!(active.last_opened.is_some());
    let unused = library
        .entries
        .iter()
        .find(|e| library.sample(&e.card.id) == Some(Sample::Adx))
        .context("other")?;
    assert!(unused.last_opened.is_none());
    Ok(())
}

#[test]
fn escape_or_settings_leave_the_existing_preview_and_history_intact() -> Result<()> {
    let mut app = library()?;
    let root = tempfile::tempdir()?;
    app.selected(&[selection::chart(root.path(), "Local")?]);
    drain(&mut app);
    app.key(KeyCode::Escape, false);
    let original = app.model.library.entries.clone();
    let demo = pick(&app, Sample::Adx, 4)?;
    app.ui.focus = Some(demo);
    app.key(KeyCode::Enter, false);
    app.key(KeyCode::Escape, false);
    drain(&mut app);
    assert_eq!(app.ui.focus, Some(demo));
    assert_eq!(app.model.page, Page::Library);
    assert_eq!(app.model.library.entries, original);
    app.key(KeyCode::Enter, false);
    app.dispatch(Action::Page(Page::Settings), false, None);
    drain(&mut app);
    assert_eq!(app.model.page, Page::Settings);
    assert_eq!(app.model.library.entries, original);
    assert_eq!(app.model.song.as_ref().context("old preview")?.title(), "Local");
    Ok(())
}

#[test]
fn accepting_a_sample_uses_the_exact_keyboard_choice_and_returns_to_it() -> Result<()> {
    let mut app = library()?;
    let action = pick(&app, Sample::Adx, 4)?;
    app.ui.focus = Some(action);
    app.key(KeyCode::Enter, false);
    assert_eq!(app.model.page, Page::Library);
    assert!(app.model.library.opening());
    drain(&mut app);
    let player = &app.model.song.as_ref().context("demo")?.player;
    assert_eq!(player.id(), "remaster");
    assert_eq!(player.transport().position(0.0).position, 0.0);
    assert!(!app.model.is_playing());
    app.key(KeyCode::Escape, false);
    assert_eq!(app.ui.focus, Some(action));
    app.key(KeyCode::Enter, false);
    let other = pick(&app, Sample::Pez, 0)?;
    app.pointer_action(other, false, None);
    let root = tempfile::tempdir()?;
    app.selected(&[selection::chart(root.path(), "Later")?]);
    drain(&mut app);
    assert_eq!(app.model.song.as_ref().context("local")?.title(), "Later");
    assert!(
        app.model.library.entries.iter().all(|entry| {
            app.model.library.sample(&entry.card.id) != Some(Sample::Pez) || entry.last_opened.is_none()
        })
    );
    Ok(())
}
