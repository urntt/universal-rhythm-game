//! Turning a whole chart over, and changing every note of it: the mirror and rotation mods of VISION's chart
//! transforms, and its All Break, All EX and All Touch note changes.
//!
//! A [`Transform`] changes where every note sits and leaves when it is hit alone, so a player can practise a chart
//! with the other hand or check how it reads the other way round. Ring charts can be mirrored either way and rotated
//! by whole keys. Line charts can be mirrored either way and turned half a circle; other rotations would push lines
//! off a canvas that is wider than it is tall. A [`NoteChange`] turns every ring note into a break, an EX note or a
//! touch note, hides slide heads, or turns touches into taps. [`random`] picks a transform from a seed, [`shuffle`]
//! moves each ring note on its own, as S-Random, [`phrase_shuffle`] turns each phrase on its own, on a ring or on
//! lines, [`random_types`] gives each note a kind picked from a seed, [`sway_lines`] sways the judgment lines
//! about, and [`dynamic_speed`] changes the note speed every bar.
//!
//! # Examples
//!
//! ```
//! use urg_converter::transform::{Transform, apply};
//! use urg_format_simai::Simai;
//! use urg_urc::ChartFormat;
//! use urg_urc::ring::RingNoteKind;
//!
//! let mut document = Simai.import(b"&inote_5=(120){4}1,2>4[8:1],E\n")?.document;
//! let chart = &mut document.charts[0];
//! apply(chart, Transform::MirrorLeftRight)?;
//! let ring = chart.ring.as_ref().expect("a ring chart");
//! // Key 1 at the top right becomes key 8 at the top left.
//! assert!(matches!(ring.notes[0].kind, RingNoteKind::Tap { key, .. } if key.number() == 8));
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```

use std::collections::HashSet;

use serde::{Deserialize, Serialize};
use thiserror::Error;
use urg_core::Rational;
use urg_urc::line::{Event, EventLayer, EventValue, JudgeLine, LineNote, LineNoteKind, LinePlayfield, LineSide};
use urg_urc::ring::{
    Key, PathStep, RingNote, RingNoteKind, RingPlayfield, SlideHead, SlideShape, SpeedChange, SpeedTarget, TapStyle,
    TouchArea, TouchGroup,
};
use urg_urc::{Chart, Extensions, IdAllocator, ObjectId};

/// A change to where every note of a chart sits.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "kind")]
pub enum Transform {
    /// Swaps left and right, as if the chart were seen in a mirror beside it.
    MirrorLeftRight,
    /// Swaps top and bottom. Line notes then fall from the other side of their line.
    MirrorUpDown,
    /// Turns the chart clockwise by `steps` eighths of a circle, one key on the ring. Negative steps turn it the
    /// other way.
    Rotate {
        /// The number of eighths to turn.
        steps: i32,
    },
}

/// A transform that the chart cannot take.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum TransformError {
    /// The chart has no unused ID above its highest object ID.
    #[error(transparent)]
    IdsExhausted(#[from] urg_urc::IdExhausted),
    /// Line charts turn only by half circles.
    #[error("a line chart can only turn by half a circle, not by {steps} eighths")]
    LineRotation {
        /// The eighths asked for.
        steps: i32,
    },
}

/// A change to every ring note of a chart, like the note changes of MajdataPlay's mods.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "kind")]
pub enum NoteChange {
    /// Makes every note, slide head and slide path a break.
    AllBreak,
    /// Makes every note and slide head an EX note.
    AllEx,
    /// Turns every tap and slide head into a touch in the `A` area of its key and every hold into a touch hold
    /// there. Slides keep their paths with no head.
    AllTouch,
    /// Hides the head of every slide, which then fades in with no tap to hit (Simai `?`).
    NoSlideHeads,
    /// Turns every touch into a tap and every touch hold into a hold on the key of the same number, as
    /// MajdataPlay's falling mode does. Touches in the `C` area have no key and stay as they are, and touches that
    /// would land on a key that a tap, hold, slide head or another turned touch takes at the same beat are removed.
    TouchToTap,
    /// Simplifies gestures that need more than one finger or a wide sweep (D285): a slide with several paths from
    /// the same head (Simai `*`) keeps only its first, and a fan (Simai `w`) becomes one straight line to its end.
    /// The removed paths are counted in [`Applied::tracks_removed`].
    Simplify,
}

/// What a transform or a note change left as it was or added.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Applied {
    /// Ring notes kept as the text of their source format, which the change cannot read and leaves as they were.
    pub raw_notes: usize,
    /// The notes the change added, such as the touches that replace slide heads.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub added: Vec<ObjectId>,
    /// The notes the change removed, such as touches that would land on a key already taken.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub removed: Vec<ObjectId>,
    /// Notes the change could not turn and left as they were, such as touches in the `C` area.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub skipped: usize,
    /// The slide paths the change removed, such as the extra paths [`NoteChange::Simplify`] takes away.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub tracks_removed: usize,
}

fn is_zero(count: &usize) -> bool {
    *count == 0
}

/// Where a ring transform sends things, as a map of the eight directions around the ring.
///
/// Directions are numbered 0 to 7 clockwise. Keys and the `A`, `B` areas point at `22.5° + 45° × n`, the `D`, `E`
/// areas and the slide code circles 1 to 8 at `45° × n`.
#[derive(Debug, Clone, Copy)]
struct RingMap {
    /// Whether the transform is a mirror, which turns clockwise paths into counterclockwise ones.
    is_mirror: bool,
    /// Sends key direction `n` to `sign × n + key_offset`.
    key_offset: i32,
    /// Sends edge direction `n` to `sign × n + edge_offset`.
    edge_offset: i32,
}

impl RingMap {
    fn new(transform: Transform) -> Self {
        match transform {
            // A key at angle `22.5° + 45° n` mirrors to `-(22.5° + 45° n)`, which is key direction `-n - 1`.
            Transform::MirrorLeftRight => Self {
                is_mirror: true,
                key_offset: -1,
                edge_offset: 0,
            },
            // Up and down mirror `θ` to `180° − θ`: key direction `3 − n`, edge direction `4 − n`.
            Transform::MirrorUpDown => Self {
                is_mirror: true,
                key_offset: 3,
                edge_offset: 4,
            },
            Transform::Rotate { steps } => Self {
                is_mirror: false,
                key_offset: steps.rem_euclid(8),
                edge_offset: steps.rem_euclid(8),
            },
        }
    }

    fn direction(self, index: u8, offset: i32) -> u8 {
        let sign = if self.is_mirror { -1 } else { 1 };
        let turned = (sign * (i32::from(index) - 1) + offset).rem_euclid(8);
        u8::try_from(turned + 1).unwrap_or(1)
    }

    fn key(self, key: Key) -> Key {
        Key::new(self.direction(key.number(), self.key_offset)).unwrap_or(key)
    }

    fn area(self, area: TouchArea) -> TouchArea {
        let offset = match area.group() {
            TouchGroup::C => return area,
            TouchGroup::A | TouchGroup::B => self.key_offset,
            TouchGroup::D | TouchGroup::E => self.edge_offset,
        };
        TouchArea::new(area.group(), self.direction(area.index(), offset)).unwrap_or(area)
    }

    fn turn(self, clockwise: bool) -> bool {
        clockwise != self.is_mirror
    }

    fn shape(self, shape: &mut SlideShape) {
        match shape {
            SlideShape::Arc { clockwise }
            | SlideShape::CenterLoop { clockwise }
            | SlideShape::WideLoop { clockwise } => *clockwise = self.turn(*clockwise),
            SlideShape::Zigzag { mirrored } => *mirrored = self.turn(*mirrored),
            SlideShape::Code { steps } => {
                for step in steps {
                    match step {
                        PathStep::Node { area } => *area = self.area(*area),
                        PathStep::Turn { circle, clockwise } => {
                            if (1..=8).contains(circle) {
                                *circle = self.direction(*circle, self.edge_offset);
                            }
                            *clockwise = self.turn(*clockwise);
                        }
                    }
                }
            }
            SlideShape::Straight | SlideShape::ThroughCenter | SlideShape::ViaKey | SlideShape::Fan => {}
        }
    }
}

/// Applies `transform` to every playfield of `chart`.
///
/// Timing, note kinds, flags and extension data stay as they are. On the ring, keys, touch areas, slide ends, via
/// keys and slide code nodes and circles move, and mirrors swap the turning direction of arcs, loops, zigzags and
/// slide code turns. On lines, mirrors negate horizontal or vertical positions and rotations; a left and right mirror
/// also negates where notes sit along their lines and how they skew, and an up and down mirror moves notes to the
/// other side of their lines. A half circle is both mirrors. Texts and textures follow their lines but are not drawn
/// mirrored, and keep upright through a half circle.
///
/// # Errors
///
/// Returns [`TransformError::LineRotation`] for a rotation of a line chart that is not a whole number of half
/// circles. The chart is left unchanged.
pub fn apply(chart: &mut Chart, transform: Transform) -> Result<Applied, TransformError> {
    if let (Some(_), Transform::Rotate { steps }) = (&chart.lines, transform)
        && steps.rem_euclid(4) != 0
    {
        return Err(TransformError::LineRotation { steps });
    }
    let mut applied = Applied::default();
    if let Some(ring) = &mut chart.ring {
        applied.raw_notes = apply_ring(ring, RingMap::new(transform));
    }
    if let Some(lines) = &mut chart.lines {
        match transform {
            Transform::MirrorLeftRight => mirror_lines(lines, false),
            Transform::MirrorUpDown => mirror_lines(lines, true),
            Transform::Rotate { steps } => {
                if steps.rem_euclid(8) == 4 {
                    mirror_lines(lines, false);
                    mirror_lines(lines, true);
                }
            }
        }
    }
    Ok(applied)
}

/// Picks a random mirror or rotation of `chart` from `seed`: the hand-feasible randomization of VISION's chart
/// transforms, which keeps every pattern playable because the whole chart turns together.
///
/// A ring chart gets one of its 15 symmetries other than itself, a left and right mirror and a rotation by up to
/// seven keys, with equal odds. A chart with lines gets one of the 3 that lines can take: either mirror or a half
/// circle. The same seed gives the same transforms on every platform. Apply them in the order returned.
///
/// # Examples
///
/// ```
/// use urg_converter::transform::{apply, random};
/// use urg_format_simai::Simai;
/// use urg_urc::ChartFormat;
///
/// let mut document = Simai.import(b"&inote_5=(120){4}1,2,3,E\n")?.document;
/// let chart = &mut document.charts[0];
/// let transforms = random(chart, 42);
/// assert_eq!(transforms, random(chart, 42));
/// for transform in transforms {
///     apply(chart, transform)?;
/// }
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
pub fn random(chart: &Chart, seed: u64) -> Vec<Transform> {
    let pick = mix(seed);
    if chart.lines.is_some() {
        return vec![match pick % 3 {
            0 => Transform::MirrorLeftRight,
            1 => Transform::MirrorUpDown,
            _ => Transform::Rotate { steps: 4 },
        }];
    }
    // 1 to 15: the rotation by `n mod 8` keys, after a mirror when `n >= 8`. Zero, the chart itself, is left out.
    let symmetry = pick % 15 + 1;
    let mut transforms = Vec::with_capacity(2);
    if symmetry >= 8 {
        transforms.push(Transform::MirrorLeftRight);
    }
    let steps = i32::try_from(symmetry % 8).unwrap_or(0);
    if steps != 0 {
        transforms.push(Transform::Rotate { steps });
    }
    transforms
}

