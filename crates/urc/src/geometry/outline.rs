//! Boundaries of URG's touch areas in ring coordinates.

use super::{B_OUTER_RADIUS, C_RADIUS, D_HALF_WIDTH, D_INNER_RADIUS, E_CENTER_RADIUS, E_HALF_DIAGONAL, Point};
use crate::ring::{TouchArea, TouchGroup};

const SECTOR: f64 = 45.0;
const ARC_STEP: f64 = 3.0;

/// The clockwise outline of `area`, closed by repeating the first point.
///
/// Straight edges are exact. Arcs are sampled at most three degrees apart, giving a maximum
/// deviation under 0.00035 ring radii. Use [`super::touch_area_at`] for precise hit testing.
/// A display can cache these points across charts, rotations and window sizes.
#[must_use]
pub fn touch_outline(area: TouchArea) -> Vec<Point> {
    let mut points = Vec::new();
    let left = SECTOR * f64::from(area.index().saturating_sub(1));
    let right = left + SECTOR;
    let arc = |points: &mut Vec<Point>, radius: f64, start: f64, end: f64| {
        let steps = ((end - start).abs() / ARC_STEP).ceil() as u32;
        for i in 0..=steps {
            let angle = start + (end - start) * f64::from(i) / f64::from(steps);
            points.push(Point::polar(radius, angle));
        }
    };
    // At the intersection of E's inner edge with the A/B circle, measured from the sector
    // edge, r (cos angle - sin angle) = center - half diagonal. All three outlines share it.
    let inner = E_CENTER_RADIUS - E_HALF_DIAGONAL;
    let outer = E_CENTER_RADIUS + E_HALF_DIAGONAL;
    let split = (inner / (B_OUTER_RADIUS * std::f64::consts::SQRT_2))
        .acos()
        .to_degrees()
        - SECTOR;
    let side = |edge: f64, sign: f64| {
        let angle = E_HALF_DIAGONAL.atan2(E_CENTER_RADIUS).to_degrees();
        Point::polar(E_CENTER_RADIUS.hypot(E_HALF_DIAGONAL), edge + sign * angle)
    };

    match area.group() {
        TouchGroup::A => {
            points.push(Point::polar(outer, left));
            arc(&mut points, D_INNER_RADIUS, left, left + D_HALF_WIDTH);
            arc(&mut points, 1.0, left + D_HALF_WIDTH, right - D_HALF_WIDTH);
            arc(&mut points, D_INNER_RADIUS, right - D_HALF_WIDTH, right);
            points.push(Point::polar(outer, right));
            points.push(side(right, -1.0));
            arc(&mut points, B_OUTER_RADIUS, right - split, left + split);
            points.push(side(left, 1.0));
        }
        TouchGroup::B => {
            points.push(Point::polar(inner, left));
            arc(&mut points, B_OUTER_RADIUS, left + split, right - split);
            points.push(Point::polar(inner, right));
            arc(&mut points, C_RADIUS, right, left);
        }
        TouchGroup::C => {
            arc(&mut points, C_RADIUS, 0.0, 360.0);
            points.pop();
        }
        TouchGroup::D => {
            arc(&mut points, 1.0, left - D_HALF_WIDTH, left + D_HALF_WIDTH);
            arc(&mut points, D_INNER_RADIUS, left + D_HALF_WIDTH, left - D_HALF_WIDTH);
        }
        TouchGroup::E => points.extend([
            Point::polar(outer, left),
            side(left, 1.0),
            Point::polar(B_OUTER_RADIUS, left + split),
            Point::polar(inner, left),
            Point::polar(B_OUTER_RADIUS, left - split),
            side(left, -1.0),
        ]),
    }
    points.push(points[0]);
    points
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;
    use crate::geometry::{touch_area_at, touch_position};

    #[test]
    fn the_inside_and_outside_of_every_edge_agree_with_point_queries() {
        for area in TouchArea::all() {
            let shape = touch_outline(area);
            assert_eq!(shape.first(), shape.last());
            let anchor = touch_position(area);
            for pair in shape.windows(2) {
                let (a, b) = (pair[0], pair[1]);
                let mid = a.lerp(b, 0.5);
                let length = a.distance(b);
                assert!(length > 1e-5);
                let normal = Point {
                    x: (b.y - a.y) / length,
                    y: (a.x - b.x) / length,
                };
                let offset = |d: f64| Point {
                    x: mid.x + d * normal.x,
                    y: mid.y + d * normal.y,
                };
                assert_eq!(touch_area_at(offset(0.0004)), area, "inside {area} at {mid:?}");
                if mid.distance(Point::CENTER) < 0.999 {
                    assert_ne!(touch_area_at(offset(-0.0004)), area, "outside {area} at {mid:?}");
                }
                let dot = normal.x * (anchor.x - mid.x) + normal.y * (anchor.y - mid.y);
                assert!(dot > 0.0, "invalid fan triangle for {area} at {mid:?}");
            }
        }
    }

    #[test]
    fn neighboring_outlines_match_segment_for_segment_including_the_wrap_at_key_one() {
        let areas: Vec<_> = TouchArea::all().collect();
        assert_eq!(areas.len(), TouchArea::COUNT);
        assert!(areas.iter().enumerate().all(|(i, area)| area.ordinal() == i));
        assert!(areas.windows(2).all(|pair| pair[0] < pair[1]));
        let mut edges = BTreeMap::new();
        let rounded = |p: Point| [(p.x * 1e9).round() as i64, (p.y * 1e9).round() as i64];
        for area in areas {
            for pair in touch_outline(area).windows(2) {
                let (a, b) = (pair[0], pair[1]);
                let outer = [a, b].iter().all(|p| p.distance(Point::CENTER) > 0.999);
                let key = (rounded(a), rounded(b));
                assert!(edges.insert(key, outer).is_none());
            }
        }
        for (&(a, b), &outer) in &edges {
            assert_eq!(edges.contains_key(&(b, a)), !outer, "{a:?} to {b:?}");
        }
    }
}
