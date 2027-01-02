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
//! The windows are in real seconds, so at half speed they cover half as much song time. Fake notes are not judged.
//! Ring charts have no judgment lines; convert them first.
//!
//! [`KeyJudge::with_zones`] makes the zone mode of VISION from the same rules: the screen is split into strips of
//! equal width from left to right, each note belongs to the strip where it meets its line at its time, and the keys
//! of each strip play only its notes, each strip as one full-screen judge of its own.
//!
//! [`KeyJudge::with_custom_zones`] lets the caller give each note its zone, for the custom mode or for the
//! original-key mode, where a chart converted from a ring keeps the keys of its source notes. A note may also be of
//! any zone: the earliest one is hit by a press that hits nothing in its own zone, and any key catches and holds it.
//!
//! [`KeyJudge::with_auto`] plays chosen kinds of notes for the player, as VISION's auto handling of chosen note
//! kinds (D279): they are judged Perfect at their time, or a Hold at its end, whatever the keys do.
//!
//! [`TouchJudge`] judges touches on the screen instead of keys, as Phira's touch judgment does (D286): see
//! [`touch`].

pub mod touch;

pub use touch::TouchJudge;

use std::cmp::Ordering;
use std::collections::{BinaryHeap, HashMap};

use urg_playback::Timeline;
use urg_urc::animation::Poser;
use urg_urc::line::{LineNote, LineNoteKind};
use urg_urc::{Chart, ObjectId};

use crate::JudgeError;

/// The most zones a screen can be split into.
pub const MAX_ZONES: u8 = 16;

/// How long [`KeyJudge::auto_inputs`] keeps a key down for a Tap, in real seconds.
const AUTO_TAP_LENGTH: f64 = 0.03;

/// The kinds of notes [`KeyJudge::with_auto`] and [`TouchJudge::with_auto`] play for the player. In JSON each kind is a
/// `true` or `false` field, and a kind left out is played by the player, such as `{"drag": true, "flick": true}`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct AutoKinds {
    /// Taps.
    pub tap: bool,
    /// Holds, head and body.
    pub hold: bool,
    /// Drags.
    pub drag: bool,
    /// Flicks.
    pub flick: bool,
}

impl AutoKinds {
    /// No kind: the player plays every note.
    pub const NONE: Self = Self {
        tap: false,
        hold: false,
        drag: false,
        flick: false,
    };

    /// Whether no kind is played for the player.
    pub const fn is_none(&self) -> bool {
        !(self.tap || self.hold || self.drag || self.flick)
    }

    const fn has(&self, kind: Kind) -> bool {
        match kind {
            Kind::Tap => self.tap,
            Kind::Hold { .. } => self.hold,
            Kind::Drag => self.drag,
            Kind::Flick => self.flick,
        }
    }
}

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

    /// Whether every limit is a finite number of seconds, none below zero, with the Perfect window inside the Good
    /// window and that inside the Bad window.
    #[must_use]
    pub fn is_valid(&self) -> bool {
        let all = [self.perfect, self.good, self.bad, self.release_tolerance];
        all.iter().all(|limit| limit.is_finite() && *limit >= 0.0) && self.perfect <= self.good && self.good <= self.bad
    }

    /// These limits with the Perfect, Good and Bad windows `factor` times as wide, to loosen or tighten the judge.
    /// The release tolerance stays, because it is how long a key may be lifted rather than how far a press may miss.
    #[must_use]
    pub fn scaled(self, factor: f64) -> Self {
        Self {
            perfect: self.perfect * factor,
            good: self.good * factor,
            bad: self.bad * factor,
            ..self
        }
    }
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

impl Grade {
    /// The grade's name in the JSON of the CLI and the web library: `perfect`, `good`, `bad` or `miss`.
    pub const fn name(self) -> &'static str {
        match self {
            Self::Perfect => "perfect",
            Self::Good => "good",
            Self::Bad => "bad",
            Self::Miss => "miss",
        }
    }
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

impl Kind {
    fn timed(note: &LineNote, timeline: &Timeline) -> (f64, Self) {
        let time = timeline.seconds_at(note.beat);
        let kind = match note.kind {
            LineNoteKind::Tap => Self::Tap,
            LineNoteKind::Drag => Self::Drag,
            LineNoteKind::Flick => Self::Flick,
            LineNoteKind::Hold => Self::Hold {
                end: timeline.seconds_at(note.end_beat).max(time),
            },
        };
        (time, kind)
    }
}

