use urg_urc::geometry::{key_angle, key_position, touch_position};
use urg_urc::ring::TouchGroup;

use super::*;

fn key(number: u8) -> Key {
    Key::new(number).expect("a key")
}

#[test]
fn each_key_covers_the_angles_around_it() {
    for number in 1..=8 {
        let angle = key_angle(key(number));
        for offset in [-22.0, 0.0, 22.0] {
            assert_eq!(
                nearest_key(Point::polar(0.9, angle + offset)),
                key(number),
                "{angle} {offset}"
            );
        }
    }
    assert_eq!(nearest_key(Point::CENTER), key(1));
}

#[test]
fn each_touch_area_is_found_at_its_center() {
    assert_eq!(touch_area_at(Point::CENTER), TouchArea::CENTER);
    for group in [TouchGroup::A, TouchGroup::B, TouchGroup::D, TouchGroup::E] {
        for index in 1..=8 {
            let area = TouchArea::new(group, index).expect("an area");
            assert_eq!(touch_area_at(touch_position(area)), area);
        }
    }
    // Just outside the center, toward key 1, is still the center; further out is B1.
    assert_eq!(touch_area_at(Point::polar(0.15, 22.5)), TouchArea::CENTER);
    assert_eq!(touch_area_at(Point::polar(0.35, 22.5)).to_string(), "B1");
    // Between keys 1 and 2, outside the A areas' inner edge, is the narrow D2 area, as the judge has it.
    assert_eq!(touch_area_at(Point::polar(0.9, 45.0)).to_string(), "D2");
    assert_eq!(touch_area_at(Point::polar(0.9, 30.0)).to_string(), "A1");
}

#[test]
fn every_candidate_fits_its_own_path_best() {
    for start in 1..=8 {
        let start = key(start);
        for candidate in candidates(start) {
            let stroke = slide_path(start, std::slice::from_ref(&candidate)).points;
            let fits = fit_slide(start, &stroke);
            assert_eq!(fits[0].segment, candidate, "from {start:?}");
            assert!(fits[0].distance < 1e-9, "{}", fits[0].distance);
            assert!(
                fits[1].distance > 0.05,
                "{:?} is too close to {:?}",
                fits[1].segment,
                candidate
            );
        }
    }
}

#[test]
fn a_rough_stroke_still_finds_its_shape() {
    // A wobbly clockwise arc from key 2 to key 5, drawn a little inside the ring.
    let stroke: Vec<Point> = (0..=30)
        .map(|i| {
            let t = f64::from(i) / 30.0;
            let wobble = 0.05 * (t * 20.0).sin();
            Point::polar(0.9 + wobble, key_angle(key(2)) + 135.0 * t)
        })
        .collect();
    let best = &fit_slide(key(2), &stroke)[0];
    assert_eq!(best.segment.shape, SlideShape::Arc { clockwise: true });
    assert_eq!(best.segment.end, key(5));
    // Into the center and out to key 3.
    let stroke = [key_position(key(8)), Point::polar(0.05, 0.0), key_position(key(3))];
    let best = &fit_slide(key(8), &stroke)[0];
    assert_eq!(
        (best.segment.shape.clone(), best.segment.end),
        (SlideShape::ThroughCenter, key(3))
    );
}

#[test]
fn a_rough_loop_or_zigzag_finds_its_shape() {
    // Counterclockwise around the center from key 1 to key 5, a little wide of the real loop.
    let loop_segment = SlideSegment {
        shape: SlideShape::CenterLoop { clockwise: false },
        end: key(5),
        via: None,
    };
    let stroke: Vec<Point> = slide_path(key(1), &[loop_segment])
        .points
        .iter()
        .map(|point| Point {
            x: point.x * 1.15,
            y: point.y * 1.15,
        })
        .collect();
    let best = &fit_slide(key(1), &stroke)[0];
    assert_eq!(
        (best.segment.shape.clone(), best.segment.end),
        (SlideShape::CenterLoop { clockwise: false }, key(5))
    );
    // A zigzag from key 1: left of the center, through it, right of it, then down to key 5.
    let stroke = [
        key_position(key(1)),
        Point::polar(0.35, 300.0),
        Point::CENTER,
        Point::polar(0.35, 120.0),
        key_position(key(5)),
    ];
    let best = &fit_slide(key(1), &stroke)[0];
    assert_eq!(best.segment.shape, SlideShape::Zigzag { mirrored: false });
}

#[test]
fn candidates_follow_the_simai_rules() {
    let all = candidates(key(1));
    let straight: Vec<u8> = all
        .iter()
        .filter(|segment| segment.shape == SlideShape::Straight)
        .map(|segment| segment.end.number())
        .collect();
    assert_eq!(straight, [3, 4, 5, 6, 7]);
    assert!(
        all.iter()
            .filter(|segment| segment.shape == SlideShape::ThroughCenter)
            .all(|segment| ![1, 5].contains(&segment.end.number()))
    );
    for segment in all.iter().filter(|segment| segment.shape == SlideShape::ViaKey) {
        let via = segment.via.expect("a via key");
        assert!([3, 7].contains(&via.number()));
        assert!(segment.end != key(1) && via.clockwise_distance(segment.end) >= 2);
        assert!(segment.end.clockwise_distance(via) >= 2);
    }
    for shape in [
        SlideShape::CenterLoop { clockwise: true },
        SlideShape::WideLoop { clockwise: false },
    ] {
        assert_eq!(all.iter().filter(|segment| segment.shape == shape).count(), 8);
    }
    let zigzags: Vec<u8> = all
        .iter()
        .filter(|segment| matches!(segment.shape, SlideShape::Zigzag { .. }))
        .map(|segment| segment.end.number())
        .collect();
    assert_eq!(zigzags, [5, 5]);
    assert!(fit_slide(key(1), &[key_position(key(1))]).is_empty());
}
