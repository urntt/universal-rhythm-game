//! Exercise the settings and playback paths on private ALSA devices, without opening a window.

mod levels;

use std::path::Path;
use std::thread;

use anyhow::Context;
use clap::Parser;

use super::*;
use crate::Options;
use crate::model::Action;
use crate::private_audio as private;

const TIMEOUT: Duration = Duration::from_secs(10);

fn visit(model: &mut Model, page: Page) -> Result<()> {
    let action = if model.page == Page::Outputs && page == Page::Outputs {
        Action::RefreshOutputs
    } else {
        Action::Page(page)
    };
    model.apply(action, false, None)?;
    let deadline = Instant::now() + TIMEOUT;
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
    let recent = model.outputs.reading(key).context("missing callback readings")?;
    assert_eq!(model.live_latency(), "—");
    assert!(model.sound_status().starts_with("Last playback"));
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
        let warning = &model.notice.as_ref().context("missing fallback warning")?.0;
        assert!(warning.contains("Selected device offline"), "{warning}");
    } else {
        assert!(model.notice.is_none(), "stale warning: {:?}", model.notice);
    }
    let deadline = Instant::now() + TIMEOUT;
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
    let recent = model.outputs.reading(key).context("missing callback readings")?;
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
    // The fallback stream must not erase the earlier measurements for the reconnected output.
    check_readings(&mut model, headphones)?;
    play(&mut model, headphones, tuning)?;
    check_readings(&mut model, primary)?;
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

fn position(model: &Model) -> Result<f64> {
    let song = model.song.as_ref().context("missing demo")?;
    Ok(song.player.transport().position(model.audible()).position)
}

fn start(model: &mut Model, pin: OutputKey) -> Result<()> {
    visit(model, Page::Player)?;
    let before = position(model)?;
    model.apply(Action::Toggle, false, None)?;
    assert_eq!(model.live_output().and_then(|output| output.key), Some(pin));
    let deadline = Instant::now() + TIMEOUT;
    while position(model)? < before + 0.05 {
        model.poll();
        ensure!(model.is_playing() && Instant::now() < deadline, "no playback progress");
        thread::sleep(private::POLL);
    }
    Ok(())
}

fn interrupt_trial(model: &mut Model, server: private::Server) -> Result<()> {
    // Interrupt the open stream before the next poll. Waiting for a particular
    // beat would also test that a busy runner never underruns during calibration.
    assert!(model.calibration.active());
    drop(server);
    let deadline = Instant::now() + TIMEOUT;
    while model.calibration.active() {
        model.poll();
        ensure!(Instant::now() < deadline, "lost calibration output still open");
        thread::sleep(private::POLL);
    }
    let (message, _) = model.notice.as_ref().context("missing trial interruption notice")?;
    assert!(message.contains("Audio interrupted. Repeat the trial."), "{message}");
    assert!(!model.calibration.attempted[0]);
    assert_eq!(model.calibration.result().suggested_ms, None);
    Ok(())
}

