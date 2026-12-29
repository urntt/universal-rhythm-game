//! Force the same-device recovery path independently of the runner's actual underrun rate.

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