/// The number of ring symmetries a shuffled note picks from: eight rotations, each with or without a mirror.
const SYMMETRIES: u64 = 16;

/// Moves each ring note of `chart` on its own, the S-Random of VISION's chart transforms: every tap, hold, slide and
/// touch gets one of the ring's 16 mirrors and rotations, picked from `seed`, so a slide keeps its shape and a
/// touch hold its area group while the chart as a whole loses its patterns.
///
/// Notes are moved in time order. A tap, hold or slide head avoids the keys that another note takes at the same
/// beat or that a hold keeps down then, trying the symmetries in a random order; a note for which every key is
/// taken stays where it is and is counted in [`Applied::skipped`]. Slides with a hidden head press no key and take
/// none. Touches in the `C` area stay. Line charts have no S-Random and stay as they are. The same seed gives the
/// same chart on every platform.
///
/// # Examples
///
/// ```
/// use urg_converter::transform::shuffle;
/// use urg_format_simai::Simai;
/// use urg_urc::ChartFormat;
/// use urg_urc::ring::RingNoteKind;
///
/// let mut document = Simai.import(b"&inote_5=(120){4}1/5,2,3,4\n")?.document;
/// let chart = &mut document.charts[0];
/// shuffle(chart, 7);
/// let keys: Vec<u8> = chart.ring.as_ref().expect("a ring chart").notes.iter().filter_map(|note| match note.kind {
///     RingNoteKind::Tap { key, .. } => Some(key.number()),
///     _ => None,
/// }).collect();
/// // The two notes of the first beat still land on two different keys.
/// assert_ne!(keys[0], keys[1]);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
pub fn shuffle(chart: &mut Chart, seed: u64) -> Applied {
    let mut applied = Applied::default();
    let tempo = chart.timing.tempo.clone();
    let Some(ring) = &mut chart.ring else {
        return applied;
    };
    let mut order: Vec<usize> = (0..ring.notes.len()).collect();
    order.sort_by_key(|&index| ring.notes[index].beat);
    // The keys pressed at each beat, and the keys held down from a beat to an end beat.
    let mut pressed: HashSet<(Rational, u8)> = HashSet::new();
    let mut held: Vec<(u8, Rational, Rational)> = Vec::new();
    let mut state = seed;
    for index in order {
        state = mix(state);
        let note = &mut ring.notes[index];
        let beat = note.beat;
        let pressed_key = match &note.kind {
            RingNoteKind::Raw { .. } => {
                applied.raw_notes += 1;
                continue;
            }
            RingNoteKind::Tap { key, .. } | RingNoteKind::Hold { key, .. } => Some(*key),
            RingNoteKind::Slide { key, head, .. } => (!matches!(head, SlideHead::Hidden { .. })).then_some(*key),
            RingNoteKind::Touch { .. } | RingNoteKind::TouchHold { .. } => None,
        };
        let is_free = |key: Key| {
            let number = key.number();
            !pressed.contains(&(beat, number))
                && !held
                    .iter()
                    .any(|&(held_key, from, to)| held_key == number && from <= beat && beat <= to)
        };
        let mut chosen = None;
        for offset in 0..SYMMETRIES {
            let map = symmetry((state + offset) % SYMMETRIES);
            if pressed_key.is_none_or(|key| is_free(map.key(key))) {
                chosen = Some(map);
                break;
            }
        }
        let Some(map) = chosen else {
            applied.skipped += 1;
            if let Some(key) = pressed_key {
                pressed.insert((beat, key.number()));
            }
            continue;
        };
        map_ring_note(&mut note.kind, map);
        if let Some(key) = pressed_key.map(|key| map.key(key)) {
            pressed.insert((beat, key.number()));
            if let RingNoteKind::Hold { duration, .. } = &note.kind
                && let Ok(end) = duration.end_beat(beat, &tempo)
            {
                held.push((key.number(), beat, end));
            }
        }
    }
    applied
}

