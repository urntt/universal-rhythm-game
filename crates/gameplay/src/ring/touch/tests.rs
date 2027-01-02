use urg_urc::ChartFormat;

use super::*;
use crate::ring::{Grade, Part};

/// A ring chart from the notes of a Simai chart at 120 BPM in quarter notes, so that each comma is 0.5 s.
fn chart(notes: &str) -> Chart {
    urg_format_simai::Simai
        .import(format!("&first=0\n&inote_5=(120){{4}}{notes},E\n").as_bytes())
        .expect("the chart reads")
        .document
        .charts
        .remove(0)
}

fn grades(judge: &TouchJudge) -> Vec<(u64, Part, Grade)> {
    judge
        .judgments()
        .iter()
        .map(|judgment| (judgment.id.0, judgment.part, judgment.grade))
        .collect()
}

fn area(name: &str) -> TouchArea {
    name.parse().expect("an area")
}

fn at(name: &str) -> Point {
    geometry::touch_position(area(name))
}

fn tap(judge: &mut TouchJudge, id: u64, time: f64, name: &str) {
    let point = at(name);
    judge.touch_down(id, time, point.x, point.y).unwrap();
    judge.touch_up(id, time + 0.05).unwrap();
}

#[test]
fn slide_playback_releases_on_the_same_clock_as_the_note_index() {
    let source = chart("1-5[0.1##0.2]");
    let touches = TouchJudge::new(&source, 1.0).unwrap().auto_touches().unwrap();
    assert!(
        touches
            .iter()
            .any(|t| matches!(t, Touch::Down { at, .. } if *at == 0.1))
    );
    assert!(matches!(touches.last(), Some(Touch::Up { at, .. }) if *at == 0.3));
    let notes = urg_playback::NoteIndex::new(&source);
    assert_eq!(notes.end(), Some(0.3));

    // Adding the floating duration back to 0.03 can move the last point one ulp past the lift at 0.29.
    let touches = TouchJudge::new(&chart("1-5[0.03##0.26]"), 1.0)
        .unwrap()
        .auto_touches()
        .unwrap();
    assert!(matches!(
        touches.as_slice(),
        [.., Touch::Move { at: last, .. }, Touch::Up { at, .. }] if *last == 0.29 && *last == *at
    ));
}

#[test]
fn connected_slides_move_the_touch_to_the_joint_at_the_written_time() {
    let judge = TouchJudge::new(&chart("1-5[4:1]-1[2:1]"), 1.0).unwrap();
    let touches = judge.auto_touches().unwrap();
    let joint = geometry::key_position(urg_urc::ring::Key::new(5).unwrap());
    assert!(touches.iter().any(|touch| matches!(touch,
        Touch::Move { at, x, y, .. } if *at == 1.0 && (x - joint.x).hypot(y - joint.y) < 1e-9
    )));
}

#[test]
fn fingers_hit_taps_by_their_a_area_and_touches_by_their_own() {
    let mut judge = TouchJudge::new(&chart("1,B3,C"), 1.0).unwrap();
    tap(&mut judge, 1, 0.0, "A1");
    tap(&mut judge, 2, 0.5, "B3");
    tap(&mut judge, 3, 1.0, "C");
    judge.finish();
    assert!(
        grades(&judge)
            .iter()
            .all(|&(.., grade)| grade == Grade::CriticalPerfect)
    );
    assert_eq!(judge.judgments().len(), 3);
}

#[test]
fn a_finger_covers_every_area_within_its_radius() {
    let judge = TouchJudge::new(&chart("1"), 1.0).unwrap();
    let border = Point::polar(0.8, 44.0);
    assert_eq!(judge.areas_at(border.x, border.y), [area("A1"), area("A2")]);
    let judge = judge.with_finger_radius(0.0);
    assert_eq!(judge.areas_at(border.x, border.y), [area("A1")]);
    assert_eq!(judge.with_finger_radius(f64::NAN).finger_radius(), 0.0);
}

