//! Seekable stereo preview using waveform similarity overlap-add (WSOLA).
//!
//! The caller owns the decoded samples and the clock. Pass song seconds relative to the first frame of the
//! slice. Restrict the slice to the playable region to keep lookahead inside a loop. Playback does not allocate.

use std::num::NonZeroU32;

use crate::speed::{Invalid, Speed};

/// Samples for the left and right channels of one instant.
pub type Stereo = [f32; 2];

const SILENCE: Stereo = [0.0; 2];
const HOP_SECONDS: f64 = 0.016;
const SEARCH_SECONDS: f64 = 0.008;
const COMPARE: usize = 48;
const SEARCH_RATE: f64 = 16000.0;

/// Two grains running at the desired pitch. A new one starts every hop near the tempo clock.
///
/// Consecutive grains overlap for one hop. Search near the target, never near the *previous* choice, so
/// small phase corrections do not change the song's duration. Both channels use the same alignment even
/// if their mono sum cancels out. The search is bounded independently of the length of the track.
#[derive(Clone, Debug)]
pub struct Stretch {
    input: f64,
    first: usize,
    step: f64,
    stride: f64,
    hop: usize,
    index: usize,
    current: f64,
    previous: f64,
    expected: Option<f64>,
    stretch: bool,
}

impl Stretch {
    /// Prepare the rate conversion once, outside the audio callback.
    ///
    /// # Errors
    ///
    /// Returns [`Invalid`] if the speed or requested pitch is out of range.
    pub fn new(input: NonZeroU32, output: NonZeroU32, speed: Speed) -> Result<Self, Invalid> {
        let conversion = speed.processing()?;
        let input = f64::from(input.get());
        let output = f64::from(output.get());
        Ok(Self {
            input,
            first: 0,
            step: input / output * conversion.tempo,
            stride: input / output * conversion.pitch_ratio,
            hop: (HOP_SECONDS * output).round().max(1.0) as usize,
            index: 0,
            current: 0.0,
            previous: 0.0,
            expected: None,
            stretch: conversion.needs_stretching,
        })
    }

    /// Discard both grains after changing the source, the bounds of a loop, or the playback position.
    pub fn reset(&mut self) {
        self.expected = None;
    }

    /// Read the next frame at the host's song time. Positions outside the source produce silence.
    /// Calls a sample apart use the previous grains. A jump restarts at the exact new position.
    pub fn frame(&mut self, frames: &[Stereo], seconds: f64) -> Stereo {
        self.window(frames, 0, seconds)
    }

    /// Read from a moving window of the same recording. `first` is its absolute source frame number.
    /// Supply overlap on either side so the previous grain and the search remain in the window.
    /// Clipping the window to the active loop prevents the grains from reading outside its bounds.
    pub fn window(&mut self, frames: &[Stereo], first: usize, seconds: f64) -> Stereo {
        if first != self.first {
            let shift = self.first as f64 - first as f64;
            self.current += shift;
            self.previous += shift;
            self.expected = self.expected.map(|time| time + shift);
            if self.current.min(self.previous) < 0.0 {
                self.reset();
            }
            self.first = first;
        }
        let mut at = seconds * self.input - first as f64;
        let len = frames.len() as f64;
        if !(1.0..len - 1.0).contains(&at) {
            // Near either edge, compare in the caller's units. Multiplication
            // can put an exact start just before zero or an exact end inside.
            let start = first as f64 / self.input;
            let end = (first as f64 + len) / self.input;
            if !(start..end).contains(&seconds) {
                self.reset();
                return SILENCE;
            }
            at = if seconds == start {
                0.0
            } else {
                at.clamp(0.0, len.next_down())
            };
        }
        if !self.stretch {
            return interpolate(frames, at);
        }
        if self.expected.is_none_or(|next| (next - at).abs() > self.step * 0.5) {
            self.current = at;
            self.previous = at;
            self.index = 0;
        } else if self.index == self.hop {
            self.previous = self.current + self.hop as f64 * self.stride;
            self.current = self.align(frames, at);
            self.index = 0;
        }
        self.expected = Some(at + self.step);
        let phase = self.index as f64 * self.stride;
        let blend = self.index as f32 / self.hop as f32;
        self.index += 1;
        let previous = self.previous + phase;
        let current = self.current + phase;
        if previous >= frames.len() as f64 {
            return interpolate(frames, if current < frames.len() as f64 { current } else { at });
        }
        if current >= frames.len() as f64 || previous == current {
            return interpolate(frames, previous);
        }
        mix(interpolate(frames, previous), interpolate(frames, current), blend)
    }

