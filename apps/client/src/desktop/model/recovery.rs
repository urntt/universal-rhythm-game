//! Exercise output changes independently of the runner's devices and actual underrun rate.

use std::path::Path;

use anyhow::ensure;
use clap::Parser;
use urg_client::audio::available_outputs;

use super::*;
use crate::private_audio as private;
use crate::profile::devices::{Buffer, Tuning};

fn live(model: &Model, key: OutputKey, tuning: Tuning) -> Result<()> {
    let output = model.output.as_ref().context("missing playback stream")?;
    assert_eq!(output.endpoint().key, Some(key));
    assert_eq!(output.channel_mix(), tuning.channels);
    assert!(!output.format().differs_from(tuning.profile()));
    let deadline = Instant::now() + Duration::from_secs(10);
    // Inspect the real callbacks without letting a busy runner trigger the retry ahead of the test.
    while output.callback_frames().is_none() || output.delivered_time(model.clock()).is_none() {
        output.check()?;
        ensure!(Instant::now() < deadline, "missing device callback");
        std::thread::sleep(private::POLL);
    }
    Ok(())
}

fn exercise(root: &Path) -> Result<()> {
    let _server = private::Server::start()?;
    let key = available_outputs()?
        .iter()
        .find(|device| !device.is_default)
        .and_then(|device| device.key)
        .context("missing test output")?;
    let options = Options::try_parse_from(["urg-player", "--demo", "adx", "--at", "68.25", "--language", "en"])?;
    let short = Tuning {
        channels: urg_audio::devices::ChannelMix {
            mono: true,
            pairs: [45, 0, 0, 0],
        },
        buffer: Some(Buffer::LowLatency),
        sample_rate: Some(48_000),
        ..Tuning::default()
    };
    for lost in [false, true] {
        let mut model = Model::new(&options)?;
        model.settings.preferred_output = Some(key);
        model
            .profile
            .set_tuning(key, short, Instant::now())
            .map_err(|_| anyhow::anyhow!("temporary device settings"))?;
        model.apply(Action::Toggle, false, None)?;
        live(&model, key, short)?;
        if lost {
            // Keep the old stream alive, but expose only the default endpoint to the next open.
            private::configure(root, false)?;
        }
        let at = model.audible();
        let before = model
            .song
            .as_ref()
            .context("missing demo")?
            .player
            .transport()
            .position(at);
        assert!(before.position >= 68.25);
        model.recover_buffer(at);
        let transport = model.song.as_ref().context("missing demo")?.player.transport();
        // Sampling before the new anchor gives the first sample without a timing race.
        assert_eq!(transport.position(0.0).position, before.position);
        assert_eq!(model.settings.preferred_output, Some(key));
        assert_eq!(model.profile.tuning(Some(key)), short);
        let message = &model.notice.as_ref().context("missing recovery notice")?.0;
        if lost {
            assert!(message.contains("Audio interrupted"), "{message}");
            assert!(model.output.is_none() && !model.is_playing());
            assert_eq!(transport.position(model.clock() + 60.0).position, before.position);
        } else {
            assert!(message.contains("Using Auto buffer"), "{message}");
            assert!(model.is_playing());
            live(&model, key, Tuning { buffer: None, ..short })?;
            let next = model.output.as_ref().context("missing replacement")?;
            assert_eq!(next.format().buffer_frames, None);
            assert!(!next.needs_default_buffer());
        }
        let previous = model.outputs.reading(key).context("missing short-buffer readings")?;
        assert!(!previous.format.differs_from(short.profile()));
        assert!(model.outputs.before_retry(key).is_none());
        let period = previous.format.buffer_frames.context("missing short period")?;
        let frames = previous.frames.context("missing callback length")?;
        assert!(frames > 0);
        println!(
            "Buffer retry at {:.6}s, disconnected={lost}, request={period}, last callback={frames}",
            before.position
        );
        if !lost {
            model.pause();
            let latest = model.outputs.reading(key).context("missing Auto readings")?;
            assert_eq!(latest.format.buffer_frames, None);
            assert_eq!(model.outputs.before_retry(key), Some(previous));
            assert!(latest.frames.is_some_and(|frames| frames > 0));
            let mut ui = crate::ui::Ui::default();
            model.page = Page::Device(key);
            model.settings_scroll = f32::MAX;
            ui.render(&mut model, [320.0, 280.0])?;
            for label in ["Before retry", "After retry"] {
                assert!(
                    ui.scene.words.iter().any(|line| line.value.starts_with(label)),
                    "{label}"
                );
            }
        }
    }
    Ok(())
}

