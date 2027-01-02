//! Resolve a chord's shared recording once and smooth relative gain changes before mixing it.

use urg_library::local::{HitGroup, HitLevels};

/// A single sample can stand for more than one simultaneous action (D919).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Gains([f32; HitGroup::ALL.len()]);

impl From<HitLevels> for Gains {
    fn from(levels: HitLevels) -> Self {
        Self(HitGroup::ALL.map(|group| levels.gain(group)))
    }
}

impl Gains {
    pub fn enabled(self) -> u8 {
        self.0
            .iter()
            .enumerate()
            .fold(0, |mask, (i, &gain)| mask | (u8::from(gain > 0.0) << i))
    }

    // Duplicate Taps must not double the amplitude. A muted Tap must not silence a simultaneous Break either.
    pub fn loudest(self, mut groups: u8) -> f32 {
        let mut peak = 0.0_f32;
        while groups != 0 {
            peak = peak.max(self.0[groups.trailing_zeros() as usize]);
            groups &= groups - 1;
        }
        peak
    }
}

/// The producer renders a two-millisecond ramp from the last mixed frame, including when a drag reverses.
/// The device still applies the independent master faders to buffered blocks.
pub(super) struct Fade {
    pub target: Gains,
    from: Gains,
    frames: u32,
    through: u64,
}

impl Fade {
    pub fn new(rate: u32, initial: Gains) -> Self {
        Self {
            target: initial,
            from: initial,
            frames: rate.div_ceil(500),
            through: 0,
        }
    }

    pub fn begin(&mut self, written: u64, target: Gains) {
        self.from = self.at(written);
        self.target = target;
        self.through = written + u64::from(self.frames);
    }

    pub fn at(&self, frame: u64) -> Gains {
        let target = self.target;
        if frame >= self.through {
            return target;
        }
        let left = (self.through - frame) as f32 / self.frames as f32;
        Gains(std::array::from_fn(|i| {
            target.0[i] + left * (self.from.0[i] - target.0[i])
        }))
    }
}