pub(crate) fn demo_hits(chart: &Chart) -> Vec<crate::demo::Hit> {
    let timeline = Timeline::from_timing(&chart.timing);
    let mut hits = Vec::new();
    for (line, judge_line) in chart.lines.iter().flat_map(|field| &field.lines).enumerate() {
        for note in judge_line.notes.iter().filter(|note| !note.is_fake) {
            let (start, kind) = Kind::timed(note, &timeline);
            hits.push(crate::demo::Hit {
                id: note.id,
                start,
                at: if let Kind::Hold { end } = kind { end } else { start },
                target: crate::demo::Target::Line { line, kind: note.kind },
            });
        }
    }
    hits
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
    zone: usize,
    kind: Kind,
    time: f64,
    state: State,
    /// Played for the player by [`KeyJudge::with_auto`].
    is_auto: bool,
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
    /// The Taps and Holds of each zone, and last those of any zone, in order. Judging is always in this order, so those
    /// before `next_head` are all judged.
    heads: Vec<Vec<usize>>,
    next_head: Vec<usize>,
    /// The Drags and Flicks of each zone and of any zone in order, for finding the ones a new press catches.
    moving: Vec<Vec<usize>>,
    /// Holds whose head was hit and that are not judged yet.
    holding: Vec<usize>,
    timers: BinaryHeap<Timer>,
    timers_made: u64,
    /// How many keys of each zone are down.
    keys_down: Vec<u32>,
    reached: f64,
    rate: f64,
    limits: Limits,
    judgments: Vec<Judgment>,
    /// For each judgment, whether it came from a press rather than a held key or a miss.
    pressed: Vec<bool>,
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
    /// Returns [`JudgeError::InvalidRate`] when `rate` is not a finite number above zero, and
    /// [`JudgeError::InvalidLimits`] when [`Limits::is_valid`] is false.
    pub fn with_limits(chart: &Chart, rate: f64, limits: Limits) -> Result<Self, JudgeError> {
        Self::with_zones(chart, rate, limits, 1)
    }

    /// A judge for the zone mode, with the screen split into `zones` strips of equal width, numbered from 0 on the
    /// left. A note belongs to the strip where it meets its line at its time; notes off the screen belong to the
    /// strip at that edge. Each strip is judged as the full-screen mode judges the whole screen, with its own keys:
    /// [`KeyJudge::press_zone`] and the other zone inputs say which strip a key plays. One zone is the full-screen
    /// mode.
    ///
    /// # Errors
    ///
    /// Returns [`JudgeError::InvalidRate`] when `rate` is not a finite number above zero,
    /// [`JudgeError::InvalidLimits`] when [`Limits::is_valid`] is false and [`JudgeError::InvalidZones`] when `zones`
    /// is not from 1 to [`MAX_ZONES`].
    pub fn with_zones(chart: &Chart, rate: f64, limits: Limits, zones: u8) -> Result<Self, JudgeError> {
        if !(1..=MAX_ZONES).contains(&zones) {
            return Err(JudgeError::InvalidZones(zones));
        }
        let poser = chart.lines.as_ref().filter(|_| zones > 1).map(Poser::new);
        let width = chart.lines.as_ref().map_or(1.0, |lines| lines.canvas_width);
        let count = f64::from(zones);
        Self::with_custom_zones(chart, rate, limits, zones, |line, note| {
            let Some(poser) = &poser else {
                return Some(0);
            };
            let x = poser.judge_pose(line, note.beat).point_along(note.position_x).0;
            let place = ((x / width + 0.5) * count).floor();
            Some(if place.is_finite() {
                // The cast saturates at 0 and 255, and the strips end at the edges.
                (place as u8).min(zones - 1)
            } else {
                0
            })
        })
    }

    /// A judge with zones that `zone_of` picks: it is given the index of each judged note's line and the note, and
    /// returns the zone of the note, from 0 to one less than `zones`, or `None` for a note that a key of any zone
    /// plays. This is the custom mode of VISION, where the player marks out the zones, or any other way of giving
    /// notes to keys, such as the keys of the chart a judgment-line chart was converted from. Each zone is judged as
    /// [`KeyJudge::with_zones`] judges a strip. A press that hits no Tap or Hold head of its zone tries the earliest
    /// one of any zone; keys of every zone catch the Drags and Flicks of any zone and hold its Holds.
    ///
    /// # Errors
    ///
    /// Returns [`JudgeError::InvalidRate`] when `rate` is not a finite number above zero,
    /// [`JudgeError::InvalidLimits`] when [`Limits::is_valid`] is false,
    /// [`JudgeError::InvalidZones`] when `zones` is not from 1 to [`MAX_ZONES`] and [`JudgeError::InvalidZone`] when
    /// `zone_of` returns a zone outside them.
    pub fn with_custom_zones(
        chart: &Chart,
        rate: f64,
        limits: Limits,
        zones: u8,
        mut zone_of: impl FnMut(usize, &LineNote) -> Option<u8>,
    ) -> Result<Self, JudgeError> {
        if !rate.is_finite() || rate <= 0.0 {
            return Err(JudgeError::InvalidRate(rate));
        }
        if !limits.is_valid() {
            return Err(JudgeError::InvalidLimits);
        }
        if !(1..=MAX_ZONES).contains(&zones) {
            return Err(JudgeError::InvalidZones(zones));
        }
        let zones = usize::from(zones);
        let timeline = Timeline::from_timing(&chart.timing);
        let mut notes = Vec::new();
        if let Some(playfield) = &chart.lines {
            for (line, judge_line) in playfield.lines.iter().enumerate() {
                for note in judge_line.notes.iter().filter(|note| !note.is_fake) {
                    let zone = match zone_of(line, note) {
                        Some(zone) if usize::from(zone) >= zones => {
                            return Err(JudgeError::InvalidZone {
                                zone: usize::from(zone),
                                zones,
                            });
                        }
                        Some(zone) => usize::from(zone),
                        None => zones,
                    };
                    let (time, kind) = Kind::timed(note, &timeline);
                    notes.push(Note {
                        id: note.id,
                        line,
                        zone,
                        kind,
                        time,
                        state: State::Waiting,
                        is_auto: false,
                    });
                }
            }
        }
        // A stable sort keeps line order, then the order within each line, for notes at the same time.
        notes.sort_by(|a, b| a.time.total_cmp(&b.time));
        let mut judge = Self {
            heads: vec![Vec::new(); zones + 1],
            next_head: vec![0; zones + 1],
            moving: vec![Vec::new(); zones + 1],
            holding: Vec::new(),
            timers: BinaryHeap::new(),
            timers_made: 0,
            keys_down: vec![0; zones],
            reached: f64::NEG_INFINITY,
            rate,
            limits,
            judgments: Vec::with_capacity(notes.len()),
            pressed: Vec::with_capacity(notes.len()),
            notes,
        };
        let bad = judge.window(limits.bad);
        for index in 0..judge.notes.len() {
            let note = judge.notes[index];
            match note.kind {
                Kind::Tap | Kind::Hold { .. } => judge.heads[note.zone].push(index),
                Kind::Drag | Kind::Flick => {
                    judge.moving[note.zone].push(index);
                    judge.schedule(note.time - bad, index, TimerKind::Open);
                    judge.schedule(note.time, index, TimerKind::Hit);
                }
            }
            judge.schedule(note.time + bad, index, TimerKind::Miss);
        }
        Ok(judge)
    }

    /// The same judge with the notes of `kinds` played for the player: a Tap, Drag or Flick is judged Perfect at its
    /// time and a Hold Perfect at its end, whatever the keys do, and presses go past them to the next note. Give it
    /// to a judge before any input; notes already judged stay as they were.
    #[must_use]
    pub fn with_auto(mut self, kinds: AutoKinds) -> Self {
        for index in 0..self.notes.len() {
            let note = self.notes[index];
            if note.state != State::Waiting || !kinds.has(note.kind) {
                continue;
            }
            self.notes[index].is_auto = true;
            match note.kind {
                Kind::Hold { end } => {
                    self.notes[index].state = State::Holding {
                        is_perfect: true,
                        offset: 0.0,
                        released: None,
                    };
                    self.schedule(end, index, TimerKind::End);
                }
                Kind::Tap => {
                    self.notes[index].state = State::Caught;
                    self.schedule(note.time, index, TimerKind::Hit);
                }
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

    /// The grade of a ring slide path that became the Drags `points` on a judgment line, as the source chart grades
    /// it ([`crate::ring::Grade::of_check_points`]): a point is hit when it was judged anything but a Miss. `None`
    /// until every point is judged, or when a point is not a note of this judge.
    #[must_use]
    pub fn slide_grade(&self, points: &[ObjectId]) -> Option<crate::ring::Grade> {
        slide_grade(&self.judgments, points)
    }

    /// The check points of a ring slide path that became the Drags `points` on a judgment line, for
    /// [`crate::ring::Score::add_check_points`]: a point that was judged anything but a Miss is a Critical Perfect,
    /// as in [`Self::slide_grade`], and the ends weigh `end_weight` ([`crate::ring::check_point_weights`]). `None`
    /// until every point is judged, or when a point is not a note of this judge.
    #[must_use]
    pub fn slide_check_points(&self, points: &[ObjectId], end_weight: u32) -> Option<Vec<crate::ring::CheckPoint>> {
        slide_check_points(&self.judgments, points, end_weight)
    }

    /// The offsets of the judgments so far that came from a press, in the order they were made: Taps and Hold heads
    /// that were hit, and not the Drags and Flicks that a held key caught, whose offset is always 0. These are the
    /// Fast/Late samples for [`crate::calibration::from_offsets`].
    pub fn press_offsets(&self) -> Vec<f64> {
        self.judgments
            .iter()
            .zip(&self.pressed)
            .filter_map(|(judgment, &is_pressed)| judgment.offset.filter(|_| is_pressed))
            .collect()
    }

    /// The Holds held down now, not yet judged or let go, in the order they were pressed: each with its ID, whether
    /// it was pressed within the Perfect window, and how far the press was from the note in real seconds, negative
    /// when early. A drawing of the run shows these being held (D327).
    pub fn holding(&self) -> impl Iterator<Item = (ObjectId, bool, f64)> + '_ {
        self.holding.iter().filter_map(|&index| match self.notes[index].state {
            State::Holding {
                is_perfect,
                offset,
                released: None,
            } => Some((self.notes[index].id, is_perfect, offset)),
            _ => None,
        })
    }

    /// How many keys are down, in all zones.
    pub fn keys_down(&self) -> u32 {
        self.keys_down.iter().sum()
    }

    /// How many zones the screen is split into: 1 in the full-screen mode.
    pub fn zone_count(&self) -> usize {
        self.keys_down.len()
    }

    /// Inputs that play every judged note Perfect, for VISION's auto play, given as a replay to a judge made the same
    /// way, such as with [`crate::replay::play`] into a new judge or one step at a time as the song plays.
    ///
    /// Each zone that has notes gets a key that goes down before the first note of the chart, far enough that the
    /// press hits nothing, and stays down until after the last one: it catches every Drag and Flick and holds every
    /// Hold. Each Tap and Hold head gets a press of another key of its zone at its time; the key goes up soon after a
    /// Tap and at the end of a Hold. A head of any zone is pressed in a zone with no head of its own within reach, or
    /// in zone 0. Notes that [`KeyJudge::with_auto`] plays get no press of their own.
    #[must_use]
    pub fn auto_inputs(&self) -> Vec<crate::replay::Input> {
        use crate::replay::Input;
        // How far a press reaches, and how long a Tap's key stays down, in song seconds.
        let reach = self.limits.bad * self.rate;
        let tap_length = AUTO_TAP_LENGTH * self.rate;
        let count = self.zone_count();
        let has_head_near = |zone: usize, time: f64| {
            let heads = &self.heads[zone];
            let from = heads.partition_point(|&index| self.notes[index].time < time - reach);
            heads[from..]
                .iter()
                .take_while(|&&index| self.notes[index].time <= time + reach)
                .any(|&index| !self.notes[index].is_auto)
        };
        let mut is_used = vec![false; count];
        let mut span: Option<(f64, f64)> = None;
        let mut inputs: Vec<Input> = Vec::new();
        for note in self.notes.iter().filter(|note| !note.is_auto) {
            let zone = if note.zone < count {
                note.zone
            } else if matches!(note.kind, Kind::Tap | Kind::Hold { .. }) {
                (0..count).find(|&zone| !has_head_near(zone, note.time)).unwrap_or(0)
            } else {
                0
            };
            let end = match note.kind {
                Kind::Tap => note.time + tap_length,
                Kind::Hold { end } => end,
                Kind::Drag | Kind::Flick => note.time,
            };
            if matches!(note.kind, Kind::Tap | Kind::Hold { .. }) {
                inputs.push(Input::Press {
                    key: zone,
                    at: note.time,
                });
                inputs.push(Input::Release { key: zone, at: end });
            }
            is_used[zone] = true;
            let span = span.get_or_insert((note.time, end));
            span.0 = span.0.min(note.time);
            span.1 = span.1.max(end);
        }
        if let Some((first, last)) = span {
            // Far from zero a reach of a fraction of a second can be lost to rounding, so the key still goes down
            // before the first note and up after the last.
            let down = (first - reach - tap_length).min(first.next_down());
            let up = (last + reach).max(last.next_up());
            for zone in (0..count).filter(|&zone| is_used[zone]) {
                inputs.push(Input::Press { key: zone, at: down });
                inputs.push(Input::Release { key: zone, at: up });
            }
        }
        // A stable sort keeps a press before the release of a key at the same time.
        inputs.sort_by(|a, b| a.at().total_cmp(&b.at()));
        inputs
    }

    /// The zone of each judged note, by its ID, in time order: `None` for a note of any zone.
    pub fn zones(&self) -> impl Iterator<Item = (ObjectId, Option<usize>)> + '_ {
        let count = self.zone_count();
        self.notes
            .iter()
            .map(move |note| (note.id, (note.zone < count).then_some(note.zone)))
    }

    /// The score of the judgments so far.
    pub fn score(&self) -> Score {
        let mut score = Score::new(self.notes.len());
        for judgment in &self.judgments {
            score.add(judgment);
        }
        score
    }

    /// A new key press at song time `at`, in zone 0, which is the whole screen in the full-screen mode. A key that
    /// repeats while held is not a new press.
    ///
    /// # Errors
    ///
    /// Returns [`JudgeError::NotFinite`] for a time that is not finite and [`JudgeError::InputInThePast`] for a time
    /// before the last input or the last [`KeyJudge::advance`]; the judge is left as it was.
    pub fn press(&mut self, at: f64) -> Result<(), JudgeError> {
        self.press_zone(0, at)
    }

    /// A key going up at song time `at`, in zone 0. Going up with no key down is ignored.
    ///
    /// # Errors
    ///
    /// The same as [`KeyJudge::press`].
    pub fn release(&mut self, at: f64) -> Result<(), JudgeError> {
        self.release_zone(0, at)
    }

    /// Sets how many keys are down at song time `at`, as when play picks up again after a pause, in zone 0; in the
    /// zone mode no key of the other zones is down after it.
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
        self.hold_zone_keys(at, &[count])
    }

    /// A new key press of zone `zone` at song time `at`: it tries the earliest unjudged Tap or Hold head of that zone
    /// and catches the Drags and Flicks of that zone within reach.
    ///
    /// # Errors
    ///
    /// Returns [`JudgeError::InvalidZone`] for a zone the screen does not have, and otherwise the errors of
    /// [`KeyJudge::press`].
    pub fn press_zone(&mut self, zone: usize, at: f64) -> Result<(), JudgeError> {
        self.check_zone(zone)?;
        self.settle_before(at)?;
        let any = self.zone_count();
        let was_down = self.keys_down() > 0;
        self.keys_down[zone] = self.keys_down[zone].saturating_add(1);
        self.catch_holds(zone);
        if !was_down {
            self.catch_holds(any);
        }
        if !self.hit_head(zone, at) {
            self.hit_head(any, at);
        }
        self.catch_moving(zone, at);
        self.catch_moving(any, at);
        Ok(())
    }

    /// A key of zone `zone` going up at song time `at`. Going up with no key of the zone down is ignored.
    ///
    /// # Errors
    ///
    /// The same as [`KeyJudge::press_zone`].
    pub fn release_zone(&mut self, zone: usize, at: f64) -> Result<(), JudgeError> {
        self.check_zone(zone)?;
        self.settle_before(at)?;
        let was_down = self.keys_down[zone] > 0;
        self.keys_down[zone] = self.keys_down[zone].saturating_sub(1);
        if was_down && self.keys_down[zone] == 0 {
            self.let_go(zone, at);
            if self.keys_down() == 0 {
                self.let_go(self.zone_count(), at);
            }
        }
        Ok(())
    }

    /// Sets how many keys of each zone are down at song time `at`, as [`KeyJudge::hold_keys`] does for one zone;
    /// zones after the end of `counts` have none down.
    ///
    /// # Errors
    ///
    /// Returns [`JudgeError::InvalidZone`] when `counts` names more zones than the screen has, and otherwise the
    /// errors of [`KeyJudge::press`].
    pub fn hold_zone_keys(&mut self, at: f64, counts: &[u32]) -> Result<(), JudgeError> {
        if counts.len() > self.zone_count() {
            return Err(JudgeError::InvalidZone {
                zone: counts.len() - 1,
                zones: self.zone_count(),
            });
        }
        self.settle_before(at)?;
        let any = self.zone_count();
        let was_any_down = self.keys_down() > 0;
        for zone in 0..any {
            let count = counts.get(zone).copied().unwrap_or(0);
            let was_down = self.keys_down[zone] > 0;
            self.keys_down[zone] = count;
            if count == 0 && was_down {
                self.let_go(zone, at);
            } else if count > 0 && !was_down {
                self.catch_holds(zone);
                self.catch_moving(zone, at);
            }
        }
        let is_any_down = self.keys_down() > 0;
        if was_any_down && !is_any_down {
            self.let_go(any, at);
        } else if is_any_down && !was_any_down {
            self.catch_holds(any);
            self.catch_moving(any, at);
        }
        Ok(())
    }

    /// Whether a key of `zone` is down; any key counts for the notes of any zone.
    fn is_down(&self, zone: usize) -> bool {
        match self.keys_down.get(zone) {
            Some(&count) => count > 0,
            None => self.keys_down() > 0,
        }
    }

    fn check_zone(&self, zone: usize) -> Result<(), JudgeError> {
        if zone < self.zone_count() {
            Ok(())
        } else {
            Err(JudgeError::InvalidZone {
                zone,
                zones: self.zone_count(),
            })
        }
    }

    /// A key of `zone` is down: its Holds are held again.
    fn catch_holds(&mut self, zone: usize) {
        for &index in &self.holding {
            let note = &mut self.notes[index];
            if note.zone == zone
                && let State::Holding { released, .. } = &mut note.state
            {
                *released = None;
            }
        }
    }

    /// The last key of `zone` went up at `at`: its Holds start to run out of time.
    fn let_go(&mut self, zone: usize, at: f64) {
        let tolerance = self.limits.release_tolerance;
        for position in 0..self.holding.len() {
            let index = self.holding[position];
            let safe_from = self.safe_from(self.notes[index]);
            let note = &mut self.notes[index];
            if note.zone == zone
                && let State::Holding { released, .. } = &mut note.state
                && at < safe_from
            {
                *released = Some(at);
                self.schedule(at + tolerance, index, TimerKind::Release);
            }
        }
    }

    /// When the judge next has something to settle with no new input, such as a Miss deadline or the end of a Hold,
    /// or `None` when nothing is pending. Calling [`Self::advance`] with any later song time settles it, so a host in
    /// the event-driven update mode wakes once the song passes this time (D217). Some of these times turn out to
    /// need nothing, such as the deadline of a note that was hit; the host wakes for nothing then, never too late.
    pub fn next_event(&self) -> Option<f64> {
        self.timers.peek().map(|timer| timer.at)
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
            (TimerKind::Open, State::Waiting) if self.is_down(note.zone) => self.catch(timer.note, timer.at),
            (TimerKind::Hit, State::Caught) => self.judge(timer.note, Grade::Perfect, timer.at, Some(0.0)),
            (TimerKind::Miss, State::Waiting) => self.judge(timer.note, Grade::Miss, timer.at, None),
            (
                TimerKind::Release,
                State::Holding {
                    released: Some(released),
                    ..
                },
            ) if !self.is_down(note.zone)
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

    /// Tries the earliest unjudged Tap or Hold head of `zone` against a press at `at`, and returns whether it hit.
    fn hit_head(&mut self, zone: usize, at: f64) -> bool {
        let heads = &self.heads[zone];
        let next = &mut self.next_head[zone];
        while heads
            .get(*next)
            .is_some_and(|&index| self.notes[index].state != State::Waiting)
        {
            *next += 1;
        }
        let Some(&index) = heads.get(*next) else {
            return false;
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
                true
            }
            Kind::Hold { end } if distance <= self.limits.good => {
                self.notes[index].state = State::Holding {
                    is_perfect: distance <= self.limits.perfect,
                    offset,
                    released: None,
                };
                self.holding.push(index);
                self.schedule(end, index, TimerKind::End);
                true
            }
            _ => false,
        }
    }

    /// Catches every Drag and Flick of `zone` within reach of a press at `at`.
    fn catch_moving(&mut self, zone: usize, at: f64) {
        let bad = self.window(self.limits.bad);
        let moving = &self.moving[zone];
        let first = moving.partition_point(|&index| self.notes[index].time < at - bad);
        let last = moving.partition_point(|&index| self.notes[index].time <= at + bad);
        for position in first..last {
            let index = self.moving[zone][position];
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

/// The grade of a ring slide path that became the Drags `points` on a judgment line, from the `judgments` of a play,
/// as [`KeyJudge::slide_grade`] and [`TouchJudge::slide_grade`] give it: a point is hit when it was judged anything
/// but a Miss. `None` until every point is judged.
#[must_use]
pub fn slide_grade(judgments: &[Judgment], points: &[ObjectId]) -> Option<crate::ring::Grade> {
    let grades: HashMap<ObjectId, Grade> = judgments.iter().map(|judgment| (judgment.id, judgment.grade)).collect();
    let hits: Option<Vec<bool>> = points
        .iter()
        .map(|point| grades.get(point).map(|&grade| grade != Grade::Miss))
        .collect();
    hits.map(|hits| crate::ring::Grade::of_check_points(&hits))
}

/// The check points of a ring slide path that became the Drags `points` on a judgment line, from the `judgments` of
/// a play, as [`KeyJudge::slide_check_points`] and [`TouchJudge::slide_check_points`] give them. `None` until every
/// point is judged.
#[must_use]
pub fn slide_check_points(
    judgments: &[Judgment],
    points: &[ObjectId],
    end_weight: u32,
) -> Option<Vec<crate::ring::CheckPoint>> {
    let grades: HashMap<ObjectId, Grade> = judgments.iter().map(|judgment| (judgment.id, judgment.grade)).collect();
    let weights = crate::ring::check_point_weights(points.len(), end_weight);
    points
        .iter()
        .zip(weights)
        .map(|(point, weight)| {
            let grade = match grades.get(point)? {
                Grade::Miss => crate::ring::Grade::Miss,
                _ => crate::ring::Grade::CriticalPerfect,
            };
            Some(crate::ring::CheckPoint {
                grade,
                timing: None,
                weight,
            })
        })
        .collect()
}

/// How a run stands so far, which judgment lines show by their color as Phigros does, and VISION's mod that colors
/// the lines by the play.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    /// Every note so far is Perfect, including when none is judged yet.
    AllPerfect,
    /// Some notes are Good, and none is Bad or missed.
    FullCombo,
    /// A note was Bad or missed.
    Broken,
}

impl Status {
    /// The color judgment lines take, as red, green and blue: the pale yellow of an all perfect run, the pale blue of
    /// a full combo, and white otherwise, the colors Phigros and Phira use.
    pub const fn line_color(self) -> [u8; 3] {
        match self {
            Self::AllPerfect => [0xfe, 0xff, 0xa9],
            Self::FullCombo => [0xa2, 0xee, 0xff],
            Self::Broken => [0xff, 0xff, 0xff],
        }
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
        self.add_grade(judgment.grade, judgment.offset.map(|offset| offset < 0.0));
    }

    /// Adds a judgment of `grade`, early when `is_early` is `Some(true)` and late when `Some(false)`; only Goods
    /// are counted as early or late.
    pub fn add_grade(&mut self, grade: Grade, is_early: Option<bool>) {
        self.counts[grade as usize] += 1;
        if matches!(grade, Grade::Perfect | Grade::Good) {
            self.combo += 1;
            self.max_combo = self.max_combo.max(self.combo);
        } else {
            self.combo = 0;
        }
        if grade == Grade::Good {
            match is_early {
                Some(true) => self.early += 1,
                Some(false) => self.late += 1,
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

    /// How the run stands so far.
    pub const fn status(&self) -> Status {
        if self.counts[Grade::Bad as usize] > 0 || self.counts[Grade::Miss as usize] > 0 {
            Status::Broken
        } else if self.counts[Grade::Good as usize] > 0 {
            Status::FullCombo
        } else {
            Status::AllPerfect
        }
    }

    /// Accuracy over every note of the chart, from 0 to 1. A chart without notes has 1.
    pub fn accuracy(&self) -> f64 {
        self.accuracy_over(self.notes)
    }

    /// Accuracy over settled notes, as in Phira's live display. Before the first judgment this is 1.
    pub fn live_accuracy(&self) -> f64 {
        self.accuracy_over(self.counts.iter().sum())
    }

    fn accuracy_over(&self, count: usize) -> f64 {
        if count == 0 {
            return 1.0;
        }
        (self.counts[0] as f64 + self.counts[1] as f64 * 0.65) / count as f64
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

    #[test]
    fn demo_ignores_fakes_and_scores_holds_at_release_like_the_judge() {
        use crate::demo::{Demo, Value};
        use urg_urc::PlayfieldKind;

        let chart = chart(&[
            (1, 1, 1, false),
            (2, 1, 4, false),
            (4, 2, 2, true),
            (3, 3, 3, false),
            (4, 4, 4, false),
        ]);
        let demo = Demo::new(&chart, PlayfieldKind::Lines).unwrap();
        let mut judge = KeyJudge::new(&chart, 1.0).unwrap().with_auto(AutoKinds {
            tap: true,
            hold: true,
            drag: true,
            flick: true,
        });
        assert_eq!(demo.hits().len(), 4);
        assert_eq!(demo.at(1.0).combo, 1);
        assert_eq!(demo.settled(1.5, 2.0).len(), 2);
        for at in [0.0_f64, 0.499, 0.5, 1.0, 1.5, 1.999, 2.0, 4.0] {
            // The input judge keeps the exact instant open for inputs. The renderer includes it.
            judge.advance(at.next_up());
            let state = demo.at(at);
            assert_eq!(state.score, Value::Points(judge.score().score()));
            assert_eq!(state.combo, judge.score().combo());
        }
        assert_eq!(demo.at(1.0).score, Value::Points(250_000));
        assert_eq!(demo.at(2.0).score, Value::Points(1_000_000));
        assert_eq!(demo.at(0.0).last, None);
        assert_eq!(Demo::new(&chart, PlayfieldKind::Ring), None);
    }

    #[test]
    fn an_empty_preview_has_no_unearned_points() {
        use crate::demo::{Demo, Value};
        use urg_urc::PlayfieldKind;

        let demo = Demo::new(&chart(&[(4, 2, 2, true)]), PlayfieldKind::Lines).unwrap();
        assert!(demo.hits().is_empty());
        assert_eq!(demo.at(10.0).score, Value::Points(0));
    }

    #[test]
    fn held_holds_are_listed_with_their_press() {
        let chart = chart(&[(2, 2, 4, false)]);
        let mut judge = KeyJudge::new(&chart, 1.0).unwrap();
        judge.press(1.02).unwrap();
        judge.advance(1.5);
        let held: Vec<_> = judge.holding().collect();
        assert_eq!(held.len(), 1);
        assert!(held[0].1, "pressed within the Perfect window");
        assert!((held[0].2 - 0.02).abs() < 1e-9, "{held:?}");
        judge.release(1.6).unwrap();
        assert_eq!(judge.holding().count(), 0, "a Hold let go is no longer held");
    }

    /// A chart as [`chart`] gives, with each note at the canvas position `x` of its line, which stays at the
    /// center of the screen.
    fn placed(notes: &[(u8, u32, u32, f64)]) -> Chart {
        let mut chart = chart(
            &notes
                .iter()
                .map(|&(kind, beat, end, _)| (kind, beat, end, false))
                .collect::<Vec<_>>(),
        );
        let line = &mut chart.lines.as_mut().expect("the chart has lines").lines[0];
        for (note, &(.., x)) in line.notes.iter_mut().zip(notes) {
            note.position_x = x;
        }
        chart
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
    fn chosen_kinds_are_played_for_the_player() {
        // A Tap at 1 s, a Drag at 1.5 s, a Flick at 2 s, a Hold from 2.5 s to 3.5 s and a Tap at 4 s.
        let notes = [
            (1, 2, 2, false),
            (4, 3, 3, false),
            (3, 4, 4, false),
            (2, 5, 7, false),
            (1, 8, 8, false),
        ];
        // With no key at all, only the chosen kinds score.
        let moving = AutoKinds {
            drag: true,
            flick: true,
            ..AutoKinds::NONE
        };
        let mut judge = KeyJudge::new(&chart(&notes), 1.0).unwrap().with_auto(moving);
        judge.finish();
        assert_eq!(
            grades(&judge),
            [
                (Grade::Miss, 1.22),
                (Grade::Perfect, 1.5),
                (Grade::Perfect, 2.0),
                (Grade::Miss, 2.72),
                (Grade::Miss, 4.22)
            ]
        );
        // An auto Tap and Hold leave the presses to the next Tap.
        let heads = AutoKinds { hold: true, ..moving };
        let mut judge = KeyJudge::new(&chart(&notes), 1.0).unwrap().with_auto(heads);
        tap(&mut judge, 1.0);
        tap(&mut judge, 3.0);
        judge.finish();
        let found: Vec<Grade> = judge.judgments().iter().map(|judgment| judgment.grade).collect();
        // The press at 3 s is too early for the Tap at 4 s, which the auto Hold does not take.
        let perfect = Grade::Perfect;
        assert_eq!(found, [perfect, perfect, perfect, perfect, Grade::Miss]);
        assert_eq!(judge.press_offsets().len(), 1, "an auto note is not a press");
        // Auto play inputs leave out the notes the judge plays itself and still play the rest Perfect.
        let every = AutoKinds { tap: true, ..heads };
        assert!(!every.is_none() && AutoKinds::NONE.is_none() && AutoKinds::default().is_none());
        let fresh = || KeyJudge::new(&chart(&notes), 1.0).unwrap().with_auto(heads);
        let mut replayed = fresh();
        crate::replay::play(&mut replayed, &fresh().auto_inputs()).unwrap();
        assert!(
            replayed
                .judgments()
                .iter()
                .all(|judgment| judgment.grade == Grade::Perfect)
        );
        let mut all = KeyJudge::new(&chart(&notes), 1.0).unwrap().with_auto(every);
        assert!(all.auto_inputs().is_empty());
        all.finish();
        assert_eq!(all.judgments().len(), 5);
        assert!(all.judgments().iter().all(|judgment| judgment.grade == Grade::Perfect));
        let json: AutoKinds = serde_json::from_str(r#"{"drag": true, "flick": true}"#).unwrap();
        assert_eq!(json, moving);
    }

    #[test]
    fn scaled_limits_widen_or_narrow_every_window() {
        let notes = [(1, 2, 2, false), (1, 4, 4, false), (1, 6, 6, false)];
        let wide = Limits::PHIRA.scaled(1.5);
        assert!(close(wide.bad, 0.33) && close(wide.release_tolerance, 0.05));
        let mut judge = KeyJudge::with_limits(&chart(&notes), 1.0, wide).unwrap();
        tap(&mut judge, 1.1);
        tap(&mut judge, 2.2);
        tap(&mut judge, 3.3);
        judge.finish();
        let found: Vec<Grade> = judge.judgments().iter().map(|judgment| judgment.grade).collect();
        assert_eq!(found, [Grade::Perfect, Grade::Good, Grade::Bad]);
        let mut judge = KeyJudge::with_limits(&chart(&notes), 1.0, Limits::PHIRA.scaled(0.5)).unwrap();
        tap(&mut judge, 1.05);
        judge.finish();
        let found: Vec<Grade> = judge.judgments().iter().map(|judgment| judgment.grade).collect();
        assert_eq!(found, [Grade::Good, Grade::Miss, Grade::Miss]);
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
        let offsets = judge.press_offsets();
        assert_eq!(offsets.len(), 4, "the missed tap has no offset");
        assert!(offsets.iter().zip([0.05, -0.1, -0.2, 0.2]).all(|(&a, b)| close(a, b)));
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
        assert!(judge.press_offsets().is_empty(), "drags and flicks are not presses");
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
        for limits in [
            Limits {
                bad: f64::NAN,
                ..Limits::PHIRA
            },
            Limits {
                perfect: -0.01,
                ..Limits::PHIRA
            },
            Limits {
                good: 0.3,
                ..Limits::PHIRA
            },
            Limits::PHIRA.scaled(-1.0),
        ] {
            assert!(matches!(
                KeyJudge::with_limits(&chart, 1.0, limits),
                Err(JudgeError::InvalidLimits)
            ));
        }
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
        assert_eq!(score.live_accuracy(), 1.0);
        assert_eq!(score.status(), Status::AllPerfect);
        score.add(&perfect);
        assert_eq!(score.status().line_color(), [0xfe, 0xff, 0xa9]);
        score.add(&Judgment {
            grade: Grade::Good,
            offset: Some(-0.1),
            ..perfect
        });
        assert_eq!(score.status(), Status::FullCombo);
        assert!(close(score.live_accuracy(), 0.825));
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
        assert_eq!(score.status(), Status::Broken);
        assert_eq!(score.count(Grade::Good), 2);
        assert_eq!(score.early_late(), (1, 1));
        assert!(close(score.accuracy(), 2.3 / 4.0));
        assert_eq!(score.live_accuracy(), score.accuracy());
        // 0.9 × 0.575 + 0.1 × 2 / 4 = 0.5675.
        assert_eq!(score.score(), 567_500);
        let mut all = Score::new(1);
        all.add(&perfect);
        assert_eq!(all.score(), 1_000_000);
        assert_eq!(Score::new(0).accuracy(), 1.0);
        assert_eq!(Score::new(0).score(), 1_000_000);
    }

    #[test]
    fn zones_split_the_screen_and_take_their_own_keys() {
        // Taps at 0.5 s in zones 0 and 3, a Hold from 1 s to 2 s in zone 1, a Drag at 1.5 s in zone 2 and a Tap at
        // 2.5 s off the right edge, in zone 3.
        let notes = placed(&[
            (1, 1, 1, -500.0),
            (1, 1, 1, 500.0),
            (2, 2, 4, -100.0),
            (4, 3, 3, 100.0),
            (1, 5, 5, 2000.0),
        ]);
        let mut judge = KeyJudge::with_zones(&notes, 1.0, Limits::PHIRA, 4).unwrap();
        assert_eq!(judge.zone_count(), 4);
        let zones: Vec<Option<usize>> = judge.zones().map(|(_, zone)| zone).collect();
        assert_eq!(zones, [0, 3, 1, 2, 3].map(Some));
        judge.press_zone(3, 0.5).unwrap();
        judge.press_zone(0, 0.5).unwrap();
        assert_eq!(judge.keys_down(), 2);
        judge.release_zone(3, 0.55).unwrap();
        judge.release_zone(0, 0.55).unwrap();
        // A key of zone 2 neither hits the Hold head of zone 1 nor holds it, but it catches the Drag of its zone.
        judge.press_zone(2, 1.0).unwrap();
        judge.release_zone(2, 1.6).unwrap();
        judge.press_zone(3, 2.5).unwrap();
        judge.finish();
        assert_eq!(
            grades(&judge).iter().map(|&(grade, _)| grade).collect::<Vec<_>>(),
            [
                Grade::Perfect,
                Grade::Perfect,
                Grade::Miss,
                Grade::Perfect,
                Grade::Perfect
            ]
        );

        // The Hold breaks when its own zone lets go, though a key of another zone is down.
        let mut judge = KeyJudge::with_zones(&notes, 1.0, Limits::PHIRA, 4).unwrap();
        judge.press_zone(1, 1.0).unwrap();
        judge.press_zone(0, 1.1).unwrap();
        judge.release_zone(1, 1.2).unwrap();
        judge.advance(1.3);
        assert!(
            grades(&judge)
                .iter()
                .any(|&(grade, at)| grade == Grade::Miss && close(at, 1.25))
        );

        // Back at a pause point, the keys held in zone 1 hold the Hold again.
        let mut judge = KeyJudge::with_zones(&notes, 1.0, Limits::PHIRA, 4).unwrap();
        judge.press_zone(1, 1.0).unwrap();
        judge.hold_zone_keys(1.2, &[0, 1]).unwrap();
        judge.hold_zone_keys(1.21, &[]).unwrap();
        judge.hold_zone_keys(1.23, &[0, 2]).unwrap();
        judge.release_zone(1, 2.0).unwrap();
        judge.finish();
        let hold = judge
            .judgments()
            .iter()
            .find(|judgment| judgment.id == notes_id(&notes, 2));
        assert_eq!(hold.map(|judgment| judgment.grade), Some(Grade::Perfect));
    }

    fn notes_id(chart: &Chart, index: usize) -> ObjectId {
        chart.lines.as_ref().expect("the chart has lines").lines[0].notes[index].id
    }

    #[test]
    fn custom_zones_give_notes_to_the_keys_the_caller_picks() {
        // Two Taps at the same place at 0.5 s and 1 s, given to zones 1 and 0 by their order on the line.
        let notes = placed(&[(1, 1, 1, 0.0), (1, 2, 2, 0.0)]);
        let pick = |order: &[u8]| {
            let mut order = order.iter().copied();
            KeyJudge::with_custom_zones(&notes, 1.0, Limits::PHIRA, 2, move |_, _| order.next())
        };
        let mut judge = pick(&[1, 0]).unwrap();
        // A key of zone 0 cannot hit the first Tap, which is in zone 1.
        judge.press_zone(0, 0.5).unwrap();
        judge.release_zone(0, 0.55).unwrap();
        judge.press_zone(0, 1.0).unwrap();
        judge.finish();
        assert_eq!(
            grades(&judge).iter().map(|&(grade, _)| grade).collect::<Vec<_>>(),
            [Grade::Miss, Grade::Perfect]
        );
        assert!(matches!(
            pick(&[0, 2]),
            Err(JudgeError::InvalidZone { zone: 2, zones: 2 })
        ));
    }

    #[test]
    fn notes_of_any_zone_take_keys_of_every_zone() {
        // A Tap at 0.5 s, a Hold from 1 s to 2 s and a Drag at 2.5 s, all of any zone, and a Tap of zone 0 at 3 s.
        let notes = placed(&[(1, 1, 1, 0.0), (2, 2, 4, 0.0), (4, 5, 5, 0.0), (1, 6, 6, 0.0)]);
        let mut order = [None, None, None, Some(0)].into_iter();
        let mut judge =
            KeyJudge::with_custom_zones(&notes, 1.0, Limits::PHIRA, 2, move |_, _| order.next().flatten()).unwrap();
        assert_eq!(judge.zone_count(), 2);
        assert_eq!(
            judge.zones().map(|(_, zone)| zone).collect::<Vec<_>>(),
            [None, None, None, Some(0)]
        );
        // A key of zone 1 hits the Tap of any zone.
        judge.press_zone(1, 0.5).unwrap();
        judge.release_zone(1, 0.55).unwrap();
        // The Hold passes from a key of zone 0 to a key of zone 1 without a break.
        judge.press_zone(0, 1.0).unwrap();
        judge.press_zone(1, 1.4).unwrap();
        judge.release_zone(0, 1.5).unwrap();
        // The key of zone 1 is still down at the Drag, and is let go before the last Tap.
        judge.release_zone(1, 2.6).unwrap();
        // A key of zone 1 cannot hit the Tap of zone 0.
        judge.press_zone(1, 3.0).unwrap();
        judge.release_zone(1, 3.05).unwrap();
        judge.finish();
        assert_eq!(
            grades(&judge).iter().map(|&(grade, _)| grade).collect::<Vec<_>>(),
            [Grade::Perfect, Grade::Perfect, Grade::Perfect, Grade::Miss]
        );
    }

    #[test]
    fn zones_must_be_on_the_screen() {
        let notes = placed(&[(1, 1, 1, 0.0)]);
        for zones in [0, MAX_ZONES + 1] {
            assert!(matches!(
                KeyJudge::with_zones(&notes, 1.0, Limits::PHIRA, zones),
                Err(JudgeError::InvalidZones(count)) if count == zones
            ));
        }
        let mut judge = KeyJudge::with_zones(&notes, 1.0, Limits::PHIRA, 2).unwrap();
        assert!(matches!(
            judge.press_zone(2, 0.5),
            Err(JudgeError::InvalidZone { zone: 2, zones: 2 })
        ));
        assert!(judge.release_zone(5, 0.5).is_err());
        assert!(judge.hold_zone_keys(0.5, &[1, 1, 1]).is_err());
        // The note at the center is on the right half.
        assert_eq!(judge.zones().next().map(|(_, zone)| zone), Some(Some(1)));
        // In one zone every note is in zone 0, as in the full-screen mode.
        let judge = KeyJudge::new(&placed(&[(1, 1, 1, 600.0)]), 1.0).unwrap();
        assert_eq!(judge.zones().next().map(|(_, zone)| zone), Some(Some(0)));
    }

    proptest! {
        /// The same inputs give the same judgments however often the judge is updated in between: on inputs only,
        /// at 60 or 240 updates a second, or at random moments.
        #[test]
        fn judgments_do_not_depend_on_when_the_judge_updates(
            notes in proptest::collection::vec((1u8..=4, 0u32..40, 1u32..6, -700.0f64..700.0), 1..24),
            gaps in proptest::collection::vec((0.0f64..0.6, 0.0f64..0.5, 0usize..4), 0..40),
            random_updates in proptest::collection::vec(0.0f64..25.0, 0..30),
            rate in prop_oneof![Just(1.0), Just(0.5), Just(1.5)],
            zones in 1u8..=4,
        ) {
            let notes: Vec<(u8, u32, u32, f64)> = notes
                .into_iter()
                .map(|(kind, beat, length, x)| (kind, beat, beat + if kind == 2 { length } else { 0 }, x))
                .collect();
            let chart = placed(&notes);
            let mut inputs = Vec::new();
            let mut time = 0.0;
            for (gap, held, zone) in gaps {
                let zone = zone % usize::from(zones);
                time += gap;
                inputs.push((time, true, zone));
                inputs.push((time + held, false, zone));
            }
            inputs.sort_by(|a, b| a.0.total_cmp(&b.0));
            let play = |updates: &[f64]| {
                let mut judge = KeyJudge::with_zones(&chart, rate, Limits::PHIRA, zones).unwrap();
                let mut updates = updates.to_vec();
                updates.sort_by(f64::total_cmp);
                let mut next = 0;
                for &(at, is_press, zone) in &inputs {
                    while next < updates.len() && updates[next] <= at {
                        judge.advance(updates[next]);
                        next += 1;
                    }
                    if is_press {
                        judge.press_zone(zone, at).unwrap();
                    } else {
                        judge.release_zone(zone, at).unwrap();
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

        /// The auto play inputs play every note Perfect, in zones by position or picked by the caller, with notes of
        /// any zone among them, at every rate.
        #[test]
        fn auto_inputs_play_every_note_perfect(
            notes in proptest::collection::vec((1u8..=4, 0u32..40, 1u32..6, -700.0f64..700.0), 1..32),
            rate in prop_oneof![Just(1.0), Just(0.5), Just(2.0)],
            zones in 1u8..=4,
            is_custom: bool,
        ) {
            let notes: Vec<(u8, u32, u32, f64)> = notes
                .into_iter()
                .map(|(kind, beat, length, x)| (kind, beat, beat + if kind == 2 { length } else { 0 }, x))
                .collect();
            let chart = placed(&notes);
            let make = || if is_custom {
                // Notes far left are of any zone; the rest go to zones by how far right they are, wrapping round.
                KeyJudge::with_custom_zones(&chart, rate, Limits::PHIRA, zones, |_, note| {
                    (note.position_x > -500.0).then(|| (note.position_x.abs() as u8) % zones)
                })
            } else {
                KeyJudge::with_zones(&chart, rate, Limits::PHIRA, zones)
            }
            .unwrap();
            let inputs = make().auto_inputs();
            prop_assert!(inputs.windows(2).all(|pair| pair[0].at() <= pair[1].at()));
            let mut judge = make();
            crate::replay::play(&mut judge, &inputs).unwrap();
            prop_assert_eq!(judge.keys_down(), 0);
            judge.finish();
            prop_assert_eq!(judge.judgments().len(), notes.len());
            prop_assert!(judge.judgments().iter().all(|judgment| judgment.grade == Grade::Perfect));
        }
    }
}
