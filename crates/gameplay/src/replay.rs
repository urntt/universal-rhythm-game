//! Input replays: the timestamped key inputs of a run, kept so the run can be replayed or judged again.
//!
//! A [`Recorder`] wraps a judge and keeps every input the judge accepted, in order. [`play`] gives a list of inputs
//! to a judge, so a saved run gives the same judgments when it is played again, at any frame rate or update mode,
//! and a run can be judged again by another judge, such as a ring chart under the classic rules instead of the
//! modern ones, or a judgment-line chart with other windows. That is VISION's re-judging: the result is a simulation
//! of the run under other rules and stands beside the real result.
//!
//! An input names a key by a number whose meaning is the judge's: a zone (from 0) for [`crate::falling::KeyJudge`],
//! and a key (1 to 8) for [`crate::ring::KeyJudge`]. Inputs serialize as JSON objects with a `kind` of `press`,
//! `release` or `resume`.
//!
//! ```
//! use urg_gameplay::replay::{Input, Recorder, play};
//! use urg_gameplay::ring::{JudgeMode, KeyJudge, Schemes};
//! use urg_urc::ChartFormat;
//!
//! let text = "&first=1\n&inote_5=(120){4}1,2,E\n";
//! let chart = &urg_format_simai::Simai.import(text.as_bytes()).unwrap().document.charts[0];
//! let mut run = Recorder::new(KeyJudge::new(chart, 1.0, Schemes::AUTO).unwrap());
//! run.press(1, 1.0).unwrap();
//! run.release(1, 1.05).unwrap();
//! run.press(2, 1.52).unwrap();
//! assert_eq!(run.inputs()[0], Input::Press { key: 1, at: 1.0 });
//! let (mut judge, inputs) = run.into_parts();
//! judge.finish();
//! // The same inputs, judged again under the classic rules.
//! let mut classic = KeyJudge::with_mode(chart, 1.0, Schemes::AUTO, JudgeMode::Classic).unwrap();
//! play(&mut classic, &inputs).unwrap();
//! classic.finish();
//! assert_eq!(classic.judgments().len(), judge.judgments().len());
//! ```

use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::JudgeError;

/// One input of a run.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Input {
    /// Key `key` goes down at song time `at`.
    Press {
        /// The key, as the judge numbers its keys.
        key: usize,
        /// The song time in seconds.
        at: f64,
    },
    /// Key `key` goes up at song time `at`.
    Release {
        /// The key, as the judge numbers its keys.
        key: usize,
        /// The song time in seconds.
        at: f64,
    },
    /// Play picks up after a pause at song time `at` with the keys in `held` down. A key listed twice counts as two
    /// keys down where the judge counts keys, as a zone of a judgment-line judge does.
    Resume {
        /// The song time in seconds.
        at: f64,
        /// The keys held down.
        held: Vec<usize>,
    },
}

impl Input {
    /// The song time of the input.
    #[must_use]
    pub fn at(&self) -> f64 {
        match self {
            Self::Press { at, .. } | Self::Release { at, .. } | Self::Resume { at, .. } => *at,
        }
    }
}

/// A judge that takes the inputs of a replay.
pub trait KeyInput {
    /// Key `key` goes down at song time `at`.
    ///
    /// # Errors
    ///
    /// Returns the judge's error for a key it does not have or a time it cannot take; the judge is left as it was.
    fn press_key(&mut self, key: usize, at: f64) -> Result<(), JudgeError>;

    /// Key `key` goes up at song time `at`.
    ///
    /// # Errors
    ///
    /// The same as [`KeyInput::press_key`].
    fn release_key(&mut self, key: usize, at: f64) -> Result<(), JudgeError>;

    /// Play picks up after a pause at song time `at` with the keys in `held` down.
    ///
    /// # Errors
    ///
    /// The same as [`KeyInput::press_key`].
    fn resume(&mut self, at: f64, held: &[usize]) -> Result<(), JudgeError>;

    /// Gives `input` to the judge.
    ///
    /// # Errors
    ///
    /// The same as [`KeyInput::press_key`].
    fn take(&mut self, input: &Input) -> Result<(), JudgeError> {
        match input {
            Input::Press { key, at } => self.press_key(*key, *at),
            Input::Release { key, at } => self.release_key(*key, *at),
            Input::Resume { at, held } => self.resume(*at, held),
        }
    }
}

/// An input of a replay that the judge refused.
#[derive(Debug, Clone, PartialEq, Error)]
#[error("input {index} of the replay cannot be played: {source}")]
pub struct ReplayError {
    /// The position of the input in the replay, from 0.
    pub index: usize,
    /// Why the judge refused it.
    pub source: JudgeError,
}

