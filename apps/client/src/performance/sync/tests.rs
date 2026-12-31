use super::*;

fn near(actual: f64, expected: f64) {
    assert!((actual - expected).abs() < 1e-7, "{actual} instead of {expected}");
}

#[test]
fn lead_uses_the_monitor_sign_and_wall_time_even_at_double_speed() {
    let mut history = SyncHistory::default();
    let origin = 4_200_000_000.0;
    history.observe(origin, 2.0, 30, Some(-3.0));
    history.observe(origin + 5_000.0, 2.0, 30, Some(1.0));
    let short = history.report().unwrap();
    assert_eq!((short.count, short.span_seconds), (2, 5.0));
    assert!(short.estimated);
    assert_eq!((short.drift_ms_per_minute, short.residual_ms), (None, None));
    near(short.median_lead_ms, -1.0);
    near(short.jitter_ms, 2.0);
    history.observe(origin + 10_000.0, 2.0, 30, Some(5.0));
    history.finish();
    let report = history.report().unwrap();
    assert_eq!((report.offset_ms, report.rate), (30, 2.0));
    near(report.median_lead_ms, 1.0);
    near(report.mean_lead_ms, 1.0);
    near(report.min_lead_ms, -3.0);
    near(report.max_lead_ms, 5.0);
    near(report.drift_ms_per_minute.unwrap(), 48.0);
    near(report.residual_ms.unwrap(), 0.0);
    let json = serde_json::to_value(report).unwrap();
    assert_eq!(json["format"], "urg-playback-sync-1");
    assert_eq!(json["estimated"], true);
    assert_eq!(json["sampleLimit"], CHOICES.sync_samples);
    assert_eq!(json["minimumDriftSeconds"], MIN_DRIFT_SPAN);
    assert_eq!(json.as_object().unwrap().len(), 15);
}

#[test]
fn missing_pairs_and_invalid_clocks_do_not_distort_an_existing_run() {
    let mut history = SyncHistory::default();
    history.observe(10.0, 1.0, 0, None);
    assert!(history.report().is_none());
    history.observe(20.0, 1.0, 0, Some(25.0));
    let prior = history.report().unwrap();
    for bad in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY, f64::MAX] {
        history.observe(30.0, 1.0, 0, Some(bad));
        history.observe(bad, 1.0, 0, Some(3.0));
        history.observe(30.0, bad, 0, Some(3.0));
    }
    history.observe(20.0, 1.0, 0, Some(2.0));
    history.observe(21.0, 1.0, 0, None);
    history.observe(22.0, 0.0, 0, Some(2.0));
    history.observe(-1.0, 1.0, 0, Some(4.0));
    assert_eq!(history.report(), Some(prior));
}

#[test]
fn audio_context_only_changes_on_accepted_pairs() {
    let mut history = SyncHistory::default();
    assert!(!history.observe(-1.0, 1.0, 0, Some(1.0)));
    assert!(!history.observe(10.0, 1.0, 0, None));
    assert!(history.observe(20.0, 1.0, 0, Some(0.0)));
    assert!(!history.observe(20.0, 1.0, 0, Some(1.0)));
    assert!(!history.observe(30.0, 1.0, 0, Some(f64::NAN)));
    assert_eq!(history.report().unwrap().count, 1);
    history.finish();
    assert!(history.observe(20.0, 1.0, 0, Some(1.0)));
    near(history.report().unwrap().median_lead_ms, 1.0);
}

#[test]
fn timing_changes_and_new_attempts_do_not_reuse_the_previous_music() {
    let mut history = SyncHistory::default();
    for (at, rate, offset) in [(21.0, 1.0, 0), (30.0, 1.5, 0), (35.0, 1.5, 20), (0.0, 1.5, 20)] {
        history.observe(at, rate, offset, Some(at));
        let report = history.report().unwrap();
        assert_eq!(report.count, 1);
        near(report.median_lead_ms, at);
    }
    history.finish();
    history.finish();
    assert!(history.report().is_some());
    history.observe(1.0, 1.5, 20, None);
    assert!(history.report().is_none());
    history.observe(2.0, 1.5, 20, Some(2.0));
    history.clear();
    assert!(history.report().is_none());
}

