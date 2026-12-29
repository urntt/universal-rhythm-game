use super::*;
use crate::Options;
use crate::model::Action;
use crate::ui::Ui;
use anyhow::Context;
use clap::Parser;

#[cfg(target_os = "linux")]
#[test]
#[ignore = "requires pulseaudio and libasound2-plugins, creates private outputs"]
fn applying_after_the_measured_device_disappears_leaves_the_previous_offset_intact() -> Result<()> {
    use crate::private_audio as private;
    use std::path::Path;

    fn exercise(root: &Path) -> Result<()> {
        let _server = private::Server::start()?;
        let mut model = calibration()?;
        let key = urg_client::audio::available_outputs()?
            .into_iter()
            .find(|output| !output.is_default)
            .and_then(|output| output.key)
            .context("missing private headphones")?;
        model.settings.offset_ms = -22;
        model.settings.preferred_output = Some(key);
        let route = {
            let stream = model.calibration_output()?;
            Route {
                key: stream.endpoint().key,
                format: Some(stream.format()),
                audio_ms: 0,
            }
        };
        assert_eq!(route.key, Some(key));
        simulate(&mut model.calibration, Mode::Sound, 0.05)?;
        model.calibration.measured = Some(route);
        simulate(&mut model.calibration, Mode::Sight, 0.1)?;
        let initial = model.calibration.result();
        assert_eq!(initial.suggested_ms, Some(40));

        // A fresh scan now returns only the fallback. No preview command intervenes.
        private::configure(root, false)?;
        assert!(
            urg_client::audio::available_outputs()?
                .iter()
                .all(|output| output.key != Some(key))
        );
        model.apply(Action::Calibrate(Command::Apply), false, None)?;
        wait_for_confirmation(&mut model)?;
        assert_eq!(model.settings.offset_ms, -22);
        assert_eq!(model.calibration.result().sight, initial.sight);
        assert!(model.calibration.result().suggested_ms.is_none());
        assert_eq!(model.settings.preferred_output, Some(key));
        assert!(model.live_output().is_none());

        private::configure(root, true)?;
        simulate(&mut model.calibration, Mode::Sound, 0.07)?;
        model.calibration.measured = Some(route);
        model.apply(Action::Calibrate(Command::Apply), false, None)?;
        wait_for_confirmation(&mut model)?;
        assert_eq!(model.settings.offset_ms, 20);
        assert!(model.live_output().is_none());
        Ok(())
    }

    private::isolated(
        "calibrate::tests::applying_after_the_measured_device_disappears_leaves_the_previous_offset_intact",
        exercise,
    )
}

