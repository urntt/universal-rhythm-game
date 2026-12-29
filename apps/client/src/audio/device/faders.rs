//! Publish the mixer's validated gains without waiting in the audio callback.

use std::sync::atomic::{AtomicU32, AtomicU64, Ordering::SeqCst};

use super::Controls;

/// The serial is shared by a published mix and all blocks rendered with it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Snapshot {
    pub serial: u64,
    pub controls: Controls,
}

#[derive(Default)]
pub(super) struct Faders {
    serial: AtomicU64,
    music: AtomicU32,
    hits: AtomicU32,
    guide: AtomicU32,
}

impl Faders {
    // The mixer is the only writer. Keep this small set of operations in a single
    // total order. An odd serial marks an update that may be preempted at any point.
    pub fn publish(&self, levels: Controls) -> Snapshot {
        self.serial.fetch_add(1, SeqCst);
        self.music.store(levels.music.to_bits(), SeqCst);
        self.hits.store(levels.hits.to_bits(), SeqCst);
        self.guide.store(levels.guide.to_bits(), SeqCst);
        let serial = self.serial.fetch_add(1, SeqCst).wrapping_add(1);
        Snapshot {
            serial,
            controls: levels,
        }
    }

    // Take one snapshot per period. If the writer intervenes, keep the previous
    // complete levels for this period instead of spinning or mixing two settings.
    pub fn read(&self) -> Option<Snapshot> {
        let before = self.serial.load(SeqCst);
        if before == 0 || before & 1 != 0 {
            return None;
        }
        let levels = Controls {
            music: f32::from_bits(self.music.load(SeqCst)),
            hits: f32::from_bits(self.hits.load(SeqCst)),
            guide: f32::from_bits(self.guide.load(SeqCst)),
            ..Default::default()
        };
        (self.serial.load(SeqCst) == before).then_some(Snapshot {
            serial: before,
            controls: levels,
        })
    }
}

// Only the device thread owns the ramps. Keep their progress across short callbacks,
// changes of mixer block and reversals while dragging a single slider.
#[derive(Default)]
struct Ramp {
    target: f32,
    step: f32,
    left: u32,
    muted_at: u64,
}

impl Ramp {
    fn value(&self) -> f32 {
        self.target - self.step * self.left as f32
    }

    fn prepare(&mut self, target: f32, rendered: f32, frames: u32) {
        if rendered == 0.0 || frames == 0 {
            // Wait for real samples before fading in a layer skipped by the producer.
            self.target = if rendered == 0.0 { 0.0 } else { target };
            self.step = 0.0;
            self.left = 0;
        } else if self.target != target {
            self.step = (target - self.value()) / frames as f32;
            self.left = frames;
            self.target = target;
        }
    }

    fn prepare_cue(&mut self, target: Snapshot, rendered: Snapshot, frames: u32, gain: fn(Controls) -> f32) {
        let level = gain(target.controls);
        if frames == 0 {
            self.muted_at = 0;
        }
        if level == 0.0 {
            self.muted_at = target.serial;
        }
        // Once a cue has gone silent, a block mixed before that mute may contain
        // the tail of a missed onset. Keep it silent until newly mixed audio arrives.
        // An unfinished fade can still reverse, and continuous music needs no gate.
        if frames != 0 && self.left == 0 && self.target == 0.0 && rendered.serial < self.muted_at {
            return;
        }
        self.prepare(level, gain(rendered.controls), frames);
    }

    fn advance(&mut self) -> f32 {
        if self.left == 0 {
            return self.target;
        }
        self.left -= 1;
        self.value()
    }
}

pub(super) struct Ramps {
    frames: u32,
    music: Ramp,
    hits: Ramp,
    guide: Ramp,
}

impl Ramps {
    pub fn new(rate: u32) -> Self {
        Self {
            frames: rate.div_ceil(500), // Two milliseconds at the device rate.
            music: Ramp::default(),
            hits: Ramp::default(),
            guide: Ramp::default(),
        }
    }

    pub fn prepare(&mut self, target: Snapshot, rendered: Snapshot, first: bool) {
        let frames = if first { 0 } else { self.frames };
        self.music
            .prepare(target.controls.music, rendered.controls.music, frames);
        self.hits.prepare_cue(target, rendered, frames, |c| c.hits);
        self.guide.prepare_cue(target, rendered, frames, |c| c.guide);
    }

    pub fn advance(&mut self) -> Controls {
        Controls {
            music: self.music.advance(),
            hits: self.hits.advance(),
            guide: self.guide.advance(),
            ..Default::default()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_interrupted_writer_never_exposes_a_partial_mix_or_holds_up_the_reader() {
        let faders = Faders::default();
        assert_eq!(faders.read(), None);
        let before = Controls::default();
        let snapshot = faders.publish(before);
        assert_eq!(faders.read(), Some(snapshot));
        faders.serial.fetch_add(1, SeqCst);
        faders.music.store(0, SeqCst);
        assert_eq!(faders.read(), None);
        faders.guide.store(0.75_f32.to_bits(), SeqCst);
        faders.serial.fetch_add(1, SeqCst);
        assert_eq!(
            faders.read().map(|snapshot| snapshot.controls),
            Some(Controls {
                music: 0.0,
                guide: 0.75,
                ..before
            })
        );
    }
}