/// Gives `inputs` to `judge` in order. It does not finish the judge, so a replay can be played in parts or followed
/// by more inputs.
///
/// # Errors
///
/// Returns [`ReplayError`] for the first input the judge refuses; the inputs before it have been played.
pub fn play<J: KeyInput + ?Sized>(judge: &mut J, inputs: &[Input]) -> Result<(), ReplayError> {
    for (index, input) in inputs.iter().enumerate() {
        judge.take(input).map_err(|source| ReplayError { index, source })?;
    }
    Ok(())
}

/// A judge that keeps every input it accepted, for saving the run as a replay.
#[derive(Debug, Clone)]
pub struct Recorder<J> {
    judge: J,
    inputs: Vec<Input>,
}

impl<J: KeyInput> Recorder<J> {
    /// Starts recording the inputs given to `judge`.
    #[must_use]
    pub fn new(judge: J) -> Self {
        Self {
            judge,
            inputs: Vec::new(),
        }
    }

    /// The judge, for reading judgments and scores. Inputs go through the recorder so that it keeps them.
    #[must_use]
    pub fn judge(&self) -> &J {
        &self.judge
    }

    /// The inputs the judge accepted, in order.
    #[must_use]
    pub fn inputs(&self) -> &[Input] {
        &self.inputs
    }

    /// The judge and the inputs it accepted.
    #[must_use]
    pub fn into_parts(self) -> (J, Vec<Input>) {
        (self.judge, self.inputs)
    }

    /// Key `key` goes down at song time `at`.
    ///
    /// # Errors
    ///
    /// The judge's errors; a refused input is not kept.
    pub fn press(&mut self, key: usize, at: f64) -> Result<(), JudgeError> {
        self.record(Input::Press { key, at })
    }

    /// Key `key` goes up at song time `at`.
    ///
    /// # Errors
    ///
    /// The judge's errors; a refused input is not kept.
    pub fn release(&mut self, key: usize, at: f64) -> Result<(), JudgeError> {
        self.record(Input::Release { key, at })
    }

    /// Play picks up after a pause at song time `at` with the keys in `held` down.
    ///
    /// # Errors
    ///
    /// The judge's errors; a refused input is not kept.
    pub fn resume(&mut self, at: f64, held: Vec<usize>) -> Result<(), JudgeError> {
        self.record(Input::Resume { at, held })
    }

    /// Gives `input` to the judge and keeps it if the judge accepts it.
    ///
    /// # Errors
    ///
    /// The judge's errors; a refused input is not kept.
    pub fn record(&mut self, input: Input) -> Result<(), JudgeError> {
        self.judge.take(&input)?;
        self.inputs.push(input);
        Ok(())
    }

    /// Calls `run` on the judge, for what is not an input, such as settling time or finishing.
    pub fn with_judge<T>(&mut self, run: impl FnOnce(&mut J) -> T) -> T {
        run(&mut self.judge)
    }
}

impl<J: KeyInput> KeyInput for Recorder<J> {
    fn press_key(&mut self, key: usize, at: f64) -> Result<(), JudgeError> {
        self.press(key, at)
    }

    fn release_key(&mut self, key: usize, at: f64) -> Result<(), JudgeError> {
        self.release(key, at)
    }

    fn resume(&mut self, at: f64, held: &[usize]) -> Result<(), JudgeError> {
        Recorder::resume(self, at, held.to_vec())
    }
}

/// Keys are zones, numbered from 0; a zone listed twice in a resume counts as two keys down there.
impl KeyInput for crate::falling::KeyJudge {
    fn press_key(&mut self, key: usize, at: f64) -> Result<(), JudgeError> {
        self.press_zone(key, at)
    }

    fn release_key(&mut self, key: usize, at: f64) -> Result<(), JudgeError> {
        self.release_zone(key, at)
    }

    fn resume(&mut self, at: f64, held: &[usize]) -> Result<(), JudgeError> {
        let zones = self.zone_count();
        let mut counts = vec![0_u32; zones];
        for &zone in held {
            let count = counts.get_mut(zone).ok_or(JudgeError::InvalidZone { zone, zones })?;
            *count = count.saturating_add(1);
        }
        self.hold_zone_keys(at, &counts)
    }
}

/// Keys are numbered 1 to 8; a number above 255 is refused as key 255.
impl KeyInput for crate::ring::KeyJudge {
    fn press_key(&mut self, key: usize, at: f64) -> Result<(), JudgeError> {
        self.press(ring_key(key), at)
    }

    fn release_key(&mut self, key: usize, at: f64) -> Result<(), JudgeError> {
        self.release(ring_key(key), at)
    }

    fn resume(&mut self, at: f64, held: &[usize]) -> Result<(), JudgeError> {
        let keys: Vec<u8> = held.iter().map(|&key| ring_key(key)).collect();
        self.hold_keys(at, &keys)
    }
}

fn ring_key(key: usize) -> u8 {
    u8::try_from(key).unwrap_or(u8::MAX)
}

#[cfg(test)]
mod tests;
