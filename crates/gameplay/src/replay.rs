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
//! Touches on a judgment-line chart are inputs of their own kind, [`Touch`], for [`crate::falling::TouchJudge`]:
//! [`play_touches`] gives them to a judge and [`humanize_touches`] moves auto play's touches as [`humanize`] moves
//! key inputs (D289).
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

    /// When the judge next settles something without new input, as the judge's own `next_event` says.
    fn next_event(&self) -> Option<f64>;

    /// Settles everything before song time `now`, as the judge's own `advance` does.
    fn advance_to(&mut self, now: f64);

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

    fn next_event(&self) -> Option<f64> {
        self.judge.next_event()
    }

    fn advance_to(&mut self, now: f64) {
        self.judge.advance_to(now);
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

    fn next_event(&self) -> Option<f64> {
        crate::falling::KeyJudge::next_event(self)
    }

    fn advance_to(&mut self, now: f64) {
        self.advance(now);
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

    fn next_event(&self) -> Option<f64> {
        crate::ring::KeyJudge::next_event(self)
    }

    fn advance_to(&mut self, now: f64) {
        self.advance(now);
    }
}

fn ring_key(key: usize) -> u8 {
    u8::try_from(key).unwrap_or(u8::MAX)
}

/// How far [`humanize`] moves a press at most, in multiples of its spread.
pub const HUMAN_LIMIT: f64 = 2.5;

/// Moves each press of `inputs`, and the release that lets it go, by a random offset with a normal spread of
/// `spread` song seconds, as VISION's human-like auto play: given [`crate::ring::KeyJudge::auto_inputs`] or
/// [`crate::falling::KeyJudge::auto_inputs`], it plays the chart the way a good player would, with grades that are
/// not all perfect.
///
/// Each press is paired with the next release of its key, and both move by the same offset, so a key is held as
/// long as before. Offsets are cut at [`HUMAN_LIMIT`] times the spread. A key's presses keep their order, a release
/// never comes before its press, and a release that came no later than the key's next press still does, so a key
/// that was let go between two notes still is. Resume inputs stay where they are and nothing moves across one. A
/// spread that is not a finite number above zero moves nothing.
///
/// The offsets depend only on `seed` and each press's place in the list, so the same seed gives the same inputs.
///
/// ```
/// use urg_gameplay::replay::{Input, humanize};
///
/// let inputs = [Input::Press { key: 1, at: 1.0 }, Input::Release { key: 1, at: 1.05 }];
/// let human = humanize(&inputs, 7, 0.01);
/// let (Input::Press { at: down, .. }, Input::Release { at: up, .. }) = (&human[0], &human[1]) else {
///     panic!("a press and its release");
/// };
/// assert!((down - 1.0).abs() <= 0.025 && (up - down - 0.05).abs() < 1e-9);
/// assert_eq!(humanize(&inputs, 7, 0.01), human);
/// ```
#[must_use]
pub fn humanize(inputs: &[Input], seed: u64, spread: f64) -> Vec<Input> {
    let mut moved = inputs.to_vec();
    if !(spread.is_finite() && spread > 0.0) {
        return moved;
    }
    let mut start = 0;
    let mut floor = f64::NEG_INFINITY;
    while start < moved.len() {
        let end = moved[start..]
            .iter()
            .position(|input| matches!(input, Input::Resume { .. }))
            .map_or(moved.len(), |offset| start + offset);
        let ceil = moved.get(end).map_or(f64::INFINITY, Input::at);
        humanize_stretch(&mut moved[start..end], start, seed, spread, (floor, ceil));
        floor = ceil;
        start = end + 1;
    }
    // A stable sort keeps a press before its release, and a release before the next press, at the same time.
    moved.sort_by(|a, b| a.at().total_cmp(&b.at()));
    moved
}

/// Moves the presses and releases of one stretch between resumes, the first of which is input `first` of the list.
fn humanize_stretch(inputs: &mut [Input], first: usize, seed: u64, spread: f64, (floor, ceil): (f64, f64)) {
    use std::collections::{BTreeMap, VecDeque};
    // Each key's presses in order, with the release that lets each go.
    let mut pairs: BTreeMap<usize, Vec<(usize, Option<usize>)>> = BTreeMap::new();
    let mut open: BTreeMap<usize, VecDeque<usize>> = BTreeMap::new();
    for (index, input) in inputs.iter().enumerate() {
        match *input {
            Input::Press { key, .. } => {
                let presses = pairs.entry(key).or_default();
                open.entry(key).or_default().push_back(presses.len());
                presses.push((index, None));
            }
            Input::Release { key, .. } => {
                if let Some(pair) = open.get_mut(&key).and_then(VecDeque::pop_front) {
                    pairs.get_mut(&key).expect("the key has presses")[pair].1 = Some(index);
                }
            }
            Input::Resume { .. } => {}
        }
    }
    let limit = HUMAN_LIMIT * spread;
    for presses in pairs.values() {
        let mut times: Vec<(f64, f64)> = Vec::with_capacity(presses.len());
        let mut last = floor;
        for &(press, _) in presses {
            let offset = (normal(seed, first + press) * spread).clamp(-limit, limit);
            let at = (inputs[press].at() + offset).clamp(last, ceil);
            times.push((at, offset));
            last = at;
        }
        for (place, &(press, release)) in presses.iter().enumerate() {
            let (down, offset) = times[place];
            set_at(&mut inputs[press], down);
            let Some(release) = release else { continue };
            let mut up = (inputs[release].at() + offset).clamp(down, ceil);
            if let Some(&(next, _)) = presses.get(place + 1)
                && inputs[release].at() <= inputs[next].at()
            {
                up = up.min(times[place + 1].0);
            }
            set_at(&mut inputs[release], up);
        }
    }
}

fn set_at(input: &mut Input, time: f64) {
    match input {
        Input::Press { at, .. } | Input::Release { at, .. } | Input::Resume { at, .. } => *at = time,
    }
}

/// One touch input of a run on a judgment-line chart, for [`crate::falling::TouchJudge`] (D289). Positions are canvas
/// points of the chart's lines, `y` up, and times are song seconds. Touches serialize as JSON objects with a `kind`
/// of `down`, `move` or `up`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Touch {
    /// Touch `id` goes down at `x`, `y`, as [`crate::falling::TouchJudge::touch_down`].
    Down {
        /// The touch, as the host numbers its touches.
        id: u64,
        /// The song time in seconds.
        at: f64,
        /// The horizontal canvas position.
        x: f64,
        /// The vertical canvas position, up.
        y: f64,
    },
    /// Touch `id` moves to `x`, `y`, as [`crate::falling::TouchJudge::touch_move`]; a touch that is not down starts
    /// to be held there without a new touch, as when play picks up after a pause.
    Move {
        /// The touch, as the host numbers its touches.
        id: u64,
        /// The song time in seconds.
        at: f64,
        /// The horizontal canvas position.
        x: f64,
        /// The vertical canvas position, up.
        y: f64,
    },
    /// Touch `id` leaves the screen, as [`crate::falling::TouchJudge::touch_up`].
    Up {
        /// The touch, as the host numbers its touches.
        id: u64,
        /// The song time in seconds.
        at: f64,
    },
}

