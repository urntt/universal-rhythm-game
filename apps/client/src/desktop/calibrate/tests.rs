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
