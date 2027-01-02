//! Integrated programme loudness and sample peaks for decoded mono and stereo music.
//!
//! This uses the two K-weighting stages and the gated 400 ms blocks of ITU-R BS.1770-5,
//! Annex 1. The peak is measured at the supplied samples, without true-peak oversampling.
//! All channels have unit weight. A mono source is measured once, before duplication for playback.

use crate::stretch::Stereo;

#[cfg(test)]
mod tests;

const REFERENCE_HZ: f64 = 48_000.0;
const OFFSET: f64 = -0.691;
const ABSOLUTE_GATE: f64 = -70.0;
const STEPS_PER_SECOND: u64 = 10;
const STEPS_PER_BLOCK: usize = 4;

/// The common playback target for the two preview hosts, in LUFS.
pub const TARGET_LUFS: f64 = -10.0;

/// A completed measurement of one piece of music, independent of playback speed and volume.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TrackLevel {
    integrated: f64,
    peak: f64,
}

impl TrackLevel {
    /// Integrated loudness in LUFS after the absolute and relative gates.
    pub fn integrated_lufs(self) -> f64 {
        self.integrated
    }

    /// Largest absolute input sample, including any partial block at the end.
    pub fn sample_peak(self) -> f64 {
        self.peak
    }

    /// Linear music gain that approaches [`TARGET_LUFS`] without pushing any sample past full scale.
    /// An individual output can have less headroom. Never apply this to the other mixer buses.
    pub fn gain(self) -> f64 {
        10.0_f64
            .powf((TARGET_LUFS - self.integrated) / 20.0)
            .min(self.peak.recip())
    }
}

#[derive(Clone, Copy)]
struct Section {
    b: [f64; 3],
    a: [f64; 2],
}

impl Section {
    // Substitute z^-1 = (r + w^-1)/(1 + r w^-1) in the 48 kHz biquad. This is the
    // inverse bilinear transform followed by the forward transform at the new rate.
    fn retune(b: [f64; 3], a: [f64; 2], rate: u32) -> Self {
        // Recover the pole frequency from the denominator at DC and Nyquist. Prewarp each
        // stage independently to preserve the corner frequency even at 8 or 11.025 kHz.
        let pole = ((1.0 + a[0] + a[1]) / (1.0 - a[0] + a[1])).sqrt();
        let tuned = (pole.atan() * REFERENCE_HZ / f64::from(rate)).tan();
        let r = (tuned - pole) / (tuned + pole);
        let convert = |[x, y, z]: [f64; 3]| {
            [
                x + y * r + z * r * r,
                (x + z) * 2.0 * r + y * (1.0 + r * r),
                x * r * r + y * r + z,
            ]
        };
        let [base, a1, a2] = convert([1.0, a[0], a[1]]);
        Self {
            b: convert(b).map(|value| value / base),
            a: [a1 / base, a2 / base],
        }
    }

    fn run(&self, x: f64, delay: &mut [f64; 2]) -> f64 {
        let y = self.b[0] * x + delay[0];
        delay[0] = self.b[1] * x - self.a[0] * y + delay[1];
        delay[1] = self.b[2] * x - self.a[1] * y;
        y
    }
}

#[derive(Default, Clone, Copy)]
struct Energy {
    sum: f64,
    frames: u64,
}

/// A streaming music meter. Stores one mean square per 100 ms step, never the original samples.
pub struct LoudnessMeter {
    stages: [Section; 2],
    state: [[[f64; 2]; 2]; 2],
    peak: f64,
    rate: u64,
    step: u64,
    next: u64,
    frames: u64,
    recent: [Energy; STEPS_PER_BLOCK],
    powers: Vec<f64>,
}

impl LoudnessMeter {
    /// Start a fresh measurement. Returns `None` outside the supported range of 8 to 384 kHz.
    pub fn new(rate: u32) -> Option<Self> {
        if !(8_000..=384_000).contains(&rate) {
            return None;
        }
        // Reference coefficients from BS.1770-5, Annex 1, Tables 1 and 2.
        let shelf = Section::retune(
            [1.53512485958697, -2.69169618940638, 1.19839281085285],
            [-1.69065929318241, 0.73248077421585],
            rate,
        );
        let high_pass = [1.0, -2.0, 1.0];
        let mut bass = Section::retune(high_pass, [-1.99004745483398, 0.99007225036621], rate);
        // The RLB stage uses a unit leading coefficient even at non-reference sample rates.
        bass.b = high_pass;
        let rate = u64::from(rate);
        Some(Self {
            stages: [shelf, bass],
            state: Default::default(),
            peak: 0.0,
            rate,
            step: 0,
            next: (rate + STEPS_PER_SECOND / 2) / STEPS_PER_SECOND,
            frames: 0,
            recent: Default::default(),
            powers: Vec::new(),
        })
    }

    /// Feed one stereo frame in playback order. Use `[mono, 0.0]` for a single channel.
    /// Non-finite samples count as silence, preserving their timing.
    pub fn push(&mut self, frame: Stereo) {
        let mut sum = 0.0;
        for (input, delay) in frame.into_iter().zip(&mut self.state) {
            let sample = if input.is_finite() { f64::from(input) } else { 0.0 };
            self.peak = self.peak.max(sample.abs());
            let weighted = self.stages[0].run(sample, &mut delay[0]);
            let high = self.stages[1].run(weighted, &mut delay[1]);
            sum += high * high;
        }
        let now = &mut self.recent[self.step as usize % STEPS_PER_BLOCK];
        now.sum += sum;
        now.frames += 1;
        self.frames += 1;
        if self.frames == self.next {
            self.advance();
        }
    }

    fn advance(&mut self) {
        self.step += 1;
        if self.step >= STEPS_PER_BLOCK as u64 {
            let frames = self.recent.iter().map(|e| e.frames).sum::<u64>();
            let power = self.recent.iter().map(|e| e.sum).sum::<f64>() / frames as f64;
            if power > 10.0_f64.powf((ABSOLUTE_GATE - OFFSET) / 10.0) {
                self.powers.push(power);
            }
        }
        self.recent[self.step as usize % STEPS_PER_BLOCK] = Energy::default();
        // Round the absolute boundary, so a rate such as 11,025 Hz never accumulates drift.
        self.next = ((self.step + 1) * self.rate + STEPS_PER_SECOND / 2) / STEPS_PER_SECOND;
    }

    /// Complete both gates, discarding the incomplete final block. Returns `None` for
    /// music shorter than 400 ms or with no complete block above the absolute gate.
    pub fn finish(self) -> Option<TrackLevel> {
        if self.powers.is_empty() {
            return None;
        }
        // The relative gate is 10 LU below the mean of the blocks above the absolute gate.
        let gate = self.powers.iter().sum::<f64>() / self.powers.len() as f64 * 0.1;
        let mut sum = 0.0;
        let mut count = 0_usize;
        for power in self.powers.into_iter().filter(|v| *v > gate) {
            sum += power;
            count += 1;
        }
        let integrated = OFFSET + 10.0 * (sum / count as f64).log10();
        Some(TrackLevel {
            integrated,
            peak: self.peak,
        })
    }
}
