//! The header, the favorite button and the list of shortcuts match the web player (D823).

use super::*;
use urg_client::hud::Part;

const LARGE: [f32; 2] = [1280.0, 800.0];

fn player() -> Result<App> {
    let mut app = selection::library()?;
    let root = tempfile::tempdir()?;
    let chart = root.path().join("Keys.txt");
    std::fs::write(&chart, "&title=Keys\n&inote_5=(120){4}1,2,E\n")?;
    app.selected(&[chart]);
    drain(&mut app);
    assert_eq!(app.model.page, Page::Player);
    app.ui.render(&mut app.model, LARGE)?;
    Ok(app)
}

#[test]
fn the_favorite_button_sits_beside_the_title_and_not_in_the_header() -> Result<()> {
    let app = player()?;
    // The chart has no music, so the notice that says so covers the title for now, and the button waits beside it.
    let heart = control(&app, Action::Favorite)?.area;
    let title = app.ui.hud_box(Part::Title).context("title part")?;
    assert!(
        heart.x > title.x && heart.cy() > title.y && heart.cy() < title.bottom(),
        "{heart:?} by {title:?}"
    );
    assert!(heart.y > 68.0, "below the header");
    let notice = control(&app, Action::DismissNotice)?.area;
    assert!(heart.x >= notice.right(), "beside the notice");
    Ok(())
}

#[test]
fn the_keyboard_button_lists_the_shortcuts_until_it_is_closed() -> Result<()> {
    let mut app = player()?;
    app.pointer_action(control(&app, Action::Shortcuts)?.action, false, None);
    assert!(app.model.shortcuts);
    app.ui.render(&mut app.model, LARGE)?;
    let words: Vec<&str> = app.ui.scene.words.iter().map(|word| word.value.as_str()).collect();
    for word in ["Shortcuts", "Space", "Shift + B", "Esc"] {
        assert!(words.contains(&word), "{word} in {words:?}");
    }
    // Nothing under the list can be pressed while it is open: a click beside it closes it, one on it does nothing.
    let centre = [LARGE[0] * 0.5, LARGE[1] * 0.5];
    assert_eq!(app.ui.hit(centre).map(|hit| hit.action), Some(Action::CloseMenu));
    assert_eq!(app.ui.hit([8.0, 400.0]).map(|hit| hit.action), Some(Action::Shortcuts));
    app.key(KeyCode::Escape, false);
    assert!(!app.model.shortcuts);
    app.pointer_action(Action::Shortcuts, false, None);
    app.pointer_action(Action::Page(Page::Library), false, None);
    assert!(!app.model.shortcuts, "a page change closes it");
    Ok(())
}
