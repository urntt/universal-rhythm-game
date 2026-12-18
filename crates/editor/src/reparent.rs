//! Giving a judgment line a new parent, or none, without moving it on screen at a chosen beat (D248).
//!
//! VISION's falling tools include parent and child lines. A child's own motion is measured from its parent, so
//! changing [`JudgeLine::parent`] alone makes the line jump. [`reparent`] also shifts the line's own position and
//! rotation so that at the beat the editor shows, it is drawn, and judged, exactly where it was. At other beats it
//! follows its new parent's motion, which is the point of reparenting.
//!
//! The shift goes into the first event layer: every event of `move_x`, `move_y` and `rotate` there moves by the same
//! amount, so the layer keeps its shape; an empty animation gets one event that holds the shift. The line's judge
//! layers (D227), when it has them, shift the same way to keep where it is judged.
//!
//! ```
//! use urg_core::Rational;
//! use urg_editor::reparent::reparent;
//! use urg_urc::line::{JudgeLine, LinePlayfield};
//! use urg_urc::animation::Poser;
//! use urg_urc::ObjectId;
//!
//! # fn line(id: u64, x: f64) -> JudgeLine {
//! #     let mut line: JudgeLine = serde_json::from_value(serde_json::json!({"id": id, "layers": [{}]})).unwrap();
//! #     urg_editor::keyframes::insert(&mut line.layers[0].move_x, Rational::ZERO, x).unwrap();
//! #     line
//! # }
//! // A line at x 100 and another at x 300.
//! let playfield = LinePlayfield { lines: vec![line(1, 100.0), line(2, 300.0)], ..LinePlayfield::default() };
//! let child = reparent(&playfield, ObjectId(2), Some(ObjectId(1)), Rational::ZERO).unwrap();
//! // Its own offset is now 200 from its parent, so it stays at 300.
//! let moved = LinePlayfield { lines: vec![playfield.lines[0].clone(), child], ..playfield.clone() };
//! assert_eq!(Poser::new(&moved).pose(1, Rational::ZERO).x, 300.0);
//! ```

use urg_core::Rational;
use urg_urc::animation::{LinePose, Poser};
use urg_urc::id::ObjectId;
use urg_urc::line::{EventLayer, EventValue, JudgeLine, LinePlayfield, OffsetAxes};

use crate::keyframes;

/// Why a line cannot be reparented.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ReparentError {
    /// The playfield has no line with this ID.
    #[error("no judgment line {0}")]
    LineNotFound(u64),
    /// A line cannot follow itself or one of the lines that follow it.
    #[error("line {line} cannot follow line {parent}, which follows it")]
    Cycle {
        /// The line being reparented.
        line: u64,
        /// The parent asked for.
        parent: u64,
    },
}

/// The line with the ID `line` in `playfield`, now following `parent` (or no line), with its own motion shifted so
/// that at `keep_at` it is drawn and judged where it was. Apply it with [`crate::Edit::UpdateLine`].
///
/// # Errors
///
/// Returns [`ReparentError::LineNotFound`] when the playfield has no `line` or no `parent`, and
/// [`ReparentError::Cycle`] when `parent` is the line itself or follows it.
pub fn reparent(
    playfield: &LinePlayfield,
    line: ObjectId,
    parent: Option<ObjectId>,
    keep_at: Rational,
) -> Result<JudgeLine, ReparentError> {
    let index = position(playfield, line)?;
    let parent_index = parent.map(|parent| position(playfield, parent)).transpose()?;
    if let Some(parent) = parent {
        let mut at = Some(parent);
        // Walk up from the new parent; meeting the line means it would follow itself.
        for _ in 0..=playfield.lines.len() {
            let Some(id) = at else { break };
            if id == line {
                return Err(ReparentError::Cycle {
                    line: line.0,
                    parent: parent.0,
                });
            }
            at = playfield
                .lines
                .iter()
                .find(|other| other.id == id)
                .and_then(|other| other.parent);
        }
    }
    let poser = Poser::new(playfield);
    let mut moved = playfield.lines[index].clone();
    let drawn = shift(
        &moved,
        poser.pose(index, keep_at),
        parent_index.map(|parent| poser.pose(parent, keep_at)),
        Poser::new(&solo(playfield, index, false)).pose(0, keep_at),
    );
    let judged = shift(
        &moved,
        poser.judge_pose(index, keep_at),
        parent_index.map(|parent| poser.judge_pose(parent, keep_at)),
        Poser::new(&solo(playfield, index, true)).judge_pose(0, keep_at),
    );
    moved.parent = parent;
    apply(&mut moved.layers, drawn, keep_at);
    if let Some(layers) = &mut moved.judge_layers {
        apply(layers, judged, keep_at);
    }
    Ok(moved)
}

fn position(playfield: &LinePlayfield, id: ObjectId) -> Result<usize, ReparentError> {
    playfield
        .lines
        .iter()
        .position(|line| line.id == id)
        .ok_or(ReparentError::LineNotFound(id.0))
}

/// The line at `index` on its own, without a parent, so that posing it gives its own motion.
fn solo(playfield: &LinePlayfield, index: usize, judged: bool) -> LinePlayfield {
    let mut line = playfield.lines[index].clone();
    line.parent = None;
    if !judged {
        line.judge_layers = None;
    }
    LinePlayfield {
        line_length: urg_urc::line::DEFAULT_LINE_LENGTH,
        canvas_width: playfield.canvas_width,
        canvas_height: playfield.canvas_height,
        lines: vec![line],
    }
}

/// How much the line's own x, y and rotation must change for it to stay at `world` under `parent`, given its own
/// motion `own` at that beat.
fn shift(line: &JudgeLine, world: LinePose, parent: Option<LinePose>, own: LinePose) -> (f64, f64, f64) {
    let wanted = match parent {
        None => world,
        Some(parent) => {
            let (x, y) = match line.offset_axes {
                OffsetAxes::Parent => parent.local(world.x, world.y),
                OffsetAxes::Screen => (world.x - parent.x, world.y - parent.y),
            };
            let turned = if line.rotate_with_parent { parent.rotation } else { 0.0 };
            LinePose {
                x,
                y,
                rotation: world.rotation - turned,
            }
        }
    };
    (wanted.x - own.x, wanted.y - own.y, wanted.rotation - own.rotation)
}

fn apply(layers: &mut Vec<EventLayer>, (x, y, rotation): (f64, f64, f64), keep_at: Rational) {
    if layers.is_empty() {
        layers.push(EventLayer::default());
    }
    let layer = &mut layers[0];
    for (events, by) in [
        (&mut layer.move_x, x),
        (&mut layer.move_y, y),
        (&mut layer.rotate, rotation),
    ] {
        if by == 0.0 {
            continue;
        }
        if events.is_empty() {
            // An empty animation holds 0, so one event holding the shift changes it by exactly that much.
            keyframes::insert(events, keep_at, by).expect("an empty animation takes a keyframe");
            continue;
        }
        for event in events.iter_mut() {
            for value in [&mut event.from, &mut event.to] {
                if let EventValue::Number(number) = value {
                    *number += by;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests;
