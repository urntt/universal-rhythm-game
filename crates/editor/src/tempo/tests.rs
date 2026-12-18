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

#[test]
fn taps_far_apart_from_a_tight_cluster_do_not_overflow_the_beat_count() {
    // The typical gap is tiny, so the far taps are more beats away than a beat count holds.
    let taps = [0.0, 1e-300, 2e-300, 3e-300, 1e300, 2e300];
    let estimate = from_taps(&taps).unwrap();
    assert_eq!((estimate.used, estimate.dropped), (4, 2));
}

#[test]
fn taps_too_close_for_a_finite_bpm_give_nothing() {
    // Found by the property test below: the fitted period was below the smallest normal number, so 60 divided by it
    // overflowed to infinity.
    assert_eq!(
        from_taps(&[
            -9.340715431275313e-309,
            1.635848580195128e-308,
            1.014282232757993e-308,
            0.0
        ]),
        None
    );
}

proptest::proptest! {
    #[test]
    fn any_taps_give_a_beat_that_is_a_number_or_nothing(
        taps in proptest::collection::vec(proptest::num::f64::ANY, 0..24),
    ) {
        let given = taps.iter().filter(|tap| tap.is_finite()).count();
        if let Some(estimate) = from_taps(&taps) {
            proptest::prop_assert!(estimate.bpm.is_finite() && estimate.bpm > 0.0);
            proptest::prop_assert!(estimate.used >= MIN_TAPS && estimate.used + estimate.dropped == given);
            proptest::prop_assert!(estimate.beats >= estimate.used as u64);
            proptest::prop_assert!(estimate.offset.is_finite() && estimate.first.is_finite());
        }
    }
}
