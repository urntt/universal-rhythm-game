//! Optional, test-only comparison of the private null sink with a device-free music mix.

use std::env;
use std::io::Write;
use std::path::Path;
use std::process::{Child, Command, Stdio};

use anyhow::{Context, Result, ensure};
use urg_client::audio::{Controls, Mixer, Plan};

use super::{App, Case, Restart};

pub(super) struct OutputCheck(Option<Child>);

impl OutputCheck {
    pub(super) fn open() -> Result<Self> {
        let Some(enabled) = env::var_os("URG_PLAYBACK_OUTPUT") else {
            return Ok(Self(None));
        };
        ensure!(enabled == "1", "set URG_PLAYBACK_OUTPUT to 1 or leave it unset");
        let runtime = env::var_os("PULSE_RUNTIME_PATH").context("missing private runtime")?;
        let script = Path::new("tests/playback_output.py").canonicalize()?;
        let child = Command::new("python3")
            .arg("-B")
            .arg(script)
            .current_dir(runtime)
            .stdin(Stdio::piped())
            .spawn()
            .context("start the private output monitor")?;
        Ok(Self(Some(child)))
    }

    // Only signal the helper here. Waiting for a recording would interrupt presentation.
    pub(super) fn trigger(&mut self, phase: &str) -> Result<()> {
        if let Some(child) = &mut self.0 {
            writeln!(child.stdin.as_mut().context("monitor input closed")?, "{phase}")?;
        }
        Ok(())
    }

    pub(super) fn verify(mut self, app: &App, case: &Case, rate: u32, restart: Option<Restart>) -> Result<()> {
        if let Some(child) = &mut self.0 {
            let reference = music(app, case, rate, restart)?;
            let data = serde_json::to_vec(&reference)?;
            child.stdin.as_mut().context("monitor input closed")?.write_all(&data)?;
            let status = child.wait()?;
            ensure!(status.success(), "private output comparison failed: {status}");
            self.0 = None;
        }
        Ok(())
    }
}

impl Drop for OutputCheck {
    fn drop(&mut self) {
        // Reap only our helper if the window test fails before verification.
        if let Some(child) = &mut self.0 {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

#[derive(serde::Serialize)]
struct Reference {
    rate: u32,
    start: Vec<f32>,
    seek: Vec<f32>,
    wrap_start: bool,
}

impl Reference {
    fn restart(&mut self, case: &Case, restart: Restart, render: impl FnOnce(f64) -> Result<Vec<f32>>) -> Result<()> {
        let Restart { after_seek, head } = restart;
        let (samples, origin) = if after_seek {
            (&mut self.seek, case.seek)
        } else {
            (&mut self.start, case.start)
        };
        // Use the delivered song position. A gap while reopening the device is
        // not part of the reference music and must remain visible in the capture.
        let played = head.position - origin + head.laps as f64 * (case.stop - case.start);
        ensure!(played >= 0.0, "negative playback before retry");
        let first = (played * f64::from(self.rate) / case.rate).round() as usize;
        if first < samples.len() {
            let next = render(head.position)?;
            let remaining = samples.len() - first;
            samples[first..].copy_from_slice(next.get(..remaining).context("short restart reference")?);
            if !after_seek {
                self.wrap_start = false;
            }
        }
        Ok(())
    }
}

// Stretching starts new grains at each seek. Render from both anchors using fresh state after pausing.
fn music(app: &App, case: &Case, rate: u32, restart: Option<Restart>) -> Result<Reference> {
    let mut reference = Reference {
        rate,
        start: render(app, case, case.start, rate)?,
        seek: render(app, case, case.seek, rate)?,
        wrap_start: true,
    };
    if let Some(restart) = restart {
        reference.restart(case, restart, |position| render(app, case, position, rate))?;
    }
    Ok(reference)
}

fn render(app: &App, case: &Case, position: f64, rate: u32) -> Result<Vec<f32>> {
    let song = app.model.song.as_ref().context("missing sample")?;
    let mut player = song.player.for_difficulty(&case.chart)?;
    player.set_rate(0.0, case.rate)?;
    player.set_loop(0.0, Some((case.start, case.stop)))?;
    player.seek(0.0, position)?;
    player.play(0.0);
    let controls = Controls {
        hits: 0.0,
        guide: 0.0,
        ..case.controls
    };
    let track = song.track()?.context("missing reference music")?;
    let mut mixer = Mixer::new(Some(track), rate)?;
    mixer.apply(Plan::new(&player, controls), 0.0)?;
    let length = ((case.stop - case.start) * f64::from(rate) / case.rate).round() as usize;
    let mut frames = vec![[0.0; 2]; length];
    mixer.render(&mut frames)?;
    Ok(frames.into_iter().map(|[left, right]| (left + right) * 0.5).collect())
}

#[test]
fn a_retry_replaces_only_the_remaining_grains_of_its_own_reference() -> Result<()> {
    let case = Case::load()?;
    let restart = |after_seek, laps, position| Restart {
        after_seek,
        head: urg_playback::Playhead {
            position,
            laps,
            has_ended: false,
        },
    };
    // At 1.5x and three frames per second, one four-second loop has eight frames.
    let mut reference = Reference {
        rate: 3,
        start: vec![1.0; 8],
        seek: vec![2.0; 8],
        wrap_start: true,
    };
    reference.restart(&case, restart(false, 1, case.start), |_| anyhow::bail!("late retry"))?;
    assert!(reference.wrap_start);
    reference.restart(&case, restart(true, 1, case.start + 0.5), |pos| {
        assert_eq!(pos, case.start + 0.5);
        Ok(vec![3.0; 8])
    })?;
    assert!(reference.wrap_start);
    assert_eq!(reference.seek, [2.0, 2.0, 2.0, 2.0, 2.0, 2.0, 3.0, 3.0]);
    assert_eq!(reference.start, [1.0; 8]);
    reference.restart(&case, restart(false, 0, case.start + 1.5), |_| Ok(vec![4.0; 8]))?;
    assert_eq!(reference.start, [1.0, 1.0, 1.0, 4.0, 4.0, 4.0, 4.0, 4.0]);
    assert!(!reference.wrap_start);
    Ok(())
}