fn wait_for_confirmation(model: &mut Model) -> Result<()> {
    let deadline = Instant::now() + std::time::Duration::from_secs(5);
    while model.calibration.checking() {
        model.poll();
        ensure!(Instant::now() < deadline, "output confirmation still pending");
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    Ok(())
}

fn confirm_measured(model: &mut Model) -> Result<()> {
    let key = model.calibration.measured.context("output")?.key;
    let suggestion = model.calibration.result().suggested_ms.context("suggestion")?;
    model.check_suggestion(suggestion, move |_| Ok(key))?;
    wait_for_confirmation(model)
}

impl Model {
    pub(crate) fn simulate_pending_calibration(&mut self) -> Result<()> {
        simulate(&mut self.calibration, Mode::Sound, 0.05)?;
        simulate(&mut self.calibration, Mode::Sight, 0.1)?;
        self.check_suggestion(40, |_| Ok(None))
    }
}

fn measured_model() -> Result<Model> {
    let mut model = calibration()?;
    model.settings.offset_ms = -22;
    simulate(&mut model.calibration, Mode::Sound, 0.05)?;
    simulate(&mut model.calibration, Mode::Sight, 0.1)?;
    model.calibration.measured.as_mut().context("output")?.key = Some(OutputKey::from_identifier("wired"));
    assert_eq!(model.calibration.result().suggested_ms, Some(40));
    Ok(model)
}

#[test]
fn verification_rejects_a_new_default_missing_pin_or_query_error_without_exposing_the_device() -> Result<()> {
    let wired = OutputKey::from_identifier("wired");
    let changed = OutputKey::from_identifier("other");
    for (preferred, actual) in [
        (None, Some(changed)),
        (Some(wired), None),
        (Some(wired), Some(changed)),
        (None, None),
    ] {
        let mut model = measured_model()?;
        model.settings.preferred_output = preferred;
        let before = model.calibration.result();
        model.check_suggestion(40, move |pin| {
            assert_eq!(pin, preferred);
            if pin.is_none() && actual.is_none() {
                anyhow::bail!("private endpoint label");
            }
            Ok(actual)
        })?;
        wait_for_confirmation(&mut model)?;
        assert_eq!(model.settings.offset_ms, -22);
        assert_eq!(model.calibration.result().sight, before.sight);
        assert_eq!(model.calibration.attempted, [false, true]);
        assert!(model.calibration.result().suggested_ms.is_none());
        let message = &model.notice.as_ref().context("output notice")?.0;
        if preferred.is_none() && actual.is_none() {
            assert!(message.contains("Cannot verify"));
        } else {
            assert!(message.contains("Output changed"));
        }
        assert!(!message.contains("private"));
    }
    Ok(())
}

#[test]
fn verification_keeps_the_window_responsive_and_a_second_apply_cannot_bypass_the_first() -> Result<()> {
    let mut model = measured_model()?;
    let (release, gate) = std::sync::mpsc::channel();
    model.check_suggestion(40, move |_| {
        gate.recv_timeout(std::time::Duration::from_secs(5))?;
        Ok(Some(OutputKey::from_identifier("other")))
    })?;
    let mut ui = Ui::default();
    for size in [[320.0, 280.0], [1180.0, 795.0]] {
        ui.render(&mut model, size)?;
        assert!(
            ui.hits
                .iter()
                .all(|hit| hit.action != Action::Calibrate(Command::Apply))
        );
        assert!(
            ui.hits
                .iter()
                .any(|hit| hit.action == Action::Calibrate(Command::Watch))
        );
    }
    model.apply(Action::Calibrate(Command::Apply), false, None)?;
    model.poll();
    assert!(model.calibration.checking());
    assert!(!model.animating());
    assert_eq!(model.settings.offset_ms, -22);
    release.send(())?;
    wait_for_confirmation(&mut model)?;
    assert_eq!(model.settings.offset_ms, -22);
    assert!(model.calibration.result().sound.is_none());
    Ok(())
}

#[test]
fn abandoned_or_superseded_verification_cannot_change_an_offset_later() -> Result<()> {
    for action in [
        Action::Calibrate(Command::Stop),
        Action::Calibrate(Command::Watch),
        Action::Page(Page::Sync),
        Action::Page(Page::Settings),
    ] {
        let mut model = measured_model()?;
        model.check_suggestion(40, |_| Ok(Some(OutputKey::from_identifier("wired"))))?;
        model.apply(action, false, None)?;
        assert!(!model.calibration.checking());
        model.poll();
        assert_eq!(model.settings.offset_ms, -22);
    }
    for control in [crate::model::Setting::CalibrationTarget, crate::model::Setting::Offset] {
        let mut model = measured_model()?;
        model.check_suggestion(40, |_| Ok(Some(OutputKey::from_identifier("wired"))))?;
        model.apply(Action::Adjust(control), false, None)?;
        let adjusted = model.settings;
        wait_for_confirmation(&mut model)?;
        assert_eq!(model.settings, adjusted);
    }
    Ok(())
}

#[test]
fn only_a_verified_estimate_survives_a_profile_reload() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut options = Options::try_parse_from(["urg-player", "--language", "en", "--calibrate"])?;
    options.data_dir = Some(dir.path().to_owned());
    let mut model = Model::load(&options)?;
    model.apply(Action::Adjust(crate::model::Setting::CalibrationTarget), false, None)?;
    simulate(&mut model.calibration, Mode::Sound, 0.05)?;
    simulate(&mut model.calibration, Mode::Sight, 0.1)?;
    model.check_suggestion(40, |_| Ok(None))?;
    model.pause();
    assert!(!model.calibration.checking());
    model
        .profile
        .flush()
        .map_err(|_| anyhow::anyhow!("saving initial settings"))?;
    assert_eq!(Model::load(&options)?.settings.outputs.current(), None);
    confirm_measured(&mut model)?;
    model
        .profile
        .flush()
        .map_err(|_| anyhow::anyhow!("saving applied offset"))?;
    let reloaded = Model::load(&options)?;
    assert_eq!(reloaded.settings.outputs.current(), Some(40));
    assert_eq!(reloaded.settings.offset_ms, 0);
    Ok(())
}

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
    confirm_measured(&mut model)?;
    confirm_measured(&mut model)?;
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
        confirm_measured(&mut model)?;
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
    confirm_measured(&mut model)?;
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
    confirm_measured(&mut model)?;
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
