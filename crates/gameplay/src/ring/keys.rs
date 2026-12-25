//! The key judge of ring charts.

use std::cmp::Ordering;
use std::collections::BinaryHeap;

use urg_core::{Rational, Span, TempoMap};
use urg_playback::Timeline;
use urg_urc::geometry;
use urg_urc::ring::{Key, RingNoteKind, SlideHead, SlideSegment, SlideShape, SlideTrack, TouchArea, TouchGroup};
use urg_urc::{Chart, ObjectId};

use super::{FRAME, Grade, Group, Kind, Score, Strictness, Timing};
use crate::JudgeError;

/// How many frames from its time a press can hit a Tap, Hold or slide head.
const BUTTON_WINDOW: f64 = 9.0;
/// How many frames early a press can hit a Touch or Touch Hold.
const TOUCH_EARLY_WINDOW: f64 = 9.0;
/// How many frames late a press can hit a Touch or Touch Hold.
const TOUCH_LATE_WINDOW: f64 = 18.0;
/// How many frames from its time a press sets off a Tap or Hold mine.
const BUTTON_MINE_WINDOW: f64 = 3.0;
/// The start of a Hold that is not checked, in frames.
const BUTTON_HOLD_IGNORED: f64 = 6.0;
/// The start of a Touch Hold that is not checked, in frames.
const TOUCH_HOLD_IGNORED: f64 = 15.0;
/// The end of a Hold or Touch Hold that is not checked, in frames.
const HOLD_TAIL_IGNORED: f64 = 12.0;
/// In the classic mode, how many frames before and after its end a Hold may be let go and keep its head's grade,
/// as MajdataPlay's `HOLD_CLASSIC_END_JUDGE_PERFECT_FAST_AREA_MSEC` and `..._LATE_AREA_MSEC`.
const CLASSIC_HOLD_RELEASE_WINDOWS: [f64; 2] = [9.0, 14.0];
/// In the classic mode, how many frames past its end a Hold that is still held ends, as MajdataPlay's
/// `CLASSIC_HOLD_ALLOW_OVER_LENGTH_SEC`.
const CLASSIC_HOLD_OVERRUN: f64 = 20.0;
/// In the classic mode, the 1st, 2nd and 3rd Perfect and Great windows of a slide path followed by key, in frames,
/// as MajdataPlay's `SLIDE_JUDGE_CLASSIC_*_MSEC`.
const CLASSIC_PATH_WINDOWS: [f64; 6] = [4.0, 8.0, 12.0, 16.0, 20.0, 24.0];
/// How long a Hold key may be up without it counting, in frames.
const HOLD_RELEASE_FORGIVEN: f64 = 2.0;
/// The lane of notes that any key plays.
const ANY_KEY: usize = 8;
/// How many touch areas there are: A1 to A8, B1 to B8, C, D1 to D8 and E1 to E8.
pub(super) const AREA_COUNT: usize = 33;
/// The lane of the first touch area; the lanes of the areas follow in the order of [`AREA_COUNT`].
const FIRST_AREA_LANE: usize = ANY_KEY + 1;
/// How many lanes there are: one for each key, one for any key and one for each touch area.
const LANES: usize = FIRST_AREA_LANE + AREA_COUNT;
/// How many frames [`KeyJudge::auto_inputs`] keeps a key down for a note that is not held.
pub(super) const AUTO_TAP_FRAMES: f64 = 2.0;
/// How long before its head a slide path followed by key or area starts to follow keys and areas, in real seconds,
/// as MajdataPlay's slides read their sensors from 0.05 s before the head.
const TRACE_OPENS_EARLY: f64 = 0.05;
/// How long before a key is needed again [`KeyJudge::auto_inputs`] lets go of it, in real seconds.
pub(super) const AUTO_GAP: f64 = 1e-3;
/// The base of the 3rd Perfect window of a slide path followed by key, in frames, before it is widened by how long
/// the star stays in its last area.
const PATH_PERFECT_WINDOW: f64 = 14.0;
/// The most the Perfect window of a slide path is widened by, in frames.
const PATH_PERFECT_WIDENED: f64 = 22.0;
/// The 1st, 2nd and 3rd Great windows of a slide path, in frames.
const PATH_GREAT_WINDOWS: [f64; 3] = [21.0, 25.0, 29.0];
/// How many frames after the star reaches the end of its path a slide path followed by key runs out of time, as
/// MajdataPlay's `SLIDE_JUDGE_GOOD_AREA_MSEC`.
const PATH_LATE_WINDOW: f64 = 36.0;

/// How Taps, Holds and slide heads are played in [`KeyJudge`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, serde::Serialize, serde::Deserialize)]
pub enum ButtonScheme {
    /// Each is hit by the key of its number, as in the chart.
    #[default]
    #[serde(rename = "keys")]
    Keys,
    /// The full-screen key mode: keys are not told apart. A new press of any key hits the earliest unjudged Tap,
    /// Hold or slide head of all keys that is in its window, so two notes at the same time take two presses, and
    /// holding any key holds every Hold whose head was hit.
    #[serde(rename = "any")]
    AnyKey,
}

/// How Touches and Touch Holds are played in [`KeyJudge`]. The player picks one; none is the default, since
/// playing them automatically must be the player's own choice.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum TouchScheme {
    /// Touches are played for the player and are Critical Perfects.
    #[serde(rename = "auto")]
    Auto,
    /// A new press of any key that hits no Tap, Hold or slide head of its own key hits the earliest Touch, and a
    /// Touch Hold is held by holding any key.
    #[serde(rename = "any")]
    AnyKey,
    /// A Touch is hit by the key with the number of its area, as key 3 for `A3`, `B3`, `D3` and `E3`; the center
    /// area `C` has no number and is played by any key as in [`TouchScheme::AnyKey`].
    #[serde(rename = "keys")]
    Keys,
    /// A Touch is hit by a new press of its own area, given with [`KeyJudge::press_area`], and a Touch Hold is held
    /// by holding that area, as on MajdataPlay's touch screen. Keys do not play them.
    #[serde(rename = "areas")]
    Areas,
}

/// How slide paths are played in [`KeyJudge`]. The player picks one; none is the default, since playing them
/// automatically must be the player's own choice.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum SlideScheme {
    /// Paths are completed for the player and are Critical Perfects.
    #[serde(rename = "auto")]
    Auto,
    /// Holding any key while the star moves completes the path; the share of the time a key was down grades it as
    /// it grades a Hold whose head was a Critical Perfect, and below 5% the path is a Miss.
    #[serde(rename = "hold")]
    HoldAnyKey,
    /// The keys of the areas the path runs through, A and B areas by their number, are pressed in order, or held down
    /// as the path reaches them, from the time of the slide on. The center has no key and is skipped. The path is
    /// graded by when its last key goes down against the time the star reaches its last area, and a path not done 36
    /// frames after the star reaches its end is a Good when only its last key is left and a Miss otherwise. A fan
    /// (Simai `w`) that ends the slide is three lines, to the key before its end, its end and the key after, as
    /// MajdataPlay judges it: each line is followed on its own, the path is done when all three are, and it is a Good
    /// when late only if each line has at most its last key left. A fan earlier in a connected slide is followed along
    /// its middle line.
    #[serde(rename = "keys")]
    Keys,
    /// As [`SlideScheme::Keys`], but the A, B and C areas the path runs through are touched in order, with
    /// [`KeyJudge::press_area`], as on MajdataPlay's touch screen: an area counts when it goes down or is already down
    /// as the path reaches it, the center counts as any other area, and the A area of a key does not stand for the key
    /// or the other way round.
    #[serde(rename = "areas")]
    Areas,
}

/// Which judgment rules [`KeyJudge`] uses, as MajdataPlay's judge mode setting.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum JudgeMode {
    /// The rules of the current games, described on [`KeyJudge`].
    #[default]
    Modern,
    /// The rules of the classic games. A Hold is graded by when its key is let go: from 9 frames before its end to
    /// 14 frames after it keeps its head's grade, and earlier or later it is a Good unless its head was missed. A
    /// Hold still held 20 frames past its end is let go then. A slide path followed by key has fixed windows of 4,
    /// 8 and 12 frames for the three Perfects and 16, 20 and 24 frames for the three Greats around its judgment
    /// time. Touch Holds, mines and everything else are judged as in the modern mode, as in MajdataPlay.
    Classic,
}

