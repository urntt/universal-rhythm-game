//! Explicit calibration trials. Keep the test clock separate from the loaded song and its saved correction.

use std::time::Instant;

use anyhow::{Result, ensure};
use urg_client::audio::{Output, Plan};
use urg_client::calibration::{Assessment, Trial, assess, pattern};

use crate::model::{Model, Page};

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum Command {
    Listen,
    Watch,
    Current,
    Suggested,
    Apply,
    Tap,
    Stop,
}

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum Mode {
    Sound,
    Sight,
    Preview(i32),
}

struct Run {
    mode: Mode,
    started: f64,
    output: Option<Output>,
    data: Trial,
}

impl Run {
    fn elapsed(&self, now: f64) -> f64 {
        self.output.as_ref().map_or(now, |o| o.audible_time(now)) - self.started
    }

    fn failed(&self) -> bool {
        self.output
            .as_ref()
            .is_some_and(|output| output.check().is_err() || output.underruns() > 0)
    }
}

pub struct Frame {
    pub mode: Mode,
    pub visual: f64,
    pub taps: usize,
}

#[derive(Default)]
pub struct Calibration {
    running: Option<Run>,
    sound: Trial,
    sight: Trial,
    pub attempted: [bool; 2],
}

impl Calibration {
    pub fn active(&self) -> bool {
        self.running.is_some()
    }

    pub fn result(&self) -> Assessment {
        assess(&self.sound, &self.sight)
    }

    fn start(&mut self, mode: Mode, origin: Instant, gain: f32, mut output: Option<Output>) -> Result<()> {
        // Opening a device can be slow. Anchor the trial only after the output is ready.
        let started = origin.elapsed().as_secs_f64();
        if let Some(device) = &mut output {
            device.apply(Plan::calibration(started, gain)?, started)?;
        }
        self.running = Some(Run {
            mode,
            started,
            output,
            data: Trial::default(),
        });
        Ok(())
    }

    pub fn stop(&mut self) {
        self.running = None;
    }

    pub fn tap(&mut self, now: f64) {
        if let Some(run) = self.running.as_mut()
            && !matches!(run.mode, Mode::Preview(_))
        {
            run.data.tap(run.elapsed(now));
        }
    }

    pub fn frame(&mut self, now: f64) -> Option<Frame> {
        let run = self.running.as_mut()?;
        let elapsed = run.elapsed(now);
        if run.mode == Mode::Sight {
            run.data.frame(elapsed);
        }
        let correction = match run.mode {
            Mode::Preview(ms) => f64::from(ms) / 1000.0,
            _ => 0.0,
        };
        Some(Frame {
            mode: run.mode,
            visual: elapsed + correction,
            taps: run.data.taps.len(),
        })
    }

    fn finish(&mut self, now: f64) -> bool {
        if self
            .running
            .as_ref()
            .is_none_or(|run| run.elapsed(now) < pattern().duration)
        {
            return false;
        }
        let Some(run) = self.running.take() else { return false };
        match run.mode {
            Mode::Sound => {
                self.attempted[0] = true;
                self.sound = run.data;
            }
            Mode::Sight => {
                self.attempted[1] = true;
                self.sight = run.data;
            }
            Mode::Preview(_) => {}
        }
        true
    }
}

impl Model {
    pub fn calibrate(&mut self, command: Command) -> Result<()> {
        ensure!(self.page == Page::Calibration, "calibration page closed");
        let now = self.clock();
        if command == Command::Stop {
            self.calibration.stop();
            return Ok(());
        }
        if command == Command::Tap {
            self.calibration.tap(now);
            return Ok(());
        }
        if self.calibration.active() {
            return Ok(());
        }
        let mode = match command {
            Command::Listen => Mode::Sound,
            Command::Watch => Mode::Sight,
            Command::Current => Mode::Preview(self.settings.output_offset_ms()),
            Command::Suggested | Command::Apply => {
                let Some(ms) = self.calibration.result().suggested_ms else {
                    self.tell(self.t("请先完成两轮测试", "Complete both trials first."));
                    return Ok(());
                };
                if command == Command::Apply {
                    self.settings.set_output_offset(ms);
                    self.logs.record(urg_client::diagnostics::Event::Calibrated);
                    self.tell(self.t("已采用画面校正", "Visual offset applied."));
                    return Ok(());
                }
                Mode::Preview(ms)
            }
            _ => return Ok(()),
        };
        let gain = self.settings.controls.music;
        ensure!(
            mode == Mode::Sight || gain > 0.0,
            self.t("请先调高音乐音量", "Raise the music volume first.")
        );
        self.notice = None;
        let failure = self.t(
            "无法播放校准音，请检查音频输出",
            "Cannot play test tones. Check the audio output.",
        );
        let output = if mode == Mode::Sight {
            None
        } else {
            let preferred = self.settings.preferred_output;
            let output = Output::open_on(self.origin, None, preferred).map_err(|_| anyhow::anyhow!(failure))?;
            // Fallback is fine for listening, but measuring another endpoint would corrupt calibration.
            ensure!(
                preferred.is_none() || preferred == output.endpoint().key,
                self.t(
                    "指定设备已离线，请先更换输出设备",
                    "Selected device offline. Choose another output first."
                )
            );
            Some(output)
        };
        self.calibration
            .start(mode, self.origin, gain, output)
            .map_err(|_| anyhow::anyhow!(failure))
    }

    pub fn poll_calibration(&mut self) -> bool {
        let now = self.clock();
        if self.calibration.running.as_ref().is_some_and(Run::failed) {
            self.calibration.stop();
            self.tell(self.t("测试音中断，请重新测试", "Audio interrupted. Repeat the trial."));
            return true;
        }
        self.calibration.finish(now)
    }
}

#[cfg(test)]
mod tests;
