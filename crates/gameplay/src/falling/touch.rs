//! Touch judgment of judgment-line charts (D286).
//!
//! [`TouchJudge`] judges touches on the screen as Phira's touch judgment does (checked against `prpr/src/judge.rs`
//! of `TeamFlos/phira`, GPL-3.0; only the behavior is followed, no code is used). Where a touch is matters only
//! along each note's line: the touch is carried into the line's frame as the line stands at the time of the touch,
//! and how far above or below the line it is does not count, as VISION's vertical judging has it. A touch is
//! near a note when its distance along the line, as a share of the canvas width over the note's
//! [`judge_area`](urg_urc::line::LineNote::judge_area), is at most [`TOUCH_REACH`]. A judge preset can make every area
//! larger or smaller with [`TouchJudge::with_area_scale`] (D315).
//!
//! - A new touch picks one note: of the notes near it and in time, the one with the smallest time difference, where
//!   a touch late by up to [`LATE_ALLOWANCE`] counts as on time and a later one as that much less late, a Drag or
//!   Flick counts [`Limits::good`] further away, and each note width beyond the note's edge counts
//!   [`DISTANCE_PENALTY`] more. A Tap is in time within [`Limits::bad`] and the other notes within
//!   [`Limits::good`]. A Tap picked is judged Perfect or Good by that time difference, and Bad beyond Good; a Hold
//!   picked starts to hold, Perfect when its head was within [`Limits::perfect`]. When the note picked is a Drag or
//!   Flick, the touch plays nothing.
//! - A touch that moved faster than [`FLICK_SPEED`] after its first move is a flick. It picks a note in the same
//!   way among the Drags and Flicks, and a Flick picked is caught, which uses up the flick.
//! - A Drag is caught by any touch near it within [`Limits::bad`] of its time. A caught Drag or Flick is judged
//!   Perfect at its time, or at once when it was caught late.
//! - A Hold holds while any touch is near it. When none is for longer than [`Limits::release_tolerance`] before the
//!   last [`Limits::bad`] of the hold, it is a Miss; otherwise it is judged at its end with the grade of its head.
//! - A note that is not hit by [`Limits::bad`] after its time is a Miss.
//!
//! Lines move, so whether a touch held still is near a Drag or a Hold changes between inputs. Phira checks this once
//! a frame, which makes the result depend on the frame rate; this judge checks at each input and, while a touch is
//! down, every [`CHECK_INTERVAL`] of real time on a grid of its own, so the same inputs give the same judgments
//! however often the host calls [`TouchJudge::advance`]. Points of the grid where a check would change nothing, such
//! as while the lines under the touches stand still, are left out (D291), so a long Hold held on a still line costs
//! no more than a short one. The windows are in real seconds, as in
//! [`super::KeyJudge`], and a flick's speed is measured in real seconds too.

use std::cmp::Ordering;
use std::collections::{BTreeMap, BinaryHeap};

use urg_core::Rational;
use urg_playback::Timeline;
use urg_urc::animation::{LinePose, Poser};
use urg_urc::{Chart, ObjectId};

use super::{AutoKinds, Grade, Judgment, Kind, Limits, Score};
use crate::JudgeError;
use crate::replay::{AutoTouches, MAX_AUTO_TOUCHES, Touch};

/// How far along its line from a note a touch may be and still be near it, as a share of the canvas width: Phira's
/// 0.21 of a 16:9 screen's height on each side.
pub const TOUCH_REACH: f64 = 0.21 / (16.0 / 9.0);

/// Half a note's width as a share of the canvas width, as Phira draws notes ([`urg_urc::line::NOTE_WIDTH`]): a touch
/// further than this from the note's center is beyond its edge.
pub const NOTE_HALF_WIDTH: f64 = urg_urc::line::NOTE_WIDTH / 2.0;

/// How many seconds each note width beyond a note's edge adds when a touch picks a note.
pub const DISTANCE_PENALTY: f64 = 0.2;

/// How late, in real seconds, a touch may be and still count as on time when it picks and grades a note.
pub const LATE_ALLOWANCE: f64 = 0.07;

/// How often, in real seconds, the judge checks the touches that are down against the moving lines: 240 times a
/// second, as fast as the fastest screens refresh.
pub const CHECK_INTERVAL: f64 = 1.0 / 240.0;

/// How fast a touch must move to flick, in canvas widths per real second: Phira's threshold at its reference screen
/// density, doubled for a flick to start.
pub const FLICK_SPEED: f64 = 0.8 * 275.0 / 386.0;

/// How long auto play keeps a touch on a Tap, Drag or Flick, in real seconds: two frames at 60 Hz.
pub const AUTO_LIFT: f64 = 1.0 / 30.0;

/// How often auto play moves a touch to follow the note of a Hold, in real seconds: once a frame at 60 Hz.
pub const AUTO_FOLLOW: f64 = 1.0 / 60.0;