    fn align(&self, frames: &[Stereo], target: f64) -> f64 {
        let reference = self.previous.floor() as usize;
        let width = self.stride * self.hop as f64;
        let radius = (self.input * SEARCH_SECONDS).round() as usize;
        if reference >= frames.len() || radius == 0 {
            return target;
        }
        let center = target.floor() as usize;
        let low = center.saturating_sub(radius);
        let high = center.saturating_add(radius).min(frames.len() - 1);
        let step = (self.input / SEARCH_RATE).ceil() as usize;
        // The overlap uses the same offsets for every candidate. Truncate each
        // position separately, including after resampling, and keep the table
        // on the stack so the audio callback never allocates.
        let offsets: [usize; COMPARE] = std::array::from_fn(|i| (width * i as f64 / COMPARE as f64) as usize);
        let previous = &frames[reference..];
        let cost = |position: usize| {
            let candidate = &frames[position..];
            let mut energy = 0.0;
            let mut error = 0.0;
            for &offset in &offsets {
                let Some(a) = previous.get(offset) else { break };
                let Some(b) = candidate.get(offset) else { break };
                let left = a[0] - b[0];
                let right = a[1] - b[1];
                error += left * left;
                error += right * right;
                energy += a[0] * a[0] + b[0] * b[0];
                energy += a[1] * a[1] + b[1] * b[1];
            }
            // Silence and repeated waves have many equivalent matches. Prefer the one nearest the clock.
            let distance = position.abs_diff(center) as f32 / radius as f32;
            error / (energy + 1e-8) + 0.002 * distance * distance
        };
        let mut best = (cost(center), center);
        for index in (low..=high).step_by(step) {
            let score = cost(index);
            if score < best.0 {
                best = (score, index);
            }
        }
        if step > 1 {
            for index in best.1.saturating_sub(step).max(low)..=best.1.saturating_add(step).min(high) {
                let score = cost(index);
                if score < best.0 {
                    best = (score, index);
                }
            }
        }
        best.1 as f64 + self.previous.fract()
    }
}

fn interpolate(frames: &[Stereo], at: f64) -> Stereo {
    let index = at as usize;
    let a = frames[index];
    let b = frames.get(index + 1).copied().unwrap_or(a);
    mix(a, b, at.fract() as f32)
}