impl Touch {
    /// The song time of the touch input.
    #[must_use]
    pub fn at(&self) -> f64 {
        match self {
            Self::Down { at, .. } | Self::Move { at, .. } | Self::Up { at, .. } => *at,
        }
    }

    /// The touch the input is about.
    #[must_use]
    pub fn id(&self) -> u64 {
        match self {
            Self::Down { id, .. } | Self::Move { id, .. } | Self::Up { id, .. } => *id,
        }
    }

    fn set_at(&mut self, time: f64) {
        match self {
            Self::Down { at, .. } | Self::Move { at, .. } | Self::Up { at, .. } => *at = time,
        }
    }
}

/// Most events in one materialized auto-play touch replay. At 60 Hz this allows over an hour of continuous
/// movement, with a bounded cost for sorting, humanizing and serializing a replay on the web. Seeking in the
/// player's presentation or feeding inputs to a judge does not allocate this list.
pub const MAX_AUTO_TOUCHES: usize = 250_000;

/// Collect whole automatic replays. Never expose a prefix with a finger left down on failure.
pub(crate) struct AutoTouches {
    events: Vec<Touch>,
    limit: usize,
}

impl AutoTouches {
    pub(crate) fn new(limit: usize) -> Self {
        Self {
            events: Vec::new(),
            limit,
        }
    }

    pub(crate) fn check_room(&self, count: usize) -> Result<(), JudgeError> {
        if count > self.limit - self.events.len() {
            return Err(JudgeError::AutoTouchLimit { limit: self.limit });
        }
        Ok(())
    }

    pub(crate) fn push(&mut self, touch: Touch) -> Result<(), JudgeError> {
        self.check_room(1)?;
        if !touch.at().is_finite() {
            return Err(JudgeError::NotFinite(touch.at()));
        }
        self.events.push(touch);
        Ok(())
    }

    pub(crate) fn finish(mut self) -> Vec<Touch> {
        // A stable sort keeps each touch's inputs in order and earlier notes first at the same time.
        self.events.sort_by(|a, b| a.at().total_cmp(&b.at()));
        self.events
    }
}

/// A judge that takes the touch inputs of a replay: [`crate::falling::TouchJudge`] or [`crate::ring::TouchJudge`].
pub trait TouchInput {
    /// Gives `touch` to the judge.
    ///
    /// # Errors
    ///
    /// Returns the judge's error for a time or position it cannot take; the judge is left as it was.
    fn take_touch(&mut self, touch: &Touch) -> Result<(), JudgeError>;
}

impl TouchInput for crate::falling::TouchJudge {
    fn take_touch(&mut self, touch: &Touch) -> Result<(), JudgeError> {
        self.take(touch)
    }
}

impl TouchInput for crate::ring::TouchJudge {
    fn take_touch(&mut self, touch: &Touch) -> Result<(), JudgeError> {
        self.take(touch)
    }
}

/// Keys are numbered 1 to 8, as for [`crate::ring::KeyJudge`]; touches are left as they are on a resume.
impl KeyInput for crate::ring::TouchJudge {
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

