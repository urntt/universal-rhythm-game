//! Optional, test-only comparison of the private null sink with a device-free music mix.

use std::env;
use std::io::Write;
use std::path::Path;
use std::process::{Child, Command, Stdio};

use anyhow::{Context, Result, ensure};
use urg_client::audio::{Controls, Mixer, Plan};

use super::{App, Case, OUTPUT_RATE};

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

    pub(super) fn verify(mut self, app: &App, case: &Case) -> Result<()> {
        if let Some(child) = &mut self.0 {
            let reference = music(app, case)?;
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
}

// Stretching starts new grains at each seek. Render from both anchors using fresh state after pausing.
fn music(app: &App, case: &Case) -> Result<Reference> {
    Ok(Reference {
        rate: OUTPUT_RATE,
        start: render(app, case, case.start)?,
        seek: render(app, case, case.seek)?,
    })
}

fn render(app: &App, case: &Case, position: f64) -> Result<Vec<f32>> {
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
    let mut mixer = Mixer::new(Some(track), OUTPUT_RATE)?;
    mixer.apply(Plan::new(&player, controls), 0.0)?;
    let length = ((case.stop - case.start) * f64::from(OUTPUT_RATE) / case.rate).round() as usize;
    let mut frames = vec![[0.0; 2]; length];
    mixer.render(&mut frames)?;
    Ok(frames.into_iter().map(|[left, right]| (left + right) * 0.5).collect())
}