/// The silence, in seconds, after which [`phrase_shuffle`] may turn the next phrase another way by default: half a
/// second, about the time a hand takes to move across the ring.
pub const DEFAULT_PHRASE_GAP: Rational = Rational::HALF;

/// Turns each phrase of a ring chart its own way, picked from `seed`, so the chart changes while every pattern stays
/// as playable as in the original (D271). It sits between [`random`], which turns the whole chart one way, and
/// [`shuffle`], which scrambles the patterns.
///
/// A phrase ends where every note so far is over, holds and slide paths included, and nothing comes for at least `gap`
/// seconds, and never between notes hit together; the next phrase takes one of the 16 mirrors and turns of the ring,
/// the original among them. All the notes of a phrase take the same one, so chords, streams, holds and slides keep
/// their shape and fingering, and only the moves across a silence change, where the hands are free. Touches in the `C`
/// area stay, and ring notes kept as source text stay and are counted in [`Applied::raw_notes`].
///
/// On a line chart a phrase runs across every line, and each phrase is mirrored left and right on its lines or left
/// as it is (D272): the notes of every line move together, so a chord split between two lines and a drag that hands
/// over from one line to the next keep their shape. The lines themselves and their animations do not move, and fake
/// notes, which are never hit, stay where they are. The same seed gives the same chart on every platform.
///
/// # Examples
///
/// ```
/// use urg_converter::transform::{DEFAULT_PHRASE_GAP, phrase_shuffle};
/// use urg_format_simai::Simai;
/// use urg_urc::ChartFormat;
/// use urg_urc::ring::RingNoteKind;
///
/// // A run of four eighths, a two-second rest, then the same run.
/// let mut document = Simai.import(b"&inote_5=(120){8}1,2,3,4,{1},,{8}1,2,3,4\n")?.document;
/// let chart = &mut document.charts[0];
/// phrase_shuffle(chart, 3, DEFAULT_PHRASE_GAP);
/// let keys: Vec<i32> = chart.ring.as_ref().expect("a ring chart").notes.iter().filter_map(|note| match note.kind {
///     RingNoteKind::Tap { key, .. } => Some(i32::from(key.number())),
///     _ => None,
/// }).collect();
/// // Each run still climbs or falls one key at a time around the ring.
/// for run in keys.chunks(4) {
///     let step = (run[1] - run[0]).rem_euclid(8);
///     assert!(step == 1 || step == 7);
///     assert!(run.windows(2).all(|pair| (pair[1] - pair[0]).rem_euclid(8) == step));
/// }
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
pub fn phrase_shuffle(chart: &mut Chart, seed: u64, gap: Rational) -> Applied {
    let mut applied = Applied::default();
    let tempo = chart.timing.tempo.clone();
    if let Some(lines) = &mut chart.lines {
        phrase_shuffle_lines(lines, &tempo, seed, gap);
    }
    let Some(ring) = &mut chart.ring else {
        return applied;
    };
    let mut order: Vec<usize> = (0..ring.notes.len()).collect();
    order.sort_by_key(|&index| ring.notes[index].beat);
    let mut state = seed;
    let mut map = None;
    // When the notes of the current phrase are all over, in seconds.
    let mut busy_until: Option<Rational> = None;
    for index in order {
        let note = &mut ring.notes[index];
        if matches!(note.kind, RingNoteKind::Raw { .. }) {
            applied.raw_notes += 1;
            continue;
        }
        let Ok(start) = tempo.seconds_at(note.beat) else {
            continue;
        };
        let end = note_end(note, start, &tempo).unwrap_or(start);
        let is_free = busy_until.is_none_or(|busy| {
            start
                .checked_sub(busy)
                .is_ok_and(|silence| silence.is_positive() && silence >= gap)
        });
        if is_free || map.is_none() {
            state = mix(state);
            map = Some(symmetry(state % SYMMETRIES));
        }
        busy_until = Some(busy_until.map_or(end, |busy| busy.max(end)));
        if let Some(map) = map {
            map_ring_note(&mut note.kind, map);
        }
    }
    applied
}

