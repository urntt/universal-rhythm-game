//! The controls hide a moment into playback and come back on input, as on the web player (D831).

use super::*;
use crate::model::{CONTROLS_LINGER, Popup, Setting};

const SIZE: [f32; 2] = [1280.0, 800.0];

fn playing() -> Result<App> {
    let model = Model::new(&Options::try_parse_from([
        "urg-player",
        "--demo",
        "adx",
        "--language",
        "en",
    ])?)?;
    let mut app = App::new(model, [1280, 800]);
    app.ui.render(&mut app.model, SIZE)?;
    app.key(KeyCode::Space, false);
    assert!(app.model.is_playing());
    assert!(!app.model.settings.hide);
    idle(&mut app)?;
    assert!(!app.ui.quiet, "controls stay visible by default");
    app.model.apply(Action::Adjust(Setting::Hide), false, None)?;
    Ok(app)
}

/// Renders a frame as if no input had come for longer than the controls stay.
fn idle(app: &mut App) -> Result<()> {
    app.model.controls_shown = app.model.clock() - CONTROLS_LINGER - 0.5;
    app.ui.render(&mut app.model, SIZE)
}

fn shown(app: &App, action: Action) -> bool {
    control(app, action).is_ok()
}

const HIDDEN: [Action; 6] = [
    Action::Toggle,
    Action::Favorite,
    Action::Difficulty,
    Action::Fullscreen,
    Action::EditLayout,
    Action::Popup(Popup::View),
];

#[test]
fn playback_hides_the_controls_until_input_and_the_stage_takes_their_room() -> Result<()> {
    let mut app = playing()?;
    app.ui.render(&mut app.model, SIZE)?;
    assert!(!app.ui.quiet, "the controls stay for a moment after the play key");
    let before = stage(&app)?;
    idle(&mut app)?;
    assert!(app.ui.quiet);
    for action in HIDDEN {
        assert!(!shown(&app, action), "{action:?}");
    }
    // The title and the score stay, and the chart grows into the bar's room.
    assert!(app.ui.scene.words.iter().any(|w| w.value == "Unary"));
    let after = stage(&app)?;
    assert!(after.h > before.h, "{after:?} {before:?}");
    // Moving the pointer brings everything back.
    app.pointer(winit::dpi::PhysicalPosition::new(640.0, 400.0));
    app.ui.render(&mut app.model, SIZE)?;
    assert!(!app.ui.quiet);
    for action in HIDDEN {
        assert!(shown(&app, action), "{action:?}");
    }
    // So does a key, and pausing keeps them.
    idle(&mut app)?;
    app.key(KeyCode::Space, false);
    assert!(!app.model.is_playing());
    idle(&mut app)?;
    assert!(!app.ui.quiet, "paused");
    Ok(())
}

#[test]
fn an_open_panel_the_layout_editor_a_focused_control_or_the_setting_keep_the_controls() -> Result<()> {
    let mut app = playing()?;
    app.model.popup = Some(Popup::Mixer);
    idle(&mut app)?;
    assert!(!app.ui.quiet, "panel");
    app.model.popup = None;
    app.model.editing_layout = true;
    idle(&mut app)?;
    assert!(!app.ui.quiet, "layout editor");
    app.model.editing_layout = false;
    app.ui.focus = Some(Action::Toggle);
    idle(&mut app)?;
    assert!(!app.ui.quiet, "keyboard focus");
    app.ui.focus = None;
    app.model.apply(Action::Adjust(Setting::Hide), false, None)?;
    assert!(!app.model.settings.hide);
    idle(&mut app)?;
    assert!(!app.ui.quiet, "setting off");
    // Closing a panel starts the wait again rather than hiding at once.
    app.model.apply(Action::Adjust(Setting::Hide), false, None)?;
    app.model.popup = Some(Popup::View);
    app.ui.render(&mut app.model, SIZE)?;
    app.model.popup = None;
    app.ui.render(&mut app.model, SIZE)?;
    assert!(!app.ui.quiet, "just closed");
    idle(&mut app)?;
    assert!(app.ui.quiet);
    Ok(())
}

