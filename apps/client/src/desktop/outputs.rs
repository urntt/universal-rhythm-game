//! The picker probes output endpoints only on entry and refresh. A snapshot never probes audio.

mod check;
mod probe;
#[cfg(all(test, target_os = "linux"))]
mod tests;

use std::collections::VecDeque;
use std::thread::{Builder, JoinHandle};
use std::time::{Duration, Instant};

use anyhow::{Result, ensure};
use urg_audio::devices::{MAX_VOICES, OUTPUT_PAIRS};
use urg_client::audio::{Endpoint, Output, OutputKey, StreamFormat, UnderrunCounts, available_outputs};
use urg_client::choices::CHOICES;

use crate::model::{Model, Page, offset_at};
use crate::profile::devices::{Buffer, MAX_RECORDS, Tuning};

#[derive(Debug, thiserror::Error)]
#[error("selected output unavailable for a sound test")]
pub(crate) struct MissingOutput;

#[derive(Debug, thiserror::Error)]
#[error("no active output channel above zero")]
pub(crate) struct MutedChannels;

impl Model {
    pub(crate) fn channel_warning(&self) -> &'static str {
        self.t(
            "请先在设备设置中调高声道音量",
            "Raise a channel level in the output settings first.",
        )
    }
}

pub(crate) fn check_route(preferred: Option<OutputKey>, actual: Option<OutputKey>) -> Result<()> {
    // Never start the stream, even in silence, on a substitute device during a sound check.
    ensure!(preferred.is_none() || preferred == actual, MissingOutput);
    Ok(())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Control {
    Audio,
    Hits,
    Mono,
    Pair(usize),
    Voices,
    Rate,
    Buffer,
}

impl Control {
    pub fn adjustable(self, value: Tuning, outputs: &Outputs, key: OutputKey) -> bool {
        if outputs.find(key).is_none() {
            return false;
        }
        let menu = outputs.probe.menu(key);
        let loaded = menu.is_some() || outputs.probe.failed;
        match self {
            Self::Mono => menu.is_some_and(|m| m.channels >= 2),
            Self::Pair(pair) => pair < OUTPUT_PAIRS && menu.is_some_and(|m| pair * 2 < usize::from(m.channels)),
            Self::Rate => loaded && (value.sample_rate.is_some() || menu.is_some_and(probe::Menu::has_rates)),
            Self::Buffer => {
                loaded && (value.buffer.is_some() || menu.is_some_and(|m| !m.buffers(value.sample_rate).is_empty()))
            }
            _ => true,
        }
    }

    fn adjust(self, tuning: &mut Tuning, reverse: bool, fraction: Option<f64>, menu: Option<&probe::Menu>) {
        let direction: i32 = if reverse { -1 } else { 1 };
        let offset = |value: i32| {
            let limit = CHOICES.offset_limit_ms;
            fraction.map_or_else(|| (value + direction).clamp(-limit, limit), offset_at)
        };
        match self {
            Self::Rate => {
                let rates = menu.map(probe::Menu::rates).unwrap_or_default();
                tuning.sample_rate = probe::next(tuning.sample_rate, &rates, reverse);
            }
            Self::Buffer => {
                let mut choices = Vec::new();
                if let Some(menu) = menu {
                    if menu.low_latency(tuning.sample_rate).is_some() {
                        choices.push(Buffer::LowLatency);
                    }
                    choices.extend(menu.buffers(tuning.sample_rate).iter().copied().map(Buffer::Fixed));
                }
                tuning.buffer = probe::next(tuning.buffer, &choices, reverse);
            }
            Self::Mono => tuning.channels.mono = !tuning.channels.mono,
            Self::Pair(index) => {
                if let Some(level) = tuning.channels.pairs.get_mut(index) {
                    *level = fraction.map_or_else(
                        || (i32::from(*level) + direction * 5).clamp(0, 100) as u8,
                        |share| (share.clamp(0.0, 1.0) * 100.0).round() as u8,
                    );
                }
            }
            Self::Audio => tuning.audio_ms = offset(tuning.audio_ms),
            Self::Hits => tuning.hitsound_ms = offset(tuning.hitsound_ms),
            Self::Voices => {
                tuning.voices = fraction.map_or_else(
                    || (i32::from(tuning.voices) + direction).clamp(1, i32::from(MAX_VOICES)) as u16,
                    |v| 1 + (v.clamp(0.0, 1.0) * f64::from(MAX_VOICES - 1)).round() as u16,
                );
            }
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RecentStream {
    pub key: OutputKey,
    pub format: StreamFormat,
    pub frames: Option<usize>,
    pub latency: Option<Duration>,
    pub underruns: UnderrunCounts,
    pub mixer_padding_frames: u64,
    pub last_underrun_queue: Option<usize>,
    pub last_underrun_callback_gap: Option<Duration>,
    pub recovered: bool,
    pub is_test: bool,
}

pub fn latency_text(latency: Option<Duration>) -> String {
    match latency {
        Some(delay) if delay < Duration::from_micros(100) => "<0.1 ms".to_owned(),
        Some(delay) => format!("≈{:.1} ms", delay.as_secs_f64() * 1000.0),
        None => "—".to_owned(),
    }
}

// A retry is still part of the same playback. Keep both sets of counters in
// one device slot so a new playback or sound test replaces them together.
struct Readings {
    last: RecentStream,
    before_retry: Option<RecentStream>,
}

#[derive(Default)]
pub struct Outputs {
    pub devices: Vec<Endpoint>,
    pub scroll: f32,
    pub failed: bool,
    pub scanned: bool,
    pub probe: probe::Probe,
    recent: VecDeque<Readings>,
    retry: Option<RecentStream>,
    task: Option<JoinHandle<Result<Vec<Endpoint>>>>,
    test: Option<check::Check>,
}

impl Outputs {
    pub fn busy(&self) -> bool {
        self.scanning() || self.test.is_some()
    }

    pub fn scanning(&self) -> bool {
        self.task.is_some() || self.probe.busy()
    }

    pub fn remember(&mut self, output: &Output) {
        if let Some(reading) = RecentStream::read(output, false) {
            self.record(reading);
        } else {
            self.retry = None;
        }
    }

    // Called only after the replacement opens. A failed reopen leaves the
    // short stream as the last reading without affecting the next playback.
    pub fn continued_on_auto(&mut self, key: Option<OutputKey>) {
        self.retry = key.and_then(|key| self.reading(key)).filter(|last| !last.is_test);
    }

    pub fn record(&mut self, reading: RecentStream) {
        let before_retry = if reading.is_test {
            None
        } else {
            self.retry.take().filter(|previous| previous.key == reading.key)
        };
        self.recent.retain(|previous| previous.last.key != reading.key);
        if self.recent.len() == MAX_RECORDS {
            self.recent.pop_back();
        }
        self.recent.push_front(Readings {
            last: reading,
            before_retry,
        });
    }

    fn readings(&self, key: OutputKey) -> Option<&Readings> {
        self.recent.iter().find(|item| item.last.key == key)
    }

    pub fn reading(&self, key: OutputKey) -> Option<RecentStream> {
        self.readings(key).map(|item| item.last)
    }

    pub fn latest(&self) -> Option<RecentStream> {
        self.recent.front().map(|item| item.last)
    }

    pub fn before_retry(&self, key: OutputKey) -> Option<RecentStream> {
        self.readings(key)?.before_retry
    }
}

impl RecentStream {
    fn read(output: &Output, is_test: bool) -> Option<Self> {
        output.endpoint().key.map(|key| Self {
            key,
            format: output.format(),
            frames: output.callback_frames(),
            latency: output.callback_latency(),
            underruns: output.underrun_counts(),
            mixer_padding_frames: output.mixer_padding_frames(),
            last_underrun_queue: output.last_underrun_queue(),
            last_underrun_callback_gap: output.last_underrun_callback_gap(),
            recovered: output.recovered_startup(),
            is_test,
        })
    }
}

impl Outputs {
    pub fn refresh(&mut self) {
        if self.scanning() {
            return;
        }
        self.scroll = 0.0;
        self.scanned = false;
        self.failed = false;
        self.devices.clear();
        match Builder::new().name("urg-outputs".into()).spawn(available_outputs) {
            Ok(job) => self.task = Some(job),
            Err(_) => self.failed = true,
        }
    }

    pub fn poll(&mut self) -> bool {
        let changed = self.probe.poll();
        if !self.task.as_ref().is_some_and(JoinHandle::is_finished) {
            return changed;
        }
        let Some(task) = self.task.take() else { return false };
        match task.join() {
            Ok(Ok(devices)) => {
                self.devices = devices;
                self.scanned = true;
            }
            // Do not pass operating system errors or identifiers to the log.
            _ => self.failed = true,
        }
        true
    }

    pub fn find(&self, key: OutputKey) -> Option<&Endpoint> {
        self.devices.iter().find(|item| item.key == Some(key))
    }
}

impl Model {
    pub fn check_device(&self, key: OutputKey) -> Result<()> {
        ensure!(
            self.page == Page::Outputs
                && (self.outputs.find(key).is_some() || self.profile.device_keys().any(|saved| saved == key)),
            self.t("请刷新设备列表后重试", "Refresh the output list and retry.")
        );
        Ok(())
    }

    pub fn tune(&mut self, control: Option<Control>, reverse: bool, fraction: Option<f64>) -> Result<()> {
        let Page::Device(key) = self.page else {
            anyhow::bail!(self.t("请先选择设备", "Select an output first."));
        };
        let connected = self.outputs.find(key).is_some();
        let next = if let Some(control) = control {
            ensure!(connected, self.t("请连接设备后重试", "Reconnect the output first."));
            let mut value = self.profile.tuning(Some(key));
            ensure!(
                control.adjustable(value, &self.outputs, key),
                self.t("没有其他选项，请刷新设备列表", "No options. Refresh the output list.")
            );
            control.adjust(&mut value, reverse, fraction, self.outputs.probe.menu(key));
            value
        } else {
            Tuning::default()
        };
        let changed = self.profile.set_tuning(key, next, Instant::now()).map_err(|_| {
            anyhow::anyhow!(self.t(
                "设备设置已满，请重置不用的设备",
                "Device settings full. Reset an unused output."
            ))
        })?;
        if changed {
            self.logs.record(urg_client::diagnostics::Event::SettingsChanged);
        }
        if !connected {
            self.page = Page::Outputs;
        }
        Ok(())
    }

    pub fn buffer_request(&self, format: StreamFormat) -> String {
        let label = self.t("缓冲请求", "Buffer request");
        let period = format
            .buffer_frames
            .map_or_else(|| self.t("自动", "Auto").to_owned(), |n| n.to_string());
        format!("{label} {period}")
    }

    pub fn report_fallback(&mut self, device_changed: bool, format: StreamFormat, requested: Tuning) {
        if format.differs_from(requested.profile()) {
            // The backend may have kept one of the two preferences. Report the accepted
            // request here. Only a later callback can establish the delivered frame count.
            let rate = format.sample_rate;
            let buffer = self.buffer_request(format);
            let prefix = if device_changed {
                self.t("备用输出 · ", "Fallback output · ")
            } else {
                self.t("本次采用 ", "Using ")
            };
            let kept = self.t("。偏好已保留", ". Preferences kept.");
            self.tell_output(format!("{prefix}{rate} Hz · {buffer}{kept}"));
        } else if device_changed {
            self.tell_output(self.t(
                "指定设备已离线，暂用其他输出。下次播放时重试",
                "Selected device offline. Using another output until the next play.",
            ));
        } else {
            self.clear_output_notice();
        }
    }

    pub fn output_label(&self) -> &str {
        let Some(key) = self.settings.preferred_output else {
            return self.t("系统默认", "System default");
        };
        let live = self.live_output();
        if live.is_some_and(|endpoint| endpoint.key != Some(key)) {
            return self.t("备用输出", "Fallback output");
        }
        if let Some(endpoint) = self.outputs.find(key).or(live) {
            if !endpoint.name.is_empty() {
                return &endpoint.name;
            }
        } else if self.outputs.scanned {
            return self.t("已离线", "Disconnected");
        }
        self.t("指定设备", "Selected device")
    }

    pub fn select_output(&mut self, key: Option<OutputKey>) -> Result<()> {
        ensure!(
            self.page == Page::Outputs && key.is_none_or(|key| self.outputs.find(key).is_some()),
            self.t("请刷新设备列表后重试", "Refresh the output list and retry.")
        );
        self.clear_output_notice();
        self.settings.preferred_output = key;
        self.page = Page::Settings;
        Ok(())
    }
}

#[test]
fn refreshing_preserves_keyboard_focus_without_enabling_another_scan() -> Result<()> {
    use anyhow::Context;
    use clap::Parser;

    use crate::Options;
    use crate::model::Action;
    use crate::ui::Ui;

    let mut model = Model::new(&Options::try_parse_from(["urg-player", "--language", "en"])?)?;
    let mut ui = Ui::default();
    let refresh = Action::RefreshOutputs;
    let follow = Action::SelectOutput(None);
    model.page = Page::Outputs;
    for size in [[320.0, 280.0], [1180.0, 795.0]] {
        for movement in [None, Some(false), Some(true)] {
            ui.focus = Some(refresh);
            ui.render(&mut model, size)?;
            let button = ui
                .hits
                .iter()
                .find(|hit| hit.action == refresh)
                .context("refresh")?
                .area;
            ui.tab(true);
            let previous = ui.focus;
            ui.focus = Some(refresh);
            // The worker can finish at any time. Only polling consumes the result.
            model.outputs.task = Some(Builder::new().spawn(|| Ok(Vec::new()))?);
            ui.render(&mut model, size)?;
            assert_eq!(ui.focus, Some(refresh));
            assert!(ui.hit([button.cx(), button.cy()]).is_none());
            let expected = match movement {
                None => Some(refresh),
                Some(true) => previous,
                Some(false) => Some(follow),
            };
            let original = model.outputs.task.as_ref().map(|task| task.thread().id());
            model.apply(refresh, false, None)?;
            assert_eq!(model.outputs.task.as_ref().map(|task| task.thread().id()), original);
            if let Some(reverse) = movement {
                ui.tab(reverse);
                ui.render(&mut model, size)?;
                assert_eq!(ui.focus, expected);
            }
            let deadline = Instant::now() + Duration::from_secs(5);
            while !model.outputs.poll() {
                ensure!(Instant::now() < deadline, "scan did not complete");
                std::thread::yield_now();
            }
            ui.render(&mut model, size)?;
            assert_eq!(ui.focus, expected);
            assert_eq!(ui.hit([button.cx(), button.cy()]).map(|hit| hit.action), Some(refresh));
            if movement.is_none() {
                ui.tab(false);
                assert_eq!(ui.focus, Some(follow));
            }
        }
    }
    Ok(())
}

#[test]
fn recent_measurements_follow_the_endpoint_and_only_the_oldest_unused_device_expires() {
    let entry = |index: usize| RecentStream {
        key: OutputKey::from_identifier(&format!("device-{index}")),
        format: StreamFormat {
            sample_rate: 48_000,
            buffer_frames: None,
        },
        frames: Some(512),
        latency: None,
        underruns: UnderrunCounts::default(),
        mixer_padding_frames: 0,
        last_underrun_queue: None,
        last_underrun_callback_gap: None,
        recovered: false,
        is_test: false,
    };
    let mut outputs = Outputs::default();
    let original = entry(0);
    assert!(outputs.latest().is_none());
    assert!(outputs.reading(original.key).is_none());
    for index in 0..MAX_RECORDS {
        outputs.record(entry(index));
    }
    let first = RecentStream {
        format: StreamFormat {
            buffer_frames: Some(128),
            ..original.format
        },
        frames: Some(85),
        underruns: UnderrunCounts { mixer: 0, backend: 2 },
        ..original
    };
    outputs.record(first);
    assert_eq!(outputs.latest(), Some(first));
    outputs.continued_on_auto(Some(first.key));
    outputs.record(original);
    assert_eq!(outputs.latest(), Some(original));
    assert_eq!(outputs.before_retry(original.key), Some(first));
    assert_eq!(outputs.recent.len(), MAX_RECORDS);
    let trial = RecentStream {
        frames: Some(1024),
        is_test: true,
        ..original
    };
    outputs.record(trial);
    assert!(outputs.before_retry(original.key).is_none());
    assert_eq!(outputs.reading(original.key), Some(trial));
    assert_eq!(outputs.reading(entry(1).key), Some(entry(1)));
    let extra = entry(MAX_RECORDS);
    outputs.record(extra);
    assert_eq!(outputs.recent.len(), MAX_RECORDS);
    assert_eq!(outputs.reading(extra.key), Some(extra));
    assert!(outputs.reading(entry(1).key).is_none());
    assert_eq!(outputs.reading(original.key), Some(trial));
    outputs.record(original);
    assert_eq!(outputs.reading(original.key), Some(original));
    assert_eq!(outputs.recent.len(), MAX_RECORDS);
    assert!(Outputs::default().reading(original.key).is_none());

    // A new playback must not inherit another device's attempt or a stale retry.
    outputs.record(first);
    outputs.continued_on_auto(Some(first.key));
    outputs.record(extra);
    assert!(outputs.before_retry(extra.key).is_none());
    outputs.record(original);
    assert!(outputs.before_retry(original.key).is_none());
    outputs.record(first);
    outputs.continued_on_auto(Some(first.key));
    outputs.record(original);
    outputs.record(original);
    assert!(outputs.before_retry(original.key).is_none());
}
