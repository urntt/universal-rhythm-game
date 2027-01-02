//! Explicit calibration trials. Keep the test clock separate from the loaded song and its saved correction.

use std::time::Instant;

use anyhow::{Result, ensure};
use urg_client::audio::{Output, OutputKey, Plan, StreamFormat};
use urg_client::calibration::{Assessment, Trial, assess, pattern};
use urg_client::choices::{CHOICES, OutputGroup};

use crate::model::{Model, Page};
use crate::outputs::{MissingOutput, check_route};
use crate::worker::{Wake, Worker};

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

#[derive(Clone, Copy, Default, PartialEq, Eq)]
struct Route {
    key: Option<OutputKey>,
    format: Option<StreamFormat>,
    audio_ms: i32,
}

struct Run {
    mode: Mode,
    route: Route,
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

// Resolving an output can block on the host. The calibration owns the
// receiver so leaving the page or starting another trial retires the result.
struct Confirmation {
    output: Worker<Option<OutputKey>>,
    preferred: Option<OutputKey>,
    group: OutputGroup,
    offset: i32,
    suggestion: i32,
}

#[derive(Default)]
pub struct Calibration {
    confirmation: Option<Confirmation>,
    running: Option<Run>,
    sound: Trial,
    measured: Option<Route>,
    sight: Trial,
    pub attempted: [bool; 2],
}

impl Calibration {
    pub fn checking(&self) -> bool {
        self.confirmation.is_some()
    }

    pub fn active(&self) -> bool {
        self.running.is_some()
    }

    pub fn result(&self) -> Assessment {
        let mut estimate = assess(&self.sound, &self.sight);
        // Both trials are raw. The visual setting must recover their net difference after the
        // player subtracts the output's residual delay. Do not silently clip an unsafe estimate.
        let delay = self.measured.map_or(0, |route| route.audio_ms);
        let limit = CHOICES.offset_limit_ms;
        estimate.suggested_ms = estimate
            .suggested_ms
            .and_then(|value| value.checked_add(delay))
            .filter(|ms| (-limit..=limit).contains(ms));
        estimate
    }

    fn invalidate_sound(&mut self) {
        self.sound = Trial::default();
        self.measured = None;
        self.attempted[0] = false;
    }

    fn changed_route(&mut self, route: Route) -> bool {
        if self.measured.is_some_and(|previous| previous != route) {
            self.invalidate_sound();
            return true;
        }
        false
    }

    fn start(
        &mut self,
        mode: Mode,
        origin: Instant,
        gain: f32,
        mut output: Option<Output>,
        route: Route,
    ) -> Result<()> {
        // Opening a device can be slow. Anchor the trial only after the output is ready.
        let started = origin.elapsed().as_secs_f64();
        if let Some(device) = &mut output {
            device.apply(Plan::calibration(started, gain)?, started)?;
        }
        self.running = Some(Run {
            mode,
            route,
            started,
            output,
            data: Trial::default(),
        });
        Ok(())
    }

    pub fn stop(&mut self) {
        self.confirmation = None;
        self.running = None;
    }

    pub fn tap(&mut self, now: f64) {
        if let Some(run) = self.running.as_mut()
            && !matches!(run.mode, Mode::Preview(_))
        {
            // A frozen clock keeps the preview steady but cannot date an input.
            // A callback gap may occur without an underrun notification.
            let at = match &run.output {
                Some(output) => output.delivered_time(now),
                None => Some(now),
            };
            if let Some(at) = at {
                run.data.tap(at - run.started);
            }
        }
    }

