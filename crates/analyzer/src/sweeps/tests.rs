use urg_urc::ChartFormat;

use super::*;

fn press(id: u32, start: f64, end: f64, x: f64) -> Press<u32> {
    Press {
        id,
        line: 0,
        start,
        end,
        x,
    }
}

#[test]
fn slow_or_short_moves_are_not_sweeps() {
    let slow = [press(1, 0.0, 0.0, -0.4), press(2, 1.0, 1.0, 0.4)];
    assert!(find(&slow, Limits::default()).is_empty());
    let short = [press(1, 0.0, 0.0, -0.1), press(2, 0.05, 0.05, 0.2)];
    assert!(find(&short, Limits::default()).is_empty());
}

#[test]
fn alternating_hands_take_far_notes() {
    // Far apart and quick, but each hand stays on its side.
    let notes: Vec<_> = (0..8)
        .map(|index| {
            press(
                index,
                f64::from(index) * 0.1,
                f64::from(index) * 0.1,
                if index % 2 == 0 { -0.45 } else { 0.45 },
            )
        })
        .collect();
    assert!(find(&notes, Limits::default()).is_empty());
}

#[test]
fn a_hand_crossing_while_the_other_holds_is_found() {
    let notes = [
        press(1, 0.0, 0.0, -0.45),
        press(2, 0.0, 2.0, 0.45),
        press(3, 0.2, 0.2, 0.45),
        press(4, 0.4, 0.4, -0.45),
    ];
    let found = find(&notes, Limits::default());
    assert_eq!(found.len(), 2);
    assert_eq!((found[0].from, found[0].to), (1, 3));
    assert!((found[0].distance - 0.9).abs() < 1e-9);
    assert!((found[0].speed - 4.5).abs() < 1e-9);
    assert!(found[0].is_other_hand_busy);
    assert_eq!((found[1].from, found[1].to), (3, 4));
}

#[test]
fn a_third_note_at_one_moment_is_left_out_and_lines_are_apart() {
    let mut notes = vec![
        press(1, 0.0, 0.0, -0.4),
        press(2, 0.0, 0.0, 0.0),
        press(3, 0.0, 0.0, 0.4),
    ];
    notes.push(Press {
        line: 1,
        ..press(4, 0.05, 0.05, 0.4)
    });
    assert!(find(&notes, Limits::default()).is_empty());
    let simultaneous = [
        press(1, 0.0, 0.0, -0.4),
        press(2, 0.0, 0.0, 0.4),
        press(3, 0.0, 0.0, 0.0),
    ];
    let strict = Limits {
        max_speed: 0.1,
        min_distance: 0.0,
    };
    assert!(find(&simultaneous, strict).is_empty());
}

#[test]
fn converted_ring_keys_eight_and_one_need_a_sweep() {
    // Keys 8 and 1 are neighbours on the ring and the two ends of the converted line.
    let ring = urg_format_simai::Simai
        .import(b"&inote_1=(240){8}1,8,1,8,\n")
        .unwrap()
        .document;
    let (lines, _) = urg_converter::convert(&ring, urg_converter::Target::Lines, urg_converter::Strategy::BestEffort)
        .expect("the chart converts");
    let chart = &lines.charts[0];
    assert_eq!(presses(chart).len(), 4);
    assert!(find(&presses(chart), Limits::default()).is_empty());
    // With one hand busy, as when the other hand holds, the same pattern is a sweep for the free one.
    let mut held = presses(chart);
    held[0].end = 10.0;
    let found = find(&held, Limits::default());
    assert!(!found.is_empty());
    assert!(found.iter().all(|sweep| sweep.distance > 0.5));
    assert!(sweeps(&ring.charts[0], Limits::default()).is_empty());
}