/// The maximum estimated checks while a Hold's judgment line is moving. This covers the same amount of
/// continuous movement as [`MAX_AUTO_TOUCHES`], at the higher sampling frequency of the judge.
pub const MAX_MOVING_HOLD_CHECKS: usize = MAX_AUTO_TOUCHES * (AUTO_FOLLOW / CHECK_INTERVAL) as usize;

/// How far each move of auto play's flick goes across its line, as a share of the canvas width.
pub const AUTO_FLICK_STEP: f64 = 0.05;

/// How long apart auto play's moves of a flick are, in real seconds: a flick of [`AUTO_FLICK_STEP`] in this time is
/// far above [`FLICK_SPEED`].
pub const AUTO_FLICK_INTERVAL: f64 = 1.0 / 120.0;

#[derive(Debug, Clone, Copy, PartialEq)]
enum State {
    Waiting,
    /// A Drag or Flick caught by a touch, to be judged Perfect at its time.
    Caught,
    /// A Hold whose head was hit. `up_since` is when it was first seen with no touch near, while none is.
    Holding {
        is_perfect: bool,
        offset: f64,
        up_since: Option<f64>,
    },
    Done,
}

#[derive(Debug, Clone, Copy)]
struct Note {
    id: ObjectId,
    line: usize,
    kind: Kind,
    time: f64,
    /// Where the note is along its line, in canvas units.
    x: f64,
    /// The note's `judge_area`.
    area: f64,
    state: State,
    /// Whether the note is played for the player ([`TouchJudge::with_auto`]): touches pass it by.
    is_auto: bool,
}

/// A touch on the screen, in canvas units of the chart's lines.
#[derive(Debug, Clone, Copy)]
struct Finger {
    x: f64,
    y: f64,
    /// The song time of the last position.
    at: f64,
    /// Which way the last move went, as a unit vector, once the touch has moved.
    heading: Option<(f64, f64)>,
    is_flicked: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Due {
    /// A Drag comes within reach of a touch.
    Open,
    /// A caught Drag or Flick reaches its time.
    Hit,
    /// An unhit note runs out of time.
    Miss,
    /// The tolerance of a Hold with no touch near runs out.
    Release,
    /// A Hold reaches its end.
    End,
}

#[derive(Debug, Clone, Copy)]
struct Timer {
    at: f64,
    order: u64,
    note: usize,
    due: Due,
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

/// The touch judge of a judgment-line chart. See the [module documentation](self) for the rules.
///
/// Feed it [`TouchJudge::touch_down`], [`TouchJudge::touch_move`] and [`TouchJudge::touch_up`] in time order, with
/// song times and canvas positions of the chart's lines, and call [`TouchJudge::advance`] once a frame. What happens
/// at a time is settled only once the judge moves past it. [`TouchJudge::finish`] settles the rest of the chart.
#[derive(Debug, Clone)]
pub struct TouchJudge {
    poser: Option<Poser>,
    timeline: Timeline,
    width: f64,
    /// How many times as large every note's touch area is, from the judge preset (D315).
    area_scale: f64,
    /// Sorted by time, then by line, then by place in the line.
    notes: Vec<Note>,
    /// The Drags in order, for finding the ones a touch catches.
    drags: Vec<usize>,
    /// Holds whose head was hit and that are not judged yet.
    holding: Vec<usize>,
    /// By touch ID, so that touches are always tried in the same order.
    fingers: BTreeMap<u64, Finger>,
    timers: BinaryHeap<Timer>,
    timers_made: u64,
    reached: f64,
    /// The song time of the last check of the touches, at an input or on the grid.
    checked: f64,
    /// The song time of the last input or timer: the grid goes on at or after it.
    settled: f64,
    /// Whether to check at every point of the grid, for tests that the points left out change nothing.
    #[cfg(test)]
    is_dense: bool,
    /// How many checks were made, for tests that points are left out.
    #[cfg(test)]
    checks: usize,
    /// When nothing can be judged any more: after this the grid of checks stops.
    last: f64,
    rate: f64,
    limits: Limits,
    judgments: Vec<Judgment>,
    /// For each judgment, whether it came from a new touch on a Tap or Hold head.
    pressed: Vec<bool>,
}

impl TouchJudge {
    /// A judge for the judged notes of `chart` played at `rate`, with Phira's windows.
    ///
    /// # Errors
    ///
    /// Returns [`JudgeError::InvalidRate`] when `rate` is not a finite number above zero, or
    /// [`JudgeError::TouchResolution`] if the interval between checks underflows to zero.
    /// Returns [`JudgeError::HoldCheckLimit`] for more than [`MAX_MOVING_HOLD_CHECKS`] estimated moving checks.
    pub fn new(chart: &Chart, rate: f64) -> Result<Self, JudgeError> {
        Self::with_limits(chart, rate, Limits::PHIRA)
    }

