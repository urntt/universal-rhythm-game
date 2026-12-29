//! Test the selected stream and the one allowed short-period retry on the private device.

use std::time::Instant;

use anyhow::{Context, Result, ensure};
use urg_client::audio::OutputKey;

use super::Model;
use crate::profile::devices::{Buffer, Tuning};

// Keep software checks reproducible while allowing a private device to negotiate
// its own defaults. No setting from this JSON can select an external output.
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct DeviceRequest {
    sample_rate: Option<u32>,
    buffer_frames: Option<Buffer>,
}

impl DeviceRequest {
    fn tuning(input: Option<&str>) -> Result<Tuning> {
        let request = match input {
            Some(json) => serde_json::from_str::<Self>(json).context("invalid URG_PLAYBACK_DEVICE")?,
            None => Self {
                sample_rate: Some(44_100),
                buffer_frames: Some(Buffer::Fixed(1_024)),
            },
        };
        Ok(Tuning {
            sample_rate: request.sample_rate,
            buffer: request.buffer_frames,
            ..Tuning::default()
        })
    }
}

pub(super) struct Device {
    key: OutputKey,
    tuning: Tuning,
}

impl Device {
    pub(super) fn select(model: &mut Model) -> Result<Self> {
        let output = urg_client::audio::available_outputs()?
            .into_iter()
            .find(|endpoint| !endpoint.is_default)
            .and_then(|endpoint| endpoint.key)
            .context("no private output")?;
        let json = std::env::var_os("URG_PLAYBACK_DEVICE")
            .map(|value| {
                value
                    .into_string()
                    .map_err(|_| anyhow::anyhow!("invalid URG_PLAYBACK_DEVICE encoding"))
            })
            .transpose()?;
        let tuning = DeviceRequest::tuning(json.as_deref())?;
        model
            .profile
            .set_tuning(output, tuning, Instant::now())
            .map_err(|_| anyhow::anyhow!("invalid private output options: {tuning:?}"))?;
        model.settings.preferred_output = Some(output);
        Ok(Self { key: output, tuning })
    }

    pub(super) fn check_route(&self, model: &Model) -> Result<()> {
        ensure!(
            model.live_output().and_then(|e| e.key) == Some(self.key),
            "unexpected output"
        );
        Ok(())
    }

    pub(super) fn pause(self, model: &mut Model, retried: bool) -> Result<u32> {
        self.check_route(model)?;
        let Self { key: output, tuning } = self;
        ensure!(
            model.profile.tuning(Some(output)) == tuning,
            "device preference changed"
        );
        let previous = model.outputs.reading(output);
        let effective = if retried {
            let first = previous.context("missing short-period output")?;
            ensure!(
                tuning.buffer == Some(Buffer::LowLatency) && !first.format.differs_from(tuning.profile()),
                "unexpected buffer retry after {:?}",
                first.format
            );
            ensure!(
                first.underruns.backend >= 2,
                "buffer changed without repeated underruns"
            );
            println!(
                "Short period: {} Hz, request {:?}, last callback {:?}, underruns {:?}, padding {}",
                first.format.sample_rate,
                first.format.buffer_frames,
                first.frames,
                first.underruns,
                first.mixer_padding_frames
            );
            println!(
                "Short period last backend underrun: queue {:?} frames, time since callback {:?}",
                first.last_underrun_queue, first.last_underrun_callback_gap
            );
            Tuning {
                sample_rate: Some(first.format.sample_rate),
                buffer: None,
                ..tuning
            }
        } else {
            tuning
        };
        model.pause();
        let recent = model.outputs.reading(output).context("missing output summary")?;
        ensure!(recent.key == output, "wrong output summary");
        let expected = if retried { previous } else { None };
        ensure!(
            model.outputs.before_retry(output) == expected,
            "wrong history after pause"
        );
        println!(
            "Private output: rate request {:?}, buffer {:?}, opened {} Hz, period request {:?}, last callback {:?}",
            tuning.sample_rate, tuning.buffer, recent.format.sample_rate, recent.format.buffer_frames, recent.frames
        );
        ensure!(
            !recent.format.differs_from(effective.profile()),
            "private output fell back from {effective:?} to {:?}",
            recent.format
        );
        println!("Last playback underruns: {:?}", recent.underruns);
        println!(
            "Last queue at backend underrun in frames: {:?}",
            recent.last_underrun_queue
        );
        println!(
            "Time since nonempty callback at last backend underrun: {:?}",
            recent.last_underrun_callback_gap
        );
        println!(
            "Frames padded because of mixer underruns: {}",
            recent.mixer_padding_frames
        );
        Ok(recent.format.sample_rate)
    }
}

#[test]
fn playback_requests_only_change_private_rate_and_buffer() -> Result<()> {
    let default = DeviceRequest::tuning(None)?;
    assert_eq!(default.sample_rate, Some(44_100));
    assert_eq!(default.buffer, Some(Buffer::Fixed(1_024)));
    assert_eq!(DeviceRequest::tuning(Some("{}"))?, Tuning::default());
    let low = DeviceRequest::tuning(Some(r#"{"buffer_frames":"low"}"#))?;
    assert!(low.profile().is_low_latency);
    assert!(low.sample_rate.is_none());
    let fixed = DeviceRequest::tuning(Some(r#"{"sample_rate":48000,"buffer_frames":256}"#))?;
    assert_eq!(fixed.sample_rate, Some(48_000));
    assert_eq!(fixed.buffer, Some(Buffer::Fixed(256)));
    for invalid in [
        "",
        r#"{"device":"system"}"#,
        r#"{"offset":10}"#,
        r#"{"buffer_frames":"256"}"#,
    ] {
        assert!(DeviceRequest::tuning(Some(invalid)).is_err());
    }
    Ok(())
}