fn interrupt(root: &Path) -> Result<()> {
    use crate::calibrate::Command;

    let server = private::Server::start()?;
    let options = Options::try_parse_from(["urg-player", "--demo", "adx", "--language", "en"])?;
    let mut model = Model::new(&options)?;
    visit(&mut model, Page::Outputs)?;
    let pin = model
        .outputs
        .devices
        .iter()
        .find(|output| !output.is_default)
        .and_then(|output| output.key)
        .context("missing private output")?;
    model.apply(Action::SelectOutput(Some(pin)), false, None)?;
    start(&mut model, pin)?;

    let before = position(&model)?;
    drop(server);
    let deadline = Instant::now() + TIMEOUT;
    while model.live_output().is_some() {
        model.poll();
        ensure!(Instant::now() < deadline, "lost output still open");
        thread::sleep(private::POLL);
    }
    let stopped = position(&model)?;
    assert!(stopped >= before);
    assert!(!model.is_playing());
    let (message, _) = model.notice.as_ref().context("missing interruption notice")?;
    assert!(message.contains("Audio interrupted"), "{message}");
    assert_eq!(model.outputs.reading(pin).map(|stream| stream.key), Some(pin));

    // The server returns with only a fallback endpoint. Neither playback nor
    // a calibration trial may start on that endpoint without the user's choice.
    private::configure(root, false)?;
    let restored = private::Server::start()?;
    model.poll();
    assert!(!model.is_playing() && model.live_output().is_none());
    assert_eq!(position(&model)?, stopped);
    visit(&mut model, Page::Calibration)?;
    let listen = Action::Calibrate(Command::Listen);
    for action in [listen, Action::Calibrate(Command::Current)] {
        let error = model.apply(action, false, None).expect_err("must reject the fallback");
        assert!(error.to_string().contains("Selected device offline"));
        assert!(!model.calibration.active());
    }
    model.apply(Action::Calibrate(Command::Watch), false, None)?;
    assert!(model.calibration.active());
    model.apply(Action::Calibrate(Command::Stop), false, None)?;

    private::configure(root, true)?;
    model.apply(listen, false, None)?;
    interrupt_trial(&mut model, restored)?;
    let _server = private::Server::start()?;
    model.apply(listen, false, None)?;
    assert!(model.calibration.active());
    model.apply(Action::Calibrate(Command::Stop), false, None)?;
    assert_eq!(position(&model)?, stopped);
    assert_eq!(model.settings.preferred_output, Some(pin));
    start(&mut model, pin)?;
    model.pause();
    assert!(position(&model)? > stopped);
    Ok(())
}

#[test]
#[ignore = "requires pulseaudio and libasound2-plugins, restarts a private audio server"]
fn output_loss_pauses_the_player_until_explicit_resume() -> Result<()> {
    private::isolated(
        "outputs::tests::output_loss_pauses_the_player_until_explicit_resume",
        interrupt,
    )
}

fn wait_for_test(model: &mut Model) -> Result<()> {
    let deadline = Instant::now() + TIMEOUT;
    while model.outputs.busy() {
        model.poll();
        ensure!(Instant::now() < deadline, "sound test did not finish");
        thread::sleep(private::POLL);
    }
    assert!(!model.testing_output());
    Ok(())
}

fn with_monitors(arguments: &[&str], exercise: impl FnOnce() -> Result<()>) -> Result<()> {
    use std::io::Read;
    use std::process::{Command, Stdio};

    let Some(enabled) = std::env::var_os("URG_OUTPUT_ROUTES") else {
        return exercise();
    };
    ensure!(enabled == "1", "set URG_OUTPUT_ROUTES to 1 or leave it unset");
    let runtime = std::env::var_os("PULSE_RUNTIME_PATH").context("missing private runtime")?;
    let script = Path::new("tests/playback_output.py").canonicalize()?;
    let mut monitor = Command::new("python3")
        .arg("-B")
        .arg(script)
        .args(arguments)
        .current_dir(runtime)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .spawn()
        .context("start the private output monitors")?;
    // Both monitors must already be producing frames when the first click is scheduled.
    let result = (|| -> Result<()> {
        let mut ready = [0; 6];
        monitor
            .stdout
            .as_mut()
            .context("missing monitor output")?
            .read_exact(&mut ready)
            .context("private monitors failed to start")?;
        ensure!(&ready == b"ready\n", "invalid monitor acknowledgement");
        exercise()
    })();
    let capture = monitor.wait_with_output()?;
    println!("{}", String::from_utf8_lossy(&capture.stdout));
    ensure!(
        capture.status.success(),
        "private output check failed: {}",
        capture.status
    );
    result
}

