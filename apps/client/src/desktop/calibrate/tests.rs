use super::*;
use crate::Options;
use crate::model::Action;
use crate::ui::Ui;
use anyhow::Context;
use clap::Parser;

fn calibration() -> Result<Model> {
    Model::new(&Options::try_parse_from([
        "urg-player",
        "--language",
        "en",
        "--calibrate",
    ])?)
}

fn simulate(state: &mut Calibration, mode: Mode, tap: f64) -> Result<()> {
    let start = 10.0;
    state.running = Some(Run {
        mode,
        route: Route::default(),
        started: start,
        output: None,
        data: Trial::default(),
    });
    for beat in pattern().beats {
        let now = start + beat + 0.01;
        let frame = state.frame(now).context("clock")?;
        let shift = match mode {
            Mode::Preview(ms) => f64::from(ms) / 1000.0,
            _ => 0.0,
        };
        assert!((frame.visual - beat - 0.01 - shift).abs() < 1e-9);
        state.tap(start + beat + tap);
    }
    assert!(!state.finish(start + pattern().duration - 0.01));
    assert!(state.finish(start + pattern().duration + 0.01));
    Ok(())
}

#[test]
fn preview_and_measurement_never_apply_a_setting_without_confirmation() -> Result<()> {
    let mut model = calibration()?;
    assert_eq!(model.page, Page::Calibration);
    assert!(!model.animating());
    let mut ui = Ui::default();
    let apply = Action::Calibrate(Command::Apply);
    let visible = |ui: &Ui| ui.hits.iter().any(|hit| hit.action == apply);
    model.settings.offset_ms = -22;
    simulate(&mut model.calibration, Mode::Sound, 0.05)?;
    ui.render(&mut model, [320.0, 280.0])?;
    assert!(!visible(&ui));
    model.apply(apply, false, None)?;
    assert_eq!(model.settings.offset_ms, -22);
    simulate(&mut model.calibration, Mode::Sight, 0.1)?;
    assert_eq!(model.calibration.result().suggested_ms, Some(40));
    simulate(&mut model.calibration, Mode::Preview(40), 0.11)?;
    assert_eq!(model.settings.offset_ms, -22);
    let result = model.calibration.result();
    ui.render(&mut model, [320.0, 280.0])?;
    assert!(visible(&ui));
    model.apply(apply, false, None)?;
    model.apply(apply, false, None)?;
    assert_eq!(model.settings.offset_ms, 40);
    assert_eq!(model.calibration.result(), result);
    model.apply(Action::Page(Page::Settings), false, None)?;
    assert_eq!(model.calibration.result().suggested_ms, None);
    Ok(())
}

#[test]
fn a_failed_sound_check_retires_the_estimate_until_listen_succeeds_again() -> Result<()> {
    for command in [Command::Suggested, Command::Current, Command::Listen] {
        let mut model = calibration()?;
        model.settings.offset_ms = -22;
        simulate(&mut model.calibration, Mode::Sound, 0.05)?;
        simulate(&mut model.calibration, Mode::Sight, 0.1)?;
        let before = model.calibration.result();
        assert_eq!(before.suggested_ms, Some(40));
        let offline = command == Command::Suggested;
        let failure = model
            .calibrate_with(command, |_| {
                if offline {
                    Err(MissingOutput.into())
                } else {
                    anyhow::bail!("failed to start the stream")
                }
            })
            .unwrap_err();
        assert!(failure.to_string().contains(if offline { "offline" } else { "output" }));
        assert!(!model.calibration.active());
        let after = model.calibration.result();
        assert_eq!(after.sight, before.sight);
        assert!(after.sound.is_none() && after.suggested_ms.is_none());
        assert_eq!(model.calibration.attempted, [false, true]);
        let mut ui = Ui::default();
        ui.render(&mut model, [320.0, 280.0])?;
        for action in [Command::Suggested, Command::Apply] {
            assert!(ui.hits.iter().all(|hit| hit.action != Action::Calibrate(action)));
            model.calibrate_with(action, |_| anyhow::bail!("no estimate to preview"))?;
        }
        assert_eq!(model.settings.offset_ms, -22);
        simulate(&mut model.calibration, Mode::Sound, 0.07)?;
        model.calibrate(Command::Apply)?;
        assert_eq!(model.settings.offset_ms, 20);
    }
    Ok(())
}

#[test]
fn no_music_gain_means_no_sound_trial_and_watch_is_silent() -> Result<()> {
    let mut model = calibration()?;
    model.settings.controls.music = 0.0;
    assert!(model.calibrate(Command::Listen).is_err());
    assert!(model.calibrate(Command::Current).is_err());
    assert!(!model.animating());
    model.calibrate(Command::Watch)?;
    assert!(model.animating());
    assert!(model.calibration.running.as_ref().context("watch")?.output.is_none());
    model.calibrate(Command::Stop)?;
    assert!(!model.animating());
    assert_eq!(model.calibration.attempted, [false; 2]);
    Ok(())
}

#[test]
fn starting_views_are_exclusive() {
    for option in ["--settings", "--convert", "--backups"] {
        assert!(Options::try_parse_from(["urg-player", "--calibrate", option]).is_err());
    }
}