#[test]
#[ignore = "requires pulseaudio and libasound2-plugins, uses private ALSA endpoints"]
fn retry_keeps_the_last_readings_and_cannot_resume_on_another_output() -> Result<()> {
    private::isolated(
        "model::recovery::retry_keeps_the_last_readings_and_cannot_resume_on_another_output",
        exercise,
    )
}

fn wait_for_devices(model: &mut Model) -> Result<()> {
    let deadline = Instant::now() + Duration::from_secs(10);
    while model.outputs.busy() {
        model.poll();
        ensure!(Instant::now() < deadline, "device scan or sound test stalled");
        std::thread::sleep(private::POLL);
    }
    Ok(())
}

fn resume_after_route_change(root: &Path) -> Result<()> {
    let _server = private::Server::start()?;
    let devices = available_outputs()?;
    let route = |default| {
        devices
            .iter()
            .find(|output| output.is_default == default)
            .and_then(|output| output.key)
            .context("missing private route")
    };
    let (primary, headphones) = (route(true)?, route(false)?);
    let mut model = Model::new(&Options::try_parse_from([
        "urg-player",
        "--demo",
        "adx",
        "--at",
        "68.25",
        "--language",
        "en",
    ])?)?;
    let settings = |headset| Tuning {
        audio_ms: if headset { 35 } else { -15 },
        sample_rate: Some(if headset { 44_100 } else { 48_000 }),
        ..Tuning::default()
    };
    for (key, headset) in [(primary, false), (headphones, true)] {
        model
            .profile
            .set_tuning(key, settings(headset), Instant::now())
            .map_err(|_| anyhow::anyhow!("temporary device settings"))?;
    }
    let bounds = 68.25..72.25;
    let song = model.song.as_mut().context("missing demo")?;
    song.player.set_loop(0.0, Some((bounds.start, bounds.end)))?;
    let mut track = song.track()?.context("missing cursor")?;
    for i in 0..96 {
        track.window(bounds.start + f64::from(i) / 32.0, bounds.clone())?;
    }
    let warmed = track.window(bounds.start, bounds.clone())?.frames.len();
    assert!(warmed > track.rate().get() as usize * 2);
    model.device_track = Some(track);
    model.settings.preferred_output = Some(headphones);
    model.apply(Action::Toggle, false, None)?;
    live(&model, headphones, settings(true))?;
    let position = |model: &Model| -> Result<f64> {
        Ok(model
            .song
            .as_ref()
            .context("missing demo")?
            .player
            .transport()
            .position(0.0)
            .position)
    };
    // Toggle leaves the old stream alive in silence. The private service still accepts
    // callbacks for that stream even after the named device leaves the host list.
    for connected in [false, false, true, true] {
        model.apply(Action::Toggle, false, None)?;
        let paused = position(&model)?;
        assert!(bounds.contains(&paused));
        assert!(model.output.is_some() && !model.is_playing());
        private::configure(root, connected)?;
        let expected = if connected { headphones } else { primary };
        assert_eq!(urg_client::audio::resolve_output_key(Some(headphones))?, Some(expected));
        let unchanged = model.live_output().is_some_and(|output| output.key == Some(expected));
        let reading = model.outputs.reading(expected);
        let start = Instant::now();
        model.apply(Action::Toggle, false, None)?;
        let elapsed = start.elapsed();
        assert_eq!(position(&model)?, paused);
        assert!(model.is_playing());
        let route = model.live_output().context("missing resumed output")?;
        assert_eq!(
            route.key,
            Some(expected),
            "connected={connected}, default={}",
            route.is_default
        );
        live(&model, expected, settings(connected))?;
        if unchanged {
            // A matching endpoint and format must not be retired and reopened.
            assert_eq!(model.outputs.reading(expected), reading);
        }
        assert_eq!(model.settings.preferred_output, Some(headphones));
        assert_eq!(model.visual_offset_ms(), -settings(connected).audio_ms);
        assert_eq!(
            model
                .notice
                .as_ref()
                .is_some_and(|(message, _)| message.contains("offline")),
            !connected
        );
        println!("Explicit resume connected={connected} at {paused:.6}s in {elapsed:?}");
    }
    model.apply(Action::Page(Page::Outputs), false, None)?;
    let cursor = model.device_track.as_mut().context("missing final cursor")?;
    let retained = cursor.window(bounds.start, bounds)?.frames.len();
    println!("Retained {retained} of {warmed} predecoded frames");
    assert!(retained >= warmed);
    wait_for_devices(&mut model)?;
    Ok(())
}

