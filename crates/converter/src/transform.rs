//! Turning a whole chart over, and changing every note of it: the mirror and rotation mods of VISION's chart
//! transforms, and its All Break, All EX and All Touch note changes.
//!
//! A [`Transform`] changes where every note sits and leaves when it is hit alone, so a player can practise a chart
//! with the other hand or check how it reads the other way round. Ring charts can be mirrored either way and rotated
//! by whole keys. Line charts can be mirrored either way and turned half a circle; other rotations would push lines
//! off a canvas that is wider than it is tall. A [`NoteChange`] turns every ring note into a break, an EX note or a
//! touch note, hides slide heads, or turns touches into taps. [`random`] picks a transform from a seed.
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
use urg_urc::line::{Event, EventValue, LinePlayfield, LineSide};
use urg_urc::ring::{
    Key, PathStep, RingNote, RingNoteKind, RingPlayfield, SlideHead, SlideShape, TapStyle, TouchArea, TouchGroup,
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

/// SplitMix64's finalizer, which spreads nearby seeds over all of `u64`.
fn mix(seed: u64) -> u64 {
    let mut z = seed.wrapping_add(0x9e37_79b9_7f4a_7c15);
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^ (z >> 31)
}

/// Applies `change` to every ring note of `chart`. Line notes have no breaks, EX notes or touches and stay as they
/// are, and so do mines, which are not hit.
///
/// [`NoteChange::AllTouch`] keeps a note's flags on its touch, replaces a slide's head with one that is hidden and
/// fades in, and puts the touch that takes the head's place right after the slide, with a new ID. Slides whose head
/// was hidden already get no touch. [`NoteChange::TouchToTap`] lists the touches it removes in
/// [`Applied::removed`] and counts the `C` touches it keeps in [`Applied::skipped`].
pub fn change_notes(chart: &mut Chart, change: NoteChange) -> Applied {
    let mut ids = IdAllocator::after(chart.max_object_id());
    let mut applied = Applied::default();
    let Some(ring) = &mut chart.ring else {
        return applied;
    };
    if change == NoteChange::TouchToTap {
        touch_to_tap(ring, &mut applied);
        return applied;
    }
    let mut notes = Vec::with_capacity(ring.notes.len());
    for mut note in std::mem::take(&mut ring.notes) {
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
            NoteChange::AllTouch => {
                head_touch = touch_in_place(&mut note).map(|area| RingNote {
                    id: ids.allocate(),
                    beat: note.beat,
                    kind: RingNoteKind::Touch { area, firework: false },
                    modifiers: note.modifiers,
                    extensions: Extensions::default(),
                });
            }
        }
        notes.push(note);
        if let Some(touch) = head_touch {
            applied.added.push(touch.id);
            notes.push(touch);
        }
    }
    ring.notes = notes;
    applied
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

/// Turns a tap or hold into a touch of the `A` area of its key, or hides a slide's head and returns the area of the
/// touch that replaces it.
fn touch_in_place(note: &mut RingNote) -> Option<TouchArea> {
    let area_of = |key: Key| TouchArea::new(TouchGroup::A, key.number()).ok();
    match &mut note.kind {
        RingNoteKind::Tap { key, .. } => {
            if let Some(area) = area_of(*key) {
                note.kind = RingNoteKind::Touch { area, firework: false };
            }
            None
        }
        RingNoteKind::Hold { key, duration } => {
            if let Some(area) = area_of(*key) {
                note.kind = RingNoteKind::TouchHold {
                    area,
                    duration: *duration,
                    firework: false,
                };
            }
            None
        }
        RingNoteKind::Slide { key, head, .. } => {
            if matches!(head, SlideHead::Hidden { .. }) {
                return None;
            }
            *head = SlideHead::Hidden { fade_in: true };
            area_of(*key)
        }
        RingNoteKind::Touch { .. } | RingNoteKind::TouchHold { .. } | RingNoteKind::Raw { .. } => None,
    }
}

/// Moves every ring note and returns how many raw notes it left alone.
fn apply_ring(ring: &mut RingPlayfield, map: RingMap) -> usize {
    let mut raw_notes = 0;
    for note in &mut ring.notes {
        match &mut note.kind {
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
            RingNoteKind::Raw { .. } => raw_notes += 1,
        }
    }
    raw_notes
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
        for layer in &mut line.layers {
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
            if is_vertical {
                note.side = match note.side {
                    LineSide::Above => LineSide::Below,
                    LineSide::Below => LineSide::Above,
                };
            } else {
                note.position_x = -note.position_x;
            }
        }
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