#[test]
fn applying_an_estimate_only_changes_the_selected_output_and_keeps_chart_correction() -> Result<()> {
    use crate::model::Setting;

    let mut model = Model::new(&Options::try_parse_from([
        "urg-player",
        "--demo",
        "adx",
        "--language",
        "en",
    ])?)?;
    model.apply(Action::Adjust(Setting::Offset), false, Some(0.6))?;
    model.apply(Action::Adjust(Setting::ChartOffset), false, Some(0.47))?;
    model.apply(Action::Adjust(Setting::CalibrationTarget), false, None)?;
    assert_eq!(model.visual_offset_ms(), 70);
    model.apply(Action::Page(Page::Calibration), false, None)?;
    simulate(&mut model.calibration, Mode::Sound, 0.05)?;
    simulate(&mut model.calibration, Mode::Sight, 0.1)?;
    assert_eq!(model.settings.outputs.current(), None);
    model.apply(Action::Calibrate(Command::Apply), false, None)?;
    assert_eq!(model.settings.outputs.current(), Some(40));
    assert_eq!(model.settings.offset_ms, 100);
    assert_eq!(model.library.chart_offset(), -30);
    assert_eq!(model.visual_offset_ms(), 10);
    model.apply(Action::Page(Page::Settings), false, None)?;
    model.apply(Action::Adjust(Setting::CalibrationTarget), true, None)?;
    assert_eq!(model.visual_offset_ms(), 70);
    Ok(())
}

#[test]
fn residual_audio_delay_is_removed_once_and_a_new_route_invalidates_only_the_sound_trial() -> Result<()> {
    let mut model = calibration()?;
    let route = Route {
        key: Some(OutputKey::from_identifier("headphones")),
        audio_ms: 125,
        format: None,
    };
    simulate(&mut model.calibration, Mode::Sound, 0.05)?;
    model.calibration.measured = Some(route);
    simulate(&mut model.calibration, Mode::Sight, 0.1)?;
    let visual = model.calibration.result().suggested_ms.context("estimate")?;
    assert_eq!(visual, 165);
    model.calibrate(Command::Apply)?;
    assert_eq!(model.settings.output_offset_ms(), visual);
    model
        .calibration
        .start(Mode::Preview(visual), model.origin, 0.5, None, route)?;
    let start = model.calibration.running.as_ref().context("preview")?.started;
    let preview = model.calibration.frame(start + 1.0).context("frame")?;
    assert!((preview.visual - 1.04).abs() < 1e-9);
    model.calibration.stop();
    assert!(!model.calibration.changed_route(route));
    model.calibration.measured = Some(Route { audio_ms: 500, ..route });
    assert!(model.calibration.result().suggested_ms.is_none());
    model.calibration.measured = Some(route);
    let other = Route {
        key: Some(OutputKey::from_identifier("speakers")),
        ..route
    };
    assert!(model.calibration.changed_route(other));
    let result = model.calibration.result();
    assert!(result.sound.is_none() && result.sight.is_some() && result.suggested_ms.is_none());
    assert_eq!(model.calibration.attempted, [false, true]);
    Ok(())
}

#[test]
fn calibration_rejects_substitution_and_retests_after_a_stream_format_change() {
    let a = Some(OutputKey::from_identifier("a"));
    let b = Some(OutputKey::from_identifier("b"));
    assert!(check_route(None, a).is_ok());
    assert!(check_route(a, a).is_ok());
    assert!(check_route(a, b).unwrap_err().is::<MissingOutput>());
    assert!(check_route(a, None).unwrap_err().is::<MissingOutput>());
    let route = |sample_rate, buffer_frames| Route {
        key: a,
        format: Some(StreamFormat {
            sample_rate,
            buffer_frames,
        }),
        audio_ms: 0,
    };
    let initial = route(48000, Some(256));
    for changed in [route(44100, Some(256)), route(48000, Some(128)), route(48000, None)] {
        let mut trial = Calibration {
            measured: Some(initial),
            attempted: [true, true],
            ..Default::default()
        };
        assert!(!trial.changed_route(initial));
        assert!(trial.changed_route(changed));
        assert_eq!(trial.attempted, [false, true]);
        assert!(trial.measured.is_none());
    }
}

#[cfg(target_os = "linux")]
#[test]
#[ignore = "requires pulseaudio and libasound2-plugins, uses a private output"]
fn listen_only_records_taps_inside_delivered_audio() -> Result<()> {
    use crate::private_audio as private;
    use std::time::Duration;

    private::isolated(
        "calibrate::tests::listen_only_records_taps_inside_delivered_audio",
        |_| {
            let _server = private::Server::start()?;
            let mut model = calibration()?;
            model.calibrate(Command::Listen)?;
            let state = &mut model.calibration;
            let start = state.running.as_ref().context("listen")?.started;

            // No callback can have delivered the new plan at the instant it was created.
            state.tap(start);
            let deadline = Instant::now() + Duration::from_secs(5);
            let (now, live) = loop {
                let output = state
                    .running
                    .as_ref()
                    .and_then(|run| run.output.as_ref())
                    .context("device")?;
                let now = model.origin.elapsed().as_secs_f64();
                if let Some(at) = output.delivered_time(now) {
                    break (now, at - start);
                }
                output.check()?;
                ensure!(Instant::now() < deadline, "missing calibration callback");
                std::thread::sleep(private::POLL);
            };
            state.tap(now);
            // Probe beyond every submitted period, without waiting for an actual device stall.
            let after = now + pattern().duration;
            state.tap(after);
            let frame = state.frame(after).context("held preview")?;
            assert!((live..pattern().duration).contains(&frame.visual));
            assert_eq!(state.running.as_ref().context("listen")?.data.taps, [live]);
            Ok(())
        },
    )
}
