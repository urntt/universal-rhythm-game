use urg_format_simai::Simai;
use urg_urc::geometry::{self, Point};
use urg_urc::ring::{Key, TouchArea};
use urg_urc::{Chart, ChartFormat};

use super::{AutoFingers, PRESS_SECONDS};

fn chart(text: &str) -> Chart {
    let document = Simai.import(text.as_bytes()).expect("the chart reads").document;
    document.charts.into_iter().next().expect("one chart")
}

fn close(a: Point, b: Point) -> bool {
    (a.x - b.x).abs() < 1e-9 && (a.y - b.y).abs() < 1e-9
}

fn key(number: u8) -> Point {
    geometry::key_position(Key::new(number).expect("a key"))
}

#[test]
fn taps_and_touches_press_for_a_moment() {
    // 120 BPM, a quarter note is 0.5 s.
    let fingers = AutoFingers::new(&chart("&first=0\n&inote_5=(120){4}1,B3,5m,E\n"));
    let first = fingers.at(0.0);
    assert_eq!(first.len(), 1);
    assert!(close(first[0].point, key(1)));
    assert_eq!(first[0].track, None);
    assert_eq!(fingers.at(PRESS_SECONDS).len(), 1);
    assert_eq!(fingers.sustained(0.01).count(), 0);
    assert!(fingers.at(PRESS_SECONDS + 0.01).is_empty());
    let touch = fingers.at(0.55);
    assert!(close(
        touch[0].point,
        geometry::touch_position("B3".parse::<TouchArea>().expect("an area"))
    ));
    assert!(fingers.at(1.0).is_empty(), "mines are not pressed");
    assert_eq!(fingers.end(), Some(0.5 + PRESS_SECONDS));
}

#[test]
fn holds_stay_down_to_their_end() {
    let fingers = AutoFingers::new(&chart("&first=0\n&inote_5=(120){4}2h[2:1],Ch[4:1],E\n"));
    let holding: Vec<_> = fingers.sustained(0.75).collect();
    assert_eq!(holding.len(), 2);
    assert!(close(holding[0].0.point, key(2)));
    assert_eq!((holding[0].1, holding[1].1), (0.75, 0.25));
    assert_eq!(fingers.sustained(1.0).count(), 0);
    // The hold lasts a half note, 1 s, and the touch hold starts while it is down.
    let both = fingers.at(0.75);
    assert_eq!(both.len(), 2);
    assert!(close(both[0].point, key(2)));
    assert!(close(both[1].point, Point::CENTER));
    assert_eq!(fingers.at(1.0).len(), 2);
    assert_eq!(fingers.at(1.01).len(), 0);
}

#[test]
fn slides_follow_their_path_after_the_wait() {
    let text = "&first=0\n&inote_5=(120){4}1-5[4:1],3?>5[4:1],E\n";
    let chart = chart(text);
    let fingers = AutoFingers::new(&chart);
    // The first head is pressed; the path waits a beat, 0.5 s, then moves for 0.5 s through the center.
    assert_eq!(fingers.at(0.3).len(), 0);
    let start = fingers.at(0.5);
    assert_eq!(start.len(), 1);
    assert_eq!(start[0].track, Some(0));
    assert!(close(start[0].point, key(1)));
    assert!(close(fingers.at(0.75)[0].point, Point::CENTER));
    let (following, elapsed) = fingers.sustained(0.75).next().expect("moving slide");
    assert!(close(following.point, Point::CENTER));
    assert_eq!(following.track, Some(0));
    assert_eq!(elapsed, 0.25);
    assert!(close(fingers.at(1.0)[0].point, key(5)));
    // The second slide has a hidden head, so its finger only comes down for the path.
    let hidden = fingers.at(1.5 - 1e-6);
    assert_eq!(hidden.len(), 1, "only the second path is down: {hidden:?}");
    assert_eq!(hidden[0].track, Some(0));
    assert!((hidden[0].point.x - key(5).x).hypot(hidden[0].point.y - key(5).y) < 1e-3);
    assert!(fingers.at(0.5 + 0.02).iter().all(|finger| finger.track.is_some()));
}

