//! Seekable stereo preview using waveform similarity overlap-add (WSOLA).
//!
//! The caller owns the decoded samples and the clock. Use seconds since the start of the clip for
//! [`Stretch::frame`] or the original recording for [`Stretch::window`]. Restrict the slice to the
//! playable region to keep lookahead inside a loop. Playback does not allocate.

use std::num::NonZeroU32;

use crate::speed::{Invalid, Speed};

/// Samples for the left and right channels of one instant.
pub type Stereo = [f32; 2];

const SILENCE: Stereo = [0.0; 2];
const HOP_SECONDS: f64 = 0.016;
const SEARCH_SECONDS: f64 = 0.008;
const COMPARE: usize = 48;
const SEARCH_RATE: f64 = 16000.0;
const ENERGY_FLOOR: f32 = 1e-8;

/// Two grains running at the desired pitch. A new one starts every hop near the tempo clock.
///
/// Consecutive grains overlap for one hop. Search near the target, never near the *previous* choice, so
/// small phase corrections do not change the song's duration. Both channels use the same alignment even
/// if their mono sum cancels out. The search is bounded independently of the length of the track.
#[derive(Clone, Debug)]
pub struct Stretch {
    input: f64,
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
        let origin = first as f64;
        let mut at = seconds * self.input - origin;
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
        // Keep the phase on the recording's absolute frame grid. Rebasing grains on
        // each decoder window can round a fractional onset across an integer. That
        // changes which frame supplies the next overlap, even with identical PCM.
        let target = origin + at;
        if self.expected.is_none_or(|next| (next - target).abs() > self.step * 0.5)
            || self.current.min(self.previous) < origin
        {
            self.current = target;
            self.previous = target;
            self.index = 0;
        } else if self.index == self.hop {
            self.previous = self.current + self.hop as f64 * self.stride;
            self.current = self.align(frames, origin, at);
            self.index = 0;
        }
        self.expected = Some(target + self.step);
        let phase = self.index as f64 * self.stride;
        let blend = self.index as f32 / self.hop as f32;
        self.index += 1;
        let previous = self.previous + phase - origin;
        let current = self.current + phase - origin;
        if previous >= frames.len() as f64 {
            return interpolate(frames, if current < frames.len() as f64 { current } else { at });
        }
        if current >= frames.len() as f64 || previous == current {
            return interpolate(frames, previous);
        }
        mix(interpolate(frames, previous), interpolate(frames, current), blend)
    }

    /// Start at the beginning of a recording and emit `length` consecutive output frames.
    ///
    /// The callback receives the output index and both channels. This lets a host write directly
    /// into interleaved or planar storage. Frames past the end of the recording are silent.
    /// Each output step advances the source by the input/output sample rate ratio times
    /// the requested tempo. A subsequent call to [`Self::frame`] can continue this sequence.
    /// Use [`Self::frame`] throughout if the playback clock can jump during rendering.
    pub fn render(&mut self, frames: &[Stereo], length: usize, mut write: impl FnMut(usize, Stereo)) {
        self.reset();
        let (step, input) = (self.step, self.input);
        let time = |i: usize| i as f64 * step / input;
        for start in (0..length).step_by(self.hop) {
            // Let the regular clock and search choose each pair of grains, including after a reset.
            write(start, self.frame(frames, time(start)));
            let count = (length - start).min(self.hop);
            if count == 1 {
                continue;
            }
            let last = time(start + count - 1);
            // With unit stride and integer origins we can walk the two complete overlaps in
            // lockstep. Near a boundary either grain can run out before the clock or vice versa.
            if self.stretch
                && self.stride == 1.0
                && last < frames.len() as f64 / input
                && let Some(previous) = integral_grain(frames, self.previous, count)
                && let Some(current) = integral_grain(frames, self.current, count)
            {
                for i in 1..count {
                    // Retain zero-weight interpolation for the exact sign of zero samples.
                    let a = mix(previous[i], previous[i + 1], 0.0);
                    let sample = if self.previous == self.current {
                        a
                    } else {
                        let b = mix(current[i], current[i + 1], 0.0);
                        mix(a, b, i as f32 / self.hop as f32)
                    };
                    write(start + i, sample);
                }
                self.index = count;
                self.expected = Some((last * input).min((frames.len() as f64).next_down()) + step);
            } else {
                for i in start + 1..start + count {
                    write(i, self.frame(frames, time(i)));
                }
            }
        }
    }

    fn align(&self, frames: &[Stereo], origin: f64, target: f64) -> f64 {
        let reference = (self.previous - origin) as usize;
        let width = self.stride * self.hop as f64;
        let radius = (self.input * SEARCH_SECONDS).round() as usize;
        if reference >= frames.len() || radius == 0 {
            return origin + target;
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
        let cost = |position: usize, max_error: f32| {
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
                if error > max_error {
                    return f32::INFINITY;
                }
                energy += a[0] * a[0] + b[0] * b[0];
                energy += a[1] * a[1] + b[1] * b[1];
            }
            // Silence and repeated waves have many equivalent matches. Prefer the one nearest the clock.
            let distance = position.abs_diff(center) as f32 / radius as f32;
            error / (energy + ENERGY_FLOOR) + 0.002 * distance * distance
        };
        let mut best = (cost(center, f32::INFINITY), center);
        if best.0 == 0.0 {
            return origin + center as f64 + self.previous.fract();
        }

        // At slow tempos a candidate near the previous grain often matches closely. Probe a point
        // on the original grid for a score ceiling, keeping the original visit order for ties.
        let nearest = (reference.saturating_sub(low) + step / 2) / step;
        let probe = low + nearest.min((high - low) / step) * step;
        let ceiling = cost(probe, f32::INFINITY);
        let end = high
            .max(reference)
            .saturating_add(offsets[COMPARE - 1])
            .min(frames.len() - 1);
        let scale = error_scale(&frames[low.min(reference)..=end], previous, &offsets);
        let cutoff = |score: f32| {
            if score <= 0.25 {
                score * scale / (1.0 - 2.0 * score)
            } else {
                f32::INFINITY
            }
        };
        let mut limit = cutoff(best.0.min(ceiling));
        for index in (low..=high).step_by(step) {
            let score = cost(index, limit);
            if score < best.0 {
                best = (score, index);
                limit = cutoff(score.min(ceiling));
            }
        }
        if step > 1 {
            for index in best.1.saturating_sub(step).max(low)..=best.1.saturating_add(step).min(high) {
                let score = cost(index, limit);
                if score < best.0 {
                    best = (score, index);
                }
            }
        }
        origin + best.1 as f64 + self.previous.fract()
    }
}