/// Mirrors each phrase of a line chart left and right or not, as [`phrase_shuffle`] says.
fn phrase_shuffle_lines(lines: &mut LinePlayfield, tempo: &urg_core::TempoMap, seed: u64, gap: Rational) {
    let mut order: Vec<(usize, usize)> = lines
        .lines
        .iter()
        .enumerate()
        .flat_map(|(line, judge_line)| {
            judge_line
                .notes
                .iter()
                .enumerate()
                .filter(|(_, note)| !note.is_fake)
                .map(move |(note, _)| (line, note))
        })
        .collect();
    order.sort_by_key(|&(line, note)| lines.lines[line].notes[note].beat);
    let mut state = seed;
    let mut is_mirror = None;
    let mut busy_until: Option<Rational> = None;
    for (line, index) in order {
        let note = &mut lines.lines[line].notes[index];
        let Ok(start) = tempo.seconds_at(note.beat) else {
            continue;
        };
        let end = if matches!(note.kind, LineNoteKind::Hold) {
            tempo.seconds_at(note.end_beat).unwrap_or(start).max(start)
        } else {
            start
        };
        let is_free = busy_until.is_none_or(|busy| {
            start
                .checked_sub(busy)
                .is_ok_and(|silence| silence.is_positive() && silence >= gap)
        });
        if is_free || is_mirror.is_none() {
            state = mix(state);
            is_mirror = Some(state % 2 == 1);
        }
        busy_until = Some(busy_until.map_or(end, |busy| busy.max(end)));
        if is_mirror == Some(true) {
            mirror_line_note(note, false);
        }
    }
}

/// When a ring note is over, in seconds, for one that is hit at `start` seconds: the end of a hold or of the last
/// slide path, otherwise the hit itself.
fn note_end(note: &RingNote, start: Rational, tempo: &urg_core::TempoMap) -> Result<Rational, urg_core::TempoError> {
    match &note.kind {
        RingNoteKind::Hold { duration, .. } | RingNoteKind::TouchHold { duration, .. } => {
            tempo.seconds_at(duration.end_beat(note.beat, tempo)?)
        }
        RingNoteKind::Slide { tracks, .. } => {
            let mut end = start;
            for track in tracks {
                let (wait, moving) = track.seconds(note.beat, tempo)?;
                end = end.max(start.checked_add(wait)?.checked_add(moving)?);
            }
            Ok(end)
        }
        _ => Ok(start),
    }
}

/// The ring symmetry numbered `index`, 0 to 15: a rotation by `index mod 8` keys, after a left and right mirror
/// when `index >= 8`.
fn symmetry(index: u64) -> RingMap {
    let steps = i32::try_from(index % 8).unwrap_or(0);
    if index >= 8 {
        RingMap {
            is_mirror: true,
            key_offset: (steps - 1).rem_euclid(8),
            edge_offset: steps,
        }
    } else {
        RingMap {
            is_mirror: false,
            key_offset: steps,
            edge_offset: steps,
        }
    }
}

/// SplitMix64's finalizer, which spreads nearby seeds over all of `u64`.
fn mix(seed: u64) -> u64 {
    let mut z = seed.wrapping_add(0x9e37_79b9_7f4a_7c15);
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^ (z >> 31)
}

