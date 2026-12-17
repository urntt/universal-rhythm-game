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
    assert!(close(fingers.at(1.0)[0].point, key(5)));
    // The second slide has a hidden head, so its finger only comes down for the path.
    let hidden = fingers.at(1.0 + 0.5 - 1e-6);
    assert!(
        hidden
            .iter()
            .all(|finger| finger.track.is_none() || finger.track == Some(0))
    );
    assert!(fingers.at(0.5 + 0.02).iter().all(|finger| finger.track.is_some()));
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
