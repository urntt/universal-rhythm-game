//! Placing judgment line notes with a pointer: the line under it, the place along that line and the beat (D246).
//!
//! A note on a judgment line is drawn above or below the line by the distance the line will scroll before the
//! note's beat. An editor that shows the chart at `now` turns a pointer on the canvas into a note by asking
//! [`nearest_line`] or [`spot_on`] for the line, the place along it and the side, and then [`spot_beat`] for the
//! beat at that height, which it can snap with [`crate::snap`]. Canvas points are in canvas units from the center
//! with `y` upwards, as [`urg_urc::animation::LinePose`] gives them; the poses are where the lines are drawn at
//! `now`. A new note has speed 1 and no `y_offset`, so its height is the scrolled distance itself.
//!
//! ```
//! use urg_editor::line_spot::nearest_line;
//! use urg_urc::animation::LinePose;
//! use urg_urc::line::LineSide;
//!
//! let poses = [LinePose { x: 0.0, y: -300.0, rotation: 0.0 }, LinePose { x: 0.0, y: 200.0, rotation: 0.0 }];
//! let spot = nearest_line(&poses, 50.0, 150.0).unwrap();
//! assert_eq!((spot.line, spot.position_x, spot.side, spot.height), (1, 50.0, LineSide::Below, 50.0));
//! ```

use serde::Serialize;
use urg_core::Rational;
use urg_urc::animation::LinePose;
use urg_urc::line::LineSide;
use urg_urc::scroll::Scroll;

/// Where a pointer is relative to one judgment line.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct LineSpot {
    /// The line's index in the chart's order of lines.
    pub line: usize,
    /// How far along the line from its center, in canvas units, as [`urg_urc::line::LineNote::position_x`].
    pub position_x: f64,
    /// The side of the line the pointer is on.
    pub side: LineSide,
    /// How far from the line, in canvas units, never negative.
    pub height: f64,
}

/// Where the canvas point `x`, `y` is relative to the line at index `line`, drawn at `pose`.
pub fn spot_on(line: usize, pose: LinePose, x: f64, y: f64) -> LineSpot {
    let (position_x, above) = pose.local(x, y);
    LineSpot {
        line,
        position_x,
        side: if above < 0.0 { LineSide::Below } else { LineSide::Above },
        height: above.abs(),
    }
}

/// The line nearest to the canvas point `x`, `y`, measured straight across each line, with the first line winning a
/// tie, or `None` when there are no lines. Lines count as endless and hidden lines count too, so an editor that hides
/// some should leave their poses out and map the index back.
pub fn nearest_line(poses: &[LinePose], x: f64, y: f64) -> Option<LineSpot> {
    poses
        .iter()
        .enumerate()
        .map(|(line, &pose)| spot_on(line, pose, x, y))
        .reduce(|best, spot| if spot.height < best.height { spot } else { best })
}

/// The beat of a note placed at `spot` while the chart shows `now`: the first beat after `now` at which `scroll`, the
/// spot's line, has scrolled `spot.height` further, or `None` when it never does.
///
/// Notes on either side come towards the line as it scrolls forward, so the side does not change the beat.
pub fn spot_beat(scroll: &Scroll<'_>, spot: &LineSpot, now: Rational) -> Option<f64> {
    scroll.beat_at(scroll.distance(now) + spot.height, now)
}

#[cfg(test)]
mod tests;
