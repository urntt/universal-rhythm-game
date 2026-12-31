use urg_core::Rational;
use urg_urc::Extensions;
use urg_urc::animation::{ColorTrack, Track};
use urg_urc::line::{Easing, EasingCurve, Event, EventValue};

use super::{
    Action, KeyframeError, Property, TrackRef, ease, edit_line, insert, keyframes, move_to, remove, set, split,
};

fn beat(value: i32) -> Rational {
    Rational::from(value)
}

fn event(start: i32, end: i32, from: f64, to: f64, curve: EasingCurve) -> Event {
    Event {
        start: beat(start),
        end: beat(end),
        from: EventValue::Number(from),
        to: EventValue::Number(to),
        easing: Easing {
            curve,
            range: None,
            bezier: None,
            expression: None,
        },
        extensions: Extensions::new(),
    }
}

/// The values at every eighth of a beat from -1 to 9, for checking that an edit keeps them.
fn samples(events: &[Event]) -> Vec<f64> {
    let track = Track::new(events);
    (-8..=72)
        .map(|eighth| {
            track
                .value(Rational::new(eighth, 8).expect("a beat"), false)
                .expect("a value")
        })
        .collect()
}

fn same(left: &[f64], right: &[f64]) {
    for (a, b) in left.iter().zip(right) {
        assert!((a - b).abs() < 1e-9, "{a} is not {b}");
    }
}

#[test]
fn splitting_an_eased_event_keeps_every_value() {
    for curve in [
        EasingCurve::Linear,
        EasingCurve::SineInOut,
        EasingCurve::QuadOut,
        EasingCurve::BackIn,
    ] {
        let mut events = vec![event(0, 8, 10.0, 90.0, curve)];
        let before = samples(&events);
        let middle = split(&mut events, beat(3)).expect("the event splits");
        assert_eq!(events.len(), 2);
        same(&samples(&events), &before);
        assert!((middle - Track::new(&events).value(beat(3), false).expect("a value")).abs() < 1e-9);
        // Splitting the halves again still keeps them.
        split(&mut events, Rational::new(11, 2).expect("a beat")).expect("splits again");
        same(&samples(&events), &before);
    }
}

#[test]
fn splitting_in_a_gap_or_before_the_start_holds_the_value() {
    let mut events = vec![
        event(2, 4, 0.0, 10.0, EasingCurve::Linear),
        event(6, 8, 30.0, 40.0, EasingCurve::Linear),
    ];
    let before = samples(&events);
    assert_eq!(split(&mut events, beat(5)), Ok(10.0));
    assert_eq!(split(&mut events, beat(1)), Ok(0.0));
    assert_eq!(split(&mut events, beat(9)), Ok(40.0));
    same(&samples(&events), &before);
    assert_eq!(keyframes(&events), [1, 2, 4, 5, 6, 8, 9].map(beat));
    // A keyframe that is already there changes nothing.
    assert_eq!(split(&mut events, beat(4)), Ok(10.0));
    assert_eq!(events.len(), 5);
    assert_eq!(split(&mut Vec::new(), beat(1)), Err(KeyframeError::Empty));
}

#[test]
fn a_bounce_touching_down_at_the_cut_cannot_be_split() {
    // Bounce in touches 0 again at a share of 1/11, where a piece from 0 would start and end level.
    let mut events = vec![event(0, 11, 0.0, 1.0, EasingCurve::BounceIn)];
    assert_eq!(split(&mut events, beat(1)), Err(KeyframeError::LevelPiece(beat(1))));
    assert_eq!(events.len(), 1);
}

#[test]
fn a_touchdown_after_an_earlier_split_is_still_a_level_piece() {
    for (curve, first, landing) in [
        (EasingCurve::BounceIn, 18, 14),
        (EasingCurve::BounceOut, 4, 8),
        (EasingCurve::BounceInOut, 9, 7),
        (EasingCurve::BounceInOut, 13, 15),
    ] {
        let mut events = vec![event(0, 22, -3.0, -20.0, curve)];
        split(&mut events, beat(first)).expect("first split");
        let before = events.clone();
        let cut = beat(landing);
        assert_eq!(
            split(&mut events, cut),
            Err(KeyframeError::LevelPiece(cut)),
            "{curve:?}"
        );
        assert_eq!(events, before);
    }
}