#[test]
fn instant_sections_finish_at_the_joint_without_an_extra_frame() {
    let fingers = AutoFingers::new(&chart("&first=0\n&inote_5=(120){4}1-5[4:1]-1[4:0]-5[4:1],E\n"));
    let finger = |at| fingers.at(at).into_iter().find(|f| f.track.is_some()).unwrap().point;
    assert!(close(finger(1.0_f64.next_down()), key(5)));
    assert!(close(finger(1.0), key(1)));
    assert!(close(finger(1.25), Point::CENTER));
}

#[test]
fn each_segment_keeps_its_own_length() {
    // A chain whose first segment takes a quarter note and whose second takes a half note.
    let fingers = AutoFingers::new(&chart("&first=0\n&inote_5=(120){4}1-5[4:1]-1[2:1],E\n"));
    let at = |seconds: f64| {
        fingers
            .at(seconds)
            .into_iter()
            .find(|finger| finger.track.is_some())
            .expect("the path finger")
            .point
    };
    assert!(close(at(0.75), Point::CENTER), "halfway through the first segment");
    assert!(close(at(1.0), key(5)));
    assert!(
        close(at(1.5), Point::CENTER),
        "halfway through the longer second segment"
    );
    assert!(close(at(2.0), key(1)));
}

#[test]
fn seeking_gives_the_positions_that_playing_reaches() {
    let chart = chart("&first=0\n&inote_5=(150){8}1-4[8:3]*-6[8:3],2h[4:1],A4,3>8[4:1],E\n");
    let fingers = AutoFingers::new(&chart);
    let end = fingers.end().expect("some fingers");
    let mut seconds = 0.0;
    while seconds <= end {
        // A finger index built afresh, as after opening the chart at this point, agrees with the running one.
        assert_eq!(AutoFingers::new(&chart).at(seconds), fingers.at(seconds));
        for finger in fingers.at(seconds) {
            assert!(finger.point.x.is_finite() && finger.point.y.is_finite());
            assert!(finger.point.x.hypot(finger.point.y) <= 1.0 + 1e-9);
        }
        seconds += 1.0 / 60.0;
    }
}

#[test]
fn crowded_stretches_need_more_fingers_than_the_limit() {
    // 120 BPM in quarter notes: a hold on key 1 from 0 s to 1 s, a pair of taps on keys 2 and 3 at 0.5 s, and a tap
    // stream that never needs a second finger.
    let fingers = AutoFingers::new(&chart("&first=0\n&inote_5=(120){4}1h[2:1],2/3,,{16}4,5,6,7,E\n"));
    assert_eq!(fingers.most(), 3);
    let crowds = fingers.crowded(2);
    assert_eq!(crowds.len(), 1);
    let crowd = &crowds[0];
    assert_eq!((crowd.start, crowd.end, crowd.fingers), (0.5, 0.5, 3));
    assert_eq!(crowd.notes.len(), 3);
    let pairs = fingers.crowded(1);
    assert_eq!(pairs.len(), 1);
    assert_eq!((pairs[0].start, pairs[0].end), (0.5, 0.5));
    // The finger shown resting on each tap of the stream does not count as a second finger.
    assert!(fingers.crowded(1).iter().all(|crowd| crowd.end < 1.0));
    assert!(fingers.crowded(3).is_empty());
    assert_eq!(AutoFingers::new(&chart("&first=0\n&inote_5=E\n")).most(), 0);
}

#[test]
fn a_slide_path_needs_a_finger_while_it_moves() {
    // The head of key 1 at 0 s, its star moving from 0.5 s to 1 s, while a hold on key 3 lasts from 0.75 s to 1.25 s.
    let fingers = AutoFingers::new(&chart("&first=0\n&inote_5=(120){8}1-5[4:1],,,3h[4:1],E\n"));
    let crowds = fingers.crowded(1);
    assert_eq!(crowds.len(), 1);
    assert_eq!((crowds[0].start, crowds[0].end, crowds[0].fingers), (0.75, 1.0, 2));
    assert_eq!(fingers.most(), 2);
}

