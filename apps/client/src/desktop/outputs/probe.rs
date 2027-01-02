//! Coalesce device page changes while a driver is busy. Rendering never queries the host.

use std::collections::BTreeMap;
use std::thread::{Builder, JoinHandle};

use anyhow::Result;
use urg_client::audio::{OutputFormats, OutputKey, low_latency_buffer};

use crate::model::cycle;

pub struct Menu {
    pub default_rate: u32,
    pub channels: u16,
    sizes: BTreeMap<u32, Vec<u32>>,
}

impl Menu {
    fn read(key: OutputKey) -> Result<Self> {
        let formats = OutputFormats::probe(key)?;
        let sizes = formats
            .sample_rates()
            .into_iter()
            .map(|rate| (rate, formats.buffer_sizes(Some(rate))))
            .collect();
        Ok(Self {
            default_rate: formats.default_rate(),
            channels: formats.output_channels(),
            sizes,
        })
    }

    pub fn has_rates(&self) -> bool {
        !self.sizes.is_empty()
    }

    pub fn offers(&self, rate: u32) -> bool {
        self.sizes.contains_key(&rate)
    }

    pub fn rates(&self) -> Vec<u32> {
        self.sizes.keys().copied().collect()
    }

    pub fn buffers(&self, rate: Option<u32>) -> &[u32] {
        self.sizes
            .get(&rate.unwrap_or(self.default_rate))
            .map_or(&[], Vec::as_slice)
    }

    pub fn low_latency(&self, rate: Option<u32>) -> Option<u32> {
        low_latency_buffer(rate.unwrap_or(self.default_rate), self.buffers(rate))
    }
}

// None always means the host's choice. A saved value which has disappeared can be cleared in one step.
pub(super) fn next<T: Copy + Eq>(current: Option<T>, choices: &[T], reverse: bool) -> Option<T> {
    let index = match current {
        Some(value) => choices.iter().position(|&n| n == value)? + 1,
        None => 0,
    };
    let selected = cycle(index, choices.len() + 1, reverse);
    selected.checked_sub(1).map(|i| choices[i])
}

#[derive(Default)]
pub struct Probe {
    pending: Option<OutputKey>,
    task: Option<JoinHandle<Result<Menu>>>,
    stale: bool,
    ready: Option<(OutputKey, Menu)>,
    pub failed: bool,
}

impl Probe {
    pub fn select(&mut self, key: Option<OutputKey>) {
        self.pending = key;
        self.ready = None;
        self.failed = false;
        self.stale = self.task.is_some();
    }

    pub fn busy(&self) -> bool {
        self.pending.is_some()
    }

    pub fn menu(&self, key: OutputKey) -> Option<&Menu> {
        self.ready.as_ref().filter(|(id, _)| *id == key).map(|(_, menu)| menu)
    }

    pub(super) fn poll(&mut self) -> bool {
        self.poll_with(|key| {
            Builder::new()
                .name("urg-audio-formats".into())
                .spawn(move || Menu::read(key))
        })
    }

    fn poll_with(&mut self, start: impl FnOnce(OutputKey) -> std::io::Result<JoinHandle<Result<Menu>>>) -> bool {
        if let Some(task) = &self.task
            && !task.is_finished()
        {
            return false;
        }
        if let Some(task) = self.task.take() {
            let result = task.join();
            if !self.stale
                && let Some(key) = self.pending.take()
            {
                match result {
                    Ok(Ok(menu)) => self.ready = Some((key, menu)),
                    _ => self.failed = true,
                }
                return true;
            }
        }
        let Some(key) = self.pending else { return false };
        self.stale = false;
        match start(key) {
            Ok(task) => self.task = Some(task),
            Err(_) => {
                self.failed = true;
                self.pending = None;
            }
        }
        self.failed
    }

    #[cfg(test)]
    pub fn simulate(&mut self, key: OutputKey) {
        self.simulate_channels(key, 2);
    }

    #[cfg(test)]
    pub fn simulate_channels(&mut self, key: OutputKey, channels: u16) {
        self.select(None);
        self.ready = Some((
            key,
            Menu {
                channels,
                ..Menu::example()
            },
        ));
    }
}

#[cfg(test)]
impl Menu {
    fn example() -> Self {
        Self {
            default_rate: 48000,
            channels: 2,
            sizes: BTreeMap::from([(44100, vec![441]), (48000, vec![96, 128, 256]), (96000, Vec::new())]),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::thread;
    use std::time::{Duration, Instant};

    #[test]
    fn explicit_values_cycle_through_automatic_in_both_directions() {
        let menu = Menu::example();
        assert_eq!(menu.buffers(None), [96, 128, 256]);
        assert_eq!(menu.buffers(Some(44100)), [441]);
        assert!(menu.buffers(Some(96000)).is_empty());
        assert!(menu.buffers(Some(192000)).is_empty());
        for choices in [menu.rates(), menu.buffers(None).to_vec(), vec![441], Vec::new()] {
            let mut current = None;
            for expected in choices.iter().copied().map(Some).chain([None]) {
                assert_eq!(next(current, &choices, false), expected);
                assert_eq!(next(expected, &choices, true), current);
                current = expected;
            }
            assert_eq!(next(Some(777), &choices, false), None);
            assert_eq!(next(Some(777), &choices, true), None);
        }
    }

    #[test]
    fn a_late_success_or_failure_cannot_replace_a_new_request() {
        let first = OutputKey::from_identifier("first");
        let second = OutputKey::from_identifier("second");
        for same in [true, false] {
            let target = if same { first } else { second };
            let mut probe = Probe::default();
            probe.select(Some(first));
            assert!(!probe.poll_with(|_| Ok(thread::spawn(move || {
                if same {
                    anyhow::bail!("stale")
                }
                Ok(Menu::example())
            }))));
            probe.select(None);
            assert!(!probe.busy());
            probe.select(Some(target));
            let deadline = Instant::now() + Duration::from_secs(5);
            let mut starts = 0;
            while probe.busy() && Instant::now() < deadline {
                probe.poll_with(|key| {
                    assert_eq!(key, target);
                    starts += 1;
                    Ok(thread::spawn(|| Ok(Menu::example())))
                });
                thread::yield_now();
            }
            assert_eq!(starts, 1);
            assert!(probe.menu(target).is_some() && !probe.failed);
            assert!(probe.menu(if same { second } else { first }).is_none());
            probe.select(Some(first));
            assert!(probe.poll_with(|_| Err(std::io::Error::other("no thread"))));
            assert!(probe.failed && !probe.busy() && probe.menu(target).is_none());
        }
    }
}
