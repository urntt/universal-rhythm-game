//! The picker probes output endpoints only on entry and refresh. A snapshot never probes audio.

use std::thread::{Builder, JoinHandle};

use anyhow::{Result, ensure};
use urg_client::audio::{Endpoint, OutputKey, available_outputs};

use crate::model::{Model, Page};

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