#[test]
fn hands_follow_the_side_and_alternate_in_streams() {
    use super::Hand::{Left, Right};
    let hands = |text: &str| -> Vec<super::Hand> {
        AutoFingers::new(&chart(text))
            .hands()
            .into_iter()
            .map(|hint| hint.hand)
            .collect()
    };
    // Quarter notes at 120 BPM are 0.5 s apart: each side keeps its own hand.
    assert_eq!(hands("&first=0\n&inote_5=(120){4}2,7,3,E\n"), [Right, Left, Right]);
    // Sixteenth notes are 0.125 s apart: a stream on the right alternates.
    assert_eq!(
        hands("&first=0\n&inote_5=(120){16}2,3,2,3,E\n"),
        [Right, Left, Right, Left]
    );
    // Two notes together on the right still take a hand each, the one further left with the left hand.
    assert_eq!(hands("&first=0\n&inote_5=(120){4}2/3,E\n"), [Left, Right]);
    // A hold on the right keeps the right hand busy, so a tap on the right during it goes to the left.
    assert_eq!(hands("&first=0\n&inote_5=(120){4}2h[2:1],3,E\n"), [Right, Left]);
}

#[test]
fn a_slide_path_stays_with_the_hand_of_its_head() {
    let hints = AutoFingers::new(&chart("&first=0\n&inote_5=(120){4}7-3[4:1],E\n")).hands();
    assert_eq!(hints.len(), 2);
    assert_eq!(hints[0].track, None);
    assert_eq!(hints[1].track, Some(0));
    assert_eq!(hints[0].hand, super::Hand::Left);
    assert_eq!(hints[1].hand, hints[0].hand);
    assert!((hints[1].start - 0.5).abs() < 1e-9);
}

#[test]
fn fan_contacts_keep_the_source_track_and_match_the_three_judged_lines() {
    let fingers = AutoFingers::new(&chart("&first=0\n&inote_5=(120){4}5w1[4:2],,,,E\n"));
    let head = fingers.at(0.0);
    assert_eq!(head.len(), 1);
    let end = fingers.at(1.5);
    assert_eq!(end.len(), 3);
    for (contact, target) in end.iter().zip([8, 1, 2]) {
        assert_eq!(contact.note, head[0].note);
        assert_eq!(contact.track, Some(0));
        assert!(close(contact.point, key(target)));
    }
    assert_eq!(fingers.at(0.5).len(), 3);
    assert_eq!(fingers.at(1.0).len(), 3);
    assert!(fingers.at(1.51).is_empty());
    assert_eq!(fingers.sustained(1.0).count(), 3);
    assert_eq!(fingers.sustained(1.5).count(), 0);
    assert_eq!(fingers.most(), 3);
    let spans = fingers.crowded(2);
    assert_eq!(spans.len(), 1);
    assert_eq!((spans[0].start, spans[0].end), (0.5, 1.5));
    assert_eq!(spans[0].notes, [head[0].note]);
    assert_eq!(fingers.hands().len(), 4);
}

#[test]
fn fan_contacts_split_only_at_a_final_fan_and_leave_other_tracks_alone() {
    for (slide, expected) in [("1-3w7[4:2]", 3), ("1w5-7[4:2]", 1), ("1w5[4:2]*-4[4:2]", 4)] {
        let fingers = AutoFingers::new(&chart(&format!("&first=0\n&inote_5=(120){{4}}{slide},,,,E\n")));
        let contacts = fingers.at(1.5);
        assert_eq!(contacts.len(), expected, "{slide}");
        if expected == 4 {
            assert_eq!(contacts[3].track, Some(1));
            assert!(close(contacts[3].point, key(4)));
        }
    }
}

#[test]
fn area_visits_follow_the_path_at_fixed_distances_and_keep_a_hold_in_one_interval() {
    let fingers = AutoFingers::new(&chart("&first=0\n&inote_5=(120){4}1-5[4:2]/Ch[1:2],,,,E\n"));
    let mut visits = Vec::new();
    fingers.visit_areas(0.02, |area, start, end| visits.push((area.to_string(), start, end)));
    assert_eq!(visits[0], (String::from("A1"), 0.0, PRESS_SECONDS));
    assert_eq!(visits[1], (String::from("C"), 0.0, 4.0));
    let slide = &visits[2..];
    assert_eq!(
        slide.iter().map(|(a, ..)| a.as_str()).collect::<Vec<_>>(),
        ["A1", "B1", "C", "B5", "A5"]
    );
    assert_eq!(slide[0].1, 0.5);
    assert_eq!(slide[4].2, 1.5);
    assert!(slide.windows(2).all(|p| p[0].2 == p[1].1));
    assert!((slide[2].1 - 0.875).abs() < 0.011);
}
