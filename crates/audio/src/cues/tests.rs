use super::*;

fn beats(plays: &[Play]) -> Vec<f64> {
    plays.iter().map(|play| play.beat).collect()
}

#[test]
fn beat_cues_follow_the_grid_and_stop_at_their_end() {
    let cue = Cue::new(
        "tick",
        Trigger::Beats {
            every: 0.5,
            from: 1.0,
            to: Some(3.0),
        },
    );
    let plays = schedule(&[cue], &[], 0.0, 10.0).unwrap();
    assert_eq!(beats(&plays), [1.0, 1.5, 2.0, 2.5, 3.0]);
}

#[test]
fn stretches_that_meet_list_each_sound_once() {
    let cue = Cue::new(
        "tick",
        Trigger::Beats {
            every: 1.0,
            from: 0.0,
            to: None,
        },
    );
    let whole = schedule(std::slice::from_ref(&cue), &[], 0.0, 8.0).unwrap();
    let mut pieces = Vec::new();
    for (from, to) in [(0.0, 2.5), (2.5, 3.0), (3.0, 8.0)] {
        pieces.extend(schedule(std::slice::from_ref(&cue), &[], from, to).unwrap());
    }
    assert_eq!(whole, pieces);
    assert_eq!(whole.len(), 8);
}

#[test]
fn offsets_move_the_sound_and_decide_where_it_counts() {
    let riser = Cue {
        offset: -2.0,
        ..Cue::new("riser", Trigger::At { beats: vec![8.0, 1.0] })
    };
    let plays = schedule(std::slice::from_ref(&riser), &[], 0.0, 7.0).unwrap();
    // Beat 1's riser would start before the stretch; beat 8's starts at beat 6.
    assert_eq!(beats(&plays), [6.0]);
    let early = Cue {
        offset: -0.25,
        ..Cue::new(
            "pickup",
            Trigger::Beats {
                every: 1.0,
                from: 0.0,
                to: None,
            },
        )
    };
    assert_eq!(beats(&schedule(&[early], &[], 0.0, 2.0).unwrap()), [0.75, 1.75]);
}

#[test]
fn tags_match_whole_words() {
    let moments = [
        Moment::new(1.0, "note.tap"),
        Moment::new(2.0, "note.tapping"),
        Moment::new(3.0, "note.hold.end"),
        Moment::new(4.0, "event.move_x"),
        Moment::new(f64::NAN, "note.tap"),
    ];
    let cue = |tags: &[&str]| {
        Cue::new(
            "clap",
            Trigger::Tags {
                tags: tags.iter().map(|tag| (*tag).to_owned()).collect(),
            },
        )
    };
    let at = |tags: &[&str]| beats(&schedule(&[cue(tags)], &moments, 0.0, 10.0).unwrap());
    assert_eq!(at(&["note.tap"]), [1.0]);
    assert_eq!(at(&["note"]), [1.0, 2.0, 3.0]);
    assert_eq!(at(&["note.hold", "event"]), [3.0, 4.0]);
    assert!(at(&[""]).is_empty());
    assert!(at(&[]).is_empty());
}

#[test]
fn sounds_come_in_order_with_ties_by_cue() {
    let a = Cue {
        db: -6.0,
        pan: 0.5,
        ..Cue::new("a", Trigger::At { beats: vec![2.0, 1.0] })
    };
    let b = Cue::new("b", Trigger::At { beats: vec![1.0] });
    let plays = schedule(&[a, b], &[], 0.0, 4.0).unwrap();
    let order: Vec<(f64, &str)> = plays.iter().map(|play| (play.beat, play.sound.as_str())).collect();
    assert_eq!(order, [(1.0, "a"), (1.0, "b"), (2.0, "a")]);
    assert_eq!((plays[0].db, plays[0].pan, plays[1].cue), (-6.0, 0.5, 1));
}

#[test]
fn settings_out_of_range_are_refused() {
    let every = |every: f64| {
        Cue::new(
            "x",
            Trigger::Beats {
                every,
                from: 0.0,
                to: None,
            },
        )
    };
    for (cue, field) in [
        (every(0.01), "every"),
        (every(f64::NAN), "every"),
        (every(f64::INFINITY), "every"),
        (
            Cue::new(
                "x",
                Trigger::Beats {
                    every: 1.0,
                    from: 4.0,
                    to: Some(2.0),
                },
            ),
            "to",
        ),
        (
            Cue::new(
                "x",
                Trigger::At {
                    beats: vec![f64::INFINITY],
                },
            ),
            "beats",
        ),
        (Cue { db: 13.0, ..every(1.0) }, "volume"),
        (
            Cue {
                pan: -1.5,
                ..every(1.0)
            },
            "pan",
        ),
        (
            Cue {
                offset: f64::NAN,
                ..every(1.0)
            },
            "offset",
        ),
    ] {
        assert_eq!(cue.check(), Err(Invalid { field }), "{field}");
    }
    let error = schedule(&[every(1.0), every(0.0)], &[], 0.0, 1.0).unwrap_err();
    assert_eq!(error.to_string(), "cue 1: the cue every is out of range");
}

#[test]
fn huge_stretches_are_refused_and_far_ones_end() {
    let tick = Cue::new(
        "tick",
        Trigger::Beats {
            every: MIN_EVERY,
            from: 0.0,
            to: None,
        },
    );
    assert_eq!(
        schedule(std::slice::from_ref(&tick), &[], 0.0, 1.0e9),
        Err(ScheduleError::TooMany)
    );
    // So far out that neighbouring steps round to the same beat, the schedule still ends.
    let far = schedule(std::slice::from_ref(&tick), &[], 1.0e17, 1.0e17 + 64.0).unwrap();
    assert!(far.len() <= 1024);
    assert!(schedule(&[tick], &[], 2.0, 1.0).unwrap().is_empty());
}

#[test]
fn cues_read_and_write_as_tagged_json() {
    let cue: Cue =
        serde_json::from_str(r#"{"sound": "bell", "trigger": {"kind": "beats", "every": 4, "from": 0}}"#).unwrap();
    assert_eq!(
        cue.trigger,
        Trigger::Beats {
            every: 4.0,
            from: 0.0,
            to: None
        }
    );
    let json = serde_json::to_string(&cue).unwrap();
    assert_eq!(
        json,
        r#"{"sound":"bell","trigger":{"kind":"beats","every":4.0,"from":0.0}}"#
    );
}

#[test]
fn a_cue_that_ends_early_fits_in_a_long_stretch() {
    let cue = Cue::new(
        "tick",
        Trigger::Beats {
            every: MIN_EVERY,
            from: 0.0,
            to: Some(10.0),
        },
    );
    let plays = schedule(&[cue], &[], 0.0, 1.0e6).unwrap();
    assert_eq!(plays.len(), 161);
    assert_eq!(plays.last().map(|play| play.beat), Some(10.0));
}
