//! Judgment of judgment-line (falling) charts.
//!
//! [`KeyJudge`] is the full-screen key mode described in VISION: keys are told apart only by how many are down. Its
//! rules follow Phira's keyboard judgment (checked against `prpr/src/judge.rs` of `TeamFlos/phira`, GPL-3.0; only
//! the behavior is followed, no code is used), with times taken from each input instead of from the frame that
//! noticed it:
//!
//! - A new key press tries to hit the earliest Tap or Hold head on any line that is not judged yet. A Tap within
//!   [`Limits::bad`] of its time is judged Perfect within [`Limits::perfect`], Good within [`Limits::good`] and Bad
//!   beyond; a Hold head must be within [`Limits::good`]. A press further away hits nothing; it does not try the
//!   next note.
//! - While any key is down, each Drag and Flick within [`Limits::bad`] of its time is caught, and judged Perfect at
//!   its time, or at once when it is caught late.
//! - A Hold whose head was hit holds while any key is down. When no key is down for longer than
//!   [`Limits::release_tolerance`] before the last [`Limits::bad`] of the hold, it is a Miss. Otherwise it is judged at
//!   its end with the grade of its head.
//! - A note that is not hit by [`Limits::bad`] after its time is a Miss.
//!
//! The windows are in real seconds, so at half speed they cover twice the song time. Fake notes are not judged.
//! Ring charts have no judgment lines; convert them first.

use std::cmp::Ordering;
use std::collections::BinaryHeap;

use urg_playback::Timeline;
use urg_urc::line::LineNoteKind;
use urg_urc::{Chart, ObjectId};

use crate::JudgeError;

/// The judgment windows, in real seconds.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Limits {
    /// The widest offset that is still Perfect.
    pub perfect: f64,
    /// The widest offset that is still Good, and the window of a Hold head.
    pub good: f64,
    /// The widest offset at which a Tap is still Bad, and the time after which an unhit note is a Miss.
    pub bad: f64,
    /// How long no key may be down during a Hold before it breaks, in song seconds as Phira measures it.
    pub release_tolerance: f64,
}

impl Limits {
    /// Phira's windows: 80 ms, 160 ms and 220 ms, with 50 ms to put a key back down during a Hold.
    pub const PHIRA: Self = Self {
        perfect: 0.08,
        good: 0.16,
        bad: 0.22,
        release_tolerance: 0.05,
    };
}

impl Default for Limits {
    fn default() -> Self {
        Self::PHIRA
    }
}

/// How well a note was played.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Grade {
    /// Within the Perfect window.
    Perfect,
    /// Within the Good window.
    Good,
    /// Hit, but outside the Good window. Only Taps can be Bad.
    Bad,
    /// Not hit, or a Hold let go too early.
    Miss,
}

