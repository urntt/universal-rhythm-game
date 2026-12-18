//! Placing ring notes with a pointer: the key or touch area under it, and the slide shape a stroke follows (D244).
//!
//! VISION's ring tools include drawing slide paths and picking touch areas, and every platform has to manage with
//! touch alone. Positions use the ring coordinates of [`urg_urc::geometry`]: a unit circle with `y` upwards. An
//! editor converts the pointer to these coordinates and asks:
//!
//! - [`nearest_key`] for the key a tap or a slide starts on;
//! - [`touch_area_at`] for the touch area under the pointer;
//! - [`fit_slide`] for the slide shapes that a stroke drawn from a key could mean, best first, so that the editor
//!   can place the first and offer the others.
//!
//! ```
//! use urg_editor::draw::{fit_slide, nearest_key};
//! use urg_urc::geometry::{Point, key_position};
//! use urg_urc::ring::{Key, SlideShape};
//!
//! let one = Key::new(1).unwrap();
//! let five = Key::new(5).unwrap();
//! // A stroke straight across the ring from key 1 to key 5.
//! let stroke: Vec<Point> = (0..=10)
//!     .map(|i| {
//!         let (a, b, t) = (key_position(one), key_position(five), f64::from(i) / 10.0);
//!         Point { x: a.x + (b.x - a.x) * t, y: a.y + (b.y - a.y) * t }
//!     })
//!     .collect();
//! assert_eq!(nearest_key(stroke[0]), one);
//! let fits = fit_slide(one, &stroke);
//! assert_eq!(fits[0].segment.shape, SlideShape::Straight);
//! assert_eq!(fits[0].segment.end, five);
//! ```

use serde::Serialize;
use urg_urc::geometry::{Path, Point, slide_path, touch_position};
use urg_urc::ring::{Key, SlideSegment, SlideShape, TouchArea, TouchGroup};

/// How many points a stroke and each candidate path are compared at.
const SAMPLES: u32 = 48;

/// The key nearest to `point`, by angle around the center. The center itself gives key 1.
pub fn nearest_key(point: Point) -> Key {
    // Degrees clockwise from the top, as the geometry module counts them.
    let degrees = point.x.atan2(point.y).to_degrees().rem_euclid(360.0);
    // Key 1 is at 22.5 degrees and each key covers 45 degrees around its own angle.
    let index = (degrees / 45.0).floor() as i32;
    Key::FIRST.rotate(index)
}

/// The touch area whose center is nearest to `point`: `C` in the middle, then the `B` and `E` rings, and the `A`
/// and `D` areas on the outside. The areas are approximated by their centers, which is how
/// [`urg_urc::geometry::touch_position`] places them.
pub fn touch_area_at(point: Point) -> TouchArea {
    let mut best = (TouchArea::CENTER, distance(point, Point::CENTER));
    for group in [TouchGroup::A, TouchGroup::B, TouchGroup::D, TouchGroup::E] {
        for index in 1..=8 {
            let Ok(area) = TouchArea::new(group, index) else {
                continue;
            };
            let gap = distance(point, touch_position(area));
            if gap < best.1 {
                best = (area, gap);
            }
        }
    }
    best.0
}

/// A slide segment that a stroke could mean, and how far the stroke strays from it.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SlideFit {
    /// The segment, from the start key given to [`fit_slide`].
    pub segment: SlideSegment,
    /// The average distance between the stroke and the segment's path, in ring radii; 0 is a perfect fit.
    pub distance: f64,
}

/// The slide segments from `start` that `stroke` could mean, best first.
///
/// The candidates are the shapes every Simai player draws the same way: straight lines (`-`) to the keys two to
/// six steps away, arcs both ways around the ring (`<`, `>`, a full circle back to `start` included), the turn
/// through the center (`v`) to any key except `start` and the opposite one, the turn at a key two steps away (`V`)
/// to a key at least two steps further on, loops around the center both ways (`p`, `q`, `pp`, `qq`) to any key, and
/// zigzags (`s`, `z`) to the opposite key (D301). The stroke is compared with each path at evenly spaced points
/// along both, so it has to be drawn from `start` towards the end, at any speed. A stroke with fewer than two points
/// gives no candidates.
pub fn fit_slide(start: Key, stroke: &[Point]) -> Vec<SlideFit> {
    if stroke.len() < 2 {
        return Vec::new();
    }
    let drawn = Path {
        points: stroke.to_vec(),
        approximate: false,
    };
    let drawn = samples(&drawn);
    let mut fits: Vec<SlideFit> = candidates(start)
        .into_iter()
        .map(|segment| {
            let path = samples(&slide_path(start, std::slice::from_ref(&segment)));
            let total: f64 = drawn.iter().zip(&path).map(|(a, b)| distance(*a, *b)).sum();
            SlideFit {
                segment,
                distance: total / f64::from(SAMPLES + 1),
            }
        })
        .collect();
    fits.sort_by(|a, b| a.distance.total_cmp(&b.distance));
    fits
}

/// Every segment [`fit_slide`] considers from `start`.
fn candidates(start: Key) -> Vec<SlideSegment> {
    let segment = |shape, end, via| SlideSegment { shape, end, via };
    let mut candidates = Vec::new();
    for steps in 0..8 {
        let end = start.rotate(steps);
        if (2..=6).contains(&steps) {
            candidates.push(segment(SlideShape::Straight, end, None));
        }
        for clockwise in [true, false] {
            candidates.push(segment(SlideShape::Arc { clockwise }, end, None));
        }
        if steps != 0 && steps != 4 {
            candidates.push(segment(SlideShape::ThroughCenter, end, None));
        }
        for clockwise in [true, false] {
            candidates.push(segment(SlideShape::CenterLoop { clockwise }, end, None));
            candidates.push(segment(SlideShape::WideLoop { clockwise }, end, None));
        }
        if steps == 4 {
            for mirrored in [false, true] {
                candidates.push(segment(SlideShape::Zigzag { mirrored }, end, None));
            }
        }
    }
    for via in [start.rotate(2), start.rotate(-2)] {
        for steps in 2..=6 {
            let end = via.rotate(steps);
            if end != start {
                candidates.push(segment(SlideShape::ViaKey, end, Some(via)));
            }
        }
    }
    candidates
}

/// Points evenly spaced along `path` by length, from its start to its end.
fn samples(path: &Path) -> Vec<Point> {
    (0..=SAMPLES)
        .map(|i| path.point_at(f64::from(i) / f64::from(SAMPLES)))
        .collect()
}

fn distance(a: Point, b: Point) -> f64 {
    (a.x - b.x).hypot(a.y - b.y)
}

#[cfg(test)]
mod tests;