// Let A be the reference energy and D the squared error. Candidate energy is at most
// 2(A + D), even for a shorter overlap. Matching a score s therefore requires
// D <= s * (3A + ENERGY_FLOOR) / (1 - 2s). Partial errors only grow. For s <= 1/4 the
// denominator stays >= 1/2 and 3.05 leaves over 1% headroom for rounding 96 positive terms.
fn error_scale(window: &[Stereo], previous: &[Stereo], offsets: &[usize; COMPARE]) -> f32 {
    // Keep the scan bounded in the callback. Fall back to complete scores if the f32 energy
    // or error could overflow, including unusual samples supplied by external callers.
    const MAX_FRAMES: usize = 4096;
    const MAX_SAMPLE: f32 = 1e16;
    if window.len() > MAX_FRAMES
        || !window
            .iter()
            .all(|s| s[0].abs() <= MAX_SAMPLE && s[1].abs() <= MAX_SAMPLE)
    {
        return f32::INFINITY;
    }
    let energy = offsets
        .iter()
        .filter_map(|&offset| previous.get(offset))
        .fold(0.0, |sum, a| sum + a[0] * a[0] + a[1] * a[1]);
    3.05 * (energy + ENERGY_FLOOR)
}

// Include the neighbour read by interpolation at the last position.
fn integral_grain(frames: &[Stereo], at: f64, count: usize) -> Option<&[Stereo]> {
    if at.fract() != 0.0 {
        return None;
    }
    frames.get(at as usize..)?.get(..=count)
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
                assert_eq!(sampler.align(clip, 0.0, matched as f64 + 2.25), matched as f64 + 0.375);
            }
        }
        sampler.previous = samples.len() as f64;
        assert_eq!(sampler.align(&samples, 0.0, 123.25), 123.25);
    }

    #[test]
    fn alignment_keeps_the_first_equal_match_even_when_the_reference_is_on_the_grid() {
        let mut sampler = Stretch::new(
            hz(48000),
            hz(48000),
            Speed {
                rate: 0.5,
                pitch: Pitch::Keep,
            },
        )
        .expect("valid speed");
        let frames: Vec<_> = (0..2000)
            .map(|i| if i % 6 < 3 { [1.0, -1.0] } else { [-1.0, 1.0] })
            .collect();
        // The earlier exact match at 597 beats the identical score at 603.
        sampler.previous = 603.375;
        assert_eq!(sampler.align(&frames, 0.0, 600.125), 597.375);
        assert_eq!(sampler.align(&[SILENCE; 2000], 0.0, 600.125), 600.375);
    }

    // Score every candidate in order with the full available stereo overlap.
    fn exhaustive(sampler: &Stretch, frames: &[Stereo], center: usize) -> f64 {
        let reference = sampler.previous.floor() as usize;
        let radius = (sampler.input * SEARCH_SECONDS).round() as usize;
        let low = center.saturating_sub(radius);
        let high = (center + radius).min(frames.len() - 1);
        let step = (sampler.input / SEARCH_RATE).ceil() as usize;
        let width = sampler.stride * sampler.hop as f64;
        let score = |start: usize| {
            let mut energy = 0.0;
            let mut error = 0.0;
            for i in 0..COMPARE {
                let offset = (width * i as f64 / COMPARE as f64) as usize;
                let Some(a) = frames.get(reference + offset) else { break };
                let Some(b) = frames.get(start + offset) else { break };
                for channel in 0..2 {
                    let delta = a[channel] - b[channel];
                    error += delta * delta;
                    energy += a[channel] * a[channel] + b[channel] * b[channel];
                }
            }
            let distance = start.abs_diff(center) as f32 / radius as f32;
            error / (energy + 1e-8) + 0.002 * distance * distance
        };
        let mut best = (score(center), center);
        for index in (low..=high).step_by(step) {
            let value = score(index);
            if value < best.0 {
                best = (value, index);
            }
        }
        if step > 1 {
            for index in best.1.saturating_sub(step).max(low)..=(best.1 + step).min(high) {
                let value = score(index);
                if value < best.0 {
                    best = (value, index);
                }
            }
        }
        best.1 as f64 + sampler.previous.fract()
    }

    #[test]
    fn alignment_matches_full_search_for_clipped_quiet_loud_and_shifted_samples() {
        for (input, pitch) in [
            (8000, Pitch::Keep),
            (44100, Pitch::Shift(-7.0)),
            (48000, Pitch::Keep),
            (192000, Pitch::Shift(12.0)),
        ] {
            let mut sampler = Stretch::new(hz(input), hz(48000), Speed { rate: 0.75, pitch }).expect("valid speed");
            for scale in [1e-21, 1e-5, 1.0, 1e18, f32::MAX] {
                let frames: Vec<Stereo> = (0..9000)
                    .map(|i| {
                        let phase = i as f32 * 0.043;
                        [phase.sin() * scale, (phase * 1.25).cos() * scale]
                    })
                    .collect();
                for (center, reference) in [
                    (0, 19),
                    (37, 5),
                    (1700, 1699),
                    (1724, 1910),
                    (1537, 4200),
                    (7295, 1279),
                    (7111, 8998),
                    (8941, 8999),
                    (8999, 6100),
                ] {
                    sampler.previous = reference as f64 + 0.625;
                    assert_eq!(
                        sampler.align(&frames, 0.0, center as f64 + 0.75),
                        exhaustive(&sampler, &frames, center),
                        "{input} Hz, scale {scale}, target {center}, reference {reference}"
                    );
                }
            }
        }
    }

    #[test]
    fn rendering_starts_from_zero_after_a_moving_window_and_silences_missing_frames() {
        let speed = Speed {
            rate: 0.5,
            pitch: Pitch::Keep,
        };
        let mut sampler = Stretch::new(hz(48000), hz(48000), speed).expect("valid speed");
        let shifted = [[0.5, -0.5]; 32];
        assert_eq!(sampler.window(&shifted, 48000, 1.0), shifted[0]);
        let mut output = [[1.0; 2]; 4];
        sampler.render(&[[0.25, -0.25]], output.len(), |i, frame| output[i] = frame);
        assert_eq!(output, [[0.25, -0.25], [0.25, -0.25], SILENCE, SILENCE]);
        sampler.render(&[], output.len(), |i, frame| output[i] = frame);
        assert_eq!(output, [SILENCE; 4]);
    }

    #[test]
    fn rendering_a_clip_matches_individual_samples_and_continues_from_the_last_frame() {
        let frames: Vec<Stereo> = (0..4271)
            .map(|i| match i % 17 {
                0 => [-0.0, -0.0],
                1 => [1.0, -1.0],
                _ => [(i as f32 * 0.097).sin(), (i as f32 * 0.059).cos()],
            })
            .collect();
        for (input, output, rate, pitch) in [
            (48000, 48000, 0.5, Pitch::Keep),
            (48000, 48000, 1.5, Pitch::Keep),
            (44100, 44100, 0.9, Pitch::Keep),
            (44100, 48000, 0.75, Pitch::Keep),
            (24000, 48000, 1.25, Pitch::Shift(12.0)),
            // At 60 Hz the search radius rounds to zero, leaving fractional grain starts at unit stride.
            (60, 120, 1.25, Pitch::Shift(12.0)),
            (48000, 48000, 0.5, Pitch::FollowSpeed),
            (8000, 8000, 4.0, Pitch::Keep),
            (7, 7, 0.25, Pitch::Keep),
        ] {
            let mut batch = Stretch::new(hz(input), hz(output), Speed { rate, pitch }).expect("valid speed");
            let mut single = batch.clone();
            let step = f64::from(input) / f64::from(output) * rate;
            let time = |i: usize| i as f64 * step / f64::from(input);
            let hop = batch.hop;
            let end = (frames.len() as f64 / batch.step).ceil() as usize;
            for length in [0, 1, hop - 1, hop, hop + 1, hop * 2 + 13, end + 5] {
                single.reset();
                let mut next = 0;
                batch.render(&frames, length, |i, sample| {
                    assert_eq!(i, next);
                    assert_eq!(
                        sample.map(f32::to_bits),
                        single.frame(&frames, time(i)).map(f32::to_bits)
                    );
                    next += 1;
                });
                assert_eq!(next, length);
                for i in length..length + 11 {
                    let sample = batch.frame(&frames, time(i));
                    assert_eq!(
                        sample.map(f32::to_bits),
                        single.frame(&frames, time(i)).map(f32::to_bits)
                    );
                }
            }
        }
    }

    #[test]
    fn a_known_tone_keeps_its_pitch_and_stereo_phase_at_every_speed() {
        let samples = wave(44100);
        // A typed rate can fall between the listed ones (D814).
        for rate in [0.25, 0.5, 0.75, 0.83, 1.0, 1.25, 1.37, 2.0, 4.0] {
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
    fn a_fractional_loop_restart_keeps_the_same_grains_when_the_window_moves() {
        let speed = Speed {
            rate: 1.5,
            pitch: Pitch::Keep,
        };
        let mut fixed = Stretch::new(hz(8000), hz(8000), speed).expect("valid speed");
        let mut moving = fixed.clone();
        let signal: Vec<Stereo> = (0..34_000).map(|i| [(i % 8192) as f32 / 32768.0; 2]).collect();
        // A 2.5-second loop wraps between output samples. The first point of this lap
        // falls just below frame 14001, so adding a hop can round across a frame boundary.
        let mut peak = 0.0_f32;
        for i in 13_334..26_667 {
            let raw = 1.75 + f64::from(i) / 8000.0 * speed.rate;
            let at = 1.75 + (raw - 4.25);
            let first = (((at * 8000.0) as usize / 4096) * 4096 - 1600).max(14_000);
            let expected = fixed.window(&signal[14_000..], 14_000, at);
            let actual = moving.window(&signal[first..], first, at);
            peak = peak.max((actual[0] - expected[0]).abs());
        }
        assert_eq!(peak, 0.0);
    }

    #[test]
    fn resampled_grains_use_the_same_source_frames_with_irregular_window_offsets() {
        for (input, output, rate, pitch) in [
            (44_100, 48_000, 1.5, Pitch::Keep),
            (48_000, 44_100, 0.75, Pitch::Shift(-7.0)),
            (11_025, 16_000, 1.25, Pitch::Shift(12.0)),
        ] {
            let mut fixed = Stretch::new(hz(input), hz(output), Speed { rate, pitch }).expect("valid speed");
            let mut moving = fixed.clone();
            let signal = wave(input);
            let mut first = 0;
            for frame in 0..output {
                let time = 0.75013 + f64::from(frame) * rate / f64::from(output);
                let sample = (time * f64::from(input)) as usize;
                if frame % 271 == 0 {
                    first = sample - input as usize / 5;
                }
                let end = sample + input as usize / 5;
                let expected = fixed.frame(&signal, time);
                let actual = moving.window(&signal[first..end], first, time);
                assert_eq!(
                    actual.map(f32::to_bits),
                    expected.map(f32::to_bits),
                    "{input} at {frame}"
                );
            }
        }
    }

    #[test]
    fn overlapping_decoder_windows_match_continuous_playback() {
        for rate in [0.25, 0.75, 0.83, 1.25, 1.37, 4.0] {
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
