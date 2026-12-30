//! Drive the application's real event callbacks on a private, unmapped native window.

use super::*;
use winit::dpi::LogicalPosition;
use winit::event::{DeviceId, Touch};

pub(super) fn check_inputs(app: &mut App, events: &ActiveEventLoop) -> Result<()> {
    let window = &app.screen.as_ref().context("window")?.window;
    let id = window.id();
    let scale = window.scale_factor();
    let device_id = DeviceId::dummy();
    app.model.notice = None;
    app.ui.focus = None;
    app.model.settings_scroll = 0.0;
    assert!(app.paint()?);
    // A switch acts on a single click; a list such as the theme opens instead (D794).
    let [x, y] = center(app, Setting::Auto)?;
    let point = LogicalPosition::new(x, y).to_physical(scale);
    let touch = |phase| {
        WindowEvent::Touch(Touch {
            device_id,
            phase,
            location: point,
            force: None,
            id: 8,
        })
    };
    let click = |app: &mut App| {
        app.window_event(
            events,
            id,
            WindowEvent::CursorMoved {
                device_id,
                position: point,
            },
        );
        for state in [ElementState::Pressed, ElementState::Released] {
            let button = MouseButton::Left;
            app.window_event(
                events,
                id,
                WindowEvent::MouseInput {
                    device_id,
                    button,
                    state,
                },
            );
        }
    };
    let wheel = |app: &mut App, delta| {
        app.window_event(
            events,
            id,
            WindowEvent::MouseWheel {
                device_id,
                delta,
                phase: Moved,
            },
        );
    };

    let initial = app.model.settings.auto;
    app.window_event(events, id, touch(Started));
    assert!(app.finger.is_some());
    app.window_event(events, id, WindowEvent::Occluded(true));
    assert!(app.hidden && app.finger.is_none());
    app.window_event(events, id, touch(Ended));
    click(app);
    assert_eq!(app.model.settings.auto, initial, "queued click while occluded");
    assert!(!app.paint()?);
    app.window_event(events, id, WindowEvent::Occluded(false));
    app.window_event(events, id, touch(Started));
    app.window_event(events, id, touch(Ended));
    assert_eq!(app.model.settings.auto, initial, "touch before first visible redraw");
    assert!(!app.hidden);
    app.window_event(events, id, WindowEvent::RedrawRequested);
    assert!(app.error.is_none());
    click(app);
    assert_ne!(app.model.settings.auto, initial);
    app.window_event(events, id, WindowEvent::CursorLeft { device_id });
    assert!(app.ui.mouse.is_none());
    app.window_event(events, id, WindowEvent::Focused(false));
    click(app);
    assert_ne!(app.model.settings.auto, initial, "click on the retired layout");
    assert!(app.paint()?);
    app.window_event(events, id, touch(Started));
    app.window_event(events, id, touch(Ended));
    assert_eq!(app.model.settings.auto, initial);

    assert!(app.ui.scroll_limit > 0.0);
    wheel(app, MouseScrollDelta::LineDelta(0.0, -1.0));
    assert!(app.model.settings_scroll > 0.0);
    wheel(
        app,
        MouseScrollDelta::PixelDelta(PhysicalPosition::new(0.0, 100.0 * scale)),
    );
    assert_eq!(app.model.settings_scroll, 0.0);
    Ok(())
}