    /// A judge with other windows.
    ///
    /// # Errors
    ///
    /// Returns [`JudgeError::InvalidRate`] when `rate` is not a finite number above zero,
    /// [`JudgeError::TouchResolution`] if the interval between checks underflows to zero, and
    /// [`JudgeError::InvalidLimits`] when [`Limits::is_valid`] is false.
    /// Returns [`JudgeError::HoldCheckLimit`] for more than [`MAX_MOVING_HOLD_CHECKS`] estimated moving checks.
    pub fn with_limits(chart: &Chart, rate: f64, limits: Limits) -> Result<Self, JudgeError> {
        if !rate.is_finite() || rate <= 0.0 {
            return Err(JudgeError::InvalidRate(rate));
        }
        if rate * CHECK_INTERVAL == 0.0 {
            return Err(JudgeError::TouchResolution);
        }
        if !limits.is_valid() {
            return Err(JudgeError::InvalidLimits);
        }
        let timeline = Timeline::from_timing(&chart.timing);
        let mut notes = Vec::new();
        if let Some(playfield) = &chart.lines {
            for (line, judge_line) in playfield.lines.iter().enumerate() {
                for note in judge_line.notes.iter().filter(|note| !note.is_fake) {
                    let (time, kind) = Kind::timed(note, &timeline);
                    notes.push(Note {
                        id: note.id,
                        line,
                        kind,
                        time,
                        x: note.position_x,
                        area: note.judge_area,
                        state: State::Waiting,
                        is_auto: false,
                    });
                }
            }
        }
        // A stable sort keeps line order, then the order within each line, for notes at the same time.
        notes.sort_by(|a, b| a.time.total_cmp(&b.time));
        let mut judge = Self {
            poser: chart.lines.as_ref().map(Poser::new),
            timeline,
            width: chart.lines.as_ref().map_or(1.0, |lines| lines.canvas_width),
            area_scale: 1.0,
            drags: Vec::new(),
            holding: Vec::new(),
            fingers: BTreeMap::new(),
            timers: BinaryHeap::new(),
            timers_made: 0,
            reached: f64::NEG_INFINITY,
            checked: f64::NEG_INFINITY,
            settled: f64::NEG_INFINITY,
            #[cfg(test)]
            is_dense: false,
            #[cfg(test)]
            checks: 0,
            last: f64::NEG_INFINITY,
            rate,
            limits,
            judgments: Vec::with_capacity(notes.len()),
            pressed: Vec::with_capacity(notes.len()),
            notes,
        };
        judge.check_motion_budget()?;
        let bad = judge.window(limits.bad);
        for index in 0..judge.notes.len() {
            let note = judge.notes[index];
            match note.kind {
                Kind::Drag => {
                    judge.drags.push(index);
                    judge.schedule(note.time - bad, index, Due::Open);
                    judge.schedule(note.time, index, Due::Hit);
                }
                Kind::Flick => judge.schedule(note.time, index, Due::Hit),
                Kind::Tap | Kind::Hold { .. } => {}
            }
            judge.schedule(note.time + bad, index, Due::Miss);
            let end = match note.kind {
                Kind::Hold { end } => end,
                _ => note.time,
            };
            judge.last = judge.last.max(end + bad);
        }
        Ok(judge)
    }

    fn check_motion_budget(&self) -> Result<(), JudgeError> {
        let Some(poser) = &self.poser else {
            return Ok(());
        };
        let holds = self.notes.iter().filter_map(|note| match note.kind {
            Kind::Hold { end } => Some((note.line, note.time, end)),
            _ => None,
        });
        let mut remaining = self.window(CHECK_INTERVAL) * MAX_MOVING_HOLD_CHECKS as f64;
        // A normal chart can fit even if the line never stops. Avoid building a second index in that case.
        if holds.clone().map(|(_, start, end)| (end - start).max(0.0)).sum::<f64>() <= remaining {
            return Ok(());
        }

        let mut spans_by_line = BTreeMap::new();
        for (line, start, end) in holds {
            let spans = spans_by_line.entry(line).or_insert_with(|| {
                poser
                    .judge_motion_spans(line)
                    .into_iter()
                    .map(|(a, b)| (self.timeline.seconds_at(a), self.timeline.seconds_at(b)))
                    .collect::<Vec<_>>()
            });
            let first = spans.partition_point(|&(_, b)| b <= start);
            for &(a, b) in &spans[first..] {
                if a >= end {
                    break;
                }
                remaining -= (end.min(b) - start.max(a)).max(0.0);
                if remaining < 0.0 {
                    return Err(JudgeError::HoldCheckLimit {
                        limit: MAX_MOVING_HOLD_CHECKS,
                    });
                }
            }
        }
        Ok(())
    }

    /// The same judge with every note's touch area `scale` times as large (D315), as the judge preset's
    /// [`area_scale`](crate::presets::Preset::area_scale) gives it: a touch is near a note when its distance over the
    /// note's `judge_area` times `scale` is at most [`TOUCH_REACH`], and the distance a touch picks notes by shrinks
    /// the same way. A scale that is not a finite number above zero leaves the areas as they are. Give it to a judge
    /// before any input.
    #[must_use]
    pub fn with_area_scale(mut self, scale: f64) -> Self {
        self.area_scale = if scale.is_finite() && scale > 0.0 { scale } else { 1.0 };
        self
    }

