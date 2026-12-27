//! Exercise the actual ALSA callback path without discovering, recording or changing host devices.

use std::os::unix::net::UnixStream;
use std::path::Path;
use std::process::{Child, Command};
use std::time::{Duration, Instant};
use std::{env, fs, thread};

use anyhow::{Context, Result, ensure};
use urg_audio::devices::Profile;
use urg_client::audio::{
    Controls, Output, OutputFormats, OutputInterrupted, OutputKey, Plan, Track, available_outputs,
};
use urg_urc::PlayfieldKind;

const POLL: Duration = Duration::from_millis(5);

struct Server(Child);

impl Server {
    fn start() -> Result<Self> {
        let child = Command::new("pulseaudio")
            .args([
                "-n",
                "--daemonize=no",
                "--use-pid-file=no",
                "--exit-idle-time=30",
                // The null sink's rewind buffer can add two seconds on every ALSA prepare.
                // Disable it only on this private sink so real xruns still exercise recovery.
                "--load=module-null-sink sink_name=urg rate=48000 channels=2 norewinds=true",
                "--load=module-native-protocol-unix",
            ])
            .spawn()
            .context("install pulseaudio and libasound2-plugins for the virtual output test")?;
        let mut server = Self(child);
        let deadline = Instant::now() + Duration::from_secs(5);
        let runtime = env::var("PULSE_RUNTIME_PATH")?;
        // Killing the old server can leave a stale socket. Wait until the new one accepts connections.
        while UnixStream::connect(Path::new(&runtime).join("native")).is_err() {
            ensure!(server.0.try_wait()?.is_none(), "private audio server exited");
            ensure!(Instant::now() < deadline, "private audio server did not start");
            thread::sleep(POLL);
        }
        Ok(server)
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        // Only ever stop the test's own process. The socket and state live under the parent's tempdir.
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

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
    let track = Track::open(super::wave(8000).into())?;
    let mut output = Output::open_with_profile(origin, Some(track), Some(key), |endpoint| {
        ensure!(endpoint.key == Some(key), "unexpected loop output");
        Ok(profile)
    })?;
    let mut player = super::preview()?;
    player.set_loop(0.0, Some((0.5, 0.625)))?;
    let controls = Controls::default();
    let now = || origin.elapsed().as_secs_f64();
    let mut predicted = 0;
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
            let heard = output.audible_time(wall);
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
    println!("Loop playback sampled {predicted} positive callback predictions.");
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
    // Set the process-wide ALSA and PulseAudio configuration before CPAL or any worker starts.
    const CHILD: &str = "URG_PRIVATE_AUDIO_TEST";
    if env::var_os(CHILD).is_some() {
        return exercise();
    }
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let config = root.join("asound.conf");
    fs::write(
        &config,
        r#"pcm.default {
    type pulse
    device urg
    hint { show on description "Test default" }
}
pcm.urg_test {
    type pulse
    device urg
    hint { show on description "Test headphones" }
}
"#,
    )?;
    let child = Command::new(env::current_exe()?)
        .args([
            "--ignored",
            "--exact",
            "linux::virtual_audio_disconnect_and_reopen",
            "--nocapture",
        ])
        .env(CHILD, "1")
        .env("HOME", root)
        .env("XDG_CONFIG_HOME", root)
        .env("XDG_RUNTIME_DIR", root)
        .env("ALSA_CONFIG_PATH", config)
        .env("PULSE_SERVER", format!("unix:{}", root.join("native").display()))
        .env("PULSE_RUNTIME_PATH", root)
        .env("PULSE_STATE_PATH", root)
        .env("PULSE_COOKIE", root.join("cookie"))
        .output()?;
    let stdout = String::from_utf8_lossy(&child.stdout);
    let stderr = String::from_utf8_lossy(&child.stderr);
    assert!(
        child.status.success() && stdout.contains("1 passed"),
        "{stdout} {stderr}"
    );
    println!("{stdout}");
    Ok(())
}