#[test]
fn a_cut_on_either_side_of_a_touchdown_still_preserves_the_bounce() {
    let original = vec![event(0, 11, -3.0, -20.0, EasingCurve::BounceIn)];
    for numerator in [699_999, 700_001] {
        let mut events = original.clone();
        split(&mut events, beat(9)).expect("first split");
        let cut = Rational::new(numerator, 100_000).expect("cut next to touchdown");
        split(&mut events, cut).expect("distinct endpoints");
        assert_eq!(events.len(), 3);
        for (actual, expected) in samples(&events).iter().zip(samples(&original)) {
            assert!(
                (actual - expected).abs() < 1e-6,
                "at cut {cut}: {actual} versus {expected}"
            );
        }
    }
}

#[test]
fn an_expression_cannot_be_split() {
    let mut events = vec![event(0, 4, 0.0, 1.0, EasingCurve::Linear)];
    events[0].easing.expression = Some(urg_urc::expression::Expression::parse("p * p"));
    assert!(matches!(
        split(&mut events, beat(2)),
        Err(KeyframeError::Expression { .. })
    ));
}

#[test]
fn set_changes_both_sides_of_a_keyframe() {
    let mut events = vec![
        event(0, 2, 0.0, 10.0, EasingCurve::Linear),
        event(2, 4, 10.0, 0.0, EasingCurve::Linear),
    ];
    set(&mut events, beat(2), 50.0).expect("a keyframe");
    assert_eq!(
        (&events[0].to, &events[1].from),
        (&EventValue::Number(50.0), &EventValue::Number(50.0))
    );
    assert_eq!(set(&mut events, beat(3), 1.0), Err(KeyframeError::NoKeyframe(beat(3))));
}

#[test]
fn moving_a_keyframe_stays_between_its_neighbours() {
    let mut events = vec![
        event(0, 2, 0.0, 10.0, EasingCurve::Linear),
        event(2, 4, 10.0, 0.0, EasingCurve::Linear),
    ];
    move_to(&mut events, beat(2), beat(3)).expect("it moves");
    assert_eq!((events[0].end, events[1].start), (beat(3), beat(3)));
    assert_eq!(
        move_to(&mut events, beat(3), beat(5)),
        Err(KeyframeError::PastNeighbour(beat(5)))
    );
    // A jump moves whole.
    let mut jump = vec![event(1, 1, 5.0, 5.0, EasingCurve::Linear)];
    move_to(&mut jump, beat(1), beat(7)).expect("it moves");
    assert_eq!((jump[0].start, jump[0].end), (beat(7), beat(7)));
}

#[test]
fn removing_a_keyframe_joins_its_events_or_trims_an_end() {
    let mut events = vec![
        event(0, 2, 0.0, 10.0, EasingCurve::QuadIn),
        event(2, 4, 10.0, 0.0, EasingCurve::Linear),
    ];
    remove(&mut events, beat(2)).expect("a keyframe");
    assert_eq!(events.len(), 1);
    assert_eq!(
        (events[0].start, events[0].end, &events[0].to),
        (beat(0), beat(4), &EventValue::Number(0.0))
    );
    assert_eq!(events[0].easing.curve, EasingCurve::Linear);
    remove(&mut events, beat(4)).expect("the end");
    assert!(events.is_empty());
    let mut jump = vec![
        event(1, 1, 5.0, 5.0, EasingCurve::Linear),
        event(1, 3, 5.0, 6.0, EasingCurve::Linear),
    ];
    remove(&mut jump, beat(1)).expect("a keyframe");
    assert!(jump.is_empty(), "the jump and the event it starts both go");
    assert_eq!(
        remove(&mut Vec::new(), beat(1)),
        Err(KeyframeError::NoKeyframe(beat(1)))
    );
}

#[test]
fn inserting_on_an_empty_animation_holds_the_value() {
    let mut events = Vec::new();
    insert(&mut events, beat(2), 7.0).expect("inserts");
    assert_eq!(Track::new(&events).value(beat(0), false), Some(7.0));
    insert(&mut events, beat(6), 9.0).expect("inserts");
    assert_eq!(Track::new(&events).value(beat(4), false), Some(8.0));
}