/// The rules of a [`KeyJudge`] besides how each kind of note is played.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rules {
    /// The judge mode.
    pub mode: JudgeMode,
    /// How strictly grades are kept.
    pub strictness: Strictness,
    /// How wide every window is against MajdataPlay's: 1 keeps them, 1.5 makes them half as wide again and 0.5 halves
    /// them. Offsets are graded as if they were this many times smaller, so the grade bands keep their shares of the
    /// window, and judgments still give the real offset.
    pub windows: f64,
    /// Whether a slide path followed by area ([`SlideScheme::Areas`]) may skip one area when the area after it is
    /// touched, as MajdataPlay's Slide Skipping setting allows by default (D311). Two areas in a row are never
    /// skipped. Paths followed by key never skip, since one key stands for both its A and B areas.
    pub is_slide_skipping: bool,
}

impl Default for Rules {
    fn default() -> Self {
        Self {
            mode: JudgeMode::Modern,
            strictness: Strictness::Normal,
            windows: 1.0,
            is_slide_skipping: true,
        }
    }
}

/// How [`KeyJudge`] plays each kind of note.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Schemes {
    /// How Taps, Holds and slide heads are played.
    pub buttons: ButtonScheme,
    /// How Touches and Touch Holds are played.
    pub touch: TouchScheme,
    /// How slide paths are played.
    pub slide: SlideScheme,
}

impl Schemes {
    /// Taps, Holds and slide heads are hit by their own keys, and Touches and slide paths are played for the player.
    pub const AUTO: Self = Self {
        buttons: ButtonScheme::Keys,
        touch: TouchScheme::Auto,
        slide: SlideScheme::Auto,
    };
}

/// Which part of a note a judgment is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Part {
    /// The whole note: a Tap, Hold, Touch or Touch Hold.
    Note,
    /// The head of a slide.
    Head,
    /// A path of a slide, by its index.
    Path(usize),
}

/// How far the player has passed along a slide path followed by area or by key (D310).
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize)]
pub struct PathPassed {
    /// The slide's ID.
    pub id: ObjectId,
    /// The path's place in the slide's tracks.
    pub track: usize,
    /// The fraction of the path's length behind the areas the player is done with, from 0 to 1.
    pub passed: f64,
}

/// The judgment of one part of a ring note.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Judgment {
    /// The note's ID.
    pub id: ObjectId,
    /// Which part of the note.
    pub part: Part,
    /// What the part counts as in the score.
    pub kind: Kind,
    /// The grade.
    pub grade: Grade,
    /// Which way the judgment missed its time: the side of the press for a Tap, Touch or head, and for a Hold the
    /// side of its head (late when the head was missed). `None` for a Critical Perfect, a press exactly on time and
    /// a part where nothing was pressed in time.
    pub timing: Option<Timing>,
    /// The song time at which the judgment was made.
    pub at: f64,
    /// For a note or head that was pressed, how far the press was from the note in real seconds: negative when
    /// early.
    pub offset: Option<f64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Sensor {
    /// A key on the ring.
    Button,
    /// A touch area.
    Touch,
    /// A slide path, held with any key.
    Path,
    /// A slide path, followed by the keys of the areas it runs through.
    Trace,
}

/// A trail is hidden by distance, while an automatic button press is scheduled by time.
#[derive(Clone, Copy, Debug, PartialEq)]
struct AreaExit {
    distance: f64,
    elapsed: f64,
}

/// The keys a slide path followed by key still needs.
#[derive(Debug, Clone, PartialEq)]
struct Trace {
    /// The keys of each line of the path, in order: one line, or three for a fan.
    lanes: Vec<Vec<usize>>,
    /// Where and when each line leaves the area of each of its keys.
    leaves: Vec<Vec<AreaExit>>,
    /// How many keys of each line are done.
    next: Vec<usize>,
    /// When the star sets off along the path.
    from: f64,
    /// When the star reaches the last area.
    judge_at: f64,
    /// When the star reaches the end of the path.
    until: f64,
    /// How many frames of real time the star stays in the last area, which widens the Perfect window.
    stay: f64,
    /// Whether an area may be skipped when the next one is down.
    can_skip: bool,
    is_open: bool,
}

impl Trace {
    /// How far along its path the player has passed: where the line that is furthest behind leaves the last area
    /// it is done with.
    fn passed(&self) -> f64 {
        self.leaves
            .iter()
            .zip(&self.next)
            .map(|(leaves, &next)| next.checked_sub(1).map_or(0.0, |last| leaves[last].distance))
            .fold(1.0, f64::min)
    }

    /// The most keys any line still needs.
    fn remaining(&self) -> usize {
        self.lanes
            .iter()
            .zip(&self.next)
            .map(|(keys, next)| keys.len() - next)
            .max()
            .unwrap_or(0)
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum State {
    Waiting,
    /// A Hold whose head was judged, waiting for its end.
    Holding {
        grade: Grade,
        offset: Option<f64>,
        judged_at: f64,
    },
    Done,
}

/// A note that is played with keys.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Note {
    id: ObjectId,
    part: Part,
    kind: Kind,
    sensor: Sensor,
    /// The key that plays it, 0 to 7, or [`ANY_KEY`].
    lane: usize,
    time: f64,
    /// The end of a Hold, Touch Hold or path.
    end: Option<f64>,
    is_ex: bool,
    is_mine: bool,
    state: State,
}

/// How long the key of a Hold was up during its checked stretch.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Body {
    start: f64,
    end: f64,
    up: f64,
    /// When the key went up, while it is up inside the checked stretch.
    up_since: Option<f64>,
    is_open: bool,
}

/// A part played for the player.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Auto {
    id: ObjectId,
    part: Part,
    kind: Kind,
    /// When the part starts being played: its time, or a slide path's start.
    from: f64,
    /// When it is judged.
    at: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Event {
    /// An unhit note runs out of time.
    Miss(usize),
    /// A mine that was not set off is passed.
    MinePassed(usize),
    /// The checked stretch of a Hold starts.
    BodyStart(usize),
    /// The checked stretch of a Hold ends.
    BodyEnd(usize),
    /// A Hold reaches its end.
    End(usize),
    /// A part played for the player reaches its time.
    Auto(usize),
    /// A slide path followed by key starts taking keys.
    TraceOpen(usize),
}

#[derive(Debug, Clone, Copy)]
struct Timer {
    at: f64,
    order: u64,
    event: Event,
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

/// The key judge of a ring chart, with one key for each of the eight positions on the ring, as in the key mode
/// that keeps the chart's keys, or with keys not told apart, as in the full-screen key mode
/// ([`ButtonScheme::AnyKey`]).
///
/// Its rules follow MajdataPlay's button play (checked against `TapDrop.cs`, `HoldDrop.cs`, `TouchDrop.cs`,
/// `TouchHoldDrop.cs`, `NoteLongDrop.cs` and `NoteManager.cs` of the `urntt/MajdataPlay` fork, GPL-3.0; only the
/// behavior is followed, no code is used), with times taken from each input:
///
/// - The Taps, Holds and slide heads of each key are judged in order. A new press of a key tries the earliest one
///   that is not judged; within 9 frames it is graded by [`Grade::of_tap`], and further away the press hits
///   nothing. An EX note that is hit is a Critical Perfect. A note that is not hit 9 frames after its time is a Miss.
/// - Unless [`TouchScheme::Auto`] is picked, a press that hits none of those tries the Touches of its key, then the
///   Touches any key plays, from 9 frames early to 18 frames late, graded by [`Grade::of_touch`]. A Touch that is
///   not hit 18 frames after its time is a Miss.
/// - A Hold or Touch Hold is judged at its end. Its head is graded as a Tap or Touch, and from 6 frames (15 for a
///   Touch Hold) after its time to 12 frames before its end the judge adds up how long its key was up; a time up of
///   2 frames or less is not counted once the head is judged. The share of that stretch the key was down lowers
///   the head's grade: all of it keeps the head's grade (Greats and Goods become a Great), from 67% a Critical
///   Perfect becomes a Perfect, from 33% a Perfect or better becomes a Great, and below that every grade becomes a
///   Good. A Hold whose head was missed is a Good when the key was down for at least 5% of the stretch.
/// - A Tap or Hold mine is a Miss when its key is pressed within 3 frames of its time, and a Touch mine when it is
///   pressed from 9 frames early to its time; a mine Hold or mine Touch Hold is also a Miss when its key is down
///   after that and before its end. Otherwise a mine is a Critical Perfect. A mine that any key plays, as every
///   button mine with [`ButtonScheme::AnyKey`] and every Touch mine with [`TouchScheme::AnyKey`] or in the center
///   area, is set off only by a new press that hits no note and moves no slide path on, within the same window or,
///   for a mine Hold or mine Touch Hold, before its end; keys held for other notes do not set it off, and it does
///   not stand in the way of the notes after it.
/// - Slide paths follow the [`SlideScheme`].
///
/// Frames are 1/60 s of real time, so at half speed they cover half as much song time. Inputs must come in time
/// order; what happens at a time is settled once the judge moves past it, as for [`crate::falling::KeyJudge`].
#[derive(Debug, Clone)]
pub struct KeyJudge {
    notes: Vec<Note>,
    bodies: Vec<Option<Body>>,
    traces: Vec<Option<Trace>>,
    /// The slide paths followed by key that take keys now.
    open_traces: Vec<usize>,
    autos: Vec<Auto>,
    /// The Taps, Holds and slide heads of each key and of any key in order, and how many of them are judged.
    buttons: [Vec<usize>; LANES],
    button_fronts: [usize; LANES],
    /// The Touches of each key, of any key and of each area in order, and how many of them are judged.
    touches: [Vec<usize>; LANES],
    touch_fronts: [usize; LANES],
    /// The Holds whose checked stretch has started and not ended, and the mine Holds being watched, by lane.
    watched: [Vec<usize>; LANES],
    /// The mines of any key in order: a press that hits nothing else sets off those whose window it is in.
    stray_mines: Vec<usize>,
    stray_front: usize,
    /// The mine Holds of any key past their window: a press that hits nothing else while they last sets them off.
    stray_watched: Vec<usize>,
    keys_down: [u32; 8],
    /// How many times each touch area is down, in the order of [`AREA_COUNT`].
    areas_down: [u32; AREA_COUNT],
    timers: BinaryHeap<Timer>,
    timers_made: u64,
    reached: f64,
    rate: f64,
    is_any_button: bool,
    is_classic: bool,
    kinds: Vec<Kind>,
    judgments: Vec<Judgment>,
    strictness: Strictness,
    windows: f64,
}

struct Parts {
    notes: Vec<Note>,
    autos: Vec<Auto>,
    traces: Vec<(usize, f64, Trace)>,
}

impl KeyJudge {
    /// A judge for the ring notes of `chart` played at `rate`, with Touches and slide paths played as `schemes`
    /// says. Raw notes are not judged.
    ///
    /// # Errors
    ///
    /// Returns [`JudgeError::InvalidRate`] when `rate` is not a finite number above zero.
    pub fn new(chart: &Chart, rate: f64, schemes: Schemes) -> Result<Self, JudgeError> {
        Self::with_mode(chart, rate, schemes, JudgeMode::Modern)
    }