/// Gives each note a kind picked from `seed`, as the random note types mod of VISION's fun play: on a ring chart each
/// note, slide head and touch is a break or not and an EX note or not, each even odds; on a line chart each Tap, Drag
/// and Flick becomes one of the three. Holds keep their kind, as their length has no Tap, Drag or Flick to match, and
/// slide paths keep their own break flag. Mines and fake notes are never hit and stay as they are, and ring notes
/// kept as source text are counted in [`Applied::raw_notes`].
///
/// A note's pick depends only on the seed and its ID, so the same seed gives the same chart and editing one note does
/// not change the others.
///
/// # Examples
///
/// ```
/// use urg_converter::transform::random_types;
/// use urg_format_simai::Simai;
/// use urg_urc::ChartFormat;
///
/// let mut document = Simai.import(b"&inote_5=(120){4}1,2,3,4,5,6,7,8\n")?.document;
/// let chart = &mut document.charts[0];
/// let mut again = chart.clone();
/// random_types(chart, 5);
/// random_types(&mut again, 5);
/// assert_eq!(*chart, again);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
pub fn random_types(chart: &mut Chart, seed: u64) -> Applied {
    let mut applied = Applied::default();
    let pick = |id: ObjectId| mix(seed ^ mix(id.0));
    if let Some(ring) = &mut chart.ring {
        for note in &mut ring.notes {
            if matches!(note.kind, RingNoteKind::Raw { .. }) {
                applied.raw_notes += 1;
                continue;
            }
            if note.modifiers.is_mine {
                continue;
            }
            let bits = pick(note.id);
            note.modifiers.is_break = bits & 1 == 1;
            note.modifiers.is_ex = bits & 2 == 2;
        }
    }
    if let Some(lines) = &mut chart.lines {
        const KINDS: [LineNoteKind; 3] = [LineNoteKind::Tap, LineNoteKind::Drag, LineNoteKind::Flick];
        for line in &mut lines.lines {
            for note in &mut line.notes {
                if note.is_fake || note.kind == LineNoteKind::Hold {
                    continue;
                }
                note.kind = KINDS[(pick(note.id) % 3) as usize];
            }
        }
    }
    applied
}

/// How far [`sway_lines`] moves the lines at most, as a share of the canvas width across and of its height up and
/// down: a twentieth, so a line near the middle never leaves the screen.
pub const SWAY_SHARE: f64 = 0.05;
/// How far [`sway_lines`] turns the lines at most, either way, in degrees.
pub const SWAY_DEGREES: f64 = 8.0;
/// How many beats each sway of [`sway_lines`] takes: one bar of four.
const SWAY_BEATS: i64 = 4;
/// The most bars [`sway_lines`] and [`dynamic_speed`] change, 400,000 beats, which is days of music at any tempo
/// a chart uses. A note at an absurd beat in a broken file would otherwise ask for billions of events.
const MAX_BARS: usize = 100_000;

/// Sways the judgment lines of `chart` about, picked from `seed`, as the random line motion of VISION's fun play
/// (D276): every bar of four beats the lines glide, easing in and out, to a new place up to [`SWAY_SHARE`] of the
/// canvas away and a new angle up to [`SWAY_DEGREES`] off, and after the last note they glide back.
///
/// The motion is one more event layer, added to every line without a parent, and to where it is judged when that
/// differs. Layers add up, so the lines keep their own animations on top of the sway, and child lines follow their
/// parents. All lines take the same motion, so lines that move together in the chart still do and notes keep their
/// places on their lines. Ring charts have no lines and stay as they are, and so do line charts without notes. The
/// same seed gives the same motion on every platform.
///
/// # Examples
///
/// ```
/// use urg_converter::transform::sway_lines;
/// use urg_format_rpe::Rpe;
/// use urg_urc::ChartFormat;
///
/// let json = br#"{"BPMList":[{"bpm":120.0,"startTime":[0,0,1]}],"META":{"RPEVersion":150,"offset":0},
///     "judgeLineList":[{"eventLayers":[],
///         "notes":[{"type":1,"startTime":[8,0,1],"endTime":[8,0,1],"positionX":0.0}]}]}"#;
/// let mut document = Rpe.import(json)?.document;
/// let chart = &mut document.charts[0];
/// sway_lines(chart, 9);
/// let line = &chart.lines.as_ref().expect("a line chart").lines[0];
/// // Two bars up to the note, and one more to glide back.
/// assert_eq!(line.layers.last().expect("the sway").move_x.len(), 3);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
pub fn sway_lines(chart: &mut Chart, seed: u64) -> Applied {
    let applied = Applied::default();
    let Some(lines) = &mut chart.lines else {
        return applied;
    };
    let Some(last) = lines
        .lines
        .iter()
        .flat_map(|line| &line.notes)
        .map(|note| note.end_beat.max(note.beat))
        .max()
    else {
        return applied;
    };
    let reach_x = lines.canvas_width * SWAY_SHARE;
    let reach_y = lines.canvas_height * SWAY_SHARE;
    let bar = Rational::from(SWAY_BEATS);
    let mut state = seed;
    // A number from -1 to 1, picked from the seed.
    let mut pick = || {
        state = mix(state);
        let unit = (state >> 11) as f64 / (1_u64 << 53) as f64;
        unit * 2.0 - 1.0
    };
    let sway = |start: Rational, end: Rational, from: f64, to: f64| Event {
        start,
        end,
        from: EventValue::Number(from),
        to: EventValue::Number(to),
        easing: urg_urc::line::Easing {
            curve: urg_urc::line::EasingCurve::SineInOut,
            ..urg_urc::line::Easing::LINEAR
        },
        extensions: Extensions::new(),
    };
    let mut layer = EventLayer::default();
    let mut place = [0.0; 3];
    let mut start = Rational::ZERO;
    let mut bars = 0;
    while let Ok(end) = start.checked_add(bar) {
        bars += 1;
        let is_last = end > last || bars == MAX_BARS;
        let next = if is_last {
            [0.0; 3]
        } else {
            [pick() * reach_x, pick() * reach_y, pick() * SWAY_DEGREES]
        };
        layer.move_x.push(sway(start, end, place[0], next[0]));
        layer.move_y.push(sway(start, end, place[1], next[1]));
        layer.rotate.push(sway(start, end, place[2], next[2]));
        if is_last {
            break;
        }
        place = next;
        start = end;
    }
    for line in lines.lines.iter_mut().filter(|line| line.parent.is_none()) {
        line.layers.push(layer.clone());
        if let Some(judge) = &mut line.judge_layers {
            judge.push(layer.clone());
        }
    }
    applied
}