#[test]
#[ignore = "requires pulseaudio and libasound2-plugins, uses private ALSA endpoints"]
fn explicit_resume_rechecks_a_live_route_and_carries_the_decoded_loop_across_fallback() -> Result<()> {
    private::isolated(
        "model::recovery::explicit_resume_rechecks_a_live_route_and_carries_the_decoded_loop_across_fallback",
        resume_after_route_change,
    )
}

fn switch_output(root: &Path) -> Result<()> {
    let _server = private::Server::launch(Some(root))?;
    let devices = available_outputs()?;
    let route = |system| {
        devices
            .iter()
            .find(|item| item.is_default == system)
            .and_then(|item| item.key)
            .context("private route")
    };
    let primary = route(true)?;
    let headphones = route(false)?;
    assert_ne!(primary, headphones);
    let options = Options::try_parse_from(["urg-player", "--demo", "adx", "--at", "68.25", "--language", "en"])?;
    let mut model = Model::new(&options)?;
    let bounds = 68.25..72.25;
    model
        .song
        .as_mut()
        .context("missing demo")?
        .player
        .set_loop(0.0, Some((bounds.start, bounds.end)))?;
    let requested = |rate| Tuning {
        sample_rate: Some(rate),
        ..Tuning::default()
    };
    for (key, rate) in [(primary, 48_000), (headphones, 44_100)] {
        model
            .profile
            .set_tuning(key, requested(rate), Instant::now())
            .map_err(|_| anyhow::anyhow!("test profile"))?;
    }
    model.settings.preferred_output = Some(primary);
    model.apply(Action::Toggle, false, None)?;
    live(&model, primary, requested(48_000))?;
    model.apply(Action::Page(Page::Outputs), false, None)?;
    assert!(model.output.is_none() && !model.is_playing());
    let position = |model: &Model| -> Result<f64> {
        Ok(model
            .song
            .as_ref()
            .context("demo")?
            .player
            .transport()
            .position(0.0)
            .position)
    };
    let paused = position(&model)?;
    assert!(bounds.contains(&paused));
    let track = model.device_track.as_mut().context("no cursor at the output list")?;
    // Warm more than one callback so a new cursor cannot look like the original.
    for i in 0..96 {
        track.window(bounds.start + f64::from(i) / 32.0, bounds.clone())?;
    }
    let warmed = track.window(bounds.start, bounds.clone())?.frames.len();
    assert!(warmed > track.rate().get() as usize * 2);

    wait_for_devices(&mut model)?;
    model.apply(Action::Page(Page::Device(headphones)), false, None)?;
    wait_for_devices(&mut model)?;
    model.apply(Action::TestOutput(headphones), false, None)?;
    wait_for_devices(&mut model)?;
    assert!(model.outputs.reading(headphones).context("missing test")?.is_test);
    assert!(model.output.is_none() && !model.is_playing());
    assert_eq!(position(&model)?, paused);
    assert_eq!(model.settings.preferred_output, Some(primary));
    model.apply(Action::Page(Page::Outputs), false, None)?;
    model.apply(Action::SelectOutput(Some(headphones)), false, None)?;
    model.apply(Action::Page(Page::Player), false, None)?;
    assert!(model.output.is_none() && !model.is_playing());
    model.apply(Action::Toggle, false, None)?;
    assert!(model.device_track.is_none());
    live(&model, headphones, requested(44_100))?;
    assert_eq!(position(&model)?, paused);

    model.apply(Action::Page(Page::Outputs), false, None)?;
    let track = model.device_track.as_mut().context("missing resumed track")?;
    assert!(track.window(bounds.start, bounds)?.frames.len() >= warmed);
    assert!(!model.outputs.reading(headphones).context("missing playback")?.is_test);
    model.apply(Action::Page(Page::Settings), false, None)?;
    model.apply(Action::Adjust(Setting::MusicLoading), false, None)?;
    assert!(model.device_track.is_none());
    Ok(())
}

#[test]
#[ignore = "requires pulseaudio and libasound2-plugins, uses two private outputs"]
fn testing_another_device_keeps_only_the_music_cursor_until_explicit_play() -> Result<()> {
    private::isolated(
        "model::recovery::testing_another_device_keeps_only_the_music_cursor_until_explicit_play",
        switch_output,
    )
}