    /// The same judge, grading as strictly as `strictness` says from now on. Judgments already made keep their grades.
    #[must_use]
    pub fn with_strictness(mut self, strictness: Strictness) -> Self {
        self.strictness = strictness;
        self
    }

    /// A judge as [`KeyJudge::new`] gives, with the rules of `mode`.
    ///
    /// # Errors
    ///
    /// The same as [`KeyJudge::new`].
    pub fn with_mode(chart: &Chart, rate: f64, schemes: Schemes, mode: JudgeMode) -> Result<Self, JudgeError> {
        Self::with_rules(
            chart,
            rate,
            schemes,
            Rules {
                mode,
                ..Rules::default()
            },
        )
    }

    /// A judge as [`KeyJudge::new`] gives, with `rules`.
    ///
    /// # Errors
    ///
    /// The errors of [`KeyJudge::new`], and [`JudgeError::InvalidWindows`] when `rules.windows` is not a finite number
    /// above zero.
    pub fn with_rules(chart: &Chart, rate: f64, schemes: Schemes, rules: Rules) -> Result<Self, JudgeError> {
        let Rules {
            mode,
            strictness,
            windows,
            is_slide_skipping,
        } = rules;
        if !rate.is_finite() || rate <= 0.0 {
            return Err(JudgeError::InvalidRate(rate));
        }
        if !windows.is_finite() || windows <= 0.0 {
            return Err(JudgeError::InvalidWindows(windows));
        }
        let Parts { notes, autos, traces } = Self::parts(chart, rate, schemes, is_slide_skipping);
        let kinds = notes
            .iter()
            .map(|note| note.kind)
            .chain(autos.iter().map(|auto| auto.kind))
            .collect();
        let mut judge = Self {
            bodies: vec![None; notes.len()],
            traces: vec![None; notes.len()],
            open_traces: Vec::new(),
            autos,
            buttons: std::array::from_fn(|_| Vec::new()),
            button_fronts: [0; LANES],
            touches: std::array::from_fn(|_| Vec::new()),
            touch_fronts: [0; LANES],
            watched: std::array::from_fn(|_| Vec::new()),
            stray_mines: Vec::new(),
            stray_front: 0,
            stray_watched: Vec::new(),
            keys_down: [0; 8],
            areas_down: [0; AREA_COUNT],
            timers: BinaryHeap::new(),
            timers_made: 0,
            reached: f64::NEG_INFINITY,
            rate,
            is_any_button: schemes.buttons == ButtonScheme::AnyKey,
            is_classic: mode == JudgeMode::Classic,
            kinds,
            judgments: Vec::new(),
            strictness,
            windows,
            notes,
        };
        for (index, _, trace) in &traces {
            judge.traces[*index] = Some(trace.clone());
        }
        let mut order: Vec<usize> = (0..judge.notes.len()).collect();
        // A stable sort keeps the order of the chart for notes at the same time.
        order.sort_by(|&a, &b| judge.notes[a].time.total_cmp(&judge.notes[b].time));
        for index in order {
            judge.prepare(index);
        }
        for (index, opens, _) in traces {
            judge.schedule(opens, Event::TraceOpen(index));
        }
        for index in 0..judge.autos.len() {
            judge.schedule(judge.autos[index].at, Event::Auto(index));
        }
        Ok(judge)
    }

    pub(crate) fn demo_hits(chart: &Chart) -> Vec<crate::demo::Hit> {
        use crate::demo::{Hit, Target};

        // All paths and touches play automatically. Button notes also hit perfectly in a preview,
        // even for a chord no physical controller could play. Do not build a judge's queues or timers.
        let Parts { notes, autos, .. } = Self::parts(chart, 1.0, Schemes::AUTO, false);
        let mut hits = Vec::with_capacity(notes.len() + autos.len());
        hits.extend(notes.into_iter().map(|note| Hit {
            id: note.id,
            start: note.time,
            at: note.end.unwrap_or(note.time),
            target: Target::Ring {
                part: note.part,
                kind: note.kind,
            },
        }));
        hits.extend(autos.into_iter().map(|auto| Hit {
            id: auto.id,
            start: auto.from,
            at: auto.at,
            target: Target::Ring {
                part: auto.part,
                kind: auto.kind,
            },
        }));
        hits
    }

