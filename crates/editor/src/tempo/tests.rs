use super::{MIN_TAPS, from_taps};

fn close(actual: f64, expected: f64, within: f64) {
    assert!((actual - expected).abs() <= within, "{actual} is not {expected}");
}

#[test]
fn steady_taps_give_their_tempo_and_the_first_beat_after_the_start() {
    // 150 BPM is 0.4 s a beat; the taps start at 2.1 s, so the first beat after 0 s is at 0.1 s.
    let taps: Vec<f64> = (0..8).map(|beat| 2.1 + 0.4 * f64::from(beat)).collect();
    let estimate = from_taps(&taps).expect("an estimate");
    close(estimate.bpm, 150.0, 1e-9);
    close(estimate.offset, 0.1, 1e-9);
    close(estimate.first, 2.1, 1e-9);
    assert_eq!((estimate.beats, estimate.used, estimate.dropped), (8, 8, 0));
    close(estimate.spread, 0.0, 1e-9);
}

#[test]
fn uneven_taps_average_out_and_report_their_spread() {
    let jitter = [0.01, -0.02, 0.015, -0.005, 0.0, 0.02, -0.01, -0.01];
    let taps: Vec<f64> = jitter
        .iter()
        .zip(0..)
        .map(|(error, beat)| 1.0 + 0.5 * f64::from(beat) + error)
        .collect();
    let estimate = from_taps(&taps).expect("an estimate");
    close(estimate.bpm, 120.0, 0.5);
    assert!(estimate.spread > 0.005 && estimate.spread < 0.02, "{}", estimate.spread);
}

#[test]
fn double_taps_and_strays_are_left_out() {
    // A double tap 0.05 s after the third beat, and a tap a third of a beat late on the seventh.
    let mut taps: Vec<f64> = (0..10).map(|beat| 0.5 * f64::from(beat)).collect();
    taps.push(1.05);
    taps[6] += 0.5 / 3.0;
    let estimate = from_taps(&taps).expect("an estimate");
    close(estimate.bpm, 120.0, 1e-9);
    close(estimate.offset, 0.0, 1e-9);
    assert_eq!((estimate.used, estimate.dropped), (9, 2));
}

#[test]
fn taps_in_any_order_give_the_same_beat() {
    let taps = [1.5, 0.0, 1.0, 0.5, 2.0];
    let sorted = [0.0, 0.5, 1.0, 1.5, 2.0];
    assert_eq!(from_taps(&taps), from_taps(&sorted));
}

#[test]
fn too_few_taps_or_taps_at_one_time_give_nothing() {
    let few: Vec<f64> = (0..MIN_TAPS - 1).map(|beat| beat as f64).collect();
    assert_eq!(from_taps(&few), None);
    assert_eq!(from_taps(&[1.0; 6]), None);
    assert_eq!(from_taps(&[f64::NAN, 0.0, 1.0, 2.0]), None);
    assert_eq!(from_taps(&[]), None);
}
