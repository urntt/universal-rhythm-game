use super::*;

fn step(at: f64, interaction: Interaction) -> Step {
    Step {
        at,
        interaction,
        after: Vec::new(),
    }
}

fn swipe() -> NoteTemplate {
    let mut template = NoteTemplate::new("Swipe out");
    template.steps = vec![
        step(0.0, Interaction::Press),
        step(0.0, Interaction::Sustain { beats: 1.0 }),
        step(1.0, Interaction::Follow { beats: 2.0 }),
        step(3.0, Interaction::Flick),
        step(
            3.0,
            Interaction::Direction {
                angle: 90.0,
                tolerance: 30.0,
            },
        ),
    ];
    template.scoring = compound::Note::new(template.stage_count());
    template
}

#[test]
fn directions_join_the_stage_before_them() {
    let template = swipe();
    assert!(template.check().is_empty());
    assert_eq!(template.stage_count(), 4);
    assert_eq!(template.stage_of(3), Some(3));
    assert_eq!(template.stage_of(4), Some(3));
    assert_eq!(template.stage_of(5), None);
    assert!((template.beats() - 3.0).abs() < 1e-9);
}

#[test]
fn every_problem_is_listed_at_once() {
    let mut template = swipe();
    template.name = " ".to_owned();
    template.steps[0] = step(
        -1.0,
        Interaction::Direction {
            angle: 0.0,
            tolerance: 0.0,
        },
    );
    template.steps[1].after = vec![1];
    template
        .steps
        .push(step(4.0, Interaction::Repeat { count: 1, beats: 1.0 }));
    template.steps.push(step(
        4.0,
        Interaction::Analog {
            from: 0.0,
            to: 2.0,
            beats: 1.0,
        },
    ));
    template
        .steps
        .push(step(4.0, Interaction::Motion { name: String::new() }));
    template.groups = vec![
        Group {
            steps: vec![2],
            combination: Combination::Together,
        },
        Group {
            steps: vec![2, 2],
            combination: Combination::AnyOne,
        },
        Group {
            steps: vec![2, 3],
            combination: Combination::InOrder,
        },
    ];
    assert_eq!(
        template.check(),
        vec![
            Problem::Name,
            Problem::Time { step: 0 },
            Problem::LoneDirection { step: 0 },
            Problem::Angle { step: 0 },
            Problem::Trigger { step: 1 },
            Problem::Amount { step: 5 },
            Problem::Amount { step: 6 },
            Problem::Motion { step: 7 },
            Problem::Group { group: 0 },
            Problem::Group { group: 1 },
            Problem::Stages { expected: 6, got: 4 },
        ]
    );
}

#[test]
fn scoring_that_cannot_be_evaluated_is_a_problem() {
    let mut template = swipe();
    template.scoring.method = compound::Method::Weighted { weights: vec![1.0] };
    assert!(matches!(template.check().as_slice(), [Problem::Scoring { .. }]));
    template.scoring = compound::Note::new(0);
    template.steps.clear();
    assert_eq!(template.check(), vec![Problem::StepCount]);
}

#[test]
fn templates_round_trip_and_newer_ones_are_flagged() {
    let mut template = swipe();
    template.constraints = Constraints {
        fingers: Fingers::Same,
        hand: Hand::Right,
        device: Some("touch".to_owned()),
    };
    template.steps[2].after = vec![0, 1];
    let text = serde_json::to_string(&template).unwrap();
    assert!(text.contains(r#""kind":"follow""#));
    let read: NoteTemplate = serde_json::from_str(&text).unwrap();
    assert_eq!(read, template);
    template.version = FORMAT_VERSION + 1;
    assert_eq!(
        template.check(),
        vec![Problem::Version {
            version: FORMAT_VERSION + 1
        }]
    );
}