    /// How many times as large every note's touch area is.
    #[must_use]
    pub fn area_scale(&self) -> f64 {
        self.area_scale
    }

    /// The same judge with the notes of `kinds` played for the player, as [`super::KeyJudge::with_auto`] does (D290):
    /// a Tap, Drag or Flick is judged Perfect at its time and a Hold Perfect at its end, whatever the touches do, and
    /// touches pass them by and pick other notes. Give it to a judge before any input; notes already judged stay as
    /// they were.
    #[must_use]
    pub fn with_auto(mut self, kinds: AutoKinds) -> Self {
        for index in 0..self.notes.len() {
            let note = self.notes[index];
            let is_auto = match note.kind {
                Kind::Tap => kinds.tap,
                Kind::Hold { .. } => kinds.hold,
                Kind::Drag => kinds.drag,
                Kind::Flick => kinds.flick,
            };
            if note.state != State::Waiting || !is_auto {
                continue;
            }
            self.notes[index].is_auto = true;
            match note.kind {
                Kind::Hold { end } => {
                    self.notes[index].state = State::Holding {
                        is_perfect: true,
                        offset: 0.0,
                        up_since: None,
                    };
                    self.schedule(end, index, Due::End);
                }
                Kind::Tap => {
                    self.notes[index].state = State::Caught;
                    self.schedule(note.time, index, Due::Hit);
                }
                // Drags and Flicks already have a timer at their time.
                Kind::Drag | Kind::Flick => self.notes[index].state = State::Caught,
            }
        }
        self
    }

    /// How many notes are judged: the notes that are not fake.
    pub fn note_count(&self) -> usize {
        self.notes.len()
    }

    /// The judgments made so far, in the order they were made.
    pub fn judgments(&self) -> &[Judgment] {
        &self.judgments
    }

    /// The grade of a ring slide path that became the Drags `points` on a judgment line, as
    /// [`super::KeyJudge::slide_grade`] gives it (D290).
    #[must_use]
    pub fn slide_grade(&self, points: &[ObjectId]) -> Option<crate::ring::Grade> {
        super::slide_grade(&self.judgments, points)
    }

    /// The check points of a ring slide path that became the Drags `points` on a judgment line, as
    /// [`super::KeyJudge::slide_check_points`] gives them (D290).
    #[must_use]
    pub fn slide_check_points(&self, points: &[ObjectId], end_weight: u32) -> Option<Vec<crate::ring::CheckPoint>> {
        super::slide_check_points(&self.judgments, points, end_weight)
    }

    /// The score of the judgments so far.
    pub fn score(&self) -> Score {
        let mut score = Score::new(self.notes.len());
        for judgment in &self.judgments {
            score.add(judgment);
        }
        score
    }

    /// The offsets of the judgments so far that came from a new touch, in the order they were made: Taps and Hold
    /// heads that were hit, and not the Drags and Flicks, whose offset is always 0. These are the Fast/Late samples
    /// for [`crate::calibration::from_offsets`].
    pub fn press_offsets(&self) -> Vec<f64> {
        self.judgments
            .iter()
            .zip(&self.pressed)
            .filter_map(|(judgment, &is_pressed)| judgment.offset.filter(|_| is_pressed))
            .collect()
    }

    /// How many touches are on the screen.
    pub fn touches_down(&self) -> usize {
        self.fingers.len()
    }

    /// When the judge next has something to settle with no new input, or `None` when nothing is pending, as
    /// [`super::KeyJudge::next_event`] says. Lines move, so a host should still advance the judge once a frame while
    /// a touch is down.
    pub fn next_event(&self) -> Option<f64> {
        self.timers.peek().map(|timer| timer.at)
    }

    /// A new touch `id` at song time `at`, at the canvas point `x`, `y` of the chart's lines (`y` up). A touch that
    /// is already down with the same ID is lifted first.
    ///
    /// # Errors
    ///
    /// Returns [`JudgeError::NotFinite`] for a time or position that is not finite and [`JudgeError::InputInThePast`]
    /// for a time before the last input or the last [`TouchJudge::advance`]; the judge is left as it was.
    pub fn touch_down(&mut self, id: u64, at: f64, x: f64, y: f64) -> Result<(), JudgeError> {
        check_point(x, y)?;
        self.settle_before(at)?;
        self.fingers.insert(
            id,
            Finger {
                x,
                y,
                at,
                heading: None,
                is_flicked: false,
            },
        );
        self.click(at, x, y);
        self.check(at);
        Ok(())
    }

