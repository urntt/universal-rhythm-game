//! Exercise the target of a selected file and the delay between winit's individual file events.

use super::*;

pub(super) fn library() -> Result<App> {
    let model = Model::new(&Options::try_parse_from(["urg-player", "--language", "en"])?)?;
    assert_eq!(model.page, Page::Library);
    Ok(App::new(model, [320, 280]))
}

pub(super) fn chart(dir: &std::path::Path, title: &str) -> Result<PathBuf> {
    let path = dir.join(format!("{title}.txt"));
    std::fs::write(&path, format!("&title={title}\n&inote_5=(120){{4}}1,2,E\n"))?;
    Ok(path)
}

#[test]
fn an_empty_multi_selection_is_also_a_cancelled_dialog() {
    assert_eq!(selected_paths(None), None);
    assert_eq!(selected_paths(Some(Vec::new())), None);
    let files = vec![PathBuf::from("track.ogg"), PathBuf::from("chart.txt")];
    assert_eq!(selected_paths(Some(files.clone())), Some(files));
}

#[test]
fn the_first_player_tab_opens_a_preview_without_replacing_conversion_input() -> Result<()> {
    let mut app = library()?;
    let dir = tempfile::tempdir()?;
    app.dispatch(Action::Page(Page::Convert), false, None);
    app.selected(&[chart(dir.path(), "Source")?]);
    app.model.studio.finish()?;
    for size in [SMALL, [1280.0, 800.0]] {
        app.ui.render(&mut app.model, size)?;
        let tab = control(&app, Action::OpenPreview)?;
        let picker = control(&app, Action::Open)?;
        assert_ne!(tab.area, picker.area);
        app.ui.focus = Some(Action::OpenPreview);
        assert_eq!(
            keys::shortcut(
                KeyCode::Enter,
                app.modifiers,
                app.model.page,
                app.ui.focus,
                false,
                false
            ),
            Some((Action::OpenPreview, false))
        );
    }
    let failure = app.model.preview_paths(&[dir.path().join("missing.txt")]);
    app.file_result(failure);
    drain(&mut app);
    assert_eq!(app.model.page, Page::Convert);
    assert!(app.model.notice.is_some());
    assert!(app.model.song.is_none());
    assert_eq!(app.ui.focus, Some(Action::OpenPreview));
    let preview = app.model.preview_paths(&[chart(dir.path(), "Preview")?]);
    app.file_result(preview);
    drain(&mut app);
    assert_eq!(app.model.page, Page::Player);
    assert_eq!(app.model.song.as_ref().context("preview")?.input.name, "Preview.txt");
    app.key(KeyCode::KeyC, false);
    assert_eq!(app.model.page, Page::Convert);
    assert_eq!(app.model.studio.input.as_ref().context("converter")?.name, "Source.txt");
    app.ui.render(&mut app.model, SMALL)?;
    control(&app, Action::Page(Page::Player))?;
    assert!(!app.ui.hits.iter().any(|hit| hit.action == Action::OpenPreview));
    Ok(())
}

#[test]
fn escape_without_a_preview_returns_to_the_library_and_keeps_the_picker_reachable() -> Result<()> {
    let mut app = library()?;
    app.dispatch(Action::Page(Page::Convert), false, None);
    app.key(KeyCode::Escape, false);
    assert_eq!(app.model.page, Page::Library);
    app.ui.render(&mut app.model, SMALL)?;
    control(&app, Action::OpenPreview)?;
    control(&app, Action::Open)?;
    Ok(())
}

#[test]
fn a_drop_is_not_forwarded_to_the_converter_after_navigation() -> Result<()> {
    let mut app = library()?;
    let dir = tempfile::tempdir()?;
    let now = Instant::now();
    app.dropped_file(chart(dir.path(), "Dropped")?, now);
    app.dispatch(Action::Page(Page::Convert), false, None);
    app.poll_drop(now + DROP_WINDOW);
    assert_eq!(app.model.page, Page::Convert);
    assert!(app.model.studio.input.is_none());
    assert!(app.model.song.is_none());
    assert!(app.model.notice.is_none());
    Ok(())
}

#[test]
fn a_later_file_selection_supersedes_the_drop_even_on_the_same_page() -> Result<()> {
    let mut app = library()?;
    let dir = tempfile::tempdir()?;
    let now = Instant::now();
    app.selected(&[chart(dir.path(), "Playing")?]);
    app.dropped_file(chart(dir.path(), "Dropped")?, now);
    app.selected(&[chart(dir.path(), "Chosen")?]);
    app.poll_drop(now + DROP_WINDOW);
    drain(&mut app);
    assert_eq!(app.model.song.as_ref().context("player")?.input.name, "Chosen.txt");
    Ok(())
}

#[test]
fn a_drop_waits_for_the_last_attachment_and_only_opens_once() -> Result<()> {
    let mut app = library()?;
    let dir = tempfile::tempdir()?;
    let now = Instant::now();
    let art = dir.path().join("bg.png");
    std::fs::write(&art, b"broken image")?;
    app.dropped_file(chart(dir.path(), "Together")?, now);
    app.dropped_file(art, now + DROP_WINDOW / 2);
    app.poll_drop(now + DROP_WINDOW);
    assert!(app.model.song.is_none());
    app.poll_drop(now + 2 * DROP_WINDOW);
    drain(&mut app);
    let input = &app.model.song.as_ref().context("player")?.input;
    assert_eq!(input.name, "Together.txt");
    assert_eq!(input.attachments[0].0, "bg.png");
    app.dispatch(Action::Page(Page::Library), false, None);
    app.poll_drop(now + 3 * DROP_WINDOW);
    assert_eq!(app.model.page, Page::Library);
    Ok(())
}
