use super::*;

#[test]
fn nothing_hit_reads_as_never() {
    let inputs = Reactions::new().inputs_at(3.0);
    assert_eq!(inputs.beat, 3.0);
    assert_eq!(inputs.combo, 0.0);
    assert_eq!(inputs.hit, Inputs::NEVER);
    assert_eq!(inputs.miss, Inputs::NEVER);
}

#[test]
fn judgments_out_of_order_count_the_same() {
    let judgments = [
        (1.0, Outcome::Hit),
        (2.0, Outcome::Hit),
        (3.0, Outcome::Miss),
        (4.0, Outcome::Hit),
        (5.0, Outcome::Hit),
        (6.0, Outcome::Hit),
    ];
    let mut in_order = Reactions::new();
    for (beat, outcome) in judgments {
        in_order.record(beat, outcome);
    }
    let mut shuffled = Reactions::new();
    for index in [3, 0, 5, 2, 1, 4] {
        let (beat, outcome) = judgments[index];
        shuffled.record(beat, outcome);
    }
    assert_eq!(in_order, shuffled);
    let combos: Vec<f64> = [0.5, 2.5, 3.5, 6.5]
        .into_iter()
        .map(|beat| in_order.inputs_at(beat).combo)
        .collect();
    assert_eq!(combos, [0.0, 2.0, 0.0, 3.0]);
    let after = in_order.inputs_at(6.5);
    assert_eq!((after.hit, after.miss), (0.5, 3.5));
}

#[test]
fn forgetting_after_a_rewind_counts_nothing_twice() {
    let mut reactions = Reactions::new();
    for beat in [1.0, 2.0, 3.0] {
        reactions.record(beat, Outcome::Hit);
    }
    reactions.forget_after(2.0);
    assert_eq!(reactions.len(), 2);
    // Played again from beat 2, beat 3 is hit once more.
    reactions.record(3.0, Outcome::Hit);
    assert_eq!(reactions.inputs_at(3.0).combo, 3.0);
    reactions.forget_after(-1.0);
    assert!(reactions.is_empty());
}

#[test]
fn judgments_at_the_same_beat_keep_their_order() {
    let mut reactions = Reactions::new();
    reactions.record(2.0, Outcome::Hit);
    reactions.record(2.0, Outcome::Miss);
    reactions.record(f64::NAN, Outcome::Hit);
    let inputs = reactions.inputs_at(2.0);
    assert_eq!((inputs.combo, inputs.hit, inputs.miss), (0.0, 0.0, 0.0));
    assert_eq!(reactions.len(), 2);
}

#[test]
fn music_levels_run_from_the_floor_to_full_scale() {
    let frame = Frame {
        loudness: -30.0,
        low: 0.0,
        mid: -90.0,
        high: -15.0,
        onset: 2.0,
    };
    let inputs = hear(Reactions::new().inputs_at(1.0), &frame);
    assert_eq!(inputs.level, 0.5);
    assert_eq!(inputs.low, 1.0);
    assert_eq!(inputs.mid, 0.0);
    assert_eq!(inputs.high, 0.75);
    assert_eq!(inputs.onset, 1.0);
    assert_eq!(inputs.beat, 1.0);
}