    fn next_event(&self) -> Option<f64> {
        crate::ring::TouchJudge::next_event(self)
    }

    fn advance_to(&mut self, now: f64) {
        self.advance(now);
    }
}

/// Gives `touches` to `judge` in order, as [`play`] gives key inputs. It does not finish the judge.
///
/// # Errors
///
/// Returns [`ReplayError`] for the first touch input the judge refuses; the ones before it have been played.
pub fn play_touches<J: TouchInput + ?Sized>(judge: &mut J, touches: &[Touch]) -> Result<(), ReplayError> {
    for (index, touch) in touches.iter().enumerate() {
        judge
            .take_touch(touch)
            .map_err(|source| ReplayError { index, source })?;
    }
    Ok(())
}

/// Moves each stroke of `touches` by a random offset with a normal spread of `spread` song seconds, as [`humanize`]
/// moves key inputs: given [`crate::falling::TouchJudge::auto_touches`] or [`crate::ring::TouchJudge::auto_touches`],
/// it plays the chart the way a good player would, with grades that are not all perfect.
///
/// A stroke is one touch from its `down`, or from its first `move` when it was not down, to its `up`, and every input
/// of a stroke moves by the same offset, so a touch stays down as long as before and moves the same way. Offsets are
/// cut at [`HUMAN_LIMIT`] times the spread. A stroke never starts before the stroke before it of the same touch ID
/// ends, so the strokes of a touch keep their order. A spread that is not a finite number above zero moves nothing.
/// The offsets depend only on `seed` and each stroke's place in the list.
///
/// ```
/// use urg_gameplay::replay::{Touch, humanize_touches};
///
/// let touches = [Touch::Down { id: 1, at: 1.0, x: 0.0, y: 0.0 }, Touch::Up { id: 1, at: 1.05 }];
/// let human = humanize_touches(&touches, 7, 0.01);
/// assert!((human[0].at() - 1.0).abs() <= 0.025 && (human[1].at() - human[0].at() - 0.05).abs() < 1e-9);
/// assert_eq!(humanize_touches(&touches, 7, 0.01), human);
/// ```
#[must_use]
pub fn humanize_touches(touches: &[Touch], seed: u64, spread: f64) -> Vec<Touch> {
    use std::collections::BTreeMap;
    let mut moved = touches.to_vec();
    if !(spread.is_finite() && spread > 0.0) {
        return moved;
    }
    let limit = HUMAN_LIMIT * spread;
    // The stroke each input belongs to, and for each stroke its first input and last input.
    let mut stroke_of = Vec::with_capacity(touches.len());
    let mut strokes: Vec<(usize, usize)> = Vec::new();
    let mut active: BTreeMap<u64, usize> = BTreeMap::new();
    for (index, touch) in touches.iter().enumerate() {
        let stroke = match (touch, active.get(&touch.id())) {
            (Touch::Move { .. } | Touch::Up { .. }, Some(&stroke)) => stroke,
            _ => {
                strokes.push((index, index));
                strokes.len() - 1
            }
        };
        strokes[stroke].1 = index;
        stroke_of.push(stroke);
        if matches!(touch, Touch::Up { .. }) {
            active.remove(&touch.id());
        } else {
            active.insert(touch.id(), stroke);
        }
    }
    // Each stroke's offset, held back where it would start before the last stroke of its touch ID ends.
    let mut offsets = Vec::with_capacity(strokes.len());
    let mut ends: BTreeMap<u64, f64> = BTreeMap::new();
    for (place, &(first, last)) in strokes.iter().enumerate() {
        let id = touches[first].id();
        let mut offset = (normal(seed, place) * spread).clamp(-limit, limit);
        if let Some(&end) = ends.get(&id) {
            offset = offset.max(end - touches[first].at());
        }
        ends.insert(id, touches[last].at() + offset);
        offsets.push(offset);
    }
    for (touch, &stroke) in moved.iter_mut().zip(&stroke_of) {
        touch.set_at(touch.at() + offsets[stroke]);
    }
    // A stable sort keeps the inputs of a stroke, and the strokes of a touch ID, in order at the same time.
    moved.sort_by(|a, b| a.at().total_cmp(&b.at()));
    moved
}

/// A standard normal number picked from `seed` and `index`, by the Box–Muller transform.
fn normal(seed: u64, index: usize) -> f64 {
    let bits = mix(seed ^ mix(index as u64));
    // Two uniform numbers from the high and low halves, the first in (0, 1] so its logarithm is finite.
    let first = (f64::from((bits >> 32) as u32) + 1.0) / 4_294_967_296.0;
    let second = f64::from(bits as u32) / 4_294_967_296.0;
    (-2.0 * first.ln()).sqrt() * (std::f64::consts::TAU * second).cos()
}

/// The SplitMix64 finalizer, which spreads nearby seeds far apart.
fn mix(seed: u64) -> u64 {
    let mut z = seed.wrapping_add(0x9e37_79b9_7f4a_7c15);
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^ (z >> 31)
}

#[cfg(test)]
mod tests;
