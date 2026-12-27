//! Exercise the settings and playback paths on private ALSA devices, without opening a window.

#[path = "../../../tests/audio/private.rs"]
mod private;

use std::path::Path;
use std::thread;

use anyhow::Context;
use clap::Parser;

use super::*;
use crate::Options;
use crate::model::Action;

fn visit(model: &mut Model, page: Page) -> Result<()> {
    let action = if model.page == Page::Outputs && page == Page::Outputs {
        Action::RefreshOutputs
    } else {
        Action::Page(page)
    };
    model.apply(action, false, None)?;
    let deadline = Instant::now() + Duration::from_secs(10);
    while model.outputs.busy() {
        model.poll();
        ensure!(Instant::now() < deadline, "output scan did not finish");
        thread::sleep(private::POLL);
    }
    ensure!(model.outputs.scanned && !model.outputs.failed, "output scan failed");
    Ok(())
}

fn pin(model: &mut Model, key: OutputKey) -> Result<Tuning> {
    visit(model, Page::Device(key))?;
    let menu = model.outputs.probe.menu(key).context("missing output options")?;
    let rates = menu.rates();
    let buffers = menu.buffers(Some(44100)).len();
    for _ in rates {
        model.apply(Action::Tune(Control::Rate), false, None)?;
        if model.profile.tuning(Some(key)).sample_rate == Some(44100) {
            break;
        }
    }
    model.apply(Action::Tune(Control::Buffer), false, None)?;
    assert_eq!(model.profile.tuning(Some(key)).buffer, Some(Buffer::LowLatency));
    for _ in 0..buffers {
        model.apply(Action::Tune(Control::Buffer), false, None)?;
        if model.profile.tuning(Some(key)).buffer == Some(Buffer::Fixed(1024)) {
            break;
        }
    }
    model.apply(Action::Tune(Control::Audio), false, None)?;
    model.apply(Action::Tune(Control::Hits), true, None)?;
    model.apply(Action::Tune(Control::Voices), false, Some(1.0))?;
    let tuning = model.profile.tuning(Some(key));
    assert_eq!(tuning.sample_rate, Some(44100));
    assert_eq!(tuning.buffer, Some(Buffer::Fixed(1024)));
    assert_eq!(
        (tuning.audio_ms, tuning.hitsound_ms, tuning.voices),
        (1, -1, MAX_VOICES)
    );
    visit(model, Page::Outputs)?;
    model.apply(Action::SelectOutput(Some(key)), false, None)?;
    assert_eq!(model.page, Page::Settings);
    assert_eq!(model.settings.preferred_output, Some(key));
    model.profile.flush().map_err(|_| anyhow::anyhow!("saving output"))?;
    Ok(tuning)
}

fn check_readings(model: &mut Model, key: OutputKey) -> Result<()> {
    visit(model, Page::Device(key))?;
    let recent = model.outputs.recent.context("missing callback readings")?;
    let rate = recent.format.sample_rate;
    let period = recent
        .format
        .buffer_frames
        .map_or_else(|| "Auto".to_owned(), |n| n.to_string());
    let frames = recent.frames.context("missing callback length")?;
    let mut ui = crate::ui::Ui::default();
    for size in [[1180.0, 795.0], [320.0, 280.0]] {
        model.settings_scroll = f32::MAX;
        ui.render(model, size)?;
        for label in [
            format!("Last playback  ·  {rate} Hz"),
            format!("Buffer request {period}  ·  Last callback {frames}"),
            format!("Output latency {}", latency_text(recent.latency)),
        ] {
            let line = ui.scene.words.iter().find(|word| word.value.starts_with(&label));
            let word = line.with_context(|| format!("missing {label} at {size:?}"))?;
            assert!(word.area.y >= 0.0 && word.area.bottom() <= size[1]);
        }
    }
    println!("Private playback at {rate} Hz, buffer request {period}, last callback {frames} frames");
    visit(model, Page::Outputs)
}

fn play(model: &mut Model, key: OutputKey, tuning: Tuning) -> Result<()> {
    visit(model, Page::Player)?;
    model.apply(Action::Toggle, false, None)?;
    assert_eq!(model.live_output().and_then(|output| output.key), Some(key));
    if model.settings.preferred_output != Some(key) {
        assert_eq!(model.output_label(), "Fallback output");
    }
    let deadline = Instant::now() + Duration::from_secs(10);
    while !model.sound_status().contains("frame") {
        model.poll();
        ensure!(
            model.is_playing() && Instant::now() < deadline,
            "missing audio callback"
        );
        thread::sleep(private::POLL);
    }
    visit(model, Page::Outputs)?;
    assert!(!model.is_playing() && model.live_output().is_none());
    let recent = model.outputs.recent.context("missing callback readings")?;
    assert_eq!(recent.key, key);
    assert!(!recent.format.differs_from(tuning.profile()));
    assert!(recent.frames.is_some_and(|frames| frames > 0));
    check_readings(model, key)
}

fn exercise(root: &Path) -> Result<()> {
    let _server = private::Server::start()?;
    let mut options = Options::try_parse_from(["urg-player", "--demo", "adx", "--language", "en"])?;
    options.data_dir = Some(root.join("profile"));
    let mut model = Model::load(&options)?;
    visit(&mut model, Page::Outputs)?;
    let device = |default| {
        model
            .outputs
            .devices
            .iter()
            .find(|output| output.is_default == default)
            .and_then(|output| output.key)
            .context("missing private output")
    };
    let primary = device(true)?;
    let headphones = device(false)?;
    assert_ne!(primary, headphones);
    let tuning = pin(&mut model, headphones)?;
    drop(model);

    let mut model = Model::load(&options)?;
    assert_eq!(model.settings.preferred_output, Some(headphones));
    assert_eq!(model.profile.tuning(Some(headphones)), tuning);
    assert_eq!(model.profile.tuning(Some(primary)), Tuning::default());
    visit(&mut model, Page::Outputs)?;
    play(&mut model, headphones, tuning)?;

    private::configure(root, false)?;
    visit(&mut model, Page::Outputs)?;
    assert!(model.outputs.find(headphones).is_none());
    assert_eq!(model.output_label(), "Disconnected");
    play(&mut model, primary, Tuning::default())?;
    assert_eq!(model.settings.preferred_output, Some(headphones));
    assert_eq!(model.profile.tuning(Some(headphones)), tuning);

    private::configure(root, true)?;
    visit(&mut model, Page::Outputs)?;
    assert!(model.outputs.find(headphones).is_some());
    play(&mut model, headphones, tuning)?;
    Ok(())
}

#[test]
#[ignore = "requires pulseaudio and libasound2-plugins, creates private outputs"]
fn device_settings_reach_playback_after_restart_and_reconnect() -> Result<()> {
    private::isolated(
        "outputs::tests::device_settings_reach_playback_after_restart_and_reconnect",
        exercise,
    )
}
