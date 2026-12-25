use super::*;

fn trial(offset: f64, fps: f64) -> Trial {
    let mut result = Trial::default();
    for at in pattern().beats {
        let drawn = (at * fps).ceil() / fps;
        result.frame(drawn);
        result.tap(drawn + offset);
    }
    result
}

#[test]
fn the_presented_frame_is_the_reference_and_common_input_lag_cancels() {
    for device in [-0.07, 0.0, 0.09] {
        let sound = trial(device, 1_000.0);
        for fps in [24.0, 30.0, 59.94, 60.0, 90.0, 144.0, 240.0] {
            for delta in [-0.11, -0.035, 0.0, 0.025, 0.1] {
                let result = assess(&sound, &trial(device + delta, fps));
                assert_eq!(result.suggested_ms, Some((delta * 1000.0).round() as i32));
                assert_eq!(result.sight.unwrap().count, PULSES - pattern().warmup);
                assert_eq!(result.sight.unwrap().spread_ms, 0);
                assert!(!result.unsteady);
            }
        }
    }
}

#[test]
fn do_not_round_the_trials_before_subtraction() {
    let sound = Trial {
        taps: pattern().beats.iter().map(|t| t + 0.0004).collect(),
        frames: vec![],
    };
    let sight = Trial {
        taps: pattern().beats.iter().map(|t| t + 0.0006).collect(),
        frames: pattern().beats.to_vec(),
    };
    assert_eq!(assess(&sound, &sight).suggested_ms, Some(0));
}

#[test]
fn warmup_dropped_frames_and_stray_taps_cannot_create_a_suggestion() {
    let plan = pattern();
    let sound = trial(0.065, 100.0);
    let mut sight = Trial::default();
    for (i, at) in plan.beats.into_iter().enumerate() {
        let late = i >= plan.warmup + plan.required - 1;
        sight.frame(at + if late { 0.14 } else { 0.01 });
        for diff in [0.11, 0.13, 0.18] {
            sight.tap(at + diff);
        }
    }
    sight.tap(plan.duration - 0.001);
    let report = assess(&sound, &sight);
    assert_eq!(report.sight.unwrap().count, plan.required - 1);
    assert_eq!(report.suggested_ms, None);
    assert_eq!(assess(&Trial::default(), &sight).sound, None);
    sight.frames[plan.warmup + plan.required - 1] -= 0.13;
    assert_eq!(assess(&sound, &sight).suggested_ms, Some(35));
}

#[test]
fn warn_about_inconsistent_rounds_without_changing_the_median() {
    let sound = Trial {
        taps: pattern()
            .beats
            .iter()
            .enumerate()
            .map(|(i, t)| t + if i % 2 == 0 { 0.11 } else { -0.05 })
            .collect(),
        frames: vec![],
    };
    let result = assess(&sound, &trial(0.06, 20.0));
    assert!(result.unsteady);
    assert_eq!(result.sound.unwrap().spread_ms, 80);
    assert_eq!(result.suggested_ms, Some(30));
}

#[test]
fn malformed_or_unbounded_input_cannot_expand_the_work_per_trial() {
    let mut source = trial(0.04, 100.0);
    let len = source.frames.len();
    source.frame(-1.0);
    source.frame(0.5);
    source.frame(f64::NAN);
    source.frame(pattern().duration);
    assert_eq!(source.frames.len(), len);
    source.frames.swap(3, 4);
    assert!(source.score(true).is_none());
    source.tap(f64::INFINITY);
    source.tap(-1.0);
    assert_eq!(source.taps.len(), len);
    for _ in 0..1000 {
        source.tap(1.0);
    }
    assert_eq!(source.taps.len(), pattern().max_taps);
    source.taps.push(1.0);
    assert!(source.score(false).is_none());
}
