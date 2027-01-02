//! A short, explicitly requested sound check for one named device, independent of playback.

use std::sync::mpsc::{Receiver, Sender, channel};

use anyhow::{Context, Result, ensure};
use urg_client::audio::{Clip, Plan};

use crate::model::Popup;
use crate::skins::Tab;

use super::{Builder, Duration, Instant, JoinHandle, Model, Output, OutputKey, Page, RecentStream, Tuning};
use super::{MissingOutput, MutedChannels, check_route};

pub(super) struct Check {
    device_page: Option<OutputKey>,
    stop: Option<Sender<()>>,
    job: JoinHandle<Result<Option<RecentStream>>>,
}

impl Check {
    fn start(key: Option<OutputKey>, tuning: Tuning, gain: f32, clip: Option<Clip>) -> Result<Self> {
        let (stop, cancel) = channel();
        let device_page = if clip.is_none() { key } else { None };
        let job = Builder::new()
            .name("urg-output-test".into())
            .spawn(move || play(key, tuning, gain, clip, cancel))?;
        Ok(Self {
            device_page,
            stop: Some(stop),
            job,
        })
    }
}

// Keep opening, monitoring and closing the stream off the window thread. The output may be slow
// to open. Recheck cancellation before applying the plan and never submit a sound to a substitute.
fn play(
    key: Option<OutputKey>,
    tuning: Tuning,
    gain: f32,
    clip: Option<Clip>,
    cancel: Receiver<()>,
) -> Result<Option<RecentStream>> {
    let origin = Instant::now();
    let cancelled = || !matches!(cancel.try_recv(), Err(std::sync::mpsc::TryRecvError::Empty));
    if cancelled() {
        return Ok(None);
    }
    let mut output = Output::open_with_profile(origin, None, key, |endpoint| {
        check_route(key, endpoint.key)?;
        Ok(tuning.profile())
    })?;
    if cancelled() {
        return Ok(None);
    }
    // A different layout may have been negotiated since the device page was shown.
    ensure!(output.has_enabled_channels(), MutedChannels);
    let start = origin.elapsed().as_secs_f64();
    let (plan, duration) = match clip {
        Some(clip) => Plan::audition(start, gain, clip)?,
        None => Plan::output_test(start, gain)?,
    };
    output.apply(plan, start)?;
    loop {
        // Closing the sender interrupts the wait immediately, including on window focus loss.
        if !matches!(
            cancel.recv_timeout(Duration::from_millis(20)),
            Err(std::sync::mpsc::RecvTimeoutError::Timeout)
        ) {
            return Ok(None);
        }
        output.check()?;
        let now = origin.elapsed().as_secs_f64();
        if output.audible_time(now) - start >= duration - 1.0 / f64::from(output.rate()) {
            return Ok(Some(
                RecentStream::read(&output, true).context("missing output test route")?,
            ));
        }
    }
}

impl Model {
    pub fn testing_output(&self) -> bool {
        self.outputs.test.as_ref().is_some_and(|check| check.stop.is_some())
    }

    pub fn stop_output_test(&mut self) {
        if let Some(check) = &mut self.outputs.test {
            check.stop = None;
        }
    }

    pub fn test_output(&mut self, key: OutputKey) -> Result<()> {
        ensure!(
            self.page == Page::Device(key) && self.outputs.find(key).is_some(),
            self.t("请连接设备后重试", "Reconnect the output first.")
        );
        // Keep a cancelled job until it closes, even on a different page. Never queue a retry.
        if self.outputs.test.is_some() {
            if !self.testing_output() {
                self.tell(self.t(
                    "正在停止试音，结束后可重试",
                    "Stopping the sound test. Try again shortly.",
                ));
            }
            return Ok(());
        }
        let gain = self.settings.controls.music;
        ensure!(gain > 0.0, self.t("请先调高音乐音量", "Raise the music volume first."));
        let tuning = self.profile.tuning(Some(key));
        self.notice = None;
        let check = Check::start(Some(key), tuning, gain, None)
            .context(self.t("无法启动试音，请重试", "Cannot start the sound test. Try again."))?;
        self.outputs.test = Some(check);
        Ok(())
    }

    pub(crate) fn audition_skin(&mut self, clip: Clip) -> Result<()> {
        let gain = self.settings.controls.hits;
        ensure!(gain > 0.0, self.t("请先调高打击音音量", "Turn up Hit sounds first."));
        if self.outputs.test.is_some() {
            self.tell(self.t("请等当前试音结束", "Wait for the current sound to finish."));
            return Ok(());
        }
        let key = self
            .live_output()
            .and_then(|device| device.key)
            .or(self.settings.preferred_output);
        let tuning = self.profile.tuning(key);
        self.outputs.test = Some(
            Check::start(key, tuning, gain, Some(clip))
                .context(self.t("无法试听，请检查音频输出", "Check the audio output and try again."))?,
        );
        Ok(())
    }

    pub fn poll_output_test(&mut self) -> bool {
        let Some(test) = &mut self.outputs.test else {
            return false;
        };
        let visible = match test.device_page {
            Some(key) => self.page == Page::Device(key),
            None => self.popup == Some(Popup::Skins) && self.skins.tab == Tab::Sources,
        };
        if !visible {
            test.stop = None;
        }
        if !test.job.is_finished() {
            return false;
        }
        let Some(test) = self.outputs.test.take() else {
            return false;
        };
        let result = test
            .job
            .join()
            .unwrap_or_else(|_| Err(anyhow::anyhow!("audio test worker stopped")));
        if test.stop.is_none() {
            return true;
        }
        match result {
            Ok(Some(stream)) => {
                self.outputs.record(stream);
                self.report_fallback(false, stream.format, self.profile.tuning(Some(stream.key)));
            }
            Ok(None) => {}
            Err(error) => {
                let message = if error.is::<MutedChannels>() {
                    self.channel_warning()
                } else if error.is::<MissingOutput>() {
                    self.t(
                        "指定设备已离线，请接回后刷新",
                        "Selected device offline. Reconnect and refresh.",
                    )
                } else {
                    self.t(
                        "无法试音，请检查音频输出后重试",
                        "Sound test failed. Check the audio output and retry.",
                    )
                };
                self.tell_output(message);
            }
        }
        true
    }
}
