//! Approximate positions on the ring playfield.
//!
//! The ring is a unit circle centered at the origin, with `x` to the right and `y` upwards. Keys sit on the
//! circle; key 1 is 22.5 degrees clockwise from the top. These positions are good enough for conversions and
//! previews. They are not the exact geometry of any particular game, which a client defines on its own.

use crate::ring::{Key, SlideSegment, SlideShape, TouchArea, TouchGroup};

/// A point on the ring playfield.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Point {
    /// Horizontal position, from -1 (left edge) to 1 (right edge).
    pub x: f64,
    /// Vertical position, from -1 (bottom edge) to 1 (top edge).
    pub y: f64,
}

impl Point {
    /// The center of the ring.
    pub const CENTER: Self = Self { x: 0.0, y: 0.0 };

    /// Returns the point at `radius` from the center and `degrees` clockwise from the top.
    pub fn polar(radius: f64, degrees: f64) -> Self {
        let radians = degrees.to_radians();
        Self {
            x: radius * radians.sin(),
            y: radius * radians.cos(),
        }
    }

    fn lerp(self, other: Self, t: f64) -> Self {
        Self {
            x: self.x + (other.x - self.x) * t,
            y: self.y + (other.y - self.y) * t,
        }
    }

    fn distance(self, other: Self) -> f64 {
        (other.x - self.x).hypot(other.y - self.y)
    }
}

/// Returns the angle of a key in degrees clockwise from the top.
pub fn key_angle(key: Key) -> f64 {
    22.5 + 45.0 * f64::from(key.number() - 1)
}

/// Returns the position of a key on the ring.
pub fn key_position(key: Key) -> Point {
    Point::polar(1.0, key_angle(key))
}

/// Returns the approximate center of a touch area.
pub fn touch_position(area: TouchArea) -> Point {
    let index = f64::from(area.index().max(1) - 1);
    match area.group() {
        TouchGroup::A => Point::polar(0.8, 22.5 + 45.0 * index),
        TouchGroup::B => Point::polar(0.4, 22.5 + 45.0 * index),
        TouchGroup::C => Point::CENTER,
        TouchGroup::D => Point::polar(0.8, 45.0 * index),
        TouchGroup::E => Point::polar(0.6, 45.0 * index),
    }
}

/// A slide path as a polyline, with a flag for shapes that are only roughly approximated.
#[derive(Debug, Clone, PartialEq)]
pub struct Path {
    /// The corners of the polyline, from the start key to the end key.
    pub points: Vec<Point>,
    /// `true` when the shape was simplified, such as a loop drawn through the center.
    pub approximate: bool,
}

impl Path {
    /// Returns the total length of the polyline.
    pub fn length(&self) -> f64 {
        self.points.windows(2).map(|pair| pair[0].distance(pair[1])).sum()
    }

    /// Returns the point at `fraction` (0 to 1) of the way along the path, by length.
    pub fn point_at(&self, fraction: f64) -> Point {
        let Some(&first) = self.points.first() else {
            return Point::CENTER;
        };
        let total = self.length();
        if total <= 0.0 {
            return first;
        }
        let mut remaining = fraction.clamp(0.0, 1.0) * total;
        for pair in self.points.windows(2) {
            let segment = pair[0].distance(pair[1]);
            if remaining <= segment && segment > 0.0 {
                return pair[0].lerp(pair[1], remaining / segment);
            }
            remaining -= segment;
        }
        self.points.last().copied().unwrap_or(first)
    }
}

fn arc_points(start: Key, end: Key, clockwise: bool, radius: f64) -> Vec<Point> {
    let steps = if clockwise {
        start.clockwise_distance(end)
    } else {
        end.clockwise_distance(start)
    };
    let steps = if steps == 0 { 8 } else { steps };
    let direction = if clockwise { 1.0 } else { -1.0 };
    let samples = u32::from(steps) * 4;
    (0..=samples)
        .map(|i| {
            let angle = key_angle(start) + direction * 45.0 * f64::from(steps) * f64::from(i) / f64::from(samples);
            Point::polar(radius, angle)
        })
        .collect()
}

/// Builds the path of a slide that starts at `start` and follows `segments`.
pub fn slide_path(start: Key, segments: &[SlideSegment]) -> Path {
    let mut points = vec![key_position(start)];
    let mut approximate = false;
    let mut from = start;
    for segment in segments {
        let end = key_position(segment.end);
        match segment.shape {
            SlideShape::Straight | SlideShape::Fan => points.push(end),
            SlideShape::Arc { clockwise } => {
                points.extend(arc_points(from, segment.end, clockwise, 1.0).into_iter().skip(1))
            }
            SlideShape::ThroughCenter => points.extend([Point::CENTER, end]),
            SlideShape::ViaKey => {
                if let Some(via) = segment.via {
                    points.push(key_position(via));
                }
                points.push(end);
            }
            SlideShape::CenterLoop { .. } | SlideShape::WideLoop { .. } | SlideShape::Zigzag { .. } => {
                approximate = true;
                points.extend([Point::CENTER, end]);
            }
        }
        if matches!(segment.shape, SlideShape::Fan) {
            approximate = true;
        }
        from = segment.end;
    }
    Path { points, approximate }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(number: u8) -> Key {
        Key::new(number).unwrap()
    }

    #[test]
    fn keys_go_clockwise_from_the_top_right() {
        let one = key_position(key(1));
        let three = key_position(key(3));
        assert!(one.x > 0.0 && one.y > 0.0);
        assert!(three.x > 0.0 && three.y < 0.0);
        assert!((key_position(key(5)).x + one.x).abs() < 1e-9);
    }

    #[test]
    fn straight_slide_midpoint() {
        let segments = [SlideSegment {
            shape: SlideShape::Straight,
            end: key(5),
            via: None,
        }];
        let path = slide_path(key(1), &segments);
        let middle = path.point_at(0.5);
        assert!(middle.x.abs() < 1e-9 && middle.y.abs() < 1e-9);
        assert!(!path.approximate);
    }

    #[test]
    fn full_circle_arc_returns_to_start() {
        let segments = [SlideSegment {
            shape: SlideShape::Arc { clockwise: true },
            end: key(1),
            via: None,
        }];
        let path = slide_path(key(1), &segments);
        assert!((path.length() - std::f64::consts::TAU).abs() < 0.05);
        let last = *path.points.last().unwrap();
        assert!(last.distance(key_position(key(1))) < 1e-9);
    }
}