#[test]
fn a_second_finger_on_a_covered_area_is_not_a_new_touch() {
    let point = at("B3");
    let mut judge = TouchJudge::new(&chart("B3,B3"), 1.0).unwrap();
    judge.touch_down(1, 0.0, point.x, point.y).unwrap();
    judge.touch_down(2, 0.5, point.x, point.y).unwrap();
    assert_eq!(judge.touches_down(), 2);
    judge.touch_up(1, 0.6).unwrap();
    assert!(judge.key_judge().is_area_down(area("B3")));
    judge.touch_up(2, 0.7).unwrap();
    assert!(!judge.key_judge().is_area_down(area("B3")));
    judge.finish();
    assert_eq!(
        grades(&judge),
        [(1, Part::Note, Grade::CriticalPerfect), (2, Part::Note, Grade::Miss)]
    );

    // Once the first finger is up, the second touches the area again.
    let mut judge = TouchJudge::new(&chart("B3,B3"), 1.0).unwrap();
    judge.touch_down(1, 0.0, point.x, point.y).unwrap();
    judge.touch_up(1, 0.49).unwrap();
    judge.touch_down(2, 0.5, point.x, point.y).unwrap();
    judge.finish();
    assert!(
        grades(&judge)
            .iter()
            .all(|&(.., grade)| grade == Grade::CriticalPerfect)
    );
}

#[test]
fn sliding_onto_an_area_touches_it() {
    let (center, b3) = (at("C"), at("B3"));
    let mut judge = TouchJudge::new(&chart("B3"), 1.0).unwrap();
    judge.touch_down(1, -0.5, center.x, center.y).unwrap();
    judge.touch_move(1, 0.0, b3.x, b3.y).unwrap();
    assert_eq!(judge.areas_of(1), Some([area("B3")].as_slice()));
    assert!(!judge.key_judge().is_area_down(area("C")));
    judge.finish();
    assert_eq!(grades(&judge), [(1, Part::Note, Grade::CriticalPerfect)]);
}

#[test]
fn a_finger_that_was_not_down_holds_without_touching() {
    let point = at("B3");
    // It hits no Touch.
    let mut judge = TouchJudge::new(&chart("B3"), 1.0).unwrap();
    judge.touch_move(1, 0.0, point.x, point.y).unwrap();
    judge.finish();
    assert_eq!(grades(&judge), [(1, Part::Note, Grade::Miss)]);

    // It holds a Touch Hold caught again after a pause.
    let mut judge = TouchJudge::new(&chart("B3h[1:1]"), 1.0).unwrap();
    judge.touch_down(1, 0.0, point.x, point.y).unwrap();
    judge.touch_up(1, 1.0).unwrap();
    judge.touch_move(2, 1.0, point.x, point.y).unwrap();
    assert!(judge.key_judge().is_area_down(area("B3")));
    judge.touch_up(2, 2.0).unwrap();
    judge.finish();
    assert_eq!(grades(&judge), [(1, Part::Note, Grade::CriticalPerfect)]);
}

#[test]
fn bad_inputs_leave_the_judge_as_it_was() {
    let mut judge = TouchJudge::new(&chart("B3"), 1.0).unwrap();
    assert!(matches!(
        judge.touch_down(1, 0.0, f64::NAN, 0.0),
        Err(JudgeError::NotFinite(_))
    ));
    assert!(matches!(
        judge.touch_move(1, 0.0, 0.0, f64::INFINITY),
        Err(JudgeError::NotFinite(_))
    ));
    assert_eq!(judge.touches_down(), 0);
    judge.advance(1.0);
    assert!(matches!(
        judge.touch_down(1, 0.5, 0.0, 0.0),
        Err(JudgeError::InputInThePast { .. })
    ));
    assert!(matches!(
        judge.touch_up(1, f64::INFINITY),
        Err(JudgeError::NotFinite(_))
    ));
    assert_eq!(judge.touches_down(), 0);
}

/// A chart with every kind of note the auto touches play, slides of many shapes among them.
/// Holds end just as the next note on their area starts, so that auto play lets go in between.
const EVERYTHING: &str = "1h[4:1],1,1h[4:1],B3,Ch[4:1],C,2-6[4:1],,,3w7[4:1],,,,4>8[4:1],,,5pp2[4:1],,,6s2[4:1],,,\
                          7V35[4:1],,,1-4[4:1]/E5,,,8^5[4:1],,,1-3-5[8:1],,,D3,E7,A6";

fn assert_all_critical(judge: &TouchJudge) {
    let bad: Vec<_> = grades(judge)
        .into_iter()
        .filter(|&(.., grade)| grade != Grade::CriticalPerfect)
        .collect();
    assert!(bad.is_empty(), "{bad:?}");
}