fn mix(a: Stereo, b: Stereo, progress: f32) -> Stereo {
    [a[0] + (b[0] - a[0]) * progress, a[1] + (b[1] - a[1]) * progress]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::speed::Pitch;

    fn hz(n: u32) -> NonZeroU32 {
        NonZeroU32::new(n).expect("a positive sample rate")
    }

    fn wave(input: u32) -> Vec<Stereo> {
        (0..input * 4)
            .map(|i| {
                let s = (std::f64::consts::TAU * 440.0 * f64::from(i) / f64::from(input)).sin() as f32;
                [s, -s]
            })
            .collect()
    }

    #[test]
    fn clipped_windows_read_the_exact_first_frame_and_stop_at_the_next_boundary() {
        let frames = [[0.5, -0.5]; 1];
        for input in [8000, 11025, 44100, 48000] {
            for rate in [1.0, 1.25] {
                let mut stretch = Stretch::new(
                    hz(input),
                    hz(48000),
                    Speed {
                        pitch: Pitch::Keep,
                        rate,
                    },
                )
                .expect("valid speed");
                for first in 1..input {
                    let start = f64::from(first) / f64::from(input);
                    let end = f64::from(first + 1) / f64::from(input);
                    let i = first as usize;
                    assert_eq!(
                        stretch.window(&frames, i, start),
                        frames[0],
                        "{input} Hz, start {first}"
                    );
                    assert_eq!(stretch.window(&frames, i, end), SILENCE, "{input} Hz, end {first}");
                }
            }
        }
    }

    #[test]
    fn alignment_compares_the_shared_overlap_and_preserves_fractional_phase() {
        let speed = Speed {
            rate: 0.75,
            pitch: Pitch::Keep,
        };
        let mut sampler = Stretch::new(hz(44100), hz(48000), speed).expect("valid speed");
        // At this ratio the comparison offsets are fractional. Repeat an
        // anti-phase stereo signal two samples before each search center.
        let mut samples = wave(44100);
        let (early, late) = (201, 1698);
        samples.copy_within(early..early + 800, late);
        for tail in [3, 15, 110, 690, 800] {
            let clip = &samples[..late + tail];
            for (reference, matched) in [(early, late), (late, early)] {
                sampler.previous = reference as f64 + 0.375;
                assert_eq!(sampler.align(clip, matched as f64 + 2.25), matched as f64 + 0.375);
            }
        }
        sampler.previous = samples.len() as f64;
        assert_eq!(sampler.align(&samples, 123.25), 123.25);
    }

    #[test]
    fn a_known_tone_keeps_its_pitch_and_stereo_phase_at_every_speed() {
        let samples = wave(44100);
        for rate in [0.25, 0.5, 0.75, 1.0, 1.25, 2.0, 4.0] {
            for (pitch, expected) in [
                (Pitch::Keep, 440.0),
                (Pitch::FollowSpeed, 440.0 * rate),
                (Pitch::Shift(12.0), 880.0),
            ] {
                let mut stretch = Stretch::new(hz(44100), hz(48000), Speed { pitch, rate }).expect("valid speed");
                let mut rises = 0;
                let mut energy = 0.0;
                let mut previous = 0.0;
                for frame in 0..36000 {
                    let time = f64::from(frame) / 48000.0;
                    let [left, right] = stretch.frame(&samples, time * rate);
                    assert_eq!(left, -right);
                    if frame >= 12000 {
                        rises += i32::from(left > 0.0 && previous <= 0.0);
                        energy += left * left;
                    }
                    previous = left;
                }
                let hz = f64::from(rises) * 2.0;
                assert!(
                    (hz - expected).abs() <= 3.0,
                    "{rate} {pitch:?} expected {expected} but got {hz}"
                );
                assert!(
                    (0.44..0.56).contains(&(energy / 24000.0)),
                    "{rate} {pitch:?} energy {energy}"
                );
            }
        }
    }

    #[test]
    fn fractional_resampling_and_silence_are_well_defined_at_both_ends() {
        let mut sampler = Stretch::new(hz(2), hz(4), Speed::default()).expect("valid speed");
        let audio = [[1.0, 0.0], [0.0, 1.0]];
        assert_eq!(sampler.frame(&audio, 0.0), [1.0, 0.0]);
        assert_eq!(sampler.frame(&audio, 0.25), [0.5, 0.5]);
        assert_eq!(sampler.frame(&audio, 0.75), [0.0, 1.0]);
        for time in [-0.01, f64::NAN, f64::INFINITY, 1.0, f64::MAX] {
            assert_eq!(sampler.frame(&audio, time), SILENCE);
        }
        assert_eq!(sampler.frame(&[], 0.0), SILENCE);
    }

    #[test]
    fn overlapping_decoder_windows_match_continuous_playback() {
        for rate in [0.25, 0.75, 1.25, 4.0] {
            let speed = Speed {
                pitch: Pitch::Keep,
                rate,
            };
            let mut whole = Stretch::new(hz(12000), hz(12000), speed).expect("valid speed");
            let mut streamed = whole.clone();
            let audio = wave(12000);
            for frame in 0..12000 {
                let time = f64::from(frame) * rate / 12000.0;
                let block = (time * 12000.0) as usize / 4096 * 4096;
                let first = block.saturating_sub(2048);
                let end = (block + 6144).min(audio.len());
                let expected = whole.frame(&audio, time);
                let actual = streamed.window(&audio[first..end], first, time);
                assert!(
                    (actual[1] - expected[1]).abs() < 1e-5,
                    "{frame} {rate} {expected:?} {actual:?}"
                );
            }
        }
    }

    #[test]
    fn a_seek_or_a_loop_restart_discards_the_previous_grains() {
        let speed = Speed {
            pitch: Pitch::Keep,
            rate: 0.5,
        };
        let mut sampler = Stretch::new(hz(12000), hz(12000), speed).expect("valid speed");
        let audio = wave(12000);
        for frame in 0..720 {
            sampler.frame(&audio, f64::from(frame) / 24000.0);
        }
        assert_eq!(sampler.frame(&audio, 64.0 / 12000.0), audio[64]);
        sampler.reset();
        assert_eq!(sampler.frame(&[[0.5, 0.8]], 0.0), [0.5, 0.8]);
        assert_eq!(sampler.frame(&[], f64::NAN), SILENCE);
        for frame in 0..2400 {
            assert_eq!(sampler.frame(&[[0.25; 2]; 1200], f64::from(frame) / 24000.0), [0.25; 2]);
        }
        assert_eq!(sampler.frame(&[[0.25; 2]; 1200], 0.1), SILENCE);
        assert!(Stretch::new(hz(1), hz(1), Speed { rate: 0.0, ..speed }).is_err());
    }
}