    /// Touch `id` moving to the canvas point `x`, `y` at song time `at`. A touch that is not down starts to be held
    /// there without a new touch, as when play picks up again after a pause: it holds Holds and catches Drags, but
    /// hits no Tap or Hold head.
    ///
    /// # Errors
    ///
    /// The same as [`TouchJudge::touch_down`].
    pub fn touch_move(&mut self, id: u64, at: f64, x: f64, y: f64) -> Result<(), JudgeError> {
        check_point(x, y)?;
        self.settle_before(at)?;
        let (width, rate) = (self.width, self.rate);
        let finger = self.fingers.entry(id).or_insert(Finger {
            x,
            y,
            at,
            heading: None,
            is_flicked: false,
        });
        let (dx, dy) = ((x - finger.x) / width, (y - finger.y) / width);
        let length = dx.hypot(dy);
        let seconds = (at - finger.at) / rate;
        if length > 0.0 {
            if finger.heading.is_some() && seconds > 0.0 && length / seconds >= FLICK_SPEED {
                finger.is_flicked = true;
            }
            finger.heading = Some((dx / length, dy / length));
        }
        finger.x = x;
        finger.y = y;
        finger.at = at;
        self.check(at);
        Ok(())
    }

    /// Touch `id` leaving the screen at song time `at`. A touch that is not down is ignored.
    ///
    /// # Errors
    ///
    /// The same as [`TouchJudge::touch_down`], for the time.
    pub fn touch_up(&mut self, id: u64, at: f64) -> Result<(), JudgeError> {
        self.settle_before(at)?;
        self.fingers.remove(&id);
        self.check(at);
        Ok(())
    }

    /// Gives one touch input of a replay to the judge (D289).
    ///
    /// # Errors
    ///
    /// The same as [`TouchJudge::touch_down`].
    pub fn take(&mut self, touch: &Touch) -> Result<(), JudgeError> {
        match *touch {
            Touch::Down { id, at, x, y } => self.touch_down(id, at, x, y),
            Touch::Move { id, at, x, y } => self.touch_move(id, at, x, y),
            Touch::Up { id, at } => self.touch_up(id, at),
        }
    }

    /// Touches that play every judged note Perfect, for VISION's auto play, given as a replay to a judge of the same
    /// chart, such as with [`crate::replay::play_touches`] or one step at a time as the song plays (D289).
    ///
    /// Each note gets a touch of its own, numbered by the note's place in time order, at the canvas point of the note
    /// as its line stands for judgment; the notes that [`TouchJudge::with_auto`] plays get none. A Tap or a Hold head
    /// is touched down at its time; the touch goes up [`AUTO_LIFT`] later from a Tap and at the end of a Hold, and
    /// follows the note every [`AUTO_FOLLOW`] while it holds. A Drag is not touched down, so that its touch picks no
    /// Tap near it: a touch moves onto it at its time, as one held there already, and catches it. A Flick is moved onto
    /// in the same way and then twice more across its line, [`AUTO_FLICK_STEP`] at a time, fast enough to flick it.
    /// Times of [`AUTO_LIFT`], [`AUTO_FOLLOW`] and the flick's moves are real seconds, scaled by the rate.
    ///
    /// # Errors
    ///
    /// Returns [`JudgeError::AutoTouchLimit`] instead of a partial replay when it would exceed
    /// [`MAX_AUTO_TOUCHES`], or [`JudgeError::NotFinite`] for a non-finite event time.
    /// Returns [`JudgeError::TouchResolution`] when successive Hold moves round to the same song time.
    pub fn auto_touches(&self) -> Result<Vec<Touch>, JudgeError> {
        self.generate_touches(MAX_AUTO_TOUCHES)
    }

    fn generate_touches(&self, limit: usize) -> Result<Vec<Touch>, JudgeError> {
        let mut touches = AutoTouches::new(limit);
        for (index, &note) in self.notes.iter().enumerate().filter(|(_, note)| !note.is_auto) {
            let id = index as u64;
            let point = |at: f64, across: f64| {
                let pose = self.pose(note, at);
                let (x, y) = pose.point_along(note.x);
                let (sin, cos) = pose.rotation.to_radians().sin_cos();
                (x + across * sin, y + across * cos)
            };
            let lift = note.time + self.window(AUTO_LIFT);
            let (x, y) = point(note.time, 0.0);
            match note.kind {
                Kind::Tap => {
                    touches.push(Touch::Down {
                        id,
                        at: note.time,
                        x,
                        y,
                    })?;
                    touches.push(Touch::Up { id, at: lift })?;
                }
                Kind::Hold { end } => {
                    touches.push(Touch::Down {
                        id,
                        at: note.time,
                        x,
                        y,
                    })?;
                    let step = self.window(AUTO_FOLLOW);
                    let mut previous = note.time;
                    let mut count = 1.0_f64;
                    loop {
                        let at = note.time + count * step;
                        if at >= end {
                            break;
                        }
                        if at <= previous {
                            return Err(JudgeError::TouchResolution);
                        }
                        previous = at;
                        let (x, y) = point(at, 0.0);
                        touches.push(Touch::Move { id, at, x, y })?;
                        // While the line stands still the touch stays (D291), and moves again one step before the
                        // line does, so that how fast it then moves is measured over one step as before.
                        let still = ((self.still_until(note.line, at) - note.time) / step).floor() - 1.0;
                        count = if still > count + 1.0 { still } else { count + 1.0 };
                    }
                    touches.push(Touch::Up { id, at: end })?;
                }
                Kind::Drag => {
                    touches.push(Touch::Move {
                        id,
                        at: note.time,
                        x,
                        y,
                    })?;
                    touches.push(Touch::Up { id, at: lift })?;
                }
                Kind::Flick => {
                    touches.push(Touch::Move {
                        id,
                        at: note.time,
                        x,
                        y,
                    })?;
                    for count in 1..=2_u32 {
                        let at = note.time + f64::from(count) * self.window(AUTO_FLICK_INTERVAL);
                        let (x, y) = point(at, f64::from(count) * AUTO_FLICK_STEP * self.width);
                        touches.push(Touch::Move { id, at, x, y })?;
                    }
                    touches.push(Touch::Up { id, at: lift })?;
                }
            }
        }
        Ok(touches.finish())
    }