/// The judgment of one note.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Judgment {
    /// The note's ID.
    pub id: ObjectId,
    /// The index of the note's judgment line.
    pub line: usize,
    /// The grade.
    pub grade: Grade,
    /// The song time at which the judgment was made.
    pub at: f64,
    /// For a Tap or Hold that was hit, how far the press was from the note, in real seconds: negative when early.
    /// Drags and Flicks have 0, and Misses have none.
    pub offset: Option<f64>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Kind {
    Tap,
    Drag,
    Flick,
    Hold { end: f64 },
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum State {
    Waiting,
    /// A Drag or Flick caught by a held key, to be judged Perfect at its time.
    Caught,
    /// A Hold whose head was hit. `released` is when the last key went up, while none is down.
    Holding {
        is_perfect: bool,
        offset: f64,
        released: Option<f64>,
    },
    Done,
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct Note {
    id: ObjectId,
    line: usize,
    kind: Kind,
    time: f64,
    state: State,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TimerKind {
    /// A Drag or Flick comes within reach of a held key.
    Open,
    /// A caught Drag or Flick reaches its time.
    Hit,
    /// An unhit note runs out of time.
    Miss,
    /// The key-up tolerance of a released Hold runs out.
    Release,
    /// A Hold reaches its end.
    End,
}

#[derive(Debug, Clone, Copy)]
struct Timer {
    at: f64,
    /// Breaks ties in the order the timers were made, so that the order never depends on the heap.
    order: u64,
    note: usize,
    kind: TimerKind,
}

impl PartialEq for Timer {
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other) == Ordering::Equal
    }
}

impl Eq for Timer {}

impl PartialOrd for Timer {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for Timer {
    /// Reversed, so that the heap gives the earliest timer first.
    fn cmp(&self, other: &Self) -> Ordering {
        other.at.total_cmp(&self.at).then(other.order.cmp(&self.order))
    }
}

/// The full-screen key judge of a judgment-line chart. See the [module documentation](self) for the rules.
///
/// Feed it [`KeyJudge::press`] and [`KeyJudge::release`] in time order, with song times, and call
/// [`KeyJudge::advance`] whenever judgments up to a time are wanted, for example once a frame. What happens at a
/// time is settled only once the judge moves past it, so a press at exactly the time a note runs out still hits it.
/// [`KeyJudge::finish`] settles the rest of the chart.
#[derive(Debug, Clone)]
pub struct KeyJudge {
    /// Sorted by time, then by line, then by place in the line.
    notes: Vec<Note>,
    /// Taps and Holds in order. Judging is always in this order, so those before `next_head` are all judged.
    heads: Vec<usize>,
    next_head: usize,
    /// Drags and Flicks in order, for finding the ones a new press catches.
    moving: Vec<usize>,
    /// Holds whose head was hit and that are not judged yet.
    holding: Vec<usize>,
    timers: BinaryHeap<Timer>,
    timers_made: u64,
    keys_down: u32,
    reached: f64,
    rate: f64,
    limits: Limits,
    judgments: Vec<Judgment>,
}

impl KeyJudge {
    /// A judge for the judged notes of `chart` played at `rate`, with Phira's windows.
    ///
    /// # Errors
    ///
    /// Returns [`JudgeError::InvalidRate`] when `rate` is not a finite number above zero.
    pub fn new(chart: &Chart, rate: f64) -> Result<Self, JudgeError> {
        Self::with_limits(chart, rate, Limits::PHIRA)
    }

    /// A judge with other windows.
    ///
    /// # Errors
    ///
    /// Returns [`JudgeError::InvalidRate`] when `rate` is not a finite number above zero.
    pub fn with_limits(chart: &Chart, rate: f64, limits: Limits) -> Result<Self, JudgeError> {
        if !rate.is_finite() || rate <= 0.0 {
            return Err(JudgeError::InvalidRate(rate));
        }
        let timeline = Timeline::new(chart.timing.tempo.clone(), chart.timing.offset);
        let mut notes = Vec::new();
        for (line, judge_line) in chart.lines.iter().flat_map(|lines| lines.lines.iter().enumerate()) {
            for note in judge_line.notes.iter().filter(|note| !note.is_fake) {
                let time = timeline.seconds_at(note.beat);
                let kind = match note.kind {
                    LineNoteKind::Tap => Kind::Tap,
                    LineNoteKind::Drag => Kind::Drag,
                    LineNoteKind::Flick => Kind::Flick,
                    LineNoteKind::Hold => Kind::Hold {
                        end: timeline.seconds_at(note.end_beat).max(time),
                    },
                };
                notes.push(Note {
                    id: note.id,
                    line,
                    kind,
                    time,
                    state: State::Waiting,
                });
            }
        }
        // A stable sort keeps line order, then the order within each line, for notes at the same time.
        notes.sort_by(|a, b| a.time.total_cmp(&b.time));
        let mut judge = Self {
            heads: Vec::new(),
            next_head: 0,
            moving: Vec::new(),
            holding: Vec::new(),
            timers: BinaryHeap::new(),
            timers_made: 0,
            keys_down: 0,
            reached: f64::NEG_INFINITY,
            rate,
            limits,
            judgments: Vec::with_capacity(notes.len()),
            notes,
        };
        let bad = judge.window(limits.bad);
        for index in 0..judge.notes.len() {
            let note = judge.notes[index];
            match note.kind {
                Kind::Tap | Kind::Hold { .. } => judge.heads.push(index),
                Kind::Drag | Kind::Flick => {
                    judge.moving.push(index);
                    judge.schedule(note.time - bad, index, TimerKind::Open);
                    judge.schedule(note.time, index, TimerKind::Hit);
                }
            }
            judge.schedule(note.time + bad, index, TimerKind::Miss);
        }
        Ok(judge)
    }

    /// How many notes are judged: the notes that are not fake.
    pub fn note_count(&self) -> usize {
        self.notes.len()
    }

    /// The judgments made so far, in the order they were made.
    pub fn judgments(&self) -> &[Judgment] {
        &self.judgments
    }

    /// How many keys are down.
    pub const fn keys_down(&self) -> u32 {
        self.keys_down
    }

    /// The score of the judgments so far.
    pub fn score(&self) -> Score {
        let mut score = Score::new(self.notes.len());
        for judgment in &self.judgments {
            score.add(judgment);
        }
        score
    }

    /// A new key press at song time `at`. A key that repeats while held is not a new press.
    ///
    /// # Errors
    ///
    /// Returns [`JudgeError::NotFinite`] for a time that is not finite and [`JudgeError::InputInThePast`] for a time
    /// before the last input or the last [`KeyJudge::advance`]; the judge is left as it was.
    pub fn press(&mut self, at: f64) -> Result<(), JudgeError> {
        self.settle_before(at)?;
        self.keys_down = self.keys_down.saturating_add(1);
        for &index in &self.holding {
            if let State::Holding { released, .. } = &mut self.notes[index].state {
                *released = None;
            }
        }
        self.hit_head(at);
        self.catch_moving(at);
        Ok(())
    }

    /// A key going up at song time `at`. Going up with no key down is ignored.
    ///
    /// # Errors
    ///
    /// The same as [`KeyJudge::press`].
    pub fn release(&mut self, at: f64) -> Result<(), JudgeError> {
        self.settle_before(at)?;
        self.keys_down = self.keys_down.saturating_sub(1);
        if self.keys_down > 0 {
            return Ok(());
        }
        let tolerance = self.limits.release_tolerance;
        for position in 0..self.holding.len() {
            let index = self.holding[position];
            let safe_from = self.safe_from(self.notes[index]);
            if let State::Holding { released, .. } = &mut self.notes[index].state
                && at < safe_from
            {
                *released = Some(at);
                self.schedule(at + tolerance, index, TimerKind::Release);
            }
        }
        Ok(())
    }

    /// Sets how many keys are down at song time `at`, as when play picks up again after a pause.
    ///
    /// A pause stops the judge where it is: while the song is rewound and replayed up to the pause point, the inputs
    /// are not given to the judge, so they score nothing and cause no Miss. When play reaches the pause point again,
    /// this tells the judge which keys the player holds there. Keys that went down count as held, so a Hold or Drag
    /// caught again goes on, but they are not presses and hit no Tap or Hold head; going from some keys to none is a
    /// release. Judgments made before the pause stay as they were.
    ///
    /// # Errors
    ///
    /// The same as [`KeyJudge::press`].
    pub fn hold_keys(&mut self, at: f64, count: u32) -> Result<(), JudgeError> {
        self.settle_before(at)?;
        let was_down = self.keys_down > 0;
        if count == 0 && was_down {
            // Releasing the last key runs the release rules.
            self.keys_down = 1;
            return self.release(at);
        }
        self.keys_down = count;
        if count > 0 && !was_down {
            for &index in &self.holding {
                if let State::Holding { released, .. } = &mut self.notes[index].state {
                    *released = None;
                }
            }
            self.catch_moving(at);
        }
        Ok(())
    }

    /// Settles everything that happened before song time `now`. Calling it is optional between inputs; it only makes
    /// judgments appear sooner.
    pub fn advance(&mut self, now: f64) {
        if now.is_finite() && now > self.reached {
            self.run_timers_before(now);
            self.reached = now;
        }
    }

    /// Settles the rest of the chart, as if playback went on with the keys as they are.
    pub fn finish(&mut self) {
        self.run_timers_before(f64::INFINITY);
    }

    /// When a Hold can no longer break: the last [`Limits::bad`] before its end.
    fn safe_from(&self, note: Note) -> f64 {
        match note.kind {
            Kind::Hold { end } => end - self.window(self.limits.bad),
            _ => f64::NEG_INFINITY,
        }
    }

    /// The span of `limit` real seconds in song seconds.
    fn window(&self, limit: f64) -> f64 {
        limit * self.rate
    }

    fn schedule(&mut self, at: f64, note: usize, kind: TimerKind) {
        self.timers_made += 1;
        self.timers.push(Timer {
            at,
            order: self.timers_made,
            note,
            kind,
        });
    }

    fn settle_before(&mut self, at: f64) -> Result<(), JudgeError> {
        if !at.is_finite() {
            return Err(JudgeError::NotFinite(at));
        }
        if at < self.reached {
            return Err(JudgeError::InputInThePast {
                at,
                reached: self.reached,
            });
        }
        self.run_timers_before(at);
        self.reached = at;
        Ok(())
    }

    fn run_timers_before(&mut self, now: f64) {
        while let Some(timer) = self.timers.peek().copied() {
            if timer.at >= now {
                break;
            }
            self.timers.pop();
            self.run(timer);
        }
    }

    fn run(&mut self, timer: Timer) {
        let note = self.notes[timer.note];
        match (timer.kind, note.state) {
            (TimerKind::Open, State::Waiting) if self.keys_down > 0 => self.catch(timer.note, timer.at),
            (TimerKind::Hit, State::Caught) => self.judge(timer.note, Grade::Perfect, timer.at, Some(0.0)),
            (TimerKind::Miss, State::Waiting) => self.judge(timer.note, Grade::Miss, timer.at, None),
            (
                TimerKind::Release,
                State::Holding {
                    released: Some(released),
                    ..
                },
            ) if self.keys_down == 0
                && released + self.limits.release_tolerance == timer.at
                && timer.at < self.safe_from(note) =>
            {
                self.judge(timer.note, Grade::Miss, timer.at, None);
            }
            (TimerKind::End, State::Holding { is_perfect, offset, .. }) => {
                let grade = if is_perfect { Grade::Perfect } else { Grade::Good };
                self.judge(timer.note, grade, timer.at, Some(offset));
            }
            _ => {}
        }
    }

    /// Tries the earliest unjudged Tap or Hold head against a press at `at`.
    fn hit_head(&mut self, at: f64) {
        while self
            .heads
            .get(self.next_head)
            .is_some_and(|&index| self.notes[index].state != State::Waiting)
        {
            self.next_head += 1;
        }
        let Some(&index) = self.heads.get(self.next_head) else {
            return;
        };
        let note = self.notes[index];
        let offset = (at - note.time) / self.rate;
        let distance = offset.abs();
        match note.kind {
            Kind::Tap if distance <= self.limits.bad => {
                let grade = if distance <= self.limits.perfect {
                    Grade::Perfect
                } else if distance <= self.limits.good {
                    Grade::Good
                } else {
                    Grade::Bad
                };
                self.judge(index, grade, at, Some(offset));
            }
            Kind::Hold { end } if distance <= self.limits.good => {
                self.notes[index].state = State::Holding {
                    is_perfect: distance <= self.limits.perfect,
                    offset,
                    released: None,
                };
                self.holding.push(index);
                self.schedule(end, index, TimerKind::End);
            }
            _ => {}
        }
    }

    /// Catches every Drag and Flick within reach of a press at `at`.
    fn catch_moving(&mut self, at: f64) {
        let bad = self.window(self.limits.bad);
        let first = self.moving.partition_point(|&index| self.notes[index].time < at - bad);
        let last = self.moving.partition_point(|&index| self.notes[index].time <= at + bad);
        for position in first..last {
            let index = self.moving[position];
            if self.notes[index].state == State::Waiting {
                self.catch(index, at);
            }
        }
    }

    fn catch(&mut self, index: usize, at: f64) {
        if at >= self.notes[index].time {
            self.judge(index, Grade::Perfect, at, Some(0.0));
        } else {
            self.notes[index].state = State::Caught;
        }
    }

    fn judge(&mut self, index: usize, grade: Grade, at: f64, offset: Option<f64>) {
        let note = &mut self.notes[index];
        note.state = State::Done;
        if matches!(note.kind, Kind::Hold { .. }) {
            self.holding.retain(|&holding| holding != index);
        }
        self.judgments.push(Judgment {
            id: note.id,
            line: note.line,
            grade,
            at,
            offset,
        });
    }
}

/// Combo, accuracy and score from judgments, by Phira's formula.
///
/// Perfect and Good keep the combo going and Bad and Miss break it. Accuracy counts a Perfect as 1 and a Good as
/// 0.65. The score is 1 000 000 when every note is Perfect, and otherwise 900 000 times the accuracy plus 100 000
/// times the longest combo over the note count, rounded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Score {
    notes: usize,
    counts: [usize; 4],
    combo: usize,
    max_combo: usize,
    early: usize,
    late: usize,
}

impl Score {
    /// No judgments yet, out of `notes` notes.
    pub const fn new(notes: usize) -> Self {
        Self {
            notes,
            counts: [0; 4],
            combo: 0,
            max_combo: 0,
            early: 0,
            late: 0,
        }
    }

    /// Adds a judgment.
    pub fn add(&mut self, judgment: &Judgment) {
        self.counts[judgment.grade as usize] += 1;
        if matches!(judgment.grade, Grade::Perfect | Grade::Good) {
            self.combo += 1;
            self.max_combo = self.max_combo.max(self.combo);
        } else {
            self.combo = 0;
        }
        if judgment.grade == Grade::Good {
            match judgment.offset {
                Some(offset) if offset < 0.0 => self.early += 1,
                Some(_) => self.late += 1,
                None => {}
            }
        }
    }

    /// How many judgments have each grade.
    pub const fn count(&self, grade: Grade) -> usize {
        self.counts[grade as usize]
    }

    /// The current combo.
    pub const fn combo(&self) -> usize {
        self.combo
    }

    /// The longest combo.
    pub const fn max_combo(&self) -> usize {
        self.max_combo
    }

    /// How many Goods were early and late.
    pub const fn early_late(&self) -> (usize, usize) {
        (self.early, self.late)
    }

    /// Accuracy over every note of the chart, from 0 to 1. A chart without notes has 1.
    pub fn accuracy(&self) -> f64 {
        if self.notes == 0 {
            return 1.0;
        }
        (self.counts[0] as f64 + self.counts[1] as f64 * 0.65) / self.notes as f64
    }

    /// The score, from 0 to 1 000 000.
    pub fn score(&self) -> u32 {
        const TOTAL: f64 = 1_000_000.0;
        if self.counts[0] == self.notes {
            return 1_000_000;
        }
        let value = (0.9 * self.accuracy() + 0.1 * self.max_combo as f64 / self.notes as f64) * TOTAL;
        // The value lies between 0 and the total, so the conversion cannot overflow.
        value.round().clamp(0.0, TOTAL) as u32
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;
    use urg_urc::ChartFormat;

    /// A chart at 120 BPM with beat 0 at 0 s, so beat `b` is at `b / 2` seconds. Each note is a kind (1 Tap, 2 Hold,
    /// 3 Flick, 4 Drag), its beat, its end beat and whether it is fake.
    fn chart(notes: &[(u8, u32, u32, bool)]) -> Chart {
        let notes: Vec<String> = notes
            .iter()
            .map(|&(kind, beat, end, fake)| {
                format!(
                    r#"{{"type": {kind}, "startTime": [{beat}, 0, 1], "endTime": [{end}, 0, 1], "positionX": 0,
                    "above": 1, "isFake": {}, "speed": 1, "size": 1, "yOffset": 0, "visibleTime": 999,
                    "alpha": 255}}"#,
                    u8::from(fake)
                )
            })
            .collect();
        let json = format!(
            r#"{{"META": {{"RPEVersion": 150, "offset": 0}}, "BPMList": [{{"bpm": 120, "startTime": [0, 0, 1]}}],
            "judgeLineList": [{{"notes": [{}], "eventLayers": []}}]}}"#,
            notes.join(",")
        );
        urg_format_rpe::Rpe
            .import(json.as_bytes())
            .expect("the chart reads")
            .document
            .charts
            .remove(0)
    }

    fn grades(judge: &KeyJudge) -> Vec<(Grade, f64)> {
        judge
            .judgments()
            .iter()
            .map(|judgment| (judgment.grade, judgment.at))
            .collect()
    }

    fn tap(judge: &mut KeyJudge, at: f64) {
        judge.press(at).unwrap();
        judge.release(at + 0.01).unwrap();
    }

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-9
    }

    #[test]
    fn taps_are_graded_by_how_far_the_press_is() {
        // Taps at 1 s, 2 s, 3 s, 4 s and 5 s.
        let notes = [
            (1, 2, 2, false),
            (1, 4, 4, false),
            (1, 6, 6, false),
            (1, 8, 8, false),
            (1, 10, 10, false),
        ];
        let mut judge = KeyJudge::new(&chart(&notes), 1.0).unwrap();
        tap(&mut judge, 1.05);
        tap(&mut judge, 1.9);
        tap(&mut judge, 2.8);
        // Too late for the fourth tap: the press hits nothing, and the tap runs out.
        tap(&mut judge, 4.25);
        tap(&mut judge, 5.2);
        judge.finish();
        let judgments = judge.judgments();
        let found: Vec<Grade> = judgments.iter().map(|judgment| judgment.grade).collect();
        assert_eq!(
            found,
            [Grade::Perfect, Grade::Good, Grade::Bad, Grade::Miss, Grade::Bad]
        );
        assert!(close(judgments[3].at, 4.22));
        assert_eq!(judgments[3].offset, None);
        assert!(close(judgments[1].offset.unwrap(), -0.1));
        assert_eq!(judge.note_count(), 5);
    }

    #[test]
    fn a_press_tries_only_the_earliest_note_and_two_taps_need_two_presses() {
        let notes = [(1, 2, 2, false), (1, 2, 2, false), (1, 3, 3, false)];
        let mut judge = KeyJudge::new(&chart(&notes), 1.0).unwrap();
        // Far too early: the first tap is not hit, and the press goes no further.
        tap(&mut judge, 0.5);
        assert!(judge.judgments().is_empty());
        judge.press(1.0).unwrap();
        judge.press(1.01).unwrap();
        assert_eq!(judge.keys_down(), 2);
        judge.release(1.1).unwrap();
        judge.release(1.1).unwrap();
        judge.release(1.2).unwrap();
        assert_eq!(judge.keys_down(), 0);
        judge.finish();
        assert_eq!(
            grades(&judge),
            [(Grade::Perfect, 1.0), (Grade::Perfect, 1.01), (Grade::Miss, 1.72)]
        );
    }

    #[test]
    fn held_keys_catch_drags_and_flicks() {
        // A drag at 1 s, a flick at 2 s, a drag at 3 s and a fake tap at 3.5 s.
        let notes = [(4, 2, 2, false), (3, 4, 4, false), (4, 6, 6, false), (1, 7, 7, true)];
        let mut judge = KeyJudge::new(&chart(&notes), 1.0).unwrap();
        judge.press(0.5).unwrap();
        judge.advance(1.5);
        assert_eq!(grades(&judge), [(Grade::Perfect, 1.0)]);
        judge.release(1.7).unwrap();
        // The flick came within reach at 1.78 s with no key down; a late press still catches it.
        judge.press(2.1).unwrap();
        judge.release(2.2).unwrap();
        judge.finish();
        assert_eq!(
            grades(&judge),
            [(Grade::Perfect, 1.0), (Grade::Perfect, 2.1), (Grade::Miss, 3.22)]
        );
        assert_eq!(judge.note_count(), 3, "the fake tap is not judged");
        assert_eq!(judge.judgments()[1].offset, Some(0.0));
    }

    #[test]
    fn a_key_held_from_before_catches_a_drag_when_it_comes_within_reach() {
        let mut judge = KeyJudge::new(&chart(&[(4, 2, 2, false)]), 1.0).unwrap();
        judge.press(0.2).unwrap();
        judge.advance(0.9);
        judge.release(0.9).unwrap();
        judge.finish();
        assert_eq!(grades(&judge), [(Grade::Perfect, 1.0)]);
    }

    #[test]
    fn holds_need_a_key_down_until_near_their_end() {
        // Holds from 1 s to 3 s, from 4 s to 6 s, from 7 s to 9 s and from 10 s to 12 s, and a hold from 13 s to
        // 14 s let go at 13.75 s, whose tolerance runs out inside its last 220 ms.
        let notes = [
            (2, 2, 6, false),
            (2, 8, 12, false),
            (2, 14, 18, false),
            (2, 20, 24, false),
            (2, 26, 28, false),
        ];
        let mut judge = KeyJudge::new(&chart(&notes), 1.0).unwrap();
        // Held through, with a 40 ms gap.
        judge.press(1.1).unwrap();
        judge.release(2.0).unwrap();
        judge.press(2.04).unwrap();
        judge.release(3.5).unwrap();
        // Let go for good at 5 s.
        judge.press(4.0).unwrap();
        judge.release(5.0).unwrap();
        // Let go inside the last 220 ms.
        judge.press(6.95).unwrap();
        judge.release(8.8).unwrap();
        // Pressed too late for a hold head: it hits nothing.
        judge.press(10.2).unwrap();
        judge.release(10.3).unwrap();
        judge.press(13.0).unwrap();
        judge.release(13.75).unwrap();
        judge.finish();
        let found: Vec<(Grade, f64, Option<f64>)> = judge
            .judgments()
            .iter()
            .map(|judgment| (judgment.grade, judgment.at, judgment.offset))
            .collect();
        assert_eq!((found[0].0, found[0].1), (Grade::Good, 3.0));
        assert!(close(found[0].2.unwrap(), 0.1));
        assert_eq!((found[1].0, found[1].1), (Grade::Miss, 5.05));
        assert_eq!((found[2].0, found[2].1), (Grade::Perfect, 9.0));
        assert!(close(found[3].1, 10.22));
        assert_eq!(found[3].0, Grade::Miss);
        assert_eq!((found[4].0, found[4].1), (Grade::Perfect, 14.0));
        assert_eq!(found.len(), 5);
    }

    #[test]
    fn resuming_after_a_pause_takes_the_keys_held_at_the_pause_point() {
        // A Hold from 4 s to 6 s, paused at 5 s with the key down.
        let hold = chart(&[(2, 8, 12, false)]);
        let resume = |count: u32| {
            let mut judge = KeyJudge::new(&hold, 1.0).unwrap();
            judge.press(4.0).unwrap();
            judge.advance(5.0);
            judge.hold_keys(5.0, count).unwrap();
            judge.finish();
            grades(&judge)
        };
        // Caught again by the pause point, the Hold goes on; not caught, it breaks as after any release.
        assert_eq!(resume(1), [(Grade::Perfect, 6.0)]);
        assert_eq!(resume(0), [(Grade::Miss, 5.05)]);
        // Keys held on resuming are not presses: the Tap at 5 s is not hit until a new press.
        let taps = chart(&[(1, 10, 10, false), (4, 12, 12, false)]);
        let mut judge = KeyJudge::new(&taps, 1.0).unwrap();
        judge.hold_keys(4.98, 1).unwrap();
        assert_eq!(judge.keys_down(), 1);
        judge.press(5.03).unwrap();
        // A Drag is caught by a key held from the resume on.
        judge.hold_keys(5.9, 2).unwrap();
        judge.finish();
        assert_eq!(grades(&judge), [(Grade::Perfect, 5.03), (Grade::Perfect, 6.0)]);
        assert!(judge.hold_keys(5.0, 0).is_err());
    }

    #[test]
    fn windows_are_in_real_seconds() {
        // At half speed 50 ms of song time is 100 ms of real time, a Good, and 150 ms is too late.
        let notes = [(1, 2, 2, false), (1, 4, 4, false)];
        let mut judge = KeyJudge::new(&chart(&notes), 0.5).unwrap();
        tap(&mut judge, 1.05);
        tap(&mut judge, 2.15);
        judge.finish();
        assert_eq!(grades(&judge), [(Grade::Good, 1.05), (Grade::Miss, 2.11)]);
        let mut fast = KeyJudge::new(&chart(&notes), 2.0).unwrap();
        tap(&mut fast, 1.15);
        fast.finish();
        assert_eq!(fast.judgments()[0].grade, Grade::Perfect);
    }

    #[test]
    fn a_press_at_the_last_moment_still_hits() {
        let mut judge = KeyJudge::new(&chart(&[(1, 2, 2, false)]), 1.0).unwrap();
        judge.advance(1.2);
        assert!(judge.judgments().is_empty());
        judge.press(1.2).unwrap();
        assert_eq!(grades(&judge), [(Grade::Bad, 1.2)]);
    }

    #[test]
    fn inputs_in_the_past_and_bad_settings_are_refused() {
        let chart = chart(&[(1, 2, 2, false)]);
        assert_eq!(KeyJudge::new(&chart, 0.0).unwrap_err(), JudgeError::InvalidRate(0.0));
        assert!(KeyJudge::new(&chart, f64::NAN).is_err());
        let mut judge = KeyJudge::new(&chart, 1.0).unwrap();
        judge.advance(2.0);
        assert_eq!(
            judge.press(1.0),
            Err(JudgeError::InputInThePast { at: 1.0, reached: 2.0 })
        );
        assert!(matches!(judge.release(f64::INFINITY), Err(JudgeError::NotFinite(_))));
        // Going back or to no time at all is ignored.
        judge.advance(1.0);
        judge.advance(f64::NAN);
        judge.release(2.5).unwrap();
        assert_eq!(judge.keys_down(), 0);
        assert_eq!(Limits::default(), Limits::PHIRA);
        let mut without_lines = chart.clone();
        without_lines.lines = None;
        assert_eq!(KeyJudge::new(&without_lines, 1.0).unwrap().note_count(), 0);
    }

    #[test]
    fn scores_follow_the_formula() {
        let perfect = Judgment {
            id: ObjectId(1),
            line: 0,
            grade: Grade::Perfect,
            at: 0.0,
            offset: Some(0.0),
        };
        let mut score = Score::new(4);
        assert_eq!(score.accuracy(), 0.0);
        score.add(&perfect);
        score.add(&Judgment {
            grade: Grade::Good,
            offset: Some(-0.1),
            ..perfect
        });
        score.add(&Judgment {
            grade: Grade::Miss,
            offset: None,
            ..perfect
        });
        score.add(&Judgment {
            grade: Grade::Good,
            offset: Some(0.1),
            ..perfect
        });
        assert_eq!((score.combo(), score.max_combo()), (1, 2));
        assert_eq!(score.count(Grade::Good), 2);
        assert_eq!(score.early_late(), (1, 1));
        assert!(close(score.accuracy(), 2.3 / 4.0));
        // 0.9 × 0.575 + 0.1 × 2 / 4 = 0.5675.
        assert_eq!(score.score(), 567_500);
        let mut all = Score::new(1);
        all.add(&perfect);
        assert_eq!(all.score(), 1_000_000);
        assert_eq!(Score::new(0).accuracy(), 1.0);
        assert_eq!(Score::new(0).score(), 1_000_000);
    }

    proptest! {
        /// The same inputs give the same judgments however often the judge is updated in between: on inputs only,
        /// at 60 or 240 updates a second, or at random moments.
        #[test]
        fn judgments_do_not_depend_on_when_the_judge_updates(
            notes in proptest::collection::vec((1u8..=4, 0u32..40, 1u32..6), 1..24),
            gaps in proptest::collection::vec((0.0f64..0.6, 0.0f64..0.5), 0..40),
            random_updates in proptest::collection::vec(0.0f64..25.0, 0..30),
            rate in prop_oneof![Just(1.0), Just(0.5), Just(1.5)],
        ) {
            let notes: Vec<(u8, u32, u32, bool)> = notes
                .into_iter()
                .map(|(kind, beat, length)| (kind, beat, beat + if kind == 2 { length } else { 0 }, false))
                .collect();
            let chart = chart(&notes);
            let mut inputs = Vec::new();
            let mut time = 0.0;
            for (gap, held) in gaps {
                time += gap;
                inputs.push((time, true));
                inputs.push((time + held, false));
            }
            inputs.sort_by(|a, b| a.0.total_cmp(&b.0));
            let play = |updates: &[f64]| {
                let mut judge = KeyJudge::new(&chart, rate).unwrap();
                let mut updates = updates.to_vec();
                updates.sort_by(f64::total_cmp);
                let mut next = 0;
                for &(at, is_press) in &inputs {
                    while next < updates.len() && updates[next] <= at {
                        judge.advance(updates[next]);
                        next += 1;
                    }
                    if is_press {
                        judge.press(at).unwrap();
                    } else {
                        judge.release(at).unwrap();
                    }
                }
                for &update in &updates[next..] {
                    judge.advance(update);
                }
                judge.finish();
                judge.judgments().to_vec()
            };
            let expected = play(&[]);
            prop_assert_eq!(expected.len(), notes.len());
            let frames = |per_second: u32| {
                (0..25 * per_second).map(|frame| f64::from(frame) / f64::from(per_second)).collect::<Vec<_>>()
            };
            prop_assert_eq!(&play(&frames(60)), &expected);
            prop_assert_eq!(&play(&frames(240)), &expected);
            prop_assert_eq!(&play(&random_updates), &expected);
        }
    }
}
