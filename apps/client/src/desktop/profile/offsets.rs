//! A selected output can inherit the global correction or explicitly override it, including with zero.

use serde::{Deserialize, Serialize};
use urg_client::choices::{CHOICES, OutputGroup};

use crate::model::{Model, Settings, cycle};

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct OutputOffsets {
    pub group: OutputGroup,
    speakers: Option<i32>,
    wired: Option<i32>,
    bluetooth: Option<i32>,
    interface: Option<i32>,
}

impl OutputOffsets {
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }

    pub fn valid(self) -> bool {
        let limit = CHOICES.offset_limit_ms;
        [self.speakers, self.wired, self.bluetooth, self.interface]
            .into_iter()
            .flatten()
            .all(|ms| (-limit..=limit).contains(&ms))
    }

    fn slot(&mut self) -> Option<&mut Option<i32>> {
        match self.group {
            OutputGroup::Global => None,
            OutputGroup::Speakers => Some(&mut self.speakers),
            OutputGroup::Wired => Some(&mut self.wired),
            OutputGroup::Bluetooth => Some(&mut self.bluetooth),
            OutputGroup::Interface => Some(&mut self.interface),
        }
    }

    pub fn current(mut self) -> Option<i32> {
        *self.slot()?
    }

    pub fn reset(&mut self) {
        if let Some(slot) = self.slot() {
            *slot = None;
        }
    }

    pub fn advance(&mut self, reverse: bool) {
        let choices = &CHOICES.calibration_targets;
        if let Some(index) = choices.iter().position(|target| target.id == self.group) {
            self.group = choices[cycle(index, choices.len(), reverse)].id;
        }
    }
}

impl Settings {
    pub fn output_offset_ms(&self) -> i32 {
        self.outputs.current().unwrap_or(self.offset_ms)
    }

    pub fn set_output_offset(&mut self, ms: i32) {
        if let Some(slot) = self.outputs.slot() {
            *slot = Some(ms);
        } else {
            self.offset_ms = ms;
        }
    }
}

impl Model {
    pub fn output_group_name(&self) -> &'static str {
        CHOICES
            .calibration_targets
            .iter()
            .find(|target| target.id == self.settings.outputs.group)
            .map_or("—", |target| self.t(&target.zh, &target.en))
    }
}