    /// Settles everything that happened before song time `now`. Calling it is optional between inputs; it only makes
    /// judgments appear sooner.
    pub fn advance(&mut self, now: f64) {
        if now.is_finite() && now > self.reached {
            self.run_before(now);
            self.reached = now;
        }
    }

    /// Settles the rest of the chart, as if playback went on with the touches where they are.
    pub fn finish(&mut self) {
        self.run_before(f64::INFINITY);
    }

    /// The span of `limit` real seconds in song seconds.
    fn window(&self, limit: f64) -> f64 {
        limit * self.rate
    }

    fn schedule(&mut self, at: f64, note: usize, due: Due) {
        self.timers_made += 1;
        self.timers.push(Timer {
            at,
            order: self.timers_made,
            note,
            due,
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
        self.run_before(at);
        self.reached = at;
        self.settled = self.settled.max(at);
        Ok(())
    }

    /// Runs the timers and the grid of checks before song time `now`, in time order, timers first at the same time.
    fn run_before(&mut self, now: f64) {
        loop {
            let timer = self.timers.peek().map_or(f64::INFINITY, |timer| timer.at);
            let grid = self.next_check();
            if timer.min(grid) >= now {
                break;
            }
            if timer <= grid {
                if let Some(timer) = self.timers.pop() {
                    self.run(timer);
                }
            } else {
                self.check(grid);
            }
        }
    }

    /// The next time on the grid of checks after the last check, at or after the last input or timer, that may change
    /// something, or infinity while no touch is down or once nothing can be judged any more.
    ///
    /// Points of the grid where a check would change nothing are left out (D291), so that a touch held on a line
    /// standing still costs nothing however long it stays: checks are needed only while a line that a Hold or a
    /// Drag in its window is on moves, while a flicked touch may pick a Drag or Flick, and when what a check would
    /// find differs from the state of a Hold or Drag. Timers and inputs come in between in time order, and the
    /// state is the same at every point left out, so the judgments are the same as with every point checked.
    fn next_check(&self) -> f64 {
        if self.fingers.is_empty() || self.checked >= self.last {
            return f64::INFINITY;
        }
        let step = self.window(CHECK_INTERVAL);
        let mut next = lattice_at_or_after(self.settled, step);
        if next <= self.checked {
            next = ((self.checked / step).floor() + 1.0) * step;
            if next <= self.checked {
                // One grid interval may be smaller than the spacing of representable song times.
                next = (next + step).max(self.checked.next_up());
            }
        }
        #[cfg(test)]
        if self.is_dense {
            return next;
        }
        let busy = self.busy_from(next);
        if busy <= next {
            return next;
        }
        // One point early, so that rounding between song seconds and beats never leaves out a check that counts.
        lattice_at_or_after(busy - step, step).max(next)
    }

    /// The earliest song time from `from` on at which a check of the touches may change something, as things stand.
    fn busy_from(&self, from: f64) -> f64 {
        let mut busy = f64::INFINITY;
        let bad = self.window(self.limits.bad);
        if self.fingers.values().any(|finger| finger.is_flicked) {
            // A flicked touch may pick a Drag or Flick as soon as one comes into what a touch picks among.
            let reach = self.window(self.limits.bad + beyond_edge(TOUCH_REACH));
            let first = self.notes.partition_point(|note| note.time < from - bad);
            let candidate = self.notes[first..].iter().find(|note| {
                !note.is_auto
                    && matches!(note.state, State::Waiting | State::Caught)
                    && matches!(note.kind, Kind::Drag | Kind::Flick)
            });
            if let Some(note) = candidate {
                busy = busy.min(note.time - reach);
            }
        }
        for &index in &self.holding {
            let note = self.notes[index];
            let State::Holding { up_since, .. } = note.state else {
                continue;
            };
            let safe_from = self.safe_from(note);
            if from >= safe_from {
                continue;
            }
            if self.is_held(note, from) != up_since.is_none() {
                return from;
            }
            let still = self.still_until(note.line, from);
            if still < safe_from {
                busy = busy.min(still);
            }
        }
        let first = self.drags.partition_point(|&index| self.notes[index].time < from - bad);
        for &index in &self.drags[first..] {
            let note = self.notes[index];
            if note.state != State::Waiting {
                continue;
            }
            if note.time > from + bad {
                // Its window opens with a timer; until then it is not checked.
                busy = busy.min(note.time - bad);
                break;
            }
            if self.is_held(note, from) {
                return from;
            }
            busy = busy.min(self.still_until(note.line, from));
        }
        busy
    }

    /// The song time from `at` on until which the line `line` stands still for judgment: `at` while it moves, and
    /// infinity when it never moves again.
    fn still_until(&self, line: usize, at: f64) -> f64 {
        let Some(poser) = &self.poser else {
            return f64::INFINITY;
        };
        let Some(beat) = self.pose_beat(at) else {
            return at;
        };
        match poser.judge_pose_still_until(line, beat) {
            None => f64::INFINITY,
            Some(until) if until <= beat => at,
            Some(until) => self.timeline.seconds_at(until).max(at),
        }
    }

    fn run(&mut self, timer: Timer) {
        self.settled = self.settled.max(timer.at);
        let note = self.notes[timer.note];
        match (timer.due, note.state) {
            (Due::Open, State::Waiting) if self.is_held(note, timer.at) => self.catch(timer.note, timer.at),
            (Due::Hit, State::Caught) => self.judge(timer.note, Grade::Perfect, timer.at, Some(0.0)),
            (Due::Miss, State::Waiting) => self.judge(timer.note, Grade::Miss, timer.at, None),
            (
                Due::Release,
                State::Holding {
                    up_since: Some(up_since),
                    ..
                },
            ) if up_since + self.limits.release_tolerance == timer.at && timer.at < self.safe_from(note) => {
                if self.is_held(note, timer.at) {
                    self.set_up_since(timer.note, None);
                } else {
                    self.judge(timer.note, Grade::Miss, timer.at, None);
                }
            }
            (Due::End, State::Holding { is_perfect, offset, .. }) => {
                let grade = if is_perfect { Grade::Perfect } else { Grade::Good };
                self.judge(timer.note, grade, timer.at, Some(offset));
            }
            _ => {}
        }
    }

    /// When a Hold can no longer break: the last [`Limits::bad`] before its end.
    fn safe_from(&self, note: Note) -> f64 {
        match note.kind {
            Kind::Hold { end } => end - self.window(self.limits.bad),
            _ => f64::NEG_INFINITY,
        }
    }

    /// Both pose and stillness must query the same beat. A decimal such as 1e-200 has a denominator too large
    /// for a Rational, even on a line that never moves. Fall back to the preceding representable fraction in
    /// that range, so a check before beat zero stays before zero. At the other extreme, large floats are integral.
    fn pose_beat(&self, at: f64) -> Option<Rational> {
        let beat = self.timeline.beat_at(at);
        if !beat.is_finite() {
            return None;
        }
        Rational::from_f64_decimal(beat)
            .or_else(|_| {
                if beat.abs() < 1.0 {
                    Rational::new((beat * i128::MAX as f64).floor() as i128, i128::MAX)
                } else {
                    Rational::new(beat as i128, 1)
                }
            })
            .ok()
    }

    /// Where the line of `note` stands for judgment at song time `at`.
    fn pose(&self, note: Note, at: f64) -> LinePose {
        let beat = self.pose_beat(at);
        match (&self.poser, beat) {
            (Some(poser), Some(beat)) => poser.judge_pose(note.line, beat),
            _ => LinePose::default(),
        }
    }

    /// How far the canvas point `x`, `y` is from `note` along its line at song time `at`, as a share of the canvas
    /// width over the note's `judge_area` and the judge's area scale.
    fn distance(&self, note: Note, at: f64, x: f64, y: f64) -> f64 {
        let along = self.pose(note, at).local(x, y).0;
        let distance = (note.x - along).abs() / self.width / (note.area * self.area_scale);
        if distance.is_nan() { f64::INFINITY } else { distance }
    }

    /// Whether any touch is near `note` at song time `at`.
    fn is_held(&self, note: Note, at: f64) -> bool {
        self.fingers
            .values()
            .any(|finger| self.distance(note, at, finger.x, finger.y) <= TOUCH_REACH)
    }

    /// The note that a touch at the canvas point `x`, `y` at song time `at` picks, with its time difference as the
    /// rules count it: among every note when `is_click`, and among the Drags and Flicks otherwise.
    fn pick(&self, at: f64, x: f64, y: f64, is_click: bool) -> Option<(usize, f64)> {
        let mut bound = self.limits.bad + beyond_edge(TOUCH_REACH);
        let mut picked = None;
        let first = self
            .notes
            .partition_point(|note| note.time < at - self.window(self.limits.bad));
        for (index, note) in self.notes.iter().enumerate().skip(first) {
            let difference = (note.time - at) / self.rate;
            if difference >= bound {
                break;
            }
            if note.is_auto
                || !matches!(note.state, State::Waiting | State::Caught)
                || (!is_click && matches!(note.kind, Kind::Tap | Kind::Hold { .. }))
            {
                continue;
            }
            let difference = if difference < 0.0 {
                (difference + LATE_ALLOWANCE).min(0.0).abs()
            } else {
                difference
            };
            let distance = self.distance(*note, at, x, y);
            let limit = if note.kind == Kind::Tap {
                self.limits.bad
            } else {
                self.limits.good
            };
            if distance > TOUCH_REACH || difference > limit {
                continue;
            }
            let ranked = match note.kind {
                Kind::Drag | Kind::Flick => difference + self.limits.good,
                _ => difference,
            };
            let key = ranked + beyond_edge(distance);
            if key < bound {
                bound = key;
                picked = Some((index, difference));
            }
        }
        picked
    }

    /// A new touch at the canvas point `x`, `y` at song time `at` plays the note it picks.
    fn click(&mut self, at: f64, x: f64, y: f64) {
        let Some((index, difference)) = self.pick(at, x, y, true) else {
            return;
        };
        let note = self.notes[index];
        let offset = (at - note.time) / self.rate;
        match note.kind {
            Kind::Tap => {
                let grade = if difference <= self.limits.perfect {
                    Grade::Perfect
                } else if difference <= self.limits.good {
                    Grade::Good
                } else {
                    Grade::Bad
                };
                self.judge(index, grade, at, Some(offset));
            }
            Kind::Hold { end } => {
                self.notes[index].state = State::Holding {
                    is_perfect: difference <= self.limits.perfect,
                    offset,
                    up_since: None,
                };
                self.holding.push(index);
                self.schedule(end, index, Due::End);
            }
            // A touch that picks a Drag or a Flick plays nothing.
            Kind::Drag | Kind::Flick => {}
        }
    }

    /// Checks the touches against the lines as they stand at song time `at`: flicks, Holds and Drags.
    fn check(&mut self, at: f64) {
        self.checked = self.checked.max(at);
        #[cfg(test)]
        {
            self.checks += 1;
        }
        let flicked: Vec<(u64, Finger)> = self
            .fingers
            .iter()
            .filter(|(_, finger)| finger.is_flicked)
            .map(|(&id, &finger)| (id, finger))
            .collect();
        for (id, finger) in flicked {
            if let Some((index, _)) = self.pick(at, finger.x, finger.y, false)
                && self.notes[index].kind == Kind::Flick
            {
                if self.notes[index].state == State::Waiting {
                    self.catch(index, at);
                }
                if let Some(finger) = self.fingers.get_mut(&id) {
                    finger.is_flicked = false;
                }
            }
        }
        for position in 0..self.holding.len() {
            let Some(&index) = self.holding.get(position) else {
                break;
            };
            let note = self.notes[index];
            let State::Holding { up_since, .. } = note.state else {
                continue;
            };
            if at >= self.safe_from(note) {
                continue;
            }
            if self.is_held(note, at) {
                self.set_up_since(index, None);
            } else if up_since.is_none() {
                self.set_up_since(index, Some(at));
                self.schedule(at + self.limits.release_tolerance, index, Due::Release);
            }
        }
        let bad = self.window(self.limits.bad);
        let first = self.drags.partition_point(|&index| self.notes[index].time < at - bad);
        let last = self.drags.partition_point(|&index| self.notes[index].time <= at + bad);
        for position in first..last {
            let index = self.drags[position];
            let note = self.notes[index];
            if note.state == State::Waiting && self.is_held(note, at) {
                self.catch(index, at);
            }
        }
    }

    fn set_up_since(&mut self, index: usize, at: Option<f64>) {
        if let State::Holding { up_since, .. } = &mut self.notes[index].state {
            *up_since = at;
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
        self.pressed
            .push(offset.is_some() && !note.is_auto && matches!(note.kind, Kind::Tap | Kind::Hold { .. }));
        self.judgments.push(Judgment {
            id: note.id,
            line: note.line,
            grade,
            at,
            offset,
        });
    }
}

/// How many seconds a touch `distance` from a note adds when it picks a note, for being beyond the note's edge.
fn beyond_edge(distance: f64) -> f64 {
    (distance / NOTE_HALF_WIDTH - 1.0).max(0.0) * DISTANCE_PENALTY
}

/// The first point of the grid of `step` at or after `at`.
fn lattice_at_or_after(at: f64, step: f64) -> f64 {
    let mut point = (at / step).ceil() * step;
    if !point.is_finite() {
        // With a finite time and a quotient too large for f64, the grid is finer than one representable step.
        return at;
    }
    if point < at {
        point += step;
    }
    point
}

fn check_point(x: f64, y: f64) -> Result<(), JudgeError> {
    match [x, y].into_iter().find(|value| !value.is_finite()) {
        Some(value) => Err(JudgeError::NotFinite(value)),
        None => Ok(()),
    }
}

#[cfg(test)]
mod tests;