#[test]
fn easing_a_keyframe_keeps_the_values_at_both_ends() {
    let mut events = vec![
        event(0, 4, 0.0, 100.0, EasingCurve::Linear),
        event(4, 8, 100.0, 0.0, EasingCurve::Linear),
    ];
    let sine = Easing {
        curve: EasingCurve::SineOut,
        range: None,
        bezier: None,
        expression: None,
    };
    ease(&mut events, beat(4), &sine).expect("an event starts at beat 4");
    assert_eq!(events[0].easing.curve, EasingCurve::Linear);
    assert_eq!(events[1].easing, sine);
    let track = Track::new(&events);
    for (at, value) in [(4, 100.0), (8, 0.0)] {
        let found = track.value(beat(at), false).expect("a value");
        assert!((found - value).abs() < 1e-9, "beat {at}: {found}");
    }
    let middle = track.value(beat(6), false).expect("a value");
    assert!(
        (middle - (100.0 - 100.0 * (std::f64::consts::FRAC_PI_4).sin())).abs() < 1e-9,
        "{middle}"
    );
}

#[test]
fn the_last_keyframe_has_no_easing_to_change() {
    let mut events = vec![event(0, 4, 0.0, 100.0, EasingCurve::Linear)];
    assert_eq!(
        ease(&mut events, beat(4), &Easing::LINEAR),
        Err(KeyframeError::NothingStarts(beat(4)))
    );
    assert_eq!(
        ease(&mut events, beat(2), &Easing::LINEAR),
        Err(KeyframeError::NothingStarts(beat(2)))
    );
}

