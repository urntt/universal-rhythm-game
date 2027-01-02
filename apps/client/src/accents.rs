//! Short original sounds shared by the offline browser player and the native mixer.

use std::f64::consts::TAU;
use std::sync::{Arc, LazyLock};

pub(crate) const RATE: u32 = 48_000;

// Leave the attack of the triggering Touch clear. A quick rising whistle splits into lighter
// sparks over the next few frames. The mixer applies the same headroom as for a recorded clip.
pub(crate) static FIREWORK: LazyLock<Arc<[f32]>> = LazyLock::new(|| {
    const LENGTH: f64 = 0.20;
    (0..(f64::from(RATE) * LENGTH) as u32)
        .map(|n| {
            let t = f64::from(n) / f64::from(RATE);
            let spark = |delay: f64, pitch: f64, sweep: f64, volume: f64| {
                let age = (t - delay).max(0.0);
                let envelope = (age / 0.002).min(1.0) * (-34.0 * age).exp();
                let phase = TAU * age * (pitch + sweep * age);
                (phase.sin() + 0.18 * (2.03 * phase).sin()) * volume * envelope
            };
            let wave = spark(0.0, 930.0, 4200.0, 0.30)
                + spark(0.026, 1395.0, 860.0, 0.19)
                + spark(0.047, 1860.0, 620.0, 0.15)
                + spark(0.072, 2325.0, -400.0, 0.09);
            (wave * (1.0 - t / LENGTH)) as f32
        })
        .collect()
});

// After the first second the last quarter-second loops. Both oscillators and the soft
// amplitude ripple make whole cycles inside that interval, including at the octave change.
pub(crate) const RISER_RATE: u32 = 12_000;
pub(crate) const SUSTAIN: f64 = 1.0;
pub(crate) const CYCLE: f64 = 0.25;
pub(crate) const RELEASE: f64 = 0.008;
pub(crate) static RISER: LazyLock<Arc<[f32]>> = LazyLock::new(|| {
    let length = (f64::from(RISER_RATE) * (SUSTAIN + CYCLE)) as u32;
    (0..length)
        .map(|n| {
            let t = f64::from(n) / f64::from(RISER_RATE);
            let rise = t.min(SUSTAIN);
            let phase = TAU * 330.0 * (rise * (1.0 + 0.5 * rise / SUSTAIN) + 2.0 * (t - rise));
            let shimmer = 0.92 + 0.08 * (TAU * t / CYCLE).cos();
            let wave = phase.sin() + 0.14 * (2.0 * phase).sin();
            (0.10 * wave * shimmer * (t / 0.035).min(1.0)) as f32
        })
        .collect()
});

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sustained_touch_tone_wraps_on_a_matching_zero_crossing() {
        let repeat = (SUSTAIN * f64::from(RISER_RATE)) as usize;
        assert_eq!(RISER[0], 0.0);
        assert!(RISER[repeat].abs() < 0.00001);
        assert!((RISER[repeat + 1] + RISER[RISER.len() - 1]).abs() < 0.00001);
        assert!(RISER.iter().all(|s| s.abs() < 0.12));
    }

    #[test]
    fn firework_has_a_clean_attack_audible_sparks_and_a_quiet_tail() {
        let wave = &*FIREWORK;
        assert_eq!(wave.len(), RATE as usize / 5);
        assert_eq!(wave[0], 0.0);
        assert!(wave.last().unwrap().abs() < 0.00001);
        assert!(wave.iter().all(|s| s.abs() < 0.6));
        for part in wave.as_chunks::<{ RATE as usize / 40 }>().0.iter().take(4) {
            assert!(part.iter().any(|s| s.abs() > 0.02));
        }
    }
}
