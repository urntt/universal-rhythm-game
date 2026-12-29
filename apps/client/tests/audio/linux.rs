//! Exercise the actual ALSA callback path without discovering, recording or changing host devices.

#[path = "private.rs"]
mod private;

use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, ensure};
use private::{POLL, Server};
use urg_audio::devices::Profile;
use urg_client::audio::{
    Controls, Output, OutputFormats, OutputInterrupted, OutputKey, Plan, Track, available_outputs,
};
use urg_urc::PlayfieldKind;

fn play(origin: Instant, preferred: Option<OutputKey>, actual: OutputKey, profile: Profile) -> Result<Output> {
    let mut output = Output::open_with_profile(origin, None, preferred, |endpoint| {
        ensure!(endpoint.key == Some(actual), "wrong profile lookup");
        Ok(profile)
    })?;
    assert_eq!(output.endpoint().key, Some(actual));
    assert!(!output.format().differs_from(profile));
    if profile.is_low_latency {
        assert_eq!(output.format().buffer_frames, Some(128));
    }
    let mut started = origin.elapsed().as_secs_f64();
    let mut retried = false;
    let mut underruns = 0;
    output.apply(Plan::calibration(started, 0.0)?, started)?;
    let mut previous = started;
    loop {
        output.check().with_context(|| {
            format!(
                "delivery stopped, rate {}, frames {:?}, underruns {}, elapsed {:.3}",
                output.rate(),
                output.callback_frames(),
                output.underruns(),
                origin.elapsed().as_secs_f64() - started
            )
        })?;
        let now = origin.elapsed().as_secs_f64();
        let position = output.audible_time(now);
        ensure!((previous..=now).contains(&position), "clock moved backwards or ahead");
        previous = position;
        if output.underruns() != underruns {
            underruns = output.underruns();
            println!(
                "{} Hz, requested {:?}, underruns {underruns}, delivered {:.3} s in {:.3} s",
                output.rate(),
                output.format().buffer_frames,
                position - started,
                now - started,
            );
        }
        if output.needs_default_buffer() {
            assert!(profile.is_low_latency && !retried);
            println!("Retrying {} Hz after {} underruns.", output.rate(), output.underruns());
            output = output.retry_default_buffer(None)?;
            assert_eq!(output.endpoint().key, Some(actual));
            assert_eq!(Some(output.rate()), profile.sample_rate);
            assert_eq!(output.format().buffer_frames, None);
            assert!(output.format().differs_from(profile));
            retried = true;
            underruns = 0;
            started = origin.elapsed().as_secs_f64();
            output.apply(Plan::calibration(started, 0.0)?, started)?;
            continue;
        }
        if position - started > 0.25 {
            break;
        }
        ensure!(
            now - started < 6.0,
            "only {:.3} s delivered at {} Hz after {} underruns",
            position - started,
            output.rate(),
            output.underruns(),
        );
        thread::sleep(POLL);
    }
    let frames = output.callback_frames().context("no reported callback length")?;
    assert!(frames > 0);
    println!(
        "{} Hz, requested {:?}, callback {frames}, recovered startup: {}, elapsed {:.3} s",
        output.rate(),
        output.format().buffer_frames,
        output.recovered_startup(),
        origin.elapsed().as_secs_f64() - started,
    );
    Ok(output)
}

