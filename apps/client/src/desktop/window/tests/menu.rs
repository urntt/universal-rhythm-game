//! Drop-down lists opened from buttons that used to step through their choices (D794).

use super::*;
use crate::Language;
use crate::model::Menu;

fn tap(app: &mut App, id: u64, action: Action) -> Result<()> {
    let area = control(app, action)?.area;
    app.touch(id, Started, [area.cx(), area.cy()]);
    app.touch(id, Ended, [area.cx(), area.cy()]);
    Ok(())
}

#[test]
fn a_tap_opens_the_list_and_a_second_tap_picks_from_it() -> Result<()> {
    let mut app = settings()?;
    tap(&mut app, 1, Action::Adjust(Setting::Theme))?;
    assert_eq!(
        app.model.menu,
        Some(Menu {
            owner: Action::Adjust(Setting::Theme),
            selected: 0,
        })
    );
    assert!(!app.model.settings.light, "opening the list changes nothing");
    app.ui.render(&mut app.model, SMALL)?;
    assert!(app.ui.scene.words.iter().any(|word| word.value == "Light"));
    tap(&mut app, 2, Action::Pick(1))?;
    assert!(app.model.settings.light);
    assert!(app.model.menu.is_none());
    Ok(())
}

#[test]
fn a_tap_outside_the_list_closes_it_without_touching_what_is_under_it() -> Result<()> {
    let mut app = settings()?;
    tap(&mut app, 1, Action::Adjust(Setting::Theme))?;
    app.ui.render(&mut app.model, SMALL)?;
    let list = app
        .ui
        .hits
        .iter()
        .filter(|hit| matches!(hit.action, Action::Pick(_)))
        .map(|hit| hit.area)
        .collect::<Vec<_>>();
    // A point of a control outside the list: the corner of the first one that no choice covers.
    let outside = app
        .ui
        .hits
        .iter()
        .filter(|hit| !matches!(hit.action, Action::Pick(_) | Action::CloseMenu))
        .map(|hit| [hit.area.x + 1.0, hit.area.y + 1.0])
        .find(|point| list.iter().all(|area| !area.contains(*point)))
        .context("a control outside the list")?;
    let page = app.model.page;
    app.touch(2, Started, outside);
    app.touch(2, Ended, outside);
    assert!(app.model.menu.is_none());
    assert_eq!(app.model.page, page);
    assert_eq!(app.model.settings.language, Language::English);
    assert!(!app.model.settings.light);
    Ok(())
}

#[test]
fn keys_move_through_the_list_and_escape_keeps_the_current_choice() -> Result<()> {
    let mut app = settings()?;
    app.ui.focus = Some(Action::Adjust(Setting::Theme));
    app.key(KeyCode::Enter, false);
    assert!(app.model.menu.is_some());
    app.key(KeyCode::ArrowDown, false);
    app.key(KeyCode::Escape, false);
    assert!(app.model.menu.is_none());
    assert!(!app.model.settings.light);
    assert_eq!(app.ui.focus, Some(Action::Adjust(Setting::Theme)));
    app.key(KeyCode::Enter, false);
    app.key(KeyCode::End, false);
    app.key(KeyCode::Enter, false);
    assert!(app.model.settings.light);
    assert_eq!(app.ui.focus, Some(Action::Adjust(Setting::Theme)));
    // The arrow keys on the focused row still step without a list.
    app.key(KeyCode::ArrowLeft, false);
    assert!(!app.model.settings.light);
    assert!(app.model.menu.is_none());
    Ok(())
}

#[test]
fn a_switch_turns_on_and_off_without_a_list() -> Result<()> {
    let mut app = settings()?;
    app.ui.render(&mut app.model, [960.0, 900.0])?;
    let before = app.model.settings.monitor;
    tap(&mut app, 1, Action::Adjust(Setting::Monitor))?;
    assert_eq!(app.model.settings.monitor, !before);
    assert!(app.model.menu.is_none());
    Ok(())
}

#[test]
fn the_note_speed_list_changes_the_preview_and_is_saved_with_the_settings() -> Result<()> {
    let model = Model::new(&Options::try_parse_from([
        "urg-player",
        "--demo",
        "adx",
        "--language",
        "en",
    ])?)?;
    let mut app = App::new(model, [960, 640]);
    app.ui.render(&mut app.model, [960.0, 640.0])?;
    tap(&mut app, 1, Action::Scroll)?;
    let rates = &urg_client::choices::CHOICES.rates;
    let index = rates.iter().position(|&rate| rate == 2.0).context("2x")?;
    app.ui.render(&mut app.model, [960.0, 640.0])?;
    assert!(app.ui.scene.words.iter().any(|word| word.value == "Note speed"));
    tap(&mut app, 2, Action::Pick(index))?;
    assert_eq!(app.model.settings.scroll, 2.0);
    let song = app.model.song.as_ref().context("song")?;
    assert_eq!(song.player.scroll_rate(), 2.0);
    // The letter shortcut still steps to the next speed.
    app.key(KeyCode::KeyS, false);
    assert_eq!(app.model.settings.scroll, rates[index + 1]);
    Ok(())
}