fn exercise_test(root: &Path) -> Result<()> {
    let _server = private::Server::launch(Some(root))?;
    let mut options = Options::try_parse_from(["urg-player", "--language", "en"])?;
    options.data_dir = Some(root.join("profile"));
    let mut model = Model::load(&options)?;
    visit(&mut model, Page::Outputs)?;
    let find = |system| {
        model
            .outputs
            .devices
            .iter()
            .find(|endpoint| endpoint.is_default == system)
            .and_then(|endpoint| endpoint.key)
            .context("missing private output")
    };
    let primary = find(true)?;
    let key = find(false)?;
    let tuning = pin(&mut model, key)?;
    visit(&mut model, Page::Outputs)?;
    visit(&mut model, Page::Device(key))?;
    let pair = Action::Tune(Control::Pair(0));
    model.apply(pair, false, Some(0.0))?;
    visit(&mut model, Page::Calibration)?;
    let listen = Action::Calibrate(crate::calibrate::Command::Listen);
    let error = model.apply(listen, false, None).expect_err("no enabled channels");
    assert!(error.to_string().contains("Raise a channel level"), "{error}");
    assert!(!model.calibration.active());
    visit(&mut model, Page::Outputs)?;
    model.apply(Action::SelectOutput(Some(primary)), false, None)?;
    visit(&mut model, Page::Outputs)?;
    visit(&mut model, Page::Device(key))?;
    let action = Action::TestOutput(key);
    model.apply(action, false, None)?;
    wait_for_test(&mut model)?;
    assert!(model.outputs.reading(key).is_none());
    let warning = &model.notice.as_ref().context("missing channel warning")?.0;
    assert!(warning.contains("Raise a channel level"), "{warning}");
    model.apply(pair, false, Some(1.0))?;
    let period = urg_client::calibration::pattern().period.to_string();
    with_monitors(&["--routes", &period], || {
        model.apply(action, false, None)?;
        assert!(model.testing_output());
        model.apply(action, false, None)?;
        assert!(model.song.is_none() && !model.calibration.active() && model.live_output().is_none());
        wait_for_test(&mut model)
    })?;
    let stream = model.outputs.reading(key).context("missing test results")?;
    assert!(stream.is_test);
    assert_eq!(stream.key, key);
    assert_eq!(stream.format.sample_rate, 44_100);
    assert_eq!(stream.format.buffer_frames, Some(1_024));
    assert!(stream.frames.is_some_and(|frames| frames > 0));
    assert_eq!(model.settings.preferred_output, Some(primary));
    assert_eq!(model.profile.tuning(Some(key)), tuning);
    let mut ui = crate::ui::Ui::default();
    for size in [[1180.0, 795.0], [320.0, 280.0]] {
        model.settings_scroll = f32::MAX;
        ui.render(&mut model, size)?;
        assert!(
            ui.scene
                .words
                .iter()
                .any(|word| word.value.starts_with("Last test  ·  44100 Hz"))
        );
    }

    assert!(model.outputs.reading(primary).is_none());
    for stop in [
        Action::StopOutputTest,
        Action::Tune(Control::Voices),
        Action::Page(Page::Outputs),
    ] {
        model.apply(action, false, None)?;
        model.apply(stop, false, None)?;
        assert!(!model.testing_output());
        wait_for_test(&mut model)?;
        assert_eq!(model.outputs.reading(key), Some(stream));
    }
    assert_eq!(model.page, Page::Outputs);
    assert!(model.apply(action, false, None).is_err());

    // Drop the endpoint after probing, so the UI still has its settings and apparent connection.
    visit(&mut model, Page::Device(key))?;
    private::configure(root, false)?;
    model.apply(action, false, None)?;
    wait_for_test(&mut model)?;
    assert_eq!(model.outputs.reading(key), Some(stream));
    let warning = &model.notice.as_ref().context("missing disconnect message")?.0;
    assert!(warning.contains("Selected device offline"), "{warning}");
    assert_eq!(model.settings.preferred_output, Some(primary));
    Ok(())
}

#[test]
#[ignore = "requires pulseaudio and libasound2-plugins, checks a private non-default output"]
fn testing_an_output_neither_pins_it_nor_plays_on_a_substitute() -> Result<()> {
    private::isolated(
        "outputs::tests::testing_an_output_neither_pins_it_nor_plays_on_a_substitute",
        exercise_test,
    )
}
