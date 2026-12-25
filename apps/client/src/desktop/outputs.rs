//! The picker probes output endpoints only on entry and refresh. A snapshot never probes audio.

use std::thread::{Builder, JoinHandle};
use std::time::Instant;

use anyhow::{Result, ensure};
use urg_audio::devices::MAX_VOICES;
use urg_client::audio::{Endpoint, OutputKey, available_outputs};
use urg_client::choices::CHOICES;

use crate::model::{Model, Page, offset_at};
use crate::profile::devices::Tuning;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Control {
    Audio,
    Hits,
    Voices,
}

impl Control {
    fn adjust(self, tuning: &mut Tuning, reverse: bool, fraction: Option<f64>) {
        let direction: i32 = if reverse { -1 } else { 1 };
        let offset = |value: i32| {
            let limit = CHOICES.offset_limit_ms;
            fraction.map_or_else(|| (value + direction).clamp(-limit, limit), offset_at)
        };
        match self {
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

#[derive(Default)]
pub struct Outputs {
    pub devices: Vec<Endpoint>,
    pub scroll: f32,
    pub failed: bool,
    pub scanned: bool,
    task: Option<JoinHandle<Result<Vec<Endpoint>>>>,
}

impl Outputs {
    pub fn busy(&self) -> bool {
        self.task.is_some()
    }

    pub fn refresh(&mut self) {
        if self.busy() {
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
        if !self.task.as_ref().is_some_and(JoinHandle::is_finished) {
            return false;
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
            control.adjust(&mut value, reverse, fraction);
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
        self.settings.preferred_output = key;
        self.page = Page::Settings;
        Ok(())
    }
}