#[test]
fn an_ease_action_reads_the_easing_as_the_chart_writes_it() {
    let action: Action =
        serde_json::from_str(r#"{"action": "ease", "beat": "3/2", "easing": {"curve": "quad_in"}}"#).expect("JSON");
    assert_eq!(
        action,
        Action::Ease {
            beat: Rational::new(3, 2).expect("a beat"),
            easing: Easing {
                curve: EasingCurve::QuadIn,
                range: None,
                bezier: None,
                expression: None,
            },
        }
    );
}

#[test]
fn scale_and_incline_are_edited_without_layers() {
    let mut line: urg_urc::line::JudgeLine = serde_json::from_value(serde_json::json!({ "id": 3 })).expect("a line");
    line.extended.scale_x = vec![event(0, 4, 1.0, 2.0, EasingCurve::Linear)];
    let mut chart = urg_urc::document::Chart::new("master", beat(120));
    chart.lines = Some(urg_urc::line::LinePlayfield {
        lines: vec![line],
        ..Default::default()
    });
    let track = TrackRef {
        line: urg_urc::id::ObjectId(3),
        layer: 0,
        judge: false,
        property: Property::ScaleX,
    };
    let edited = edit_line(&chart, track, Action::Split { beat: beat(2) }).expect("the split");
    assert_eq!(keyframes(&edited.extended.scale_x), [beat(0), beat(2), beat(4)]);
    let tilted = TrackRef {
        property: Property::Incline,
        ..track
    };
    let edited = edit_line(
        &chart,
        tilted,
        Action::Insert {
            beat: beat(1),
            value: EventValue::Number(30.0),
        },
    )
    .expect("the insert");
    assert_eq!(Track::new(&edited.extended.incline).value(beat(1), false), Some(30.0));
    for wrong in [TrackRef { layer: 1, ..track }, TrackRef { judge: true, ..track }] {
        assert_eq!(
            edit_line(&chart, wrong, Action::Split { beat: beat(2) }),
            Err(KeyframeError::NotLayered(Property::ScaleX))
        );
        assert_eq!(
            super::track_events(&chart, wrong),
            Err(KeyframeError::NotLayered(Property::ScaleX))
        );
    }
    assert!(Property::ScaleY.is_extended() && !Property::Speed.is_extended());
    assert_eq!(
        KeyframeError::NotLayered(Property::ScaleY).to_string(),
        "the scale_y animation has no layers: name layer 0 of the drawn layers"
    );
}

fn valued(start: i32, end: i32, from: EventValue, to: EventValue, curve: EasingCurve) -> Event {
    Event {
        from,
        to,
        ..event(start, end, 0.0, 0.0, curve)
    }
}

#[test]
fn color_events_split_where_their_color_is() {
    let black_to_white = |curve| {
        vec![valued(
            0,
            4,
            EventValue::Color([0, 0, 0]),
            EventValue::Color([255, 100, 10]),
            curve,
        )]
    };
    let mut events = black_to_white(EasingCurve::Linear);
    let middle = super::split_value(&mut events, beat(1)).expect("the event splits");
    assert_eq!(middle, EventValue::Color([64, 25, 3]));
    assert_eq!((&events[0].to, &events[1].from), (&middle, &middle));
    // An eased curve keeps its shape through the easing ranges, off by at most the rounding.
    let mut eased = black_to_white(EasingCurve::QuadIn);
    let before: Vec<_> = (0..=32)
        .map(|eighth| ColorTrack::new(&eased).value(Rational::new(eighth, 8).expect("a beat")))
        .collect();
    super::split_value(&mut eased, beat(3)).expect("the event splits");
    for (eighth, before) in (0..=32).zip(before) {
        let after = ColorTrack::new(&eased).value(Rational::new(eighth, 8).expect("a beat"));
        for (a, b) in before.expect("a color").into_iter().zip(after.expect("a color")) {
            assert!((a - b).abs() <= 0.5 + 1e-9, "{a} and {b} at {eighth}/8");
        }
    }
    // Numbers only.
    assert!(matches!(
        split(&mut eased, beat(2)),
        Err(KeyframeError::NotNumber { .. })
    ));
    assert_eq!(super::value_at(&events, beat(1)), Some(EventValue::Color([64, 25, 3])));
}

#[test]
fn text_events_split_only_where_the_text_holds() {
    let text = |from: &str, to: &str| {
        vec![valued(
            0,
            4,
            EventValue::Text(from.to_owned()),
            EventValue::Text(to.to_owned()),
            EasingCurve::Linear,
        )]
    };
    let mut holds = text("left", "right");
    assert_eq!(
        super::split_value(&mut holds, beat(2)),
        Ok(EventValue::Text("left".to_owned()))
    );
    assert_eq!(holds.len(), 2);
    // A text that stays the same holds too, even an empty one or one that counts.
    for same in ["Hello", "", "%P%5"] {
        let mut events = text(same, same);
        assert_eq!(
            super::split_value(&mut events, beat(2)),
            Ok(EventValue::Text(same.to_owned()))
        );
        assert_eq!(events.len(), 2);
    }
    for changing in [text("", "Hello"), text("Hello", "Hello world"), text("%P%1", "%P%9")] {
        let mut events = changing.clone();
        assert!(matches!(
            super::split_value(&mut events, beat(2)),
            Err(KeyframeError::TextChanges { .. })
        ));
        assert_eq!(events, changing);
    }
    // At its ends and in the gaps any text event takes a keyframe.
    let mut typed = text("", "Hello");
    super::insert_value(&mut typed, beat(6), EventValue::Text("Bye".to_owned())).expect("a keyframe after");
    assert_eq!(
        super::value_at(&typed, beat(6)),
        Some(EventValue::Text("Bye".to_owned()))
    );
    assert_eq!(
        super::set_value(&mut typed, beat(4), EventValue::Number(1.0)),
        Err(KeyframeError::WrongKind { expected: "text" })
    );
}

#[test]
fn color_and_text_tracks_take_only_their_kind_of_value() {
    let line: urg_urc::line::JudgeLine = serde_json::from_value(serde_json::json!({ "id": 3 })).expect("a line");
    let mut chart = urg_urc::document::Chart::new("master", beat(120));
    chart.lines = Some(urg_urc::line::LinePlayfield {
        lines: vec![line],
        ..Default::default()
    });
    let track = TrackRef {
        line: urg_urc::id::ObjectId(3),
        layer: 0,
        judge: false,
        property: Property::Color,
    };
    let action: Action =
        serde_json::from_str(r#"{"action": "insert", "beat": "1", "value": [255, 0, 0]}"#).expect("a color insert");
    let edited = edit_line(&chart, track, action).expect("the insert");
    assert_eq!(edited.extended.color.len(), 1);
    let text = TrackRef {
        property: Property::Text,
        ..track
    };
    let action: Action =
        serde_json::from_str(r#"{"action": "insert", "beat": "1", "value": "Go"}"#).expect("a text insert");
    assert_eq!(
        edit_line(&chart, text, action).expect("the insert").extended.text.len(),
        1
    );
    assert_eq!(
        edit_line(
            &chart,
            text,
            Action::Insert {
                beat: beat(1),
                value: EventValue::Color([1, 2, 3]),
            },
        ),
        Err(KeyframeError::WrongKind { expected: "text" })
    );
    assert_eq!(
        edit_line(
            &chart,
            TrackRef {
                property: Property::ScaleX,
                ..track
            },
            Action::Insert {
                beat: beat(1),
                value: EventValue::Text("x".to_owned()),
            },
        ),
        Err(KeyframeError::WrongKind { expected: "numbers" })
    );
    assert!(Property::Color.is_extended() && Property::Text.is_extended());
    assert_eq!((Property::Color.name(), Property::Text.kind()), ("color", "text"));
}

#[test]
fn every_property_lives_in_one_place_and_reads_back_by_name() {
    let all = [
        Property::MoveX,
        Property::MoveY,
        Property::Rotate,
        Property::Alpha,
        Property::Speed,
        Property::ScaleX,
        Property::ScaleY,
        Property::Incline,
        Property::Color,
        Property::Text,
    ];
    let layer = urg_urc::line::EventLayer::default();
    let extended = urg_urc::line::ExtendedEvents::default();
    for property in all {
        assert_ne!(
            property.of(&layer).is_some(),
            property.of_extended(&extended).is_some(),
            "{property:?}"
        );
        assert_eq!(property.is_extended(), property.of_extended(&extended).is_some());
        let named: Property = serde_json::from_value(serde_json::json!(property.name())).unwrap();
        assert_eq!(named, property);
        let colored = matches!(property, Property::Color | Property::Text);
        assert_eq!(property.kind() == "numbers", !colored, "{property:?}");
    }
    assert_eq!(all.iter().filter(|property| property.is_extended()).count(), 5);
}

#[test]
fn layered_tracks_move_keyframes_and_name_a_missing_judge_layer() {
    let mut line: urg_urc::line::JudgeLine = serde_json::from_value(serde_json::json!({ "id": 3 })).expect("a line");
    line.layers = vec![urg_urc::line::EventLayer {
        move_x: vec![
            event(0, 2, 0.0, 1.0, EasingCurve::Linear),
            event(2, 4, 1.0, 0.0, EasingCurve::Linear),
        ],
        ..Default::default()
    }];
    line.extended.scale_y = vec![event(0, 4, 1.0, 2.0, EasingCurve::Linear)];
    let mut chart = urg_urc::document::Chart::new("master", beat(120));
    chart.lines = Some(urg_urc::line::LinePlayfield {
        lines: vec![line],
        ..Default::default()
    });
    let track = TrackRef {
        line: urg_urc::id::ObjectId(3),
        layer: 0,
        judge: false,
        property: Property::MoveX,
    };
    let moved = edit_line(
        &chart,
        track,
        Action::Move {
            beat: beat(2),
            to: beat(3),
        },
    )
    .expect("the move");
    assert_eq!(keyframes(&moved.layers[0].move_x), [beat(0), beat(3), beat(4)]);
    let scaled = TrackRef {
        property: Property::ScaleY,
        ..track
    };
    let removed = edit_line(&chart, scaled, Action::Remove { beat: beat(4) }).expect("the removal");
    assert!(removed.extended.scale_y.is_empty());

    // The line has no judge layers, so both editing and reading one say which layer is missing.
    let judged = TrackRef { judge: true, ..track };
    let missing = KeyframeError::LayerNotFound {
        kind: "judge",
        index: 0,
    };
    assert_eq!(
        edit_line(&chart, judged, Action::Remove { beat: beat(2) }),
        Err(missing.clone())
    );
    assert_eq!(super::track_events(&chart, judged), Err(missing));
    let unknown = TrackRef {
        line: urg_urc::id::ObjectId(9),
        ..track
    };
    assert_eq!(
        super::track_events(&chart, unknown),
        Err(KeyframeError::LineNotFound(9))
    );
}

#[test]
fn a_keyframe_must_be_there_to_move_and_a_mixed_event_cannot_be_split() {
    let mut events = vec![event(0, 2, 0.0, 1.0, EasingCurve::Linear)];
    assert_eq!(
        move_to(&mut events, beat(1), beat(2)),
        Err(KeyframeError::NoKeyframe(beat(1)))
    );
    // An event that goes from a number to a color has no value to cut at.
    let mut mixed = vec![valued(
        0,
        2,
        EventValue::Number(0.0),
        EventValue::Color([255, 255, 255]),
        EasingCurve::Linear,
    )];
    assert_eq!(
        super::split_value(&mut mixed, beat(1)),
        Err(KeyframeError::WrongKind { expected: "numbers" })
    );
    // A zero-length event is the only thing at its beat, so removing that keyframe leaves nothing.
    let mut point = vec![event(1, 1, 5.0, 5.0, EasingCurve::Linear)];
    remove(&mut point, beat(1)).expect("the removal");
    assert!(point.is_empty());
}
