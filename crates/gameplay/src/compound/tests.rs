use super::*;

fn hit(value: f64) -> Stage {
    Stage { value, is_hit: true }
}

fn note(method: Method, stages: usize) -> Note {
    Note {
        method,
        ..Note::new(stages)
    }
}

fn value(note: &Note, results: &[Stage]) -> f64 {
    evaluate(note, results).unwrap().parts[0].value
}

#[test]
fn whole_worst_and_weighted_make_one_result() {
    let results = [hit(1.0), hit(0.5), hit(0.75)];
    assert!((value(&note(Method::Whole, 3), &results) - 0.75).abs() < 1e-12);
    assert_eq!(value(&note(Method::Worst, 3), &results), 0.5);
    let weighted = note(
        Method::Weighted {
            weights: vec![2.0, 0.0, 2.0],
        },
        3,
    );
    assert!((value(&weighted, &results) - 0.875).abs() < 1e-12);
    let worst = evaluate(&note(Method::Worst, 3), &[hit(1.0), Stage::MISSED, hit(1.0)]).unwrap();
    assert!(!worst.parts[0].is_hit);
}

#[test]
fn independent_stages_keep_their_own_score_and_combo() {
    let mut note = note(Method::Independent, 3);
    note.stages[1].is_combo = false;
    note.stages[2].is_scored = false;
    let outcome = evaluate(&note, &[hit(0.5), Stage::MISSED, hit(1.0)]).unwrap();
    assert_eq!(outcome.parts.len(), 2, "the unscored stage gives no part");
    assert_eq!(outcome.parts[0].stage, Some(0));
    assert!(!outcome.parts[1].is_hit && !outcome.parts[1].is_combo);
}

#[test]
fn a_missed_stage_can_end_the_note() {
    let mut note = note(Method::Independent, 3);
    note.after_miss = AfterMiss::End;
    let outcome = evaluate(&note, &[Stage::MISSED, hit(1.0), hit(1.0)]).unwrap();
    assert!(outcome.parts.iter().all(|part| !part.is_hit));
}

#[test]
fn key_nodes_must_be_hit_even_when_unscored() {
    let mut note = note(Method::KeyNodes { keys: vec![1] }, 2);
    note.stages[1].is_scored = false;
    assert_eq!(value(&note, &[hit(0.8), hit(1.0)]), 0.8);
    assert!(!evaluate(&note, &[hit(0.8), Stage::MISSED]).unwrap().parts[0].is_hit);
}

#[test]
fn custom_rules_combine_choices_and_requirements() {
    // Press, then either of two flicks, and the press must be hit.
    let rule = Rule::Require {
        stages: vec![0],
        then: Box::new(Rule::Mean {
            of: vec![
                Rule::Stage { index: 0 },
                Rule::Best {
                    of: vec![Rule::Stage { index: 1 }, Rule::Stage { index: 2 }],
                },
            ],
            weights: Some(vec![1.0, 3.0]),
        }),
    };
    let note = note(Method::Custom { rule }, 3);
    assert!((value(&note, &[hit(1.0), Stage::MISSED, hit(0.6)]) - 0.7).abs() < 1e-12);
    assert!(!evaluate(&note, &[Stage::MISSED, hit(1.0), hit(1.0)]).unwrap().parts[0].is_hit);
    let json = serde_json::to_value(&note).unwrap();
    assert_eq!(json["method"]["rule"]["kind"], "require");
    assert_eq!(serde_json::from_value::<Note>(json).unwrap(), note);
}

#[test]
fn a_perfect_note_earns_the_bonus() {
    let mut note = note(Method::Whole, 2);
    note.bonus = 0.1;
    assert_eq!(evaluate(&note, &[hit(1.0), hit(1.0)]).unwrap().bonus, 0.1);
    assert_eq!(evaluate(&note, &[hit(1.0), hit(0.9)]).unwrap().bonus, 0.0);
}

#[test]
fn settings_that_do_not_fit_are_refused() {
    let two = [hit(1.0), hit(1.0)];
    assert_eq!(evaluate(&Note::new(0), &[]), Err(CompoundError::StageCount(0)));
    assert!(matches!(
        evaluate(&Note::new(3), &two),
        Err(CompoundError::Results { .. })
    ));
    assert_eq!(
        evaluate(&Note::new(2), &[hit(1.0), hit(1.5)]),
        Err(CompoundError::Value(1))
    );
    let weights = note(Method::Weighted { weights: vec![1.0] }, 2);
    assert_eq!(evaluate(&weights, &two), Err(CompoundError::Weights));
    let zero = note(
        Method::Weighted {
            weights: vec![0.0, 0.0],
        },
        2,
    );
    assert_eq!(evaluate(&zero, &two), Err(CompoundError::Weights));
    let keys = note(Method::KeyNodes { keys: vec![5] }, 2);
    assert_eq!(evaluate(&keys, &two), Err(CompoundError::NoStage(5)));
    let empty = note(
        Method::Custom {
            rule: Rule::Worst { of: Vec::new() },
        },
        2,
    );
    assert_eq!(evaluate(&empty, &two), Err(CompoundError::Rule));
    let mut deep = Rule::Stage { index: 0 };
    for _ in 0..=MAX_DEPTH {
        deep = Rule::Best { of: vec![deep] };
    }
    assert_eq!(
        evaluate(&note(Method::Custom { rule: deep }, 2), &two),
        Err(CompoundError::Rule)
    );
    let mut bonus = Note::new(2);
    bonus.bonus = f64::NAN;
    assert_eq!(evaluate(&bonus, &two), Err(CompoundError::Bonus));
}
