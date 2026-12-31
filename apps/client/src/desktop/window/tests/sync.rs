//! The sync page reuses the last monitored run and never opens a device.

use super::*;
use crate::Language;

const REVIEW: Action = Action::Page(Page::Sync);

fn open_sync(app: &mut App) -> Result<()> {
    app.key(KeyCode::KeyK, false);
    app.ui.render(&mut app.model, SMALL)?;
    let button = control(app, REVIEW)?.area;
    let point = [button.cx(), button.cy()];
    app.touch(1, Started, point);
    app.touch(1, Ended, point);
    app.ui.render(&mut app.model, SMALL)?;
    assert_eq!(app.model.page, Page::Sync);
    Ok(())
}

#[test]
fn sync_review_can_enable_monitoring_without_starting_playback_or_exporting_old_values() -> Result<()> {
    let mut app = settings()?;
    open_sync(&mut app)?;
    let enable = Action::EnableMonitor;
    control(&app, enable)?;
    assert!(control(&app, Action::ExportSync).is_err());
    assert!(app.model.sync_export().is_err());
    app.ui.focus = Some(enable);
    // Two key events can arrive before the next redraw removes the enable button.
    app.key(KeyCode::Enter, false);
    app.key(KeyCode::Enter, false);
    app.ui.render(&mut app.model, SMALL)?;
    assert!(app.model.settings.monitor);
    assert!(!app.model.animating());
    assert!(control(&app, enable).is_err());
    assert_ne!(app.ui.focus, Some(enable));
    assert!(app.model.live_output().is_none());
    Ok(())
}

#[test]
fn review_is_scrollable_preserves_the_calibration_rounds_and_can_be_cleared() -> Result<()> {
    let mut app = settings()?;
    app.model.settings.monitor = true;
    for n in 0..21 {
        app.model.sync_history.observe_with_delivery(
            f64::from(n) * 500.0,
            1.5,
            30,
            Some(2.0 - f64::from(n)),
            Some(13.0 + f64::from(n) * 0.49375),
        );
    }
    app.model.sync_audio = Some(crate::model::FrameAudio {
        rate: 44_100,
        latency: Some(std::time::Duration::from_micros(8_300)),
        callback: Some(682),
        queued_ms: Some(52.2),
        underruns: Default::default(),
        lead_ms: Some(-18.0),
        delivered_seconds: Some(22.875),
    });
    app.key(KeyCode::KeyK, false);
    app.model.calibration.attempted = [true, false];
    app.ui.render(&mut app.model, SMALL)?;
    app.ui.focus = Some(REVIEW);
    app.key(KeyCode::Space, false);
    assert_eq!(app.model.page, Page::Sync);
    let snapshot = app.model.sync_export()?;
    let json: serde_json::Value = serde_json::from_str(&snapshot)?;
    assert_eq!(json["count"], 21);
    assert_eq!(json["medianLeadMs"], -8.0);
    assert!(json.get("readings").is_none());
    assert_eq!(json.as_object().context("sync report")?.len(), 15);
    assert!(json.get("audio").is_none());
    assert!(!app.model.animating());

    for (language, light) in [(Language::English, false), (Language::Chinese, true)] {
        app.model.settings.language = language;
        app.model.settings.light = light;
        app.model.settings_scroll = 0.0;
        app.ui.render(&mut app.model, [1_180.0, 960.0])?;
        let words = &app.ui.scene.words;
        for value in [
            "-18.0 ms",
            "+2.0 ms",
            "44100 Hz",
            "≈8.3 ms",
            "52.2 ms",
            "9.875 s",
            "-125.0 ms",
        ] {
            assert!(words.iter().any(|word| word.value == value), "{value}");
        }
        let callback = app.model.t("682 帧", "682 frames");
        assert!(words.iter().any(|word| word.value == callback));
        for size in [SMALL, [390.0, 844.0], [1_180.0, 720.0]] {
            app.ui.render(&mut app.model, size)?;
            for action in [Action::ClearSync, Action::CopySync, Action::ExportSync] {
                let r = control(&app, action)?.area;
                assert!(r.x >= 0.0 && r.right() <= size[0] && r.y >= 0.0 && r.bottom() <= size[1]);
                assert_eq!(app.ui.hit([r.cx(), r.cy()]).map(|hit| hit.action), Some(action));
            }
            if size == SMALL {
                assert!(app.ui.scroll_limit > 0.0);
                app.key(KeyCode::End, false);
                app.ui.render(&mut app.model, size)?;
                assert_eq!(app.model.settings_scroll, app.ui.scroll_limit);
                assert_eq!(app.model.sync_export()?, snapshot);
            }
        }
    }

    app.key(KeyCode::Escape, false);
    assert_eq!(app.model.page, Page::Calibration);
    assert_eq!(app.ui.focus, Some(REVIEW));
    assert_eq!(app.model.calibration.attempted, [true, false]);
    app.key(KeyCode::Enter, false);
    assert_eq!(app.model.sync_export()?, snapshot);
    app.ui.focus = Some(Action::ClearSync);
    app.key(KeyCode::Enter, false);
    app.ui.render(&mut app.model, SMALL)?;
    assert!(app.model.sync_history.report().is_none());
    assert!(app.model.sync_export().is_err());
    assert!(app.model.sync_audio.is_none());
    assert_eq!(app.model.sync_history.delivery_span(), None);
    assert!(control(&app, Action::ClearSync).is_err());
    assert_ne!(app.ui.focus, Some(Action::ClearSync));
    Ok(())
}

#[test]
fn turning_off_the_monitor_drops_the_last_segment_even_while_paused() -> Result<()> {
    let mut app = settings()?;
    app.model.settings.monitor = true;
    app.model.sync_history.observe(15.0, 1.0, 10, Some(2.0));
    app.model.pause();
    assert!(app.model.sync_history.report().is_some());
    app.model.apply(Action::Adjust(Setting::Monitor), false, None)?;
    assert!(app.model.sync_history.report().is_none());
    open_sync(&mut app)?;
    assert!(app.model.sync_export().is_err());
    Ok(())
}

#[test]
fn muting_music_ends_a_segment_but_changing_gain_keeps_it() -> Result<()> {
    let mut app = settings()?;
    app.model.settings.monitor = true;
    let change = Action::Adjust(Setting::Music);
    app.model.sync_history.observe(100.0, 1.0, 0, Some(1.0));
    app.model.apply(change, false, Some(0.5))?;
    app.model.sync_history.observe(600.0, 1.0, 0, Some(1.0));
    assert_eq!(app.model.sync_history.report().context("segment")?.count, 2);
    app.model.apply(change, false, Some(0.0))?;
    app.model.sync_history.observe(1_100.0, 1.0, 0, None);
    assert!(app.model.sync_history.report().is_none());
    app.model.apply(change, false, Some(1.0))?;
    app.model.sync_history.observe(1_600.0, 1.0, 0, Some(2.0));
    assert_eq!(app.model.sync_history.report().context("new segment")?.count, 1);
    Ok(())
}