/// How far [`dynamic_speed`] changes the note speed at most, in octaves: half of one, so notes come at most about
/// 1.41 times as fast or slow as written.
pub const DYNAMIC_OCTAVES: f64 = 0.5;
/// The step [`dynamic_speed`] rounds its multipliers to, so a ring chart writes them as short decimals.
const DYNAMIC_STEP: f64 = 20.0;

/// The multiplier [`dynamic_speed`] picks for one bar, from -1 to 1 scaled to [`DYNAMIC_OCTAVES`].
fn dynamic_factor(pick: f64) -> Rational {
    let factor = (2.0_f64.powf(pick * DYNAMIC_OCTAVES) * DYNAMIC_STEP).round() / DYNAMIC_STEP;
    Rational::from_f64_decimal(factor).unwrap_or(Rational::ONE)
}

/// Changes the note speed of `chart` every bar, picked from `seed`, as the dynamic note speed of VISION's fun play
/// (D277): every bar of four beats up to the last note, notes come faster or slower than written, by up to
/// [`DYNAMIC_OCTAVES`], and after it at the written speed. Only where notes are drawn changes; when they are hit
/// stays.
///
/// On a ring chart the multipliers join the note speed changes, multiplied with the ones already there; slide
/// speed changes stay. On a line chart each line with notes gets one more event layer of steady speed events
/// that add the difference, so its own speed changes still show; where its speed eases during a bar the
/// difference follows the speed at the middle of the bar. Lines with no speed of their own stay. The same seed
/// gives the same speeds on every platform.
///
/// # Examples
///
/// ```
/// use urg_converter::transform::dynamic_speed;
/// use urg_format_simai::Simai;
/// use urg_urc::ChartFormat;
///
/// let mut document = Simai.import(b"&inote_5=(120){4}1,2,3,4,5,6,7,8,E\n")?.document;
/// let chart = &mut document.charts[0];
/// dynamic_speed(chart, 4);
/// let changes = &chart.ring.as_ref().expect("a ring chart").speed_changes;
/// assert!(!changes.is_empty() && changes.len() <= 3);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
pub fn dynamic_speed(chart: &mut Chart, seed: u64) -> Applied {
    let applied = Applied::default();
    let ends = chart
        .ring
        .iter()
        .flat_map(|ring| &ring.notes)
        .map(|note| note.beat)
        .chain(
            chart
                .lines
                .iter()
                .flat_map(|lines| &lines.lines)
                .flat_map(|line| &line.notes)
                .map(|note| note.end_beat.max(note.beat)),
        );
    let Some(last) = ends.max() else {
        return applied;
    };
    let bar = Rational::from(SWAY_BEATS);
    let mut state = seed;
    // Each bar's start and multiplier, then the start of the written speed after the last note.
    let mut bars: Vec<(Rational, Rational)> = Vec::new();
    let mut start = Rational::ZERO;
    while start <= last && bars.len() < MAX_BARS {
        state = mix(state);
        let unit = (state >> 11) as f64 / (1_u64 << 53) as f64;
        bars.push((start, dynamic_factor(unit * 2.0 - 1.0)));
        let Ok(next) = start.checked_add(bar) else {
            break;
        };
        start = next;
    }
    let end = start;
    // The bars are in order, so the one a beat falls in is found by halving rather than by a walk through them all.
    let factor_at = |beat: Rational| {
        let started = bars.partition_point(|(start, _)| *start <= beat);
        bars[..started]
            .last()
            .filter(|_| beat < end)
            .map_or(Rational::ONE, |(_, factor)| *factor)
    };
    if let Some(ring) = &mut chart.ring {
        let written = |beat: Rational| ring.speed_at(SpeedTarget::Notes, beat);
        let mut points: Vec<Rational> = bars.iter().map(|(start, _)| *start).collect();
        points.push(end);
        points.extend(
            ring.speed_changes
                .iter()
                .filter(|change| change.target == SpeedTarget::Notes)
                .map(|change| change.beat),
        );
        points.sort();
        points.dedup();
        let mut changes: Vec<SpeedChange> = Vec::new();
        let mut current = Rational::ONE;
        for beat in points {
            let Ok(multiplier) = written(beat).checked_mul(factor_at(beat)) else {
                continue;
            };
            if multiplier != current {
                changes.push(SpeedChange {
                    beat,
                    target: SpeedTarget::Notes,
                    multiplier,
                });
                current = multiplier;
            }
        }
        ring.speed_changes.retain(|change| change.target != SpeedTarget::Notes);
        ring.speed_changes.extend(changes);
        ring.speed_changes.sort_by_key(|change| change.beat);
    }
    if let Some(lines) = &mut chart.lines {
        for line in lines.lines.iter_mut().filter(|line| !line.notes.is_empty()) {
            let speed: Vec<urg_urc::animation::Track<'_>> = line
                .layers
                .iter()
                .filter(|layer| !layer.speed.is_empty())
                .map(|layer| urg_urc::animation::Track::new(&layer.speed))
                .collect();
            let speed_at = |beat: Rational| -> f64 { speed.iter().filter_map(|track| track.value(beat, false)).sum() };
            let mut layer = EventLayer::default();
            for (index, &(start, factor)) in bars.iter().enumerate() {
                let finish = bars.get(index + 1).map_or(end, |next| next.0);
                let middle = start
                    .checked_add(finish)
                    .and_then(|sum| sum.checked_div(Rational::from(2)))
                    .unwrap_or(start);
                let difference = (factor.to_f64() - 1.0) * speed_at(middle);
                // Every bar gets its event, a zero one too, as an event holds its value until the next starts.
                if difference.is_finite() {
                    layer.speed.push(Event {
                        start,
                        end: finish,
                        from: EventValue::Number(difference),
                        to: EventValue::Number(difference),
                        easing: urg_urc::line::Easing::LINEAR,
                        extensions: Extensions::new(),
                    });
                }
            }
            let moves = layer.speed.iter().any(|event| event.from != EventValue::Number(0.0));
            if moves {
                // A step back to the written speed, so the difference does not hold on after the last bar.
                layer.speed.push(Event {
                    start: end,
                    end: end.checked_add(bar).unwrap_or(end),
                    from: EventValue::Number(0.0),
                    to: EventValue::Number(0.0),
                    easing: urg_urc::line::Easing::LINEAR,
                    extensions: Extensions::new(),
                });
                line.layers.push(layer);
            }
        }
    }
    applied
}