    pub fn frame(&mut self, now: f64) -> Option<Frame> {
        let run = self.running.as_mut()?;
        let elapsed = run.elapsed(now);
        if run.mode == Mode::Sight {
            run.data.frame(elapsed);
        }
        let correction = match run.mode {
            Mode::Preview(ms) => f64::from(ms - run.route.audio_ms) / 1000.0,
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
                self.measured = Some(run.route);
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
    fn calibration_output(&self) -> Result<Output> {
        let preferred = self.settings.preferred_output;
        Output::open_with_profile(self.origin, None, preferred, |endpoint| {
            check_route(preferred, endpoint.key)?;
            Ok(self.profile.tuning(endpoint.key).profile())
        })
    }

    fn calibration_failure(&mut self, error: anyhow::Error) -> anyhow::Error {
        // Neither a missing endpoint nor a failed stream can confirm the previous sound route.
        self.calibration.invalidate_sound();
        let message = if error.is::<MissingOutput>() {
            self.t(
                "指定设备已离线，请接回或更换后重测声音",
                "Selected device offline. Reconnect or switch outputs and repeat Listen.",
            )
        } else {
            self.t(
                "无法播放校准音，请检查音频输出并重测声音",
                "Cannot play test tones. Check the audio output and repeat Listen.",
            )
        };
        error.context(message)
    }

    fn check_suggestion(
        &mut self,
        suggestion: i32,
        resolve: impl FnOnce(Option<OutputKey>) -> Result<Option<OutputKey>> + Send + 'static,
    ) -> Result<()> {
        if self.calibration.checking() {
            return Ok(());
        }
        let preferred = self.settings.preferred_output;
        let output = Wake::Manual
            .spawn("urg-calibration-output", move || resolve(preferred))
            .map_err(|error| self.verification_failure(error.into()))?;
        self.calibration.confirmation = Some(Confirmation {
            output,
            preferred,
            group: self.settings.outputs.group,
            offset: self.settings.output_offset_ms(),
            suggestion,
        });
        self.notice = None;
        Ok(())
    }

    fn verification_failure(&mut self, error: anyhow::Error) -> anyhow::Error {
        self.calibration.invalidate_sound();
        error.context(self.t(
            "无法核对输出，请检查设备并重测声音",
            "Cannot verify the output. Check the device and repeat Listen.",
        ))
    }

    fn poll_confirmation(&mut self) -> bool {
        let Some(check) = self.calibration.confirmation.as_ref() else {
            return false;
        };
        let Some(result) = check.output.poll() else {
            return false;
        };
        let Some(check) = self.calibration.confirmation.take() else {
            return false;
        };
        if self.page != Page::Calibration
            || self.settings.outputs.group != check.group
            || self.settings.output_offset_ms() != check.offset
            || self.settings.preferred_output != check.preferred
            || self.calibration.result().suggested_ms != Some(check.suggestion)
        {
            return true;
        }
        match result {
            Err(error) => {
                let message = self.verification_failure(error).to_string();
                self.tell_output(message);
            }
            Ok(actual)
                if check_route(check.preferred, actual).is_err()
                    || self.calibration.measured.is_none_or(|route| route.key != actual) =>
            {
                self.calibration.invalidate_sound();
                self.tell_output(self.t(
                    "声音输出已更换或离线，请重测声音",
                    "Output changed or disconnected. Repeat Listen.",
                ));
            }
            Ok(_) => {
                self.settings.set_output_offset(check.suggestion);
                self.logs.record(urg_client::diagnostics::Event::Calibrated);
                self.tell(self.t("已采用画面偏移", "Visual offset applied."));
            }
        }
        true
    }

    pub fn calibrate(&mut self, command: Command) -> Result<()> {
        self.calibrate_with(command, Self::calibration_output)
    }

    fn calibrate_with(&mut self, command: Command, open: impl FnOnce(&Self) -> Result<Output>) -> Result<()> {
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
        if command != Command::Apply {
            self.calibration.confirmation = None;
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
                    return self.check_suggestion(ms, urg_client::audio::resolve_output_key);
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
        let output = if mode == Mode::Sight {
            None
        } else {
            let output = open(self).map_err(|error| self.calibration_failure(error))?;
            ensure!(output.has_enabled_channels(), self.channel_warning());
            Some(output)
        };
        let key = output.as_ref().and_then(|device| device.endpoint().key);
        let tuning = self.profile.tuning(key);
        let route = Route {
            key,
            format: output.as_ref().map(Output::format),
            audio_ms: tuning.audio_ms,
        };
        if output.is_some() && self.calibration.changed_route(route) && command == Command::Suggested {
            self.tell_output(self.t("声音输出已更换，请重测声音", "Output changed. Repeat the sound trial."));
            return Ok(());
        }
        self.calibration
            .start(mode, self.origin, gain, output, route)
            .map_err(|error| self.calibration_failure(error))?;
        if let Some(format) = route.format {
            self.report_fallback(false, format, tuning);
        }
        Ok(())
    }

    pub fn poll_calibration(&mut self) -> bool {
        if self.calibration.checking() {
            return self.poll_confirmation();
        }
        let now = self.clock();
        if self.calibration.running.as_ref().is_some_and(Run::failed) {
            self.calibration.stop();
            self.calibration.invalidate_sound();
            self.tell_output(self.t("测试音中断，请重新测试", "Audio interrupted. Repeat the trial."));
            return true;
        }
        self.calibration.finish(now)
    }
}

#[cfg(test)]
mod tests;
