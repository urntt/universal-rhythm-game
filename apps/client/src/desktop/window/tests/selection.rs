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

fn first_difficulty(app: &App) -> Result<[f32; 2]> {
    let hit = app
        .ui
        .hits
        .iter()
        .find(|hit| matches!(hit.action, Action::Browse(Browse::Pick(..))))
        .context("visible difficulty")?;
    Ok([hit.area.cx(), hit.area.cy()])
}

#[test]
fn a_search_commit_cannot_open_an_old_difficulty_before_redraw() -> Result<()> {
    for touch in [false, true] {
        let mut app = library()?;
        app.dispatch(Action::Browse(Browse::Search), false, None);
        app.ui.render(&mut app.model, SMALL)?;
        let point = first_difficulty(&app)?;
        app.ime(Ime::Commit("no such title".into()));
        assert!(app.model.library.browser.hits.is_empty());
        if touch {
            app.touch(3, Started, point);
            app.touch(3, Ended, point);
        } else {
            app.ui.mouse = Some(point);
            app.press(false);
        }
        assert!(!app.model.library.opening());
        assert!(app.model.library.browser.editing);
        app.keyboard(KeyCode::KeyX, Some("x"), false);
        assert_eq!(app.model.library.browser.text, "no such titlex");
    }
    Ok(())
}

#[test]
fn a_finger_held_across_a_query_change_cannot_select_even_the_same_level() -> Result<()> {
    let mut app = library()?;
    app.dispatch(Action::Browse(Browse::Search), false, None);
    app.ui.render(&mut app.model, SMALL)?;
    let point = first_difficulty(&app)?;
    app.touch(2, Started, point);
    // A trailing space keeps the same ordered results but resets the viewport.
    app.ime(Ime::Commit(" ".into()));
    app.ui.render(&mut app.model, SMALL)?;
    assert_eq!(first_difficulty(&app)?, point);
    app.touch(2, Ended, point);
    assert!(!app.model.library.opening());
    app.touch(4, Started, point);
    app.touch(4, Ended, point);
    assert!(app.model.library.opening());
    app.key(KeyCode::Escape, false);
    Ok(())
}

#[test]
fn tab_after_a_query_or_filter_change_uses_the_current_matches_before_redraw() -> Result<()> {
    let mut app = library()?;
    app.ui.render(&mut app.model, SMALL)?;
    app.dispatch(Action::Browse(Browse::Search), false, None);
    app.ime(Ime::Commit("unary".into()));
    app.keyboard(KeyCode::Tab, None, false);
    assert_eq!(app.ui.focus, Some(Action::Browse(Browse::Reset)));
    app.key(KeyCode::Tab, false);
    assert_eq!(app.ui.focus, Some(Action::Browse(Browse::Filter)));
    app.ui.render(&mut app.model, SMALL)?;
    app.key(KeyCode::ArrowRight, false);
    assert!(app.model.library.browser.hits.is_empty());
    for _ in 0..14 {
        app.key(KeyCode::Tab, false);
        assert!(!matches!(app.ui.focus, Some(Action::Browse(Browse::Pick(..)))));
    }
    Ok(())
}

#[test]
fn saving_a_favorite_updates_tab_order_even_if_the_empty_list_has_not_redrawn() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut options = Options::try_parse_from(["urg-player", "--language", "en"])?;
    options.data_dir = Some(dir.path().join("profile"));
    let mut app = App::new(Model::load(&options)?, [320, 280]);
    app.selected(&[chart(dir.path(), "Orbit")?]);
    drain(&mut app);
    app.dispatch(Action::Favorite, false, None);
    assert!(app.model.library.writing());
    app.dispatch(Action::Page(Page::Library), false, None);
    app.dispatch(Action::Browse(Browse::Filter), false, None);
    assert!(app.model.library.browser.hits.is_empty());
    app.ui.render(&mut app.model, SMALL)?;
    app.ui.focus = Some(Action::Browse(Browse::Clear));
    drain(&mut app);
    let result = app.model.library.browser.hits.first().context("saved chart")?;
    let pick = Action::Browse(Browse::Pick(result.card, result.levels[0]));
    app.key(KeyCode::Tab, false);
    assert_eq!(app.ui.focus, Some(pick));
    assert!(app.ui.hits.is_empty());
    app.ui.render(&mut app.model, SMALL)?;
    control(&app, pick)?;
    Ok(())
}

#[test]
fn sorting_an_empty_list_retires_the_previous_reset_button() -> Result<()> {
    let mut app = library()?;
    app.dispatch(Action::Browse(Browse::Filter), false, None);
    assert!(app.model.library.browser.hits.is_empty());
    app.ui.render(&mut app.model, SMALL)?;
    let reset = control(&app, Action::Browse(Browse::Reset))?.area;
    let old = app.model.library.browser.order;
    app.ui.focus = Some(Action::Browse(Browse::Order));
    app.key(KeyCode::ArrowRight, false);
    let sorted = app.model.library.browser.order;
    assert_ne!(old, sorted);
    assert!(app.model.library.browser.hits.is_empty());
    app.ui.mouse = Some([reset.cx(), reset.cy()]);
    app.press(false);
    assert_eq!(app.model.library.browser.order, sorted);
    app.ui.render(&mut app.model, SMALL)?;
    let reset = control(&app, Action::Browse(Browse::Reset))?.area;
    app.ui.mouse = Some([reset.cx(), reset.cy()]);
    app.press(false);
    assert_eq!(app.model.library.browser.order, old);
    Ok(())
}