/// Applies `change` to every ring note of `chart`. Line notes have no breaks, EX notes or touches and stay as they
/// are, and so do mines, which are not hit.
///
/// [`NoteChange::AllTouch`] keeps a note's flags on its touch, replaces a slide's head with one that is hidden and
/// fades in, and puts the touch that takes the head's place right after the slide, with a new ID. Slides whose head
/// was hidden already get no touch. [`NoteChange::TouchToTap`] lists the touches it removes in
/// [`Applied::removed`] and counts the `C` touches it keeps in [`Applied::skipped`].
///
/// # Errors
///
/// Returns [`TransformError::IdsExhausted`] without changing the chart if a new touch has no free ID.
pub fn change_notes(chart: &mut Chart, change: NoteChange) -> Result<Applied, TransformError> {
    let mut ids = IdAllocator::after(chart.max_object_id());
    let mut applied = Applied::default();
    let Some(ring) = &mut chart.ring else {
        return Ok(applied);
    };
    if change == NoteChange::TouchToTap {
        touch_to_tap(ring, &mut applied);
        return Ok(applied);
    }
    // Only a visible slide head creates a new note. Allocate all its replacements before editing any note,
    // so a chart that runs out of IDs stays exactly as it was.
    let mut heads = Vec::new();
    if change == NoteChange::AllTouch {
        for (index, note) in ring.notes.iter().enumerate() {
            if let RingNoteKind::Slide { key, head, .. } = &note.kind
                && !note.modifiers.is_mine
                && !matches!(head, SlideHead::Hidden { .. })
                && let Ok(area) = TouchArea::new(TouchGroup::A, key.number())
            {
                let id = ids.allocate()?;
                heads.push((index, id, area));
                applied.added.push(id);
            }
        }
    }
    let mut heads = heads.into_iter().peekable();
    let mut notes = Vec::with_capacity(ring.notes.len() + applied.added.len());
    for (index, mut note) in std::mem::take(&mut ring.notes).into_iter().enumerate() {
        if matches!(note.kind, RingNoteKind::Raw { .. }) {
            applied.raw_notes += 1;
            notes.push(note);
            continue;
        }
        if note.modifiers.is_mine {
            notes.push(note);
            continue;
        }
        let mut head_touch = None;
        match change {
            NoteChange::AllBreak => {
                note.modifiers.is_break = true;
                if let RingNoteKind::Slide { tracks, .. } = &mut note.kind {
                    for track in tracks {
                        track.modifiers.is_break = true;
                    }
                }
            }
            NoteChange::AllEx => note.modifiers.is_ex = true,
            NoteChange::NoSlideHeads => {
                if let RingNoteKind::Slide { head, .. } = &mut note.kind {
                    *head = SlideHead::Hidden { fade_in: true };
                }
            }
            NoteChange::TouchToTap => {}
            NoteChange::Simplify => {
                if let RingNoteKind::Slide { tracks, .. } = &mut note.kind {
                    if tracks.len() > 1 {
                        applied.tracks_removed += tracks.len() - 1;
                        tracks.truncate(1);
                    }
                    for segment in tracks.iter_mut().flat_map(|track| track.segments.iter_mut()) {
                        if segment.shape == SlideShape::Fan {
                            segment.shape = SlideShape::Straight;
                        }
                    }
                }
            }
            NoteChange::AllTouch => {
                if let Some((_, id, area)) = heads.next_if(|&(position, _, _)| position == index) {
                    if let RingNoteKind::Slide { head, .. } = &mut note.kind {
                        *head = SlideHead::Hidden { fade_in: true };
                    }
                    head_touch = Some(RingNote {
                        id,
                        beat: note.beat,
                        kind: RingNoteKind::Touch { area, firework: false },
                        modifiers: note.modifiers,
                        extensions: Extensions::default(),
                    });
                } else {
                    touch_in_place(&mut note);
                }
            }
        }
        notes.push(note);
        if let Some(touch) = head_touch {
            notes.push(touch);
        }
    }
    ring.notes = notes;
    Ok(applied)
}