fn loop_and_seek(origin: Instant, key: OutputKey, profile: Profile) -> Result<()> {
    // Force a streaming cursor so its lifetime can be checked across a retry.
    let bytes: Arc<[u8]> = super::wave(8000).into();
    let source = Arc::downgrade(&bytes);
    let track = Track::cached(bytes, 0)?;
    let mut output = Output::open_with_profile(origin, Some(track), Some(key), |endpoint| {
        ensure!(endpoint.key == Some(key), "unexpected loop output");
        Ok(profile)
    })?;
    let mut player = super::preview()?;
    player.set_loop(0.0, Some((0.5, 0.625)))?;
    let controls = Controls::default();
    let now = || origin.elapsed().as_secs_f64();
    let mut predicted = 0;
    let mut paired = 0;
    for (speed, seek, field) in [(1.5, 0.5625, PlayfieldKind::Lines), (0.75, 0.5, PlayfieldKind::Ring)] {
        let start = now();
        player.seek(start, seek)?;
        player.set_rate(start, speed)?;
        player.play(start);
        let mut plan = Plan::new(&player, controls);
        plan.set_output_profile(profile)?;
        output.apply(plan, start)?;
        let mut previous = start;
        let fields = [field, player.view().field(), field];
        let mut switched = 0;
        loop {
            output.check()?;
            let wall = now();
            let delivered = output.delivered_time(wall);
            let heard = output.audible_time(wall);
            if let Some(at) = delivered {
                assert_eq!(at, heard);
                paired += 1;
            }
            assert!((previous..=wall).contains(&heard));
            previous = heard;
            if let Some(latency) = output.callback_latency() {
                assert!(!latency.is_zero());
                predicted += 1;
            }
            let cursor = player.transport().position(heard);
            if heard > start {
                // A new revision cannot advance until its first callback.
                assert!(output.queued_frames().is_some());
            }
            assert!((0.5..0.625).contains(&cursor.position));
            let elapsed = (heard - start) * speed;
            let played = cursor.position - seek + cursor.laps as f64 * 0.125;
            assert!((played - elapsed).abs() < 1e-9);
            if switched < fields.len() && cursor.laps > switched as u64 {
                let target = fields[switched];
                if let Some(request) = player.begin_switch(target) {
                    let ready = thread::spawn(move || request.prepare())
                        .join()
                        .map_err(|_| anyhow::anyhow!("view preparation failed"))??;
                    assert!(player.finish_switch(ready));
                }
                assert_eq!(player.view().field(), target);
                assert_eq!(player.transport().position(heard), cursor);
                let mut mix = Plan::new(&player, controls);
                mix.set_output_profile(profile)?;
                output.update_mix(mix)?;
                switched += 1;
            }
            assert_eq!(player.frame(heard), player.frame_at(cursor.position));
            if switched == fields.len() && cursor.laps >= 4 {
                let frame = player.frame(heard);
                player.pause(heard);
                assert_eq!(player.frame(wall + 1.0), frame);
                break;
            }
            ensure!(wall - start < 8.0, "loop stopped at {cursor:?} at {speed}x");
            thread::sleep(POLL);
        }
    }
    ensure!(paired > 0, "no delivered period observed");

    // The new output starts in silence. Only the source survives, not the
    // previous clock or queue. Explicitly replacing it must still release it.
    let mut resumed = output.retry_current_track()?;
    assert!(source.upgrade().is_some());
    assert_eq!(resumed.endpoint().key, Some(key));
    assert_eq!(resumed.format().buffer_frames, None);
    assert_eq!(resumed.delay(), None);
    assert_eq!(resumed.queued_frames(), None);
    let start = now();
    player.play(start);
    resumed.apply(Plan::new(&player, controls), start)?;
    while resumed.delay().is_none() {
        resumed.check()?;
        ensure!(now() - start < 5.0, "no delivery after resuming the current track");
        thread::sleep(POLL);
    }
    let replaced = resumed.retry_default_buffer(None)?;
    assert!(source.upgrade().is_none());
    assert_eq!(replaced.endpoint().key, Some(key));
    println!("Loop playback sampled {predicted} positive callback predictions and {paired} delivered positions.");
    Ok(())
}

fn exercise() -> Result<()> {
    let origin = Instant::now();
    let server = Server::start()?;
    let devices = available_outputs()?;
    let key = |default| {
        devices
            .iter()
            .find(|endpoint| endpoint.is_default == default)
            .and_then(|endpoint| endpoint.key)
            .context("missing test output")
    };
    let primary = key(true)?;
    let pin = key(false)?;
    assert_ne!(primary, pin);
    let missing = OutputKey::from_identifier("not-in-the-test-config");
    assert!(OutputFormats::probe(missing).is_err());
    let formats = OutputFormats::probe(pin)?;
    let tuned = Profile {
        sample_rate: Some(44100),
        buffer_frames: Some(1024),
        ..Profile::default()
    };
    assert!(formats.sample_rates().contains(&44100));
    assert!(formats.buffer_sizes(tuned.sample_rate).contains(&1024));
    drop(play(origin, None, primary, Profile::default())?);
    for rate in [44100, 48000] {
        let short = Profile {
            sample_rate: Some(rate),
            is_low_latency: true,
            ..Profile::default()
        };
        let output = play(origin, Some(pin), pin, short)?;
        // Exercise the reopen path even on machines that sustain short periods.
        let normal = if output.format().buffer_frames.is_some() {
            output.retry_default_buffer(None)?
        } else {
            output
        };
        assert_eq!(normal.endpoint().key, Some(pin));
        assert_eq!(normal.rate(), rate);
        assert_eq!(normal.format().buffer_frames, None);
        assert!(!normal.needs_default_buffer());
    }
    loop_and_seek(origin, pin, tuned)?;
    let output = play(origin, Some(pin), pin, tuned)?;
    drop(server);
    let deadline = Instant::now() + Duration::from_secs(5);
    let error = loop {
        if let Err(error) = output.check() {
            break error;
        }
        ensure!(Instant::now() < deadline, "loss of the output went undetected");
        thread::sleep(POLL);
    };
    assert!(error.is::<OutputInterrupted>());
    let frozen = output.audible_time(origin.elapsed().as_secs_f64());
    assert_eq!(output.delivered_time(origin.elapsed().as_secs_f64()), None);
    assert_eq!(frozen, output.audible_time(origin.elapsed().as_secs_f64() + 60.0));
    let error = output
        .retry_default_buffer(None)
        .err()
        .context("reopened a lost device")?;
    assert!(error.is::<OutputInterrupted>());

    let _new_server = Server::start()?;
    drop(play(origin, Some(missing), primary, Profile::default())?);
    drop(play(origin, Some(pin), pin, tuned)?);
    Ok(())
}

#[test]
#[ignore = "requires pulseaudio and libasound2-plugins, creates a private null sink"]
fn virtual_audio_disconnect_and_reopen() -> Result<()> {
    private::isolated("linux::virtual_audio_disconnect_and_reopen", |_| exercise())
}