#[test]
fn auto_touches_play_every_note_critical_perfect() {
    let judge = TouchJudge::new(&chart(EVERYTHING), 1.0).unwrap();
    let auto = judge.auto_touches().expect("complete replay");
    // The first Hold lets go just before the Tap after it.
    assert!(matches!(auto[1], Touch::Up { id: 0, at } if at < 0.5 && at > 0.49));
    for rate in [1.0, 0.5, 1.5] {
        let chart = chart(EVERYTHING);
        let mut judge = TouchJudge::new(&chart, rate).unwrap();
        let auto = judge.auto_touches().expect("complete replay");
        crate::replay::play_touches(&mut judge, &auto).unwrap();
        judge.finish();
        assert_eq!(judge.judgments().len(), judge.key_judge().part_count());
        assert_all_critical(&judge);
        assert_eq!(judge.touches_down(), 0);
    }
}

#[test]
fn a_fan_takes_three_fingers() {
    let judge = TouchJudge::new(&chart("1w5[4:1]"), 1.0).unwrap();
    let auto = judge.auto_touches().expect("complete replay");
    let downs = auto.iter().filter(|touch| matches!(touch, Touch::Down { .. })).count();
    // The head and one finger for each line.
    assert_eq!(downs, 4);
    // Holding anything plays a path, so one finger is enough.
    let schemes = Schemes {
        slide: SlideScheme::HoldAnyKey,
        ..TouchJudge::SCHEMES
    };
    let mut judge = TouchJudge::with_rules(&chart("1w5[4:1]"), 1.0, schemes, Rules::default()).unwrap();
    let auto = judge.auto_touches().expect("complete replay");
    assert_eq!(
        auto.iter().filter(|touch| matches!(touch, Touch::Down { .. })).count(),
        2
    );
    crate::replay::play_touches(&mut judge, &auto).unwrap();
    judge.finish();
    assert_all_critical(&judge);
}

#[test]
fn auto_touches_follow_the_schemes() {
    // Touches by key are touched on the A area of their number.
    let schemes = Schemes {
        touch: TouchScheme::Keys,
        slide: SlideScheme::Auto,
        ..TouchJudge::SCHEMES
    };
    let mut judge = TouchJudge::with_rules(&chart("B3,E5h[4:1],C,1-5[4:1]"), 1.0, schemes, Rules::default()).unwrap();
    let auto = judge.auto_touches().expect("complete replay");
    let first = &auto[0];
    assert!(matches!(*first, Touch::Down { x, y, .. } if geometry::touch_area_at(Point { x, y }) == area("A3")));
    crate::replay::play_touches(&mut judge, &auto).unwrap();
    judge.finish();
    assert_all_critical(&judge);

    // Touches played for the player get no finger, and mines are left alone.
    let schemes = Schemes {
        touch: TouchScheme::Auto,
        ..TouchJudge::SCHEMES
    };
    let judge = TouchJudge::with_rules(&chart("B3,Cm,1m"), 1.0, schemes, Rules::default()).unwrap();
    assert!(judge.auto_touches().expect("complete replay").is_empty());
}

#[test]
fn fingers_and_keys_play_together() {
    let point = at("B3");
    let mut judge = TouchJudge::new(&chart("1/B3"), 1.0).unwrap();
    judge.press(1, 0.0).unwrap();
    judge.touch_down(1, 0.0, point.x, point.y).unwrap();
    judge.release(1, 0.05).unwrap();
    judge.touch_up(1, 0.05).unwrap();
    judge.finish();
    assert_eq!(judge.judgments().len(), 2);
    assert_all_critical(&judge);
}

#[test]
fn humanized_auto_touches_judge_every_part() {
    let chart = chart(EVERYTHING);
    let mut judge = TouchJudge::new(&chart, 1.0).unwrap();
    let human = crate::replay::humanize_touches(&judge.auto_touches().expect("complete replay"), 3, 0.03);
    crate::replay::play_touches(&mut judge, &human).unwrap();
    judge.finish();
    assert_eq!(judge.judgments().len(), judge.key_judge().part_count());
    assert!(
        grades(&judge)
            .iter()
            .any(|&(.., grade)| grade != Grade::CriticalPerfect)
    );
    let missed: Vec<_> = grades(&judge)
        .into_iter()
        .filter(|&(.., grade)| grade == Grade::Miss)
        .collect();
    assert!(missed.is_empty(), "{missed:?}");
}

