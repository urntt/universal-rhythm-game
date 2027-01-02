//! Drop-down lists opened from buttons that used to step through their choices (D794).

use super::*;
use crate::Language;
use crate::model::{Menu, Speed};
use urg_client::choices::CHOICES;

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
    app.ui.focus = Some(Action::Adjust(Setting::Monitor));
    app.ui.render(&mut app.model, SMALL)?;
    let before = app.model.settings.monitor;
    tap(&mut app, 1, Action::Adjust(Setting::Monitor))?;
    assert_eq!(app.model.settings.monitor, !before);
    assert!(app.model.menu.is_none());
    Ok(())
}

#[test]
fn the_note_speed_opens_a_slider_and_takes_a_typed_value_for_each_view_on_its_own() -> Result<()> {
    let model = Model::new(&Options::try_parse_from([
        "urg-player",
        "--demo",
        "adx",
        "--language",
        "en",
    ])?)?;
    let mut app = App::new(model, [960, 640]);
    let size = [960.0, 640.0];
    // The ring's speed opens with its slider, and the whole value is selected, so typing replaces it.
    app.ui.render(&mut app.model, size)?;
    tap(&mut app, 1, Action::SpeedPopup)?;
    assert!(
        app.model
            .speed_edit
            .as_ref()
            .is_some_and(|edit| edit.popup && edit.which == Speed::Ring)
    );
    app.ui.render(&mut app.model, size)?;
    for word in ["Ring speed", "1.00", "10.00"] {
        assert!(app.ui.scene.words.iter().any(|w| w.value == word), "{word}");
    }
    // Space and letters are not shortcuts while typing.
    type_in(&mut app, "8 x.3");
    app.keyboard(KeyCode::Enter, None, false);
    assert!(app.model.speed_edit.is_none());
    assert_eq!(app.model.settings.ring_speed, 8.3);
    let song = app.model.song.as_ref().context("song")?;
    assert_eq!(song.player.ring_speeds(), [8.3, 7.5]);
    assert!(!song.player.is_playing(app.model.audible()));
    // A value past the limit stops at it; one that is not a number leaves the value as it was.
    app.ui.render(&mut app.model, size)?;
    tap(&mut app, 2, Action::SpeedPopup)?;
    type_in(&mut app, "99");
    app.keyboard(KeyCode::Enter, None, false);
    assert_eq!(app.model.settings.ring_speed, 10.0);
    app.ui.render(&mut app.model, size)?;
    tap(&mut app, 3, Action::SpeedPopup)?;
    type_in(&mut app, ".");
    app.keyboard(KeyCode::Enter, None, false);
    assert_eq!(app.model.settings.ring_speed, 10.0);
    // The slider sets the value at once; Esc puts it back; the arrow keys move one step.
    app.ui.render(&mut app.model, size)?;
    tap(&mut app, 4, Action::SpeedPopup)?;
    app.ui.render(&mut app.model, size)?;
    let slider = control(&app, Action::SlideSpeed(Speed::Ring))?.area;
    app.touch(5, Started, [slider.x + 1.0, slider.cy()]);
    app.touch(5, Ended, [slider.x + 1.0, slider.cy()]);
    assert_eq!(app.model.settings.ring_speed, 1.0);
    assert!(app.model.speed_edit.is_some(), "the slider keeps the value open");
    app.keyboard(KeyCode::Escape, None, false);
    assert_eq!(app.model.settings.ring_speed, 10.0);
    app.ui.render(&mut app.model, size)?;
    tap(&mut app, 6, Action::SpeedPopup)?;
    app.keyboard(KeyCode::ArrowDown, None, false);
    app.keyboard(KeyCode::Enter, None, false);
    assert_eq!(app.model.settings.ring_speed, 9.75);
    // The letter shortcut steps the ring's speed and leaves the falling multiplier alone.
    app.key(KeyCode::KeyS, false);
    assert_eq!(app.model.settings.ring_speed, 10.0);
    assert_eq!(app.model.settings.scroll, 1.0);
    Ok(())
}

