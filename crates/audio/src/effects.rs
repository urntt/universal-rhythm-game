//! Filters, echo and reverb for audio objects (D222), as VISION's multiple tracks and audio events ask: every
//! audio object can be filtered and given reverb and echo.
//!
//! An [`Effect`] says what to do and [`Effect::check`] keeps its settings in range. [`Chain`] runs a list of effects
//! over interleaved samples, in order, so that every platform, and the web through WebAssembly, sounds the same
//! instead of relying on each system's own filters.
//!
//! - The filters are the second-order low-pass and high-pass filters of Robert Bristow-Johnson's Audio EQ
//!   Cookbook, run in direct form I.
//! - The echo repeats the sound after `delay` seconds, each repeat `feedback` times as loud.
//! - The reverb follows Jezar's public-domain Freeverb design: eight parallel comb filters with damping, then four
//!   all-pass filters, per channel, with the delay lengths stretched for the sample rate and the right channel's
//!   spread by 23 samples so a stereo reverb sounds wide.
//!
//! ```
//! use urg_audio::effects::{Chain, Effect};
//!
//! let mut chain = Chain::new(&[Effect::LowPass { cutoff: 200.0, resonance: 0.707 }], 48_000, 1).unwrap();
//! // A fast change from sample to sample is high-pitched, so the filter nearly removes it.
//! let mut buzz: Vec<f32> = (0..4800).map(|i| if i % 2 == 0 { 0.5 } else { -0.5 }).collect();
//! chain.process(&mut buzz);
//! assert!(buzz[4000..].iter().all(|sample| sample.abs() < 0.01));
//! ```

use serde::{Deserialize, Serialize};

/// The lowest cutoff of a filter, in hertz.
pub const MIN_CUTOFF: f64 = 10.0;

/// The highest cutoff of a filter, in hertz. A cutoff at or above half the sample rate is lowered to just below it.
pub const MAX_CUTOFF: f64 = 22_000.0;

/// The lowest resonance (Q) of a filter.
pub const MIN_RESONANCE: f64 = 0.1;

/// The highest resonance (Q) of a filter.
pub const MAX_RESONANCE: f64 = 20.0;

/// The longest echo delay, in seconds.
pub const MAX_DELAY: f64 = 4.0;

/// The shortest echo delay, in seconds.
pub const MIN_DELAY: f64 = 0.001;

/// The most an echo's feedback may be, so the echo always fades away.
pub const MAX_FEEDBACK: f64 = 0.95;

/// The highest sample rate a [`Chain`] takes, in frames a second: the highest that audio devices offer. Echo lines
/// grow with the rate, so a limit keeps a chain from asking for more memory than any real stream needs.
pub const MAX_SAMPLE_RATE: u32 = 768_000;

/// The most channels a [`Chain`] takes, as many as a Web Audio `AudioBuffer` can have.
pub const MAX_CHANNELS: u16 = 32;

/// One effect, with its settings.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Effect {
    /// Lets through what is lower than `cutoff` hertz.
    LowPass {
        /// The cutoff, from [`MIN_CUTOFF`] to [`MAX_CUTOFF`] hertz.
        cutoff: f64,
        /// How much the cutoff is stressed, from [`MIN_RESONANCE`] to [`MAX_RESONANCE`]; 0.707 is flat.
        resonance: f64,
    },
    /// Lets through what is higher than `cutoff` hertz.
    HighPass {
        /// The cutoff, from [`MIN_CUTOFF`] to [`MAX_CUTOFF`] hertz.
        cutoff: f64,
        /// How much the cutoff is stressed, from [`MIN_RESONANCE`] to [`MAX_RESONANCE`]; 0.707 is flat.
        resonance: f64,
    },
    /// Repeats the sound after a delay.
    Echo {
        /// Seconds between repeats, from [`MIN_DELAY`] to [`MAX_DELAY`].
        delay: f64,
        /// How loud each repeat is compared with the one before, from 0 to [`MAX_FEEDBACK`].
        feedback: f64,
        /// How much of the result is the echo, from 0 (none) to 1 (only the echo).
        mix: f64,
    },
    /// Makes the sound ring as in a room.
    Reverb {
        /// How large the room sounds, from 0 to 1.
        size: f64,
        /// How quickly the treble dies away, from 0 to 1.
        damping: f64,
        /// How much of the result is the reverb, from 0 (none) to 1 (only the reverb).
        mix: f64,
    },
}

/// A setting out of range.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("the {effect} {field} is out of range")]
pub struct Invalid {
    /// The effect, such as "echo".
    pub effect: &'static str,
    /// The setting, such as "feedback".
    pub field: &'static str,
}

