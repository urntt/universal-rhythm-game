//! Reproduce the delay between winit's individual file events and the combined selection.

use super::*;

fn library() -> Result<App> {
    let model = Model::new(&Options::try_parse_from(["urg-player", "--language", "en"])?)?;
    assert_eq!(model.page, Page::Library);
    Ok(App::new(model, [320, 280]))
}

fn chart(dir: &std::path::Path, title: &str) -> Result<PathBuf> {
    let path = dir.join(format!("{title}.txt"));
    std::fs::write(&path, format!("&title={title}\n&inote_5=(120){{4}}1,2,E\n"))?;
    Ok(path)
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
    let input = &app.model.song.as_ref().context("player")?.input;
    assert_eq!(input.name, "Together.txt");
    assert_eq!(input.attachments[0].0, "bg.png");
    app.dispatch(Action::Page(Page::Library), false, None);
    app.poll_drop(now + 3 * DROP_WINDOW);
    assert_eq!(app.model.page, Page::Library);
    Ok(())
}
