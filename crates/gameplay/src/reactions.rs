//! What animations that react to play read (D223): the combo and how long ago the last hit and the last miss were,
//! and how loud the music is, as [`Inputs`] for the chart's easing expressions.
//!
//! [`Reactions`] keeps every hit and miss of a run with its beat, so the inputs at any beat come out the same
//! however play got there: after a seek, a pause that rewinds or a replay, nothing is counted twice.
//!
//! ```
//! use urg_gameplay::reactions::{Outcome, Reactions};
//!
//! let mut reactions = Reactions::new();
//! reactions.record(4.0, Outcome::Hit);
//! reactions.record(5.0, Outcome::Hit);
//! reactions.record(6.0, Outcome::Miss);
//! let inputs = reactions.inputs_at(5.5);
//! assert_eq!((inputs.combo, inputs.hit), (2.0, 0.5));
//! // Going back before the miss finds the combo it broke.
//! assert_eq!(reactions.inputs_at(6.5).combo, 0.0);
//! assert_eq!(reactions.inputs_at(5.0).combo, 2.0);
//! ```

use urg_audio::analysis::{Frame, level};
use urg_urc::expression::Inputs;

/// The loudness taken as silence when the music's level is read for an animation: 60 dB below full scale, about
/// where a quiet passage fades into the noise of a room.
pub const SOUND_FLOOR_DB: f32 = -60.0;

/// What a judgment did to the combo.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    /// A judgment that keeps the combo going.
    Hit,
    /// A judgment that breaks it.
    Miss,
}

/// One judgment, with the combo right after it.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Record {
    beat: f64,
    outcome: Outcome,
    combo: u32,
}

/// The hits and misses of a run, by beat.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Reactions {
    records: Vec<Record>,
}

impl Reactions {
    /// No judgments yet.
    pub fn new() -> Self {
        Self::default()
    }

    /// Records a judgment at `beat`. Judgments may come in any order; one at a beat that is not a finite number is
    /// left out. Several at the same beat count in the order they were recorded.
    pub fn record(&mut self, beat: f64, outcome: Outcome) {
        if !beat.is_finite() {
            return;
        }
        let index = self.records.partition_point(|record| record.beat <= beat);
        self.records.insert(
            index,
            Record {
                beat,
                outcome,
                combo: 0,
            },
        );
        let mut combo = index.checked_sub(1).map_or(0, |previous| self.records[previous].combo);
        for record in &mut self.records[index..] {
            combo = match record.outcome {
                Outcome::Hit => combo.saturating_add(1),
                Outcome::Miss => 0,
            };
            record.combo = combo;
        }
    }

    /// Forgets the judgments after `beat`, for a run that starts again from there.
    pub fn forget_after(&mut self, beat: f64) {
        let keep = self.records.partition_point(|record| record.beat <= beat);
        self.records.truncate(keep);
    }

    /// How many judgments are recorded.
    pub fn len(&self) -> usize {
        self.records.len()
    }

    /// Whether no judgment is recorded.
    pub fn is_empty(&self) -> bool {
        self.records.is_empty()
    }

    /// The inputs at `beat`: the song's beat, the combo, and the beats since the last hit and the last miss at or
    /// before it ([`Inputs::NEVER`] when there was none). The music's fields stay silent; [`hear`] fills them.
    pub fn inputs_at(&self, beat: f64) -> Inputs {
        let seen = &self.records[..self.records.partition_point(|record| record.beat <= beat)];
        let since = |outcome: Outcome| {
            seen.iter()
                .rev()
                .find(|record| record.outcome == outcome)
                .map_or(Inputs::NEVER, |record| beat - record.beat)
        };
        Inputs {
            beat,
            combo: seen.last().map_or(0.0, |record| f64::from(record.combo)),
            hit: since(Outcome::Hit),
            miss: since(Outcome::Miss),
            ..Inputs::default()
        }
    }
}

/// `inputs` with the music's fields read from `frame` of `urg_audio::analysis`: each level from 0 at
/// [`SOUND_FLOOR_DB`] to 1 at full scale, and the onset as it is.
pub fn hear(inputs: Inputs, frame: &Frame) -> Inputs {
    let share = |decibels: f32| f64::from(level(decibels, SOUND_FLOOR_DB));
    Inputs {
        level: share(frame.loudness),
        low: share(frame.low),
        mid: share(frame.mid),
        high: share(frame.high),
        onset: f64::from(frame.onset.clamp(0.0, 1.0)),
        ..inputs
    }
}

#[cfg(test)]
mod tests;