impl Effect {
    /// The effect's name for messages.
    pub fn name(&self) -> &'static str {
        match self {
            Self::LowPass { .. } => "low-pass",
            Self::HighPass { .. } => "high-pass",
            Self::Echo { .. } => "echo",
            Self::Reverb { .. } => "reverb",
        }
    }

    /// The first setting that is out of range, if any.
    ///
    /// # Errors
    ///
    /// Returns which setting is not a number or outside its range.
    pub fn check(&self) -> Result<(), Invalid> {
        let fields: &[(&'static str, f64, f64, f64)] = match *self {
            Self::LowPass { cutoff, resonance } | Self::HighPass { cutoff, resonance } => &[
                ("cutoff", cutoff, MIN_CUTOFF, MAX_CUTOFF),
                ("resonance", resonance, MIN_RESONANCE, MAX_RESONANCE),
            ],
            Self::Echo { delay, feedback, mix } => &[
                ("delay", delay, MIN_DELAY, MAX_DELAY),
                ("feedback", feedback, 0.0, MAX_FEEDBACK),
                ("mix", mix, 0.0, 1.0),
            ],
            Self::Reverb { size, damping, mix } => &[
                ("size", size, 0.0, 1.0),
                ("damping", damping, 0.0, 1.0),
                ("mix", mix, 0.0, 1.0),
            ],
        };
        match fields
            .iter()
            .find(|(_, value, low, high)| !(*low..=*high).contains(value))
        {
            Some((field, ..)) => Err(Invalid {
                effect: self.name(),
                field,
            }),
            None => Ok(()),
        }
    }
}

/// Second-order filter coefficients, normalised so that `a0` is 1.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Biquad {
    b: [f32; 3],
    a: [f32; 2],
}

impl Biquad {
    fn new(is_low: bool, cutoff: f64, resonance: f64, sample_rate: u32) -> Self {
        let rate = f64::from(sample_rate);
        let cutoff = cutoff.min(rate * 0.49);
        let omega = std::f64::consts::TAU * cutoff / rate;
        let (sin, cos) = omega.sin_cos();
        let alpha = sin / (2.0 * resonance);
        let a0 = 1.0 + alpha;
        let b = if is_low {
            [(1.0 - cos) / 2.0, 1.0 - cos, (1.0 - cos) / 2.0]
        } else {
            [(1.0 + cos) / 2.0, -(1.0 + cos), (1.0 + cos) / 2.0]
        };
        #[expect(clippy::cast_possible_truncation, reason = "samples are single precision")]
        Self {
            b: b.map(|value| (value / a0) as f32),
            a: [(-2.0 * cos / a0) as f32, ((1.0 - alpha) / a0) as f32],
        }
    }
}

/// A delay line that reads back what was written `length` samples ago.
#[derive(Debug, Clone)]
struct Delay {
    buffer: Vec<f32>,
    at: usize,
}

impl Delay {
    fn new(length: usize) -> Self {
        Self {
            buffer: vec![0.0; length.max(1)],
            at: 0,
        }
    }

    fn read(&self) -> f32 {
        self.buffer[self.at]
    }

    fn write(&mut self, value: f32) {
        self.buffer[self.at] = value;
        self.at = (self.at + 1) % self.buffer.len();
    }
}

/// Freeverb's comb filter delays and all-pass delays at 44.1 kHz, and the right channel's extra delay.
const COMBS: [usize; 8] = [1116, 1188, 1277, 1356, 1422, 1491, 1557, 1617];
const ALL_PASSES: [usize; 4] = [556, 441, 341, 225];
const STEREO_SPREAD: usize = 23;
/// Freeverb scales the input to the combs down, so eight of them added together stay in range.
const REVERB_INPUT: f32 = 0.015;

#[derive(Debug, Clone)]
struct Comb {
    delay: Delay,
    store: f32,
}

#[derive(Debug, Clone)]
enum State {
    Filter {
        coefficients: Biquad,
        /// Per channel: the last two inputs and the last two outputs.
        history: Vec<[f32; 4]>,
    },
    Echo {
        lines: Vec<Delay>,
        feedback: f32,
        mix: f32,
    },
    Reverb {
        combs: Vec<Vec<Comb>>,
        all_passes: Vec<Vec<Delay>>,
        feedback: f32,
        damping: f32,
        mix: f32,
    },
}

/// A list of effects ready to run over a stream, keeping what each needs to remember between calls.
#[derive(Debug, Clone)]
pub struct Chain {
    channels: usize,
    states: Vec<State>,
}