#[test]
fn nightcore_multiplies_only_the_base_rate_and_preserves_loop_and_position() -> Result<()> {
    use urg_audio::speed::Pitch;
    let model = Model::new(&Options::try_parse_from([
        "urg-player",
        "--demo",
        "adx",
        "--language",
        "en",
    ])?)?;
    let mut app = App::new(model, [960, 640]);
    app.model.set_speed(Speed::Rate, 1.37)?;
    let player = &mut app.model.song.as_mut().context("song")?.player;
    player.set_loop(0.0, Some((3.0, 8.0)))?;
    player.seek(0.0, 5.0)?;
    let bounds = player.transport().loop_range();
    assert!(bounds.is_some());
    let toggle = Action::Adjust(Setting::Nightcore);
    app.model.apply(toggle, false, None)?;
    let rate = |app: &App| -> Result<f64> {
        let transport = app.model.song.as_ref().context("song")?.player.transport();
        assert_eq!(transport.loop_range(), bounds);
        assert_eq!(transport.position(app.model.audible()).position, 5.0);
        Ok(transport.rate())
    };
    assert_eq!(rate(&app)?, 2.055);
    app.ui.render(&mut app.model, [960.0, 640.0])?;
    assert!(app.ui.scene.words.iter().any(|w| w.value == "2.055×"));
    tap(&mut app, 1, Action::Speed)?;
    assert_eq!(
        app.model.speed_edit.as_ref().map(|edit| edit.text.as_str()),
        Some("1.37")
    );
    app.keyboard(KeyCode::ArrowUp, None, false);
    assert_eq!(rate(&app)?, 2.25);
    app.keyboard(KeyCode::Escape, None, false);
    assert_eq!(rate(&app)?, 2.055);
    app.model.set_speed(Speed::Rate, 3.0)?;
    assert_eq!(rate(&app)?, 4.0);
    app.model.apply(toggle, false, None)?;
    assert_eq!(rate(&app)?, 3.0);
    assert_eq!(app.model.settings.playback_controls().pitch, Pitch::Keep);
    app.model.set_speed(Speed::Rate, 4.0)?;
    app.model.apply(toggle, false, None)?;
    assert_eq!(rate(&app)?, 4.0);
    assert_eq!(app.model.settings.playback_controls().pitch, Pitch::FollowSpeed);
    Ok(())
}

#[test]
fn the_music_speed_list_also_takes_a_typed_rate_and_marks_no_listed_one_for_it() -> Result<()> {
    let model = Model::new(&Options::try_parse_from([
        "urg-player",
        "--demo",
        "adx",
        "--language",
        "en",
    ])?)?;
    let mut app = App::new(model, [960, 640]);
    let size = [960.0, 640.0];
    let rate = |app: &App| -> Result<f64> { Ok(app.model.song.as_ref().context("song")?.player.transport().rate()) };
    // The list opens with the rate selected in its field, so typing replaces it (D814).
    app.ui.render(&mut app.model, size)?;
    tap(&mut app, 1, Action::Speed)?;
    assert_eq!(app.model.menu.map(|menu| menu.owner), Some(Action::Speed));
    assert!(
        app.model
            .speed_edit
            .as_ref()
            .is_some_and(|edit| edit.which == Speed::Rate)
    );
    app.ui.render(&mut app.model, size)?;
    let field = app
        .ui
        .scene
        .words
        .iter()
        .find(|w| w.value == "1")
        .context("typed rate")?;
    assert_eq!(field.selection.as_ref().map(|(range, _)| range.clone()), Some(0..1));
    type_in(&mut app, "1 r.37");
    app.keyboard(KeyCode::Enter, None, false);
    assert!(app.model.menu.is_none() && app.model.speed_edit.is_none());
    assert_eq!((app.model.settings.rate, rate(&app)?), (1.37, 1.37));
    assert!(
        !app.model
            .song
            .as_ref()
            .context("song")?
            .player
            .is_playing(app.model.audible())
    );
    // No listed rate is marked current, and the arrow keys move to the listed ones next to it.
    app.ui.render(&mut app.model, size)?;
    tap(&mut app, 2, Action::Speed)?;
    assert_eq!(
        app.model.menu_choices(Action::Speed).map(|(_, current)| current),
        Some(None)
    );
    assert_eq!(app.model.menu.map(|menu| menu.selected), Some(crate::model::NONE));
    app.keyboard(KeyCode::ArrowDown, None, false);
    assert_eq!(rate(&app)?, 1.25);
    let listed = CHOICES.rates.iter().position(|&r| r == 1.25);
    assert_eq!(app.model.menu.map(|menu| menu.selected), listed);
    // Esc puts back the rate the edit began with and closes the list.
    app.keyboard(KeyCode::Escape, None, false);
    assert!(app.model.menu.is_none());
    assert_eq!((app.model.settings.rate, rate(&app)?), (1.37, 1.37));
    // Past the limits a typed rate stops at them, and one that is not a number leaves the rate alone.
    for (id, text, expected) in [(3, "9", 4.0), (4, ".", 4.0), (5, "0,1", 0.25), (6, "0.833", 0.83)] {
        app.ui.render(&mut app.model, size)?;
        tap(&mut app, id, Action::Speed)?;
        type_in(&mut app, text);
        app.keyboard(KeyCode::Enter, None, false);
        assert_eq!(rate(&app)?, expected, "{text}");
    }
    // A listed rate picked from the list replaces what was being typed.
    app.ui.render(&mut app.model, size)?;
    tap(&mut app, 7, Action::Speed)?;
    type_in(&mut app, "3");
    app.ui.render(&mut app.model, size)?;
    tap(
        &mut app,
        8,
        Action::Pick(CHOICES.rates.iter().position(|&r| r == 1.5).context("1.5")?),
    )?;
    assert!(app.model.speed_edit.is_none() && app.model.menu.is_none());
    assert_eq!(rate(&app)?, 1.5);
    // R moves on to the next listed rate, from a typed one too.
    app.model.set_speed(Speed::Rate, 1.37)?;
    app.key(KeyCode::KeyR, false);
    assert_eq!(rate(&app)?, 1.5);
    Ok(())
}