    fn parts(chart: &Chart, rate: f64, schemes: Schemes, is_slide_skipping: bool) -> Parts {
        let tempo = &chart.timing.tempo;
        let timeline = Timeline::new(tempo.clone(), chart.timing.offset);
        let mut notes = Vec::new();
        let mut traces = Vec::new();
        let mut autos = Vec::new();
        for note in chart.ring.iter().flat_map(|ring| &ring.notes) {
            let time = timeline.seconds_at(note.beat);
            let modifiers = note.modifiers;
            let or_break = |kind: Kind, is_break: bool| if is_break { Kind::Break } else { kind };
            let end_of = |duration: &Span| {
                duration
                    .end_beat(note.beat, tempo)
                    .map_or(time, |end| timeline.seconds_at(end))
                    .max(time)
            };
            let played = |part, kind, sensor, lane, end| Note {
                id: note.id,
                part,
                kind: or_break(kind, modifiers.is_break),
                sensor,
                lane,
                time,
                end,
                is_ex: modifiers.is_ex,
                is_mine: modifiers.is_mine,
                state: State::Waiting,
            };
            let button_lane = |key: Key| match schemes.buttons {
                ButtonScheme::Keys => lane(key),
                ButtonScheme::AnyKey => ANY_KEY,
            };
            let touch_lane = |area: TouchArea| match (schemes.touch, area.index()) {
                (TouchScheme::Areas, _) => area_lane(area),
                (TouchScheme::Keys, 1..=8) => usize::from(area.index() - 1),
                _ => ANY_KEY,
            };
            let auto = |part, kind, at| Auto {
                id: note.id,
                part,
                kind: or_break(kind, modifiers.is_break),
                from: time,
                at,
            };
            match &note.kind {
                RingNoteKind::Tap { key, .. } => {
                    notes.push(played(Part::Note, Kind::Tap, Sensor::Button, button_lane(*key), None));
                }
                RingNoteKind::Hold { key, duration } => {
                    let end = Some(end_of(duration));
                    notes.push(played(Part::Note, Kind::Hold, Sensor::Button, button_lane(*key), end));
                }
                RingNoteKind::Touch { area, .. } => match schemes.touch {
                    TouchScheme::Auto => autos.push(auto(Part::Note, Kind::Touch, time)),
                    _ => notes.push(played(Part::Note, Kind::Touch, Sensor::Touch, touch_lane(*area), None)),
                },
                RingNoteKind::TouchHold { area, duration, .. } => {
                    let end = end_of(duration);
                    match schemes.touch {
                        TouchScheme::Auto => autos.push(auto(Part::Note, Kind::Hold, end)),
                        _ => notes.push(played(
                            Part::Note,
                            Kind::Hold,
                            Sensor::Touch,
                            touch_lane(*area),
                            Some(end),
                        )),
                    }
                }
                RingNoteKind::Slide { key, head, tracks } => {
                    if !matches!(head, SlideHead::Hidden { .. }) {
                        notes.push(played(Part::Head, Kind::Tap, Sensor::Button, button_lane(*key), None));
                    }
                    for (index, track) in tracks.iter().enumerate() {
                        let (start, end) = timeline.slide_times(note.beat, track);
                        let kind = if track.modifiers.is_break {
                            Kind::Break
                        } else {
                            Kind::Slide
                        };
                        match schemes.slide {
                            SlideScheme::Auto => autos.push(Auto {
                                id: note.id,
                                part: Part::Path(index),
                                kind,
                                from: start,
                                at: end,
                            }),
                            SlideScheme::Keys | SlideScheme::Areas => {
                                let by_area = schemes.slide == SlideScheme::Areas;
                                let (lanes, leaves, judged) = trace_lanes(*key, track, note.beat, tempo, by_area);
                                let judge_at = start + (end - start) * judged;
                                notes.push(Note {
                                    id: note.id,
                                    part: Part::Path(index),
                                    kind,
                                    sensor: Sensor::Trace,
                                    lane: ANY_KEY,
                                    time: judge_at,
                                    end: None,
                                    is_ex: false,
                                    is_mine: false,
                                    state: State::Waiting,
                                });
                                let stay = (end - judge_at) / rate / FRAME;
                                traces.push((
                                    notes.len() - 1,
                                    time - TRACE_OPENS_EARLY * rate,
                                    Trace {
                                        next: vec![0; lanes.len()],
                                        lanes,
                                        leaves,
                                        from: start,
                                        judge_at,
                                        until: end,
                                        stay,
                                        can_skip: by_area && is_slide_skipping,
                                        is_open: false,
                                    },
                                ));
                            }
                            SlideScheme::HoldAnyKey => notes.push(Note {
                                id: note.id,
                                part: Part::Path(index),
                                kind,
                                sensor: Sensor::Path,
                                lane: ANY_KEY,
                                time: start,
                                end: Some(end),
                                is_ex: false,
                                is_mine: false,
                                state: State::Holding {
                                    grade: Grade::CriticalPerfect,
                                    offset: None,
                                    judged_at: start,
                                },
                            }),
                        }
                    }
                }
                RingNoteKind::Raw { .. } => {}
            }
        }
        Parts { notes, autos, traces }
    }

    /// How many parts are judged: every Tap, Hold, Touch, Touch Hold, slide head and slide path.
    pub fn part_count(&self) -> usize {
        self.kinds.len()
    }

    /// The judgments made so far, in the order they were made.
    pub fn judgments(&self) -> &[Judgment] {
        &self.judgments
    }

    /// The IDs of the Holds and Touch Holds held down now and not yet judged, mines left out, and of the Touch
    /// Holds the judge plays itself that have started and not yet ended. A drawing of the run shows these being held
    /// (D327).
    pub fn holding(&self) -> impl Iterator<Item = ObjectId> + '_ {
        let held = self
            .notes
            .iter()
            .filter(|note| note.part == Part::Note && !note.is_mine && matches!(note.state, State::Holding { .. }))
            .map(|note| note.id);
        let played = self
            .autos
            .iter()
            .filter(|auto| auto.part == Part::Note && auto.from <= self.reached && self.reached < auto.at)
            .map(|auto| auto.id);
        held.chain(played)
    }

    /// Inputs that play every Tap, Hold, slide head and Touch, and every slide path held with any key, as well as
    /// keys can, for VISION's auto play, given as a replay to a judge made the same way, such as with
    /// [`crate::replay::play`] into a new judge or one step at a time as the song plays. Keys are numbered 1 to 8.
    ///
    /// Each note is pressed on its key at its time; the key goes up soon after, or at the end of a Hold or Touch
    /// Hold. A note that any key plays, and a slide path held with any key, take the first key with nothing of its
    /// own nearby, or key 1. Mines are not pressed. A slide path followed by key has each key it runs through
    /// pressed as the star comes to it, and its last key as the star reaches it; a path followed by area that runs
    /// through an inner area is left alone, since a replay holds only keys. Where the chart needs one key twice at
    /// once, the earlier note lets go of the key just before the later one is pressed, so it may not be a Critical
    /// Perfect.
    #[must_use]
    pub fn auto_inputs(&self) -> Vec<crate::replay::Input> {
        use crate::replay::Input;
        let reach = self.frames(BUTTON_WINDOW);
        let tap_length = self.frames(AUTO_TAP_FRAMES);
        // What each note needs: its lane, when its key goes down and when it goes up.
        let wanted: Vec<(usize, f64, f64)> = self
            .notes
            .iter()
            .filter(|note| !note.is_mine && note.sensor != Sensor::Trace && note.lane <= ANY_KEY)
            .map(|note| (note.lane, note.time, note.end.unwrap_or(note.time + tap_length)))
            .collect();
        let mut wanted = wanted;
        wanted.extend(
            self.traces
                .iter()
                .flatten()
                .flat_map(|trace| trace_presses(trace, tap_length)),
        );
        let mut keys: [Vec<(f64, f64)>; 8] = Default::default();
        for &(lane, start, end) in &wanted {
            if lane < ANY_KEY {
                keys[lane].push((start, end));
            }
        }
        for key in &mut keys {
            key.sort_by(|a, b| a.0.total_cmp(&b.0));
        }
        let mut any: Vec<(f64, f64)> = wanted
            .iter()
            .filter(|&&(lane, ..)| lane == ANY_KEY)
            .map(|&(_, start, end)| (start, end))
            .collect();
        any.sort_by(|a, b| a.0.total_cmp(&b.0));
        for (start, end) in any {
            let is_free = |key: &Vec<(f64, f64)>| {
                key.iter()
                    .all(|&(other_start, other_end)| other_end < start - reach || other_start > end + reach)
            };
            let key = keys.iter().position(is_free).unwrap_or(0);
            let at = keys[key].partition_point(|&(other_start, _)| other_start <= start);
            keys[key].insert(at, (start, end));
        }
        let mut inputs = Vec::new();
        for (key, spans) in keys.iter().enumerate() {
            for (index, &(start, end)) in spans.iter().enumerate() {
                // Let go just before the key is needed again.
                let next = spans.get(index + 1).map_or(f64::INFINITY, |&(next, _)| next);
                let release = end.min(next - AUTO_GAP * self.rate).max(start);
                inputs.push(Input::Press {
                    key: key + 1,
                    at: start,
                });
                inputs.push(Input::Release {
                    key: key + 1,
                    at: release,
                });
            }
        }
        // A stable sort keeps each press before its release at the same time.
        inputs.sort_by(|a, b| a.at().total_cmp(&b.at()));
        inputs
    }

    /// Whether key `key` (1 to 8) is down.
    pub fn is_down(&self, key: u8) -> bool {
        Self::key_index(key).is_ok_and(|index| self.keys_down[index] > 0)
    }

    /// Whether touch area `area` is down.
    pub fn is_area_down(&self, area: TouchArea) -> bool {
        self.areas_down[area_position(area)] > 0
    }

    /// How far the player has passed along path `track` of slide `id`, so that the arrows behind can be hidden as
    /// MajdataPlay hides them (D310): where the path leaves the last area the player is done with, 0 before the
    /// first and 1 once the path is judged. A fan counts the line that is furthest behind. `None` for a path that is
    /// not followed by area or by key, which a renderer draws by time.
    pub fn path_passed(&self, id: ObjectId, track: usize) -> Option<f64> {
        self.notes
            .iter()
            .zip(&self.traces)
            .find(|(note, _)| note.id == id && note.part == Part::Path(track))
            .and_then(|(note, trace)| Some(Self::passed(note, trace.as_ref()?)))
    }