impl Chain {
    /// Prepares `effects`, in order, for sound at `sample_rate` frames a second with `channels` channels. A rate or
    /// channel count of 0 is taken as 1.
    ///
    /// # Errors
    ///
    /// Returns the first effect setting that is out of range, or a `stream` setting when `sample_rate` is above
    /// [`MAX_SAMPLE_RATE`] or `channels` above [`MAX_CHANNELS`].
    pub fn new(effects: &[Effect], sample_rate: u32, channels: u16) -> Result<Self, Invalid> {
        if sample_rate > MAX_SAMPLE_RATE {
            return Err(Invalid {
                effect: "stream",
                field: "sample rate",
            });
        }
        if channels > MAX_CHANNELS {
            return Err(Invalid {
                effect: "stream",
                field: "channel count",
            });
        }
        let sample_rate = sample_rate.max(1);
        let channels = usize::from(channels.max(1));
        let stretch = |samples: usize| {
            #[expect(
                clippy::cast_possible_truncation,
                clippy::cast_sign_loss,
                reason = "a small positive length"
            )]
            let length = (samples as f64 * f64::from(sample_rate) / 44_100.0).round() as usize;
            length.max(1)
        };
        #[expect(
            clippy::cast_possible_truncation,
            reason = "settings are checked and samples single precision"
        )]
        let states = effects
            .iter()
            .map(|effect| {
                effect.check()?;
                Ok(match *effect {
                    Effect::LowPass { cutoff, resonance } | Effect::HighPass { cutoff, resonance } => State::Filter {
                        coefficients: Biquad::new(
                            matches!(effect, Effect::LowPass { .. }),
                            cutoff,
                            resonance,
                            sample_rate,
                        ),
                        history: vec![[0.0; 4]; channels],
                    },
                    Effect::Echo { delay, feedback, mix } => {
                        #[expect(clippy::cast_sign_loss, reason = "the delay is checked to be positive")]
                        let length = ((delay * f64::from(sample_rate)).round() as usize).max(1);
                        State::Echo {
                            lines: (0..channels).map(|_| Delay::new(length)).collect(),
                            feedback: feedback as f32,
                            mix: mix as f32,
                        }
                    }
                    Effect::Reverb { size, damping, mix } => {
                        let spread = |channel: usize| if channel % 2 == 1 { STEREO_SPREAD } else { 0 };
                        State::Reverb {
                            combs: (0..channels)
                                .map(|channel| {
                                    COMBS
                                        .iter()
                                        .map(|length| Comb {
                                            delay: Delay::new(stretch(length + spread(channel))),
                                            store: 0.0,
                                        })
                                        .collect()
                                })
                                .collect(),
                            all_passes: (0..channels)
                                .map(|channel| {
                                    ALL_PASSES
                                        .iter()
                                        .map(|length| Delay::new(stretch(length + spread(channel))))
                                        .collect()
                                })
                                .collect(),
                            // Freeverb's room size and damping scales.
                            feedback: (0.7 + 0.28 * size) as f32,
                            damping: (0.4 * damping) as f32,
                            mix: mix as f32,
                        }
                    }
                })
            })
            .collect::<Result<_, Invalid>>()?;
        Ok(Self { channels, states })
    }

    /// Runs the effects over `samples`, interleaved by channel, in place. A trailing partial frame is left as it is.
    /// Samples that aren't numbers are treated as silence, so one bad sample can't silence the rest of the stream.
    pub fn process(&mut self, samples: &mut [f32]) {
        let channels = self.channels;
        let frames = samples.len() / channels;
        for sample in &mut samples[..frames * channels] {
            if !sample.is_finite() {
                *sample = 0.0;
            }
        }
        for state in &mut self.states {
            for (index, sample) in samples[..frames * channels].iter_mut().enumerate() {
                let channel = index % channels;
                *sample = step(state, channel, *sample);
            }
        }
    }
}

fn step(state: &mut State, channel: usize, input: f32) -> f32 {
    match state {
        State::Filter { coefficients, history } => {
            let [x1, x2, y1, y2] = history[channel];
            let Biquad { b, a } = *coefficients;
            let output = b[0] * input + b[1] * x1 + b[2] * x2 - a[0] * y1 - a[1] * y2;
            // Very quiet leftovers turn to 0 rather than slow denormal numbers.
            let output = if output.abs() < 1e-20 { 0.0 } else { output };
            history[channel] = [input, x1, output, y1];
            output
        }
        State::Echo { lines, feedback, mix } => {
            let line = &mut lines[channel];
            let echoed = line.read();
            line.write(input + echoed * *feedback);
            input * (1.0 - *mix) + echoed * *mix
        }
        State::Reverb {
            combs,
            all_passes,
            feedback,
            damping,
            mix,
        } => {
            let scaled = input * REVERB_INPUT;
            let mut wet = 0.0;
            for comb in &mut combs[channel] {
                let output = comb.delay.read();
                comb.store = output * (1.0 - *damping) + comb.store * *damping;
                if comb.store.abs() < 1e-20 {
                    comb.store = 0.0;
                }
                comb.delay.write(scaled + comb.store * *feedback);
                wet += output;
            }
            for pass in &mut all_passes[channel] {
                let buffered = pass.read();
                let output = buffered - wet;
                pass.write(wet + buffered * 0.5);
                wet = output;
            }
            // Freeverb's wet gain, so a full mix is about as loud as the dry sound.
            input * (1.0 - *mix) + wet * 3.0 * *mix
        }
    }
}

#[cfg(test)]
mod tests;