/// Turns the touches of `ring` into taps and holds, as [`NoteChange::TouchToTap`] describes.
fn touch_to_tap(ring: &mut RingPlayfield, applied: &mut Applied) {
    // Keys that keyed notes take at each beat, before any touch is turned. A slide with a hidden head has nothing to
    // hit at its start and takes no key.
    let mut taken: HashSet<(Rational, u8)> = ring
        .notes
        .iter()
        .filter_map(|note| match &note.kind {
            RingNoteKind::Tap { key, .. } | RingNoteKind::Hold { key, .. } => Some((note.beat, key.number())),
            RingNoteKind::Slide { key, head, .. } if !matches!(head, SlideHead::Hidden { .. }) => {
                Some((note.beat, key.number()))
            }
            _ => None,
        })
        .collect();
    let mut notes = Vec::with_capacity(ring.notes.len());
    for mut note in std::mem::take(&mut ring.notes) {
        let (area, duration) = match &note.kind {
            RingNoteKind::Touch { area, .. } => (*area, None),
            RingNoteKind::TouchHold { area, duration, .. } => (*area, Some(*duration)),
            RingNoteKind::Raw { .. } => {
                applied.raw_notes += 1;
                notes.push(note);
                continue;
            }
            _ => {
                notes.push(note);
                continue;
            }
        };
        let key = match area.group() {
            TouchGroup::C => None,
            TouchGroup::A | TouchGroup::B | TouchGroup::D | TouchGroup::E => Key::new(area.index()).ok(),
        };
        let Some(key) = key else {
            applied.skipped += 1;
            notes.push(note);
            continue;
        };
        if !taken.insert((note.beat, key.number())) {
            applied.removed.push(note.id);
            continue;
        }
        note.kind = match duration {
            Some(duration) => RingNoteKind::Hold { key, duration },
            None => RingNoteKind::Tap {
                key,
                style: TapStyle::default(),
            },
        };
        notes.push(note);
    }
    ring.notes = notes;
}

/// Turns each tap or hold into a touch in the A area of its key.
fn touch_in_place(note: &mut RingNote) {
    let area_of = |key: Key| TouchArea::new(TouchGroup::A, key.number()).ok();
    match &mut note.kind {
        RingNoteKind::Tap { key, .. } => {
            if let Some(area) = area_of(*key) {
                note.kind = RingNoteKind::Touch { area, firework: false };
            }
        }
        RingNoteKind::Hold { key, duration } => {
            if let Some(area) = area_of(*key) {
                note.kind = RingNoteKind::TouchHold {
                    area,
                    duration: *duration,
                    firework: false,
                };
            }
        }
        _ => {}
    }
}

/// Applies `transform` to one ring note, as [`apply`] moves every note of a ring chart, and returns whether it could:
/// a raw note, kept as the text of its source format, cannot be read and stays as it was. The editor uses this to
/// mirror or turn only the selected notes.
pub fn transform_ring_note(note: &mut RingNote, transform: Transform) -> bool {
    map_ring_note(&mut note.kind, RingMap::new(transform))
}

/// Mirrors one judgment line, its animations and its notes as [`apply`] mirrors every line, left and right or up and
/// down when `is_vertical`. The line's position and angle are in its parent's frame, so a line with a parent is
/// mirrored across its parent, and a line's children follow it only when they are mirrored too.
pub fn mirror_line(line: &mut JudgeLine, is_vertical: bool) {
    for layer in line.layers.iter_mut().chain(line.judge_layers.iter_mut().flatten()) {
        let moved = if is_vertical {
            &mut layer.move_y
        } else {
            &mut layer.move_x
        };
        negate(moved);
        negate(&mut layer.rotate);
    }
    if !is_vertical {
        for point in &mut line.controls.skew {
            point.value = -point.value;
        }
    }
    for note in &mut line.notes {
        mirror_line_note(note, is_vertical);
    }
}

/// Mirrors one line note on its line, as [`mirror_line`] does: left and right moves it to the other end of the line,
/// up and down to the other side.
pub fn mirror_line_note(note: &mut LineNote, is_vertical: bool) {
    if is_vertical {
        note.side = match note.side {
            LineSide::Above => LineSide::Below,
            LineSide::Below => LineSide::Above,
        };
    } else {
        note.position_x = -note.position_x;
    }
}

/// Moves every ring note and returns how many raw notes it left alone.
fn apply_ring(ring: &mut RingPlayfield, map: RingMap) -> usize {
    let mut raw_notes = 0;
    for note in &mut ring.notes {
        if !map_ring_note(&mut note.kind, map) {
            raw_notes += 1;
        }
    }
    raw_notes
}

/// Moves one ring note as `map` says, and returns whether it could: raw notes cannot be read and stay.
fn map_ring_note(kind: &mut RingNoteKind, map: RingMap) -> bool {
    match kind {
        RingNoteKind::Tap { key, .. } | RingNoteKind::Hold { key, .. } => *key = map.key(*key),
        RingNoteKind::Touch { area, .. } | RingNoteKind::TouchHold { area, .. } => *area = map.area(*area),
        RingNoteKind::Slide { key, tracks, .. } => {
            *key = map.key(*key);
            for segment in tracks.iter_mut().flat_map(|track| &mut track.segments) {
                segment.end = map.key(segment.end);
                segment.via = segment.via.map(|via| map.key(via));
                map.shape(&mut segment.shape);
            }
        }
        RingNoteKind::Raw { .. } => return false,
    }
    true
}

/// Mirrors a line playfield left and right, or up and down when `is_vertical`.
///
/// A mirror `M` turns a rotation by `a` into a rotation by `-a` (`M R(a) M = R(-a)`), so negating the mirrored
/// coordinate and every angle keeps child lines, which move in the frame of their parent, in step with it. A note at
/// `u` along a line at angle `a` sits at `u (cos a, sin a)` from its center; after a left and right mirror the line is
/// at `-a` and the note at `-u` keeps the note's side of the line, while after an up and down mirror the note keeps
/// `u` and the side flips. Skew shifts a note along the line by its distance from it, so it flips with `u` alone.
fn mirror_lines(lines: &mut LinePlayfield, is_vertical: bool) {
    for line in &mut lines.lines {
        mirror_line(line, is_vertical);
    }
}

fn negate(events: &mut [Event]) {
    for event in events {
        for value in [&mut event.from, &mut event.to] {
            if let EventValue::Number(number) = value {
                *number = -*number;
            }
        }
    }
}

#[cfg(test)]
mod tests;