    /// [`KeyJudge::path_passed`] for every path followed by area or by key, in the order of the chart.
    pub fn paths_passed(&self) -> Vec<PathPassed> {
        self.notes
            .iter()
            .zip(&self.traces)
            .filter_map(|(note, trace)| {
                let Part::Path(track) = note.part else {
                    return None;
                };
                Some(PathPassed {
                    id: note.id,
                    track,
                    passed: Self::passed(note, trace.as_ref()?),
                })
            })
            .collect()
    }

    fn passed(note: &Note, trace: &Trace) -> f64 {
        if note.state == State::Waiting {
            trace.passed()
        } else {
            1.0
        }
    }

    /// The score of the judgments so far.
    pub fn score(&self) -> Score {
        let mut score = Score::new(&self.kinds);
        for judgment in &self.judgments {
            score.add(judgment.kind, judgment.grade, judgment.timing);
        }
        score
    }

    /// Key `key` (1 to 8) goes down at song time `at`. Pressing a key that is already down, for example through a
    /// second binding, is not a new press.
    ///
    /// # Errors
    ///
    /// Returns [`JudgeError::InvalidKey`] for a key outside 1 to 8, [`JudgeError::NotFinite`] for a time that is not
    /// finite and [`JudgeError::InputInThePast`] for a time before the last input or the last [`KeyJudge::advance`];
    /// the judge is left as it was.
    pub fn press(&mut self, key: u8, at: f64) -> Result<(), JudgeError> {
        let key = Self::key_index(key)?;
        self.settle_before(at)?;
        if self.keys_down[key] > 0 {
            self.keys_down[key] = self.keys_down[key].saturating_add(1);
            return Ok(());
        }
        let was_any_down = self.any_down();
        let was_lane_down = self.is_lane_down(key);
        self.keys_down[key] = 1;
        if !was_lane_down {
            self.went_down(key, at);
        }
        if !was_any_down {
            self.went_down(ANY_KEY, at);
        }
        self.pressed(Some(key), None, at);
        Ok(())
    }

    /// Touch area `area` goes down at song time `at`, as when a finger enters it on a touch screen. Touching an area
    /// that is already down, for example with a second finger, is not a new touch.
    ///
    /// The A area of a key also presses that key for its Taps, Holds and slide heads, for Touches played by key and
    /// for slide paths followed by key, as MajdataPlay's touch screen does; a key held and its A area touched count as
    /// one key down. Other areas play only the Touches of [`TouchScheme::Areas`], the slide paths of
    /// [`SlideScheme::Areas`] and the notes that any key plays.
    ///
    /// # Errors
    ///
    /// Returns [`JudgeError::NotFinite`] for a time that is not finite and [`JudgeError::InputInThePast`] for a time
    /// before the last input or the last [`KeyJudge::advance`]; the judge is left as it was.
    pub fn press_area(&mut self, area: TouchArea, at: f64) -> Result<(), JudgeError> {
        self.settle_before(at)?;
        let position = area_position(area);
        if self.areas_down[position] > 0 {
            self.areas_down[position] = self.areas_down[position].saturating_add(1);
            return Ok(());
        }
        let was_any_down = self.any_down();
        let key = (area.group() == TouchGroup::A).then_some(position);
        let was_key_down = key.is_some_and(|key| self.is_lane_down(key));
        self.areas_down[position] = 1;
        self.went_down(FIRST_AREA_LANE + position, at);
        if let Some(key) = key
            && !was_key_down
        {
            self.went_down(key, at);
        }
        if !was_any_down {
            self.went_down(ANY_KEY, at);
        }
        self.pressed(key, Some(FIRST_AREA_LANE + position), at);
        Ok(())
    }

    /// A new press of `key`, of the lane of an area, or of both, at `at`: hits the note it can and moves slide paths
    /// on, and sets off mines of any key when it does neither.
    fn pressed(&mut self, key: Option<usize>, area: Option<usize>, at: f64) {
        let mut is_hit = false;
        if let Some(key) = key {
            let button_lane = if self.is_any_button { ANY_KEY } else { key };
            is_hit = self.hit_button(button_lane, at) || self.hit_touch(key, at);
        }
        if let Some(lane) = area {
            is_hit = is_hit || self.hit_touch(lane, at);
        }
        is_hit = is_hit || self.hit_touch(ANY_KEY, at);
        for position in 0..self.open_traces.len() {
            is_hit |= self.follow(self.open_traces[position], at);
        }
        let notes = &self.notes;
        self.open_traces.retain(|&index| notes[index].state == State::Waiting);
        if !is_hit {
            self.set_off_stray_mines(at);
        }
    }

    /// Key `key` (1 to 8) goes up at song time `at`. Releasing a key that is not down is ignored.
    ///
    /// # Errors
    ///
    /// The same as [`KeyJudge::press`].
    pub fn release(&mut self, key: u8, at: f64) -> Result<(), JudgeError> {
        let key = Self::key_index(key)?;
        self.settle_before(at)?;
        if self.keys_down[key] == 0 {
            return Ok(());
        }
        self.keys_down[key] -= 1;
        if self.keys_down[key] == 0 {
            if !self.is_lane_down(key) {
                self.went_up(key, at);
            }
            if !self.any_down() {
                self.went_up(ANY_KEY, at);
            }
        }
        Ok(())
    }

    /// Touch area `area` goes up at song time `at`. Releasing an area that is not down is ignored.
    ///
    /// # Errors
    ///
    /// The same as [`KeyJudge::press_area`].
    pub fn release_area(&mut self, area: TouchArea, at: f64) -> Result<(), JudgeError> {
        self.settle_before(at)?;
        let position = area_position(area);
        if self.areas_down[position] == 0 {
            return Ok(());
        }
        self.areas_down[position] -= 1;
        if self.areas_down[position] == 0 {
            self.went_up(FIRST_AREA_LANE + position, at);
            if area.group() == TouchGroup::A && !self.is_lane_down(position) {
                self.went_up(position, at);
            }
            if !self.any_down() {
                self.went_up(ANY_KEY, at);
            }
        }
        Ok(())
    }

    /// Sets which keys (1 to 8) are down at song time `at`, as when play picks up again after a pause.
    ///
    /// A pause stops the judge where it is: while the song is rewound and replayed up to the pause point, the inputs
    /// are not given to the judge, so they score nothing and cause no Miss. When play reaches the pause point again,
    /// this tells the judge which keys the player holds there. Keys that are no longer down are released. Keys that
    /// went down count as held, so a Hold, Touch Hold or slide path caught again goes on and a mine Hold whose key is
    /// down goes off (a mine that any key plays goes off only on a press), but they are not presses and hit no Tap,
    /// Hold head, slide head or Touch. Judgments made before the pause stay as they were. Touch areas are left as
    /// they are; [`KeyJudge::hold_areas`] sets them.
    ///
    /// # Errors
    ///
    /// The same as [`KeyJudge::press`]; a key outside 1 to 8 gives [`JudgeError::InvalidKey`].
    pub fn hold_keys(&mut self, at: f64, keys: &[u8]) -> Result<(), JudgeError> {
        let mut held = [0; 8];
        for &key in keys {
            held[Self::key_index(key)?] = 1;
        }
        self.settle_before(at)?;
        let areas = self.areas_down.map(|down| down.min(1));
        self.hold(at, held, areas);
        Ok(())
    }

    /// Sets which touch areas are down at song time `at`, as [`KeyJudge::hold_keys`] does for keys. Keys are left as
    /// they are.
    ///
    /// # Errors
    ///
    /// The same as [`KeyJudge::press_area`].
    pub fn hold_areas(&mut self, at: f64, areas: &[TouchArea]) -> Result<(), JudgeError> {
        let mut held = [0; AREA_COUNT];
        for &area in areas {
            held[area_position(area)] = 1;
        }
        self.settle_before(at)?;
        let keys = self.keys_down.map(|down| down.min(1));
        self.hold(at, keys, held);
        Ok(())
    }