#[test]
fn only_the_most_recent_observations_contribute_to_a_long_run() {
    let mut history = SyncHistory::default();
    for index in 0..CHOICES.sync_samples + 7 {
        history.observe(index as f64 * 500.0, 1.0, -10, Some(10.0 - index as f64));
    }
    let report = history.report().unwrap();
    assert_eq!(report.count, CHOICES.sync_samples);
    near(report.span_seconds, (CHOICES.sync_samples - 1) as f64 * 0.5);
    near(report.max_lead_ms, 3.0);
    near(report.drift_ms_per_minute.unwrap(), -120.0);
    near(report.residual_ms.unwrap(), 0.0);
}

#[test]
fn paired_delivery_covers_the_same_window_as_lead_even_across_laps_and_gaps() {
    let mut history = SyncHistory::default();
    let observe =
        |history: &mut SyncHistory, at, audio| history.observe_with_delivery(at, 1.5, 30, Some(30.0), Some(audio));
    assert!(observe(&mut history, 1_000.0, 8.0));
    assert_eq!(history.delivery_span(), None);
    assert!(!observe(&mut history, 1_000.0, 0.0));
    assert!(!history.observe_with_delivery(1_500.0, 1.5, 30, None, Some(42.0)));
    for bad in [f64::NAN, f64::INFINITY, -0.001] {
        assert!(!observe(&mut history, 1_800.0, bad));
    }
    assert!(observe(&mut history, 2_000.0, 8.875));
    assert_eq!(history.delivery_span(), Some(0.875));
    let report = history.report().unwrap();
    assert_eq!((report.count, report.span_seconds), (2, 1.0));
    near(report.median_lead_ms, 30.0);
    assert!(observe(&mut history, 2_500.0, 8.875));
    history.finish();
    assert_eq!(history.delivery_span(), Some(0.875));
    assert!(observe(&mut history, 3_000.0, 9.0));
    assert_eq!(history.delivery_span(), None);
    assert!(observe(&mut history, 4_000.0, 0.0));
    assert_eq!(history.report().unwrap().count, 1);
    assert_eq!(history.delivery_span(), None);
    assert!(observe(&mut history, 4_500.0, 0.0));
    assert_eq!(history.delivery_span(), Some(0.0));
    assert!(history.observe(5_000.0, 1.5, 30, Some(30.0)));
    assert_eq!(history.report().unwrap().count, 1);
    assert_eq!(history.delivery_span(), None);
    history.clear();
    assert!(history.report().is_none());
}

#[test]
fn rolling_delivery_span_retires_exactly_the_same_samples_as_the_summary() {
    let mut history = SyncHistory::default();
    let limit = CHOICES.sync_samples;
    let clock = |index: usize| index as f64 * 0.5 + (index % 5) as f64 / 32.0;
    for index in 0..2 * limit + 7 {
        let at = index as f64 * 500.0;
        assert!(history.observe_with_delivery(at, 2.0, -20, Some(-20.0), Some(clock(index))));
        if index > 0 {
            let start = (index + 1).saturating_sub(limit);
            assert_eq!(history.delivery_span(), Some(clock(index) - clock(start)));
        }
    }
    let report = history.report().unwrap();
    assert_eq!(report.count, limit);
    near(report.span_seconds, (limit - 1) as f64 * 0.5);
    assert!(!history.observe_with_delivery(1.0, 1.0, 0, None, None));
    assert_eq!(history.delivery_span(), None);
    assert!(history.report().is_none());
}

#[test]
fn a_typed_speed_between_the_listed_ones_is_measured() {
    let mut history = SyncHistory::default();
    assert!(!CHOICES.rates.contains(&0.83));
    assert!(history.observe(10.0, 0.83, 0, Some(4.0)));
    assert!(history.observe(20.0, 0.83, 0, Some(6.0)));
    let report = history.report().unwrap();
    assert_eq!((report.count, report.rate), (2, 0.83));
    for rate in [0.835, 0.24, 4.01] {
        assert!(!history.observe(30.0, rate, 0, Some(5.0)));
    }
}
