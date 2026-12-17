//! Turning a whole chart over: the mirror and rotation mods of VISION's chart transforms.
//!
//! A [`Transform`] changes where every note sits and leaves when it is hit alone, so a player can practise a chart
//! with the other hand or check how it reads the other way round. Ring charts can be mirrored either way and rotated
//! by whole keys. Line charts can be mirrored either way and turned half a circle; other rotations would push lines
//! off a canvas that is wider than it is tall.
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

use serde::{Deserialize, Serialize};
use thiserror::Error;
use urg_urc::Chart;
use urg_urc::line::{Event, EventValue, LinePlayfield, LineSide};
use urg_urc::ring::{Key, PathStep, RingNoteKind, RingPlayfield, SlideShape, TouchArea, TouchGroup};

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

/// What a transform left as it was.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Applied {
    /// Ring notes kept as the text of their source format, which the transform cannot read and leaves where they
    /// were.
    pub raw_notes: usize,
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