    /// Sets how many times each key and area is down at `at`, without pressing anything.
    fn hold(&mut self, at: f64, keys: [u32; 8], areas: [u32; AREA_COUNT]) {
        let before: [bool; LANES] = std::array::from_fn(|lane| self.is_lane_down(lane));
        for (down, held) in self.keys_down.iter_mut().zip(keys) {
            // A key that stays down keeps its count, so that a second binding still lets go of it.
            if held == 0 || *down == 0 {
                *down = held;
            }
        }
        for (down, held) in self.areas_down.iter_mut().zip(areas) {
            if held == 0 || *down == 0 {
                *down = held;
            }
        }
        let after: [bool; LANES] = std::array::from_fn(|lane| self.is_lane_down(lane));
        // Lanes go down before others go up, so that what any key holds is not let go in between.
        for lane in 0..LANES {
            if after[lane] && !before[lane] {
                self.went_down(lane, at);
            }
        }
        for lane in 0..LANES {
            if before[lane] && !after[lane] {
                self.went_up(lane, at);
            }
        }
        for position in 0..self.open_traces.len() {
            self.follow(self.open_traces[position], at);
        }
        let notes = &self.notes;
        self.open_traces.retain(|&index| notes[index].state == State::Waiting);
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

    /// Settles everything before `at`, as an input at `at` does first, so that inputs at `at` cannot fail for their
    /// time.
    pub(super) fn settle(&mut self, at: f64) -> Result<(), JudgeError> {
        self.settle_before(at)
    }

    fn key_index(key: u8) -> Result<usize, JudgeError> {
        if (1..=8).contains(&key) {
            Ok(usize::from(key - 1))
        } else {
            Err(JudgeError::InvalidKey(key))
        }
    }

    /// `count` frames of real time in song seconds.
    fn frames(&self, count: f64) -> f64 {
        count * FRAME * self.rate * self.windows
    }

    fn any_down(&self) -> bool {
        self.keys_down.iter().chain(&self.areas_down).any(|&down| down > 0)
    }

    /// Whether a lane is down: a key when it or its A area is, any key when anything is, and an area when it is.
    fn is_lane_down(&self, lane: usize) -> bool {
        match lane {
            ANY_KEY => self.any_down(),
            // The first eight areas are A1 to A8.
            key if key < ANY_KEY => self.keys_down[key] > 0 || self.areas_down[key] > 0,
            area => self
                .areas_down
                .get(area - FIRST_AREA_LANE)
                .is_some_and(|&down| down > 0),
        }
    }

    /// Queues a note and schedules its timers.
    fn prepare(&mut self, index: usize) {
        let note = self.notes[index];
        match note.sensor {
            Sensor::Button | Sensor::Touch if note.is_mine && note.lane == ANY_KEY => self.stray_mines.push(index),
            Sensor::Button => self.buttons[note.lane].push(index),
            Sensor::Touch => self.touches[note.lane].push(index),
            Sensor::Path | Sensor::Trace => {}
        }
        let late = match note.sensor {
            Sensor::Button if note.is_mine => BUTTON_MINE_WINDOW,
            Sensor::Button => BUTTON_WINDOW,
            Sensor::Touch if note.is_mine => 0.0,
            Sensor::Touch => TOUCH_LATE_WINDOW,
            Sensor::Trace => PATH_LATE_WINDOW,
            Sensor::Path => 0.0,
        };
        // A path followed by key runs out of time counted from the end of the star's travel, not its judgment time.
        let from = self.traces[index].as_ref().map_or(note.time, |trace| trace.until);
        if note.is_mine {
            self.schedule(from + self.frames(late), Event::MinePassed(index));
        } else if note.sensor != Sensor::Path {
            self.schedule(from + self.frames(late), Event::Miss(index));
        }
        if self.is_classic_hold(index) {
            // A classic Hold ends when its key is let go, or at the latest a while past its end.
            if let Some(end) = note.end {
                self.schedule(end + self.frames(CLASSIC_HOLD_OVERRUN), Event::End(index));
            }
        } else if let Some(end) = note.end {
            self.schedule(end, Event::End(index));
            let ignored = match note.sensor {
                Sensor::Button => BUTTON_HOLD_IGNORED,
                Sensor::Touch => TOUCH_HOLD_IGNORED,
                Sensor::Path | Sensor::Trace => 0.0,
            };
            let tail = if note.sensor == Sensor::Path {
                0.0
            } else {
                HOLD_TAIL_IGNORED
            };
            let start = note.time + self.frames(ignored);
            let body_end = end - self.frames(tail);
            if !note.is_mine && body_end > start {
                self.bodies[index] = Some(Body {
                    start,
                    end: body_end,
                    up: 0.0,
                    up_since: None,
                    is_open: false,
                });
                self.schedule(start, Event::BodyStart(index));
                self.schedule(body_end, Event::BodyEnd(index));
            }
        }
    }

    fn schedule(&mut self, at: f64, event: Event) {
        self.timers_made += 1;
        self.timers.push(Timer {
            at,
            order: self.timers_made,
            event,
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
            self.run(timer.event, timer.at);
        }
    }

    fn run(&mut self, event: Event, at: f64) {
        match event {
            Event::Miss(index) if self.notes[index].state != State::Waiting => {}
            Event::Miss(index) => {
                if let Some(trace) = &self.traces[index] {
                    let grade = if trace.remaining() <= 1 {
                        Grade::Good
                    } else {
                        Grade::Miss
                    };
                    let timing = (grade == Grade::Good).then_some(Timing::Late);
                    self.open_traces.retain(|&open| open != index);
                    self.push(index, grade, timing, at, None);
                } else {
                    self.judge_head(index, at, None);
                }
            }
            Event::TraceOpen(index) => {
                if let Some(trace) = &mut self.traces[index] {
                    trace.is_open = true;
                }
                self.open_traces.push(index);
                self.follow(index, at);
                if self.notes[index].state != State::Waiting {
                    self.open_traces.retain(|&open| open != index);
                }
            }
            Event::MinePassed(index) => {
                let note = self.notes[index];
                if note.state != State::Waiting {
                    return;
                }
                match note.end {
                    None => self.judge_mine(index, at, None),
                    Some(end) => {
                        self.notes[index].state = State::Holding {
                            grade: Grade::CriticalPerfect,
                            offset: None,
                            judged_at: at,
                        };
                        let is_stray = note.lane == ANY_KEY;
                        if !is_stray && self.is_lane_down(note.lane) {
                            self.judge_mine(index, at, Some(Timing::Late));
                        } else if at >= end {
                            // A mine Hold shorter than its window has already ended.
                            self.judge_mine(index, at, None);
                        } else if is_stray {
                            // Keys held for other notes do not set off a mine Hold of any key.
                            self.stray_watched.push(index);
                        } else {
                            self.watched[note.lane].push(index);
                        }
                    }
                }
            }
            Event::BodyStart(index) => {
                let lane = self.notes[index].lane;
                let is_up = !self.is_lane_down(lane);
                if let Some(body) = &mut self.bodies[index] {
                    body.is_open = true;
                    body.up_since = is_up.then_some(at);
                }
                self.watched[lane].push(index);
            }
            Event::BodyEnd(index) => {
                self.close_gap(index, at);
                if let Some(body) = &mut self.bodies[index] {
                    body.is_open = false;
                }
                let lane = self.notes[index].lane;
                self.watched[lane].retain(|&watched| watched != index);
            }
            Event::End(index) => {
                let note = self.notes[index];
                if let State::Holding { .. } = note.state {
                    if note.is_mine {
                        self.watched[note.lane].retain(|&watched| watched != index);
                        self.stray_watched.retain(|&watched| watched != index);
                        self.judge_mine(index, at, None);
                    } else {
                        self.finish_hold(index, at);
                    }
                }
            }
            Event::Auto(index) => {
                let auto = self.autos[index];
                self.judgments.push(Judgment {
                    id: auto.id,
                    part: auto.part,
                    kind: auto.kind,
                    grade: Grade::CriticalPerfect,
                    timing: None,
                    at,
                    offset: None,
                });
            }
        }
    }

    /// The keys of `lane` went down at `at`: watched mine Holds go off and Holds stop counting time up.
    fn went_down(&mut self, lane: usize, at: f64) {
        for position in 0..self.watched[lane].len() {
            let index = self.watched[lane][position];
            if self.notes[index].is_mine {
                if matches!(self.notes[index].state, State::Holding { .. }) {
                    self.judge_mine(index, at, Some(Timing::Late));
                }
            } else {
                self.close_gap(index, at);
            }
        }
        let notes = &self.notes;
        self.watched[lane].retain(|&index| notes[index].state != State::Done);
    }

    /// The keys of `lane` went up at `at`: Holds start counting time up, and classic Holds end.
    fn went_up(&mut self, lane: usize, at: f64) {
        // Ending a classic Hold takes it off the list, so the list is walked as it was.
        for index in self.watched[lane].clone() {
            if self.is_classic_hold(index) {
                self.finish_hold(index, at);
            } else if let Some(body) = &mut self.bodies[index] {
                body.up_since = Some(at);
            }
        }
        let notes = &self.notes;
        self.watched[lane].retain(|&index| notes[index].state != State::Done);
    }

    /// Whether the note at `index` is a Hold judged by the classic rules.
    fn is_classic_hold(&self, index: usize) -> bool {
        let note = &self.notes[index];
        self.is_classic && note.sensor == Sensor::Button && note.end.is_some() && !note.is_mine
    }

    /// Moves a slide path followed by key on through every key it needs next that is down at `at`, and judges it when
    /// none is left. Returns whether the path moved on.
    fn follow(&mut self, index: usize, at: f64) -> bool {
        if self.notes[index].state != State::Waiting {
            return false;
        }
        let down: [bool; LANES] = std::array::from_fn(|lane| self.is_lane_down(lane));
        let Some(trace) = &mut self.traces[index] else {
            return false;
        };
        if !trace.is_open {
            return false;
        }
        let mut has_moved = false;
        let can_skip = trace.can_skip;
        for (lanes, next) in trace.lanes.iter().zip(&mut trace.next) {
            let is_down = |at: usize| lanes.get(at).is_some_and(|&lane| down[lane]);
            loop {
                if is_down(*next) {
                    *next += 1;
                } else if can_skip && is_down(*next + 1) {
                    // The area after the next one is down: the next one is skipped, as MajdataPlay allows.
                    *next += 2;
                } else {
                    break;
                }
                has_moved = true;
            }
        }
        if trace.remaining() > 0 {
            return has_moved;
        }
        let offset = (at - trace.judge_at) / self.rate;
        let graded = offset / self.windows;
        let grade = if self.is_classic {
            classic_path_grade(graded)
        } else {
            path_timing_grade(graded, trace.stay)
        };
        self.push(index, grade, timing_of(Some(offset)), at, Some(offset));
        true
    }

    /// Ends the time a Hold's key was up, if it was, at `at`.
    fn close_gap(&mut self, index: usize, at: f64) {
        let forgiven = self.frames(HOLD_RELEASE_FORGIVEN);
        let judged_at = match self.notes[index].state {
            State::Holding { judged_at, .. } => judged_at,
            State::Waiting => f64::INFINITY,
            State::Done => return,
        };
        if let Some(body) = &mut self.bodies[index]
            && body.is_open
            && let Some(since) = body.up_since.take()
        {
            let length = at.min(body.end) - since;
            // A short time up is forgiven only when the head had already been judged as it started.
            if length > forgiven || judged_at > since {
                body.up += length.max(0.0);
            }
        }
    }

    /// A press at `at` that hit nothing sets off every mine of any key whose window it is in and every mine Hold of
    /// any key that lasts.
    fn set_off_stray_mines(&mut self, at: f64) {
        for position in 0..self.stray_watched.len() {
            let index = self.stray_watched[position];
            if matches!(self.notes[index].state, State::Holding { .. }) {
                self.judge_mine(index, at, Some(Timing::Late));
            }
        }
        self.stray_watched.clear();
        while self
            .stray_mines
            .get(self.stray_front)
            .is_some_and(|&index| self.notes[index].state != State::Waiting)
        {
            self.stray_front += 1;
        }
        let latest = at + self.frames(BUTTON_MINE_WINDOW.max(TOUCH_EARLY_WINDOW));
        for position in self.stray_front..self.stray_mines.len() {
            let index = self.stray_mines[position];
            let note = self.notes[index];
            if note.time > latest {
                break;
            }
            let (early, late) = match note.sensor {
                Sensor::Touch => (TOUCH_EARLY_WINDOW, 0.0),
                _ => (BUTTON_MINE_WINDOW, BUTTON_MINE_WINDOW),
            };
            let offset = at - note.time;
            if note.state == State::Waiting && offset >= -self.frames(early) && offset <= self.frames(late) {
                self.hit(index, at);
            }
        }
    }

    /// Tries the earliest unjudged Tap, Hold or slide head of `key` against a press at `at`.
    fn hit_button(&mut self, key: usize, at: f64) -> bool {
        let Some(index) = self.front(true, key) else {
            return false;
        };
        let note = self.notes[index];
        let window = self.frames(if note.is_mine {
            BUTTON_MINE_WINDOW
        } else {
            BUTTON_WINDOW
        });
        if (at - note.time).abs() > window {
            return false;
        }
        self.hit(index, at);
        true
    }

    /// Tries the earliest unjudged Touch of `lane` against a press at `at`.
    fn hit_touch(&mut self, lane: usize, at: f64) -> bool {
        let Some(index) = self.front(false, lane) else {
            return false;
        };
        let note = self.notes[index];
        let late = if note.is_mine { 0.0 } else { TOUCH_LATE_WINDOW };
        let offset = at - note.time;
        if offset < -self.frames(TOUCH_EARLY_WINDOW) || offset > self.frames(late) {
            return false;
        }
        self.hit(index, at);
        true
    }

    /// The earliest unjudged note of a queue.
    fn front(&mut self, is_button: bool, lane: usize) -> Option<usize> {
        let (queue, front) = if is_button {
            (&self.buttons[lane], &mut self.button_fronts[lane])
        } else {
            (&self.touches[lane], &mut self.touch_fronts[lane])
        };
        while queue
            .get(*front)
            .is_some_and(|&index| self.notes[index].state != State::Waiting)
        {
            *front += 1;
        }
        queue.get(*front).copied()
    }

    /// A press at `at` hits a note.
    fn hit(&mut self, index: usize, at: f64) {
        let note = self.notes[index];
        let offset = (at - note.time) / self.rate;
        if note.is_mine {
            let timing = if offset <= 0.0 { Timing::Fast } else { Timing::Late };
            self.judge_mine(index, at, Some(timing));
        } else {
            self.judge_head(index, at, Some(offset));
        }
    }

    /// Judges the head of a note at `at`: pressed `offset` real seconds from its time, or missed.
    fn judge_head(&mut self, index: usize, at: f64, offset: Option<f64>) {
        let note = self.notes[index];
        let grade = match offset {
            None => Grade::Miss,
            Some(_) if note.is_ex => Grade::CriticalPerfect,
            Some(offset) => match note.sensor {
                Sensor::Touch => Grade::of_touch(offset / self.windows),
                _ => Grade::of_tap(offset / self.windows),
            }
            .unwrap_or(Grade::Good),
        };
        match note.end {
            None => self.push(index, grade, timing_of(offset), at, offset),
            Some(_) if self.is_classic_hold(index) => {
                if grade == Grade::Miss {
                    self.push(index, grade, None, at, None);
                } else {
                    self.notes[index].state = State::Holding {
                        grade,
                        offset,
                        judged_at: at,
                    };
                    self.watched[note.lane].push(index);
                }
            }
            Some(end) => {
                self.notes[index].state = State::Holding {
                    grade,
                    offset,
                    judged_at: at,
                };
                // A Hold shorter than its head's window can end before its head is judged.
                if at >= end {
                    self.finish_hold(index, at);
                }
            }
        }
    }

    fn judge_mine(&mut self, index: usize, at: f64, set_off: Option<Timing>) {
        let grade = if set_off.is_some() {
            Grade::Miss
        } else {
            Grade::CriticalPerfect
        };
        self.push(index, grade, set_off, at, None);
    }

    fn finish_hold(&mut self, index: usize, at: f64) {
        let note = self.notes[index];
        let State::Holding { grade, offset, .. } = note.state else {
            return;
        };
        if self.is_classic_hold(index) {
            let end = note.end.unwrap_or(note.time);
            let released = (at - end) / self.rate;
            let frames = released.abs() / FRAME / self.windows;
            let window = CLASSIC_HOLD_RELEASE_WINDOWS[usize::from(released >= 0.0)];
            let (grade, timing, offset) = if frames < window {
                (grade, timing_of(offset), offset)
            } else {
                (Grade::Good, timing_of(Some(released)), Some(released))
            };
            self.watched[note.lane].retain(|&watched| watched != index);
            self.push(index, grade, timing, at, offset);
            return;
        }
        // The checked stretch of a path ends with it.
        self.close_gap(index, at);
        let is_late = offset.is_none_or(|offset| offset >= 0.0);
        let (grade, timing) = match self.bodies[index] {
            Some(body) => {
                let length = body.end - body.start;
                let share = ((length - body.up) / length).clamp(0.0, 1.0);
                if note.sensor == Sensor::Path {
                    (path_grade(share), None)
                } else {
                    hold_grade(grade, is_late, share)
                }
            }
            None => (grade, timing_of(offset)),
        };
        self.watched[note.lane].retain(|&watched| watched != index);
        self.push(index, grade, timing, at, offset);
    }

    fn push(&mut self, index: usize, grade: Grade, timing: Option<Timing>, at: f64, offset: Option<f64>) {
        let note = &mut self.notes[index];
        note.state = State::Done;
        self.judgments.push(Judgment {
            id: note.id,
            part: note.part,
            kind: note.kind,
            grade: grade.under(self.strictness),
            timing,
            at,
            offset,
        });
    }
}

fn lane(key: Key) -> usize {
    usize::from(key.number() - 1)
}

fn timing_of(offset: Option<f64>) -> Option<Timing> {
    match offset {
        Some(offset) if offset < 0.0 => Some(Timing::Fast),
        Some(offset) if offset > 0.0 => Some(Timing::Late),
        _ => None,
    }
}

/// The grade of a Hold from the grade of its head, the side of its head and the share of its checked stretch that
/// its key was down.
fn hold_grade(head: Grade, is_late: bool, share: f64) -> (Grade, Option<Timing>) {
    let side = Some(if is_late { Timing::Late } else { Timing::Fast });
    if head == Grade::Miss {
        return if share >= 0.05 {
            (Grade::Good, Some(Timing::Late))
        } else {
            (Grade::Miss, None)
        };
    }
    let group = head.group();
    let grade = if share >= 1.0 {
        match group {
            Group::CriticalPerfect | Group::Perfect => head,
            _ => Grade::Great1,
        }
    } else if share >= 0.67 {
        match group {
            Group::CriticalPerfect => Grade::Perfect2,
            Group::Perfect => head,
            _ => Grade::Great1,
        }
    } else if share >= 0.33 {
        match group {
            Group::CriticalPerfect => Grade::Great2,
            _ => Grade::Great1,
        }
    } else {
        Grade::Good
    };
    let timing = if grade == Grade::CriticalPerfect { None } else { side };
    (grade, timing)
}

/// The presses that follow `trace` by key as auto play: each key of each line as the star leaves the key before
/// it, held for `length`, and the last key of each line as the star reaches it. A trace with an area that no key
/// presses gets none.
fn trace_presses(trace: &Trace, length: f64) -> Vec<(usize, f64, f64)> {
    if trace.lanes.iter().flatten().any(|&lane| lane >= ANY_KEY) {
        return Vec::new();
    }
    let span = trace.until - trace.from;
    let mut presses: Vec<(usize, f64, f64)> = Vec::new();
    for (lanes, leaves) in trace.lanes.iter().zip(&trace.leaves) {
        for (position, &lane) in lanes.iter().enumerate() {
            let at = if position + 1 == lanes.len() {
                trace.judge_at
            } else {
                position
                    .checked_sub(1)
                    .map_or(trace.from, |before| trace.from + span * leaves[before].elapsed)
            };
            // The lines of a fan share their first keys, which are pressed once.
            if !presses
                .iter()
                .any(|&(other, other_at, _)| other == lane && other_at == at)
            {
                presses.push((lane, at, at + length));
            }
        }
    }
    presses
}

/// Lanes in each branch, exits from them, and the elapsed fraction when all branches reach their last area.
fn trace_lanes(
    start: Key,
    track: &SlideTrack,
    head: Rational,
    tempo: &TempoMap,
    by_area: bool,
) -> (Vec<Vec<usize>>, Vec<Vec<AreaExit>>, f64) {
    let lines = path_lines(&track.segments);
    let mut lanes = Vec::with_capacity(lines.len());
    let mut leaves = Vec::with_capacity(lines.len());
    let mut judged: f64 = 0.0;
    for line in &lines {
        let timing = geometry::SlideTiming::new(start, line, track, head, tempo).unwrap_or_default();
        let (keys, distances, enter) = line_lanes(start, line, by_area);
        lanes.push(keys);
        leaves.push(
            distances
                .into_iter()
                .map(|distance| AreaExit {
                    distance,
                    elapsed: timing.time_at(distance),
                })
                .collect(),
        );
        judged = judged.max(timing.time_at(enter));
    }
    (lanes, leaves, judged.clamp(0.0, 1.0))
}

/// The lines a slide path is judged along: the path itself, or for a path that ends in a fan (Simai `w`) the three
/// lines to the key before its end, its end and the key after. A fan earlier in the path is its middle line.
pub(super) fn path_lines(segments: &[SlideSegment]) -> Vec<Vec<SlideSegment>> {
    let middle: Vec<SlideSegment> = segments
        .iter()
        .map(|segment| match segment.shape {
            SlideShape::Fan => SlideSegment {
                shape: SlideShape::Straight,
                ..segment.clone()
            },
            _ => segment.clone(),
        })
        .collect();
    match segments.last() {
        Some(last) if last.shape == SlideShape::Fan => [-1, 0, 1]
            .into_iter()
            .map(|steps| {
                let mut line = middle.clone();
                if let Some(end) = line.last_mut() {
                    end.end = last.end.rotate(steps);
                }
                line
            })
            .collect(),
        _ => vec![middle],
    }
}

/// The lanes one line of a slide path needs, in order: the keys of its A and B areas, or with `by_area` its A, B
/// and C areas themselves, where the line leaves each of them, and the fraction of the line at which it reaches its
/// last area.
fn line_lanes(start: Key, segments: &[SlideSegment], by_area: bool) -> (Vec<usize>, Vec<f64>, f64) {
    let path = geometry::slide_path(start, segments);
    let mut lanes: Vec<usize> = Vec::new();
    let mut leaves: Vec<f64> = Vec::new();
    let mut last = 1.0;
    for visit in geometry::judgment_areas(&path) {
        let lane = if by_area {
            area_lane(visit.area)
        } else if visit.area.group() == TouchGroup::C {
            continue;
        } else {
            usize::from(visit.area.index() - 1)
        };
        if lanes.last() == Some(&lane) {
            if let Some(leave) = leaves.last_mut() {
                *leave = visit.leave;
            }
        } else {
            lanes.push(lane);
            leaves.push(visit.leave);
        }
        last = visit.enter;
    }
    if lanes.is_empty() {
        lanes.push(if by_area {
            area_lane(touch_area_of_key(start))
        } else {
            lane(start)
        });
        leaves.push(1.0);
        last = 0.0;
    }
    (lanes, leaves, last)
}

/// The A area of a key.
pub(super) fn touch_area_of_key(key: Key) -> TouchArea {
    // Keys are numbered 1 to 8, as A areas are.
    TouchArea::new(TouchGroup::A, key.number()).unwrap_or(TouchArea::CENTER)
}

/// Where an area is in the order of [`AREA_COUNT`].
pub(super) fn area_position(area: TouchArea) -> usize {
    let index = usize::from(area.index().max(1) - 1);
    match area.group() {
        TouchGroup::A => index,
        TouchGroup::B => 8 + index,
        TouchGroup::C => 16,
        TouchGroup::D => 17 + index,
        TouchGroup::E => 25 + index,
    }
}

/// The lane of an area.
fn area_lane(area: TouchArea) -> usize {
    FIRST_AREA_LANE + area_position(area)
}

/// The grade of a slide path followed by key that was done `offset` real seconds from its judgment time, when the
/// star stays `stay` frames in its last area.
fn path_timing_grade(offset: f64, stay: f64) -> Grade {
    let frames = offset.abs() / FRAME;
    let perfect = PATH_PERFECT_WINDOW + (stay / 4.0).clamp(0.0, PATH_PERFECT_WIDENED);
    if frames <= perfect / 3.0 {
        Grade::CriticalPerfect
    } else if frames <= perfect * 2.0 / 3.0 {
        Grade::Perfect2
    } else if frames <= perfect {
        Grade::Perfect3
    } else if frames <= PATH_GREAT_WINDOWS[0] {
        Grade::Great1
    } else if frames <= PATH_GREAT_WINDOWS[1] {
        Grade::Great2
    } else if frames <= PATH_GREAT_WINDOWS[2] {
        Grade::Great3
    } else {
        Grade::Good
    }
}

/// The grade of a slide path followed by key that was done `offset` real seconds from its judgment time, in the
/// classic mode.
fn classic_path_grade(offset: f64) -> Grade {
    let frames = offset.abs() / FRAME;
    const GRADES: [Grade; 6] = [
        Grade::CriticalPerfect,
        Grade::Perfect2,
        Grade::Perfect3,
        Grade::Great1,
        Grade::Great2,
        Grade::Great3,
    ];
    CLASSIC_PATH_WINDOWS
        .iter()
        .zip(GRADES)
        .find(|(window, _)| frames <= **window)
        .map_or(Grade::Good, |(_, grade)| grade)
}

/// The grade of a slide path held with any key, from the share of its travel that a key was down.
fn path_grade(share: f64) -> Grade {
    if share < 0.05 {
        Grade::Miss
    } else {
        hold_grade(Grade::CriticalPerfect, true, share).0
    }
}

#[cfg(test)]
mod tests;