#[test]
fn double_pause_guards_only_direct_pause_and_disarms_on_interruption() -> Result<()> {
    let mut app = playing()?;
    let press = |app: &mut App| app.pointer_action(Action::Toggle, false, None);
    assert!(!app.model.settings.double_pause);
    press(&mut app);
    assert!(!app.model.is_playing());
    app.model.apply(Action::Adjust(Setting::DoublePause), false, None)?;
    press(&mut app);
    assert!(app.model.is_playing());
    app.model.reveal_controls();
    press(&mut app);
    assert!(app.model.is_playing());
    app.ui.render(&mut app.model, SIZE)?;
    assert!(
        app.ui
            .scene
            .words
            .iter()
            .any(|word| word.value == "Press again to pause")
    );
    app.cancel_input();
    press(&mut app);
    assert!(app.model.is_playing());
    app.pointer_action(Action::Seek, false, Some(0.1));
    press(&mut app);
    assert!(app.model.is_playing());
    press(&mut app);
    assert!(!app.model.is_playing());
    press(&mut app);
    app.key(KeyCode::Space, false);
    assert!(!app.model.is_playing());
    press(&mut app);
    press(&mut app);
    assert!(app.model.is_playing());
    app.dispatch(Action::Page(Page::Settings), false, None);
    assert!(!app.model.is_playing());
    Ok(())
}

#[test]
fn input_markers_follow_all_contacts_even_without_playback_and_never_activate_a_second_control() -> Result<()> {
    use TouchPhase::*;
    use urg_renderer::batch::STRIDE;

    let mut app = playing()?;
    app.key(KeyCode::Space, false);
    app.ui.render(&mut app.model, SIZE)?;
    let area = stage(&app)?;
    let left = [area.cx() - 43.0, area.cy() - 33.0];
    let right = [area.cx() + 19.0, area.cy() + 65.0];
    app.touch(11, Started, left);
    assert!(app.ui.input_markers.is_empty());
    app.touch(11, Ended, left);
    app.model.apply(Action::Adjust(Setting::InputMarkers), false, None)?;
    app.touch(11, Started, left);
    app.touch(u64::MAX, Started, right);
    assert_eq!(app.ui.input_markers.len(), 2);
    let next = [left[0] - 11.0, left[1] + 23.0];
    app.touch(11, Moved, next);
    app.ui.render(&mut app.model, SIZE)?;
    let shapes = app.ui.scene.shapes.data().as_chunks::<STRIDE>().0;
    for point in [next, right] {
        assert_eq!(shapes.iter().filter(|row| row[..2] == point).count(), 3);
    }
    let play = control(&app, Action::Toggle)?.area;
    app.touch(99, Started, [play.cx(), play.cy()]);
    app.touch(99, Ended, [play.cx(), play.cy()]);
    assert_eq!(app.ui.input_markers.len(), 2);
    assert!(!app.model.is_playing());
    app.touch(11, Ended, next);
    assert_eq!(app.ui.input_markers.len(), 1);
    app.touch(u64::MAX, Cancelled, right);
    assert!(app.ui.input_markers.is_empty());
    app.ui.mouse = Some(right);
    app.mouse_button(ElementState::Pressed, MouseButton::Left);
    app.mark_input(None, Moved, left);
    assert_eq!(app.ui.input_markers.get(&None), Some(&left));
    app.touch(42, Started, right);
    app.mouse_button(ElementState::Released, MouseButton::Left);
    assert_eq!(app.ui.input_markers.len(), 1);
    assert_eq!(app.ui.input_markers.get(&Some(42)), Some(&right));
    app.cancel_input();
    assert!(app.ui.input_markers.is_empty());
    app.mark_input(None, Started, right);
    app.model.editing_layout = true;
    app.ui.render(&mut app.model, SIZE)?;
    assert!(app.ui.input_markers.is_empty());
    Ok(())
}