#[test]
fn a_slide_with_no_star_is_followed_without_touching_its_key() {
    let mut judge = TouchJudge::new(&chart("1?-5[4:1]"), 1.0).unwrap();
    let auto = judge.auto_touches().expect("complete replay");
    // A finger follows the path; nothing taps the hidden head on key 1 when the slide appears.
    let first = auto.first().expect("touches");
    assert!(matches!(*first, Touch::Down { at, .. } if at > 0.0), "{first:?}");
    crate::replay::play_touches(&mut judge, &auto).unwrap();
    let id = judge.paths_passed()[0].id;
    assert_eq!(judge.path_passed(id, 0), Some(1.0));
    assert_eq!(judge.paths_passed()[0].passed, 1.0);
    judge.finish();
    assert_all_critical(&judge);
    assert_eq!(judge.score(), judge.key_judge().score());
}

#[test]
fn a_touch_that_comes_down_again_is_lifted_first() {
    let (b3, b5) = (at("B3"), at("B5"));
    let mut judge = TouchJudge::new(&chart("B3,B5"), 1.0).unwrap();
    judge.touch_down(1, 0.0, b3.x, b3.y).unwrap();
    judge.touch_down(1, 0.5, b5.x, b5.y).unwrap();
    assert_eq!(judge.touches_down(), 1);
    assert_eq!(judge.areas_of(1), Some([area("B5")].as_slice()));
    assert!(!judge.key_judge().is_area_down(area("B3")));
    judge.finish();
    assert_all_critical(&judge);
}

#[test]
fn a_slow_slide_cannot_exhaust_the_touch_budget() {
    let judge = TouchJudge::new(&chart("1-5[4:1]"), 0.0001).unwrap();
    assert_eq!(
        judge.auto_touches(),
        Err(JudgeError::AutoTouchLimit {
            limit: MAX_AUTO_TOUCHES
        })
    );
}

#[test]
fn touch_limits_include_all_branches_and_the_final_lift() {
    let judge = TouchJudge::new(&chart("1w5[4:1]"), 1.0).unwrap();
    let auto = judge.auto_touches().unwrap();
    let limit = auto.len() - 1;
    assert_eq!(judge.generate_touches(limit), Err(JudgeError::AutoTouchLimit { limit }));
    assert_eq!(judge.generate_touches(auto.len()).unwrap(), auto);
    let slow = TouchJudge::new(&chart("1-5[4:1]"), 1e-300).unwrap();
    assert_eq!(
        slow.auto_touches(),
        Err(JudgeError::AutoTouchLimit {
            limit: MAX_AUTO_TOUCHES
        })
    );
}

#[test]
fn extra_reach_is_confined_to_its_group_and_default_contacts_keep_the_original_stencil() {
    use super::{ContactRadii, FINGER_RADIUS};
    use urg_urc::ring::TouchGroup;

    let point = Point::polar(0.32, 22.5);
    let judge = TouchJudge::new(&chart("B1,C"), 1.0).unwrap();
    let base = ContactRadii::default();
    assert_eq!(base.base(), FINGER_RADIUS);
    assert_eq!(judge.areas_at(point.x, point.y), [area("B1")]);
    let expanded = base.with_extra(TouchGroup::C, 0.04);
    let mut samples = Vec::new();
    expanded.visit(point, |p, a, extended| samples.push((p, a, extended)));
    assert!(samples.len() > 9);
    assert!(
        samples[9..]
            .iter()
            .all(|(_, a, extended)| *extended && a.group() == TouchGroup::C)
    );
    assert_eq!(
        judge.clone().with_contact_radii(expanded).areas_at(point.x, point.y),
        [area("B1"), area("C")]
    );
    for group in [TouchGroup::A, TouchGroup::B, TouchGroup::D, TouchGroup::E] {
        let profile = base.with_extra(group, 0.04);
        assert_eq!(
            judge.clone().with_contact_radii(profile).areas_at(point.x, point.y),
            [area("B1")]
        );
    }
    for bad in [f64::NAN, -0.3, f64::INFINITY] {
        assert_eq!(base.with_extra(TouchGroup::C, bad), base);
        assert_eq!(ContactRadii::new(bad).base(), 0.0);
    }
    let mut count = 0;
    ContactRadii::new(0.0).visit(point, |_, _, _| count += 1);
    assert_eq!(count, 1);
}
