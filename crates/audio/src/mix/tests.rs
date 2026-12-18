use super::*;

const CENTRE: f64 = std::f64::consts::FRAC_1_SQRT_2;

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-9
}

fn one_track(clip: Clip) -> Mix {
    let mut track = Track::new("a");
    track.clips.push(clip);
    Mix {
        tracks: vec![track],
        ..Mix::default()
    }
}

#[test]
fn clip_sounds_from_its_start_up_to_its_end() {
    let mix = one_track(Clip {
        at: 1.0,
        length: 2.0,
        offset: 0.5,
        ..Clip::new("a.ogg")
    });
    assert!(mix.voices(0.999).is_empty());
    let voices = mix.voices(1.0);
    assert_eq!(voices.len(), 1);
    assert_eq!((voices[0].source, voices[0].source_time), ("a.ogg", 0.5));
    assert!(close(voices[0].left, CENTRE) && close(voices[0].right, CENTRE));
    assert!(close(mix.voices(2.5)[0].source_time, 2.0));
    assert!(mix.voices(3.0).is_empty());
    assert_eq!(mix.end(), 3.0);
    assert_eq!(Mix::default().end(), 0.0);
}

#[test]
fn looped_clip_repeats_its_part_of_the_source() {
    let mix = one_track(Clip {
        length: 10.0,
        offset: 1.0,
        looped: Some(2.0),
        ..Clip::new("a.ogg")
    });
    assert!(close(mix.voices(0.5)[0].source_time, 1.5));
    assert!(close(mix.voices(4.5)[0].source_time, 1.5));
    assert!(close(mix.voices(5.0)[0].source_time, 2.0));
    // A loop too short to play is ignored rather than read endlessly, and reported.
    let tiny = one_track(Clip {
        length: 10.0,
        looped: Some(0.0),
        ..Clip::new("a.ogg")
    });
    assert!(close(tiny.voices(4.5)[0].source_time, 4.5));
    assert_eq!(tiny.check(), vec![Problem::Loop { track: 0, clip: 0 }]);
}

#[test]
fn fades_and_curve_shape_the_volume() {
    let mix = one_track(Clip {
        length: 4.0,
        fade_in: 1.0,
        fade_out: 2.0,
        ..Clip::new("a.ogg")
    });
    assert!(mix.voices(0.0).is_empty(), "silent at the very start of a fade-in");
    assert!(close(mix.voices(0.25)[0].left, 0.25 * CENTRE));
    assert!(close(mix.voices(1.5)[0].left, CENTRE));
    assert!(close(mix.voices(3.0)[0].left, 0.5 * CENTRE));

    let curve = vec![Point { at: 1.0, db: 0.0 }, Point { at: 3.0, db: -20.0 }];
    let mix = one_track(Clip {
        length: 4.0,
        curve,
        ..Clip::new("a.ogg")
    });
    assert!(close(mix.voices(0.5)[0].left, CENTRE));
    assert!(close(mix.voices(2.0)[0].left, amplitude(-10.0) * CENTRE));
    assert!(close(mix.voices(3.5)[0].left, 0.1 * CENTRE));
}

#[test]
fn volumes_add_up_and_pans_add_and_clamp() {
    let mut track = Track {
        db: -6.0,
        pan: 0.75,
        group: Some("band".into()),
        ..Track::new("guitar")
    };
    track.clips.push(Clip {
        length: 1.0,
        db: -4.0,
        pan: 0.5,
        ..Clip::new("g.ogg")
    });
    let mix = Mix {
        tracks: vec![track],
        groups: vec![Group {
            name: "band".into(),
            db: -3.0,
            ..Group::default()
        }],
        db: -7.0,
    };
    let voice = &mix.voices(0.5)[0];
    assert!(close(voice.right, amplitude(-20.0)), "fully right at -20 dB");
    assert!(close(voice.left, 0.0));
    assert_eq!(pan_law(-1.0), (1.0, 0.0));
    assert_eq!(pan_law(f64::NAN), pan_law(0.0));
    assert_eq!(pan_law(f64::INFINITY), pan_law(1.0));
    assert_eq!(amplitude(SILENT_DB), 0.0);
    assert_eq!(amplitude(f64::NAN), 0.0);
    assert!(close(amplitude(-20.0), 0.1));
}

#[test]
fn mute_wins_over_solo_and_solo_silences_the_rest() {
    let clip = || Clip {
        length: 1.0,
        ..Clip::new("x.ogg")
    };
    let track = |name: &str, group: Option<&str>| {
        let mut track = Track {
            group: group.map(Into::into),
            ..Track::new(name)
        };
        track.clips.push(clip());
        track
    };
    let mut mix = Mix {
        tracks: vec![
            track("kick", Some("drums")),
            track("snare", Some("drums")),
            track("vocals", None),
        ],
        groups: vec![Group {
            name: "drums".into(),
            ..Group::default()
        }],
        db: 0.0,
    };
    let heard = |mix: &Mix| mix.voices(0.5).iter().map(|voice| voice.track).collect::<Vec<_>>();
    assert_eq!(heard(&mix), vec![0, 1, 2]);

    mix.groups[0].solo = true;
    assert_eq!(heard(&mix), vec![0, 1]);
    mix.tracks[2].solo = true;
    assert_eq!(heard(&mix), vec![0, 1, 2]);
    mix.tracks[1].muted = true;
    assert_eq!(heard(&mix), vec![0, 2]);
    mix.groups[0].muted = true;
    assert_eq!(heard(&mix), vec![2]);
    assert!(!mix.is_audible(9));

    mix.tracks[2].db = SILENT_DB;
    assert!(heard(&mix).is_empty(), "a track at the quietest volume is skipped");
}

#[test]
fn check_lists_numbers_ranges_and_arrangement_problems() {
    let mut track = Track {
        pan: 2.0,
        group: Some("missing".into()),
        ..Track::new("a")
    };
    track.clips.push(Clip {
        at: 0.0,
        length: 2.0,
        fade_in: 1.5,
        fade_out: 1.0,
        ..Clip::new("a.ogg")
    });
    track.clips.push(Clip {
        at: 1.0,
        length: -1.0,
        offset: f64::NAN,
        ..Clip::new("b.ogg")
    });
    track.clips.push(Clip {
        at: 5.0,
        db: 20.0,
        curve: vec![Point { at: 1.0, db: 0.0 }, Point { at: 0.5, db: -100.0 }],
        ..Clip::new("c.ogg")
    });
    let mix = Mix {
        tracks: vec![track],
        groups: vec![
            Group {
                name: "g".into(),
                ..Group::default()
            },
            Group {
                name: "g".into(),
                ..Group::default()
            },
        ],
        db: 0.0,
    };
    let problems = mix.check();
    assert_eq!(
        problems,
        vec![
            Problem::Range {
                place: "track 0".into(),
                field: "pan"
            },
            Problem::UnknownGroup {
                track: 0,
                group: "missing".into()
            },
            Problem::Fades { track: 0, clip: 0 },
            Problem::Number {
                track: 0,
                clip: 1,
                field: "offset",
                negative: false
            },
            Problem::Number {
                track: 0,
                clip: 1,
                field: "length",
                negative: true
            },
            Problem::Range {
                place: "track 0, clip 2".into(),
                field: "db"
            },
            Problem::Range {
                place: "track 0, clip 2".into(),
                field: "curve"
            },
            Problem::Curve { track: 0, clip: 2 },
            Problem::Overlap {
                track: 0,
                first: 0,
                second: 1
            },
            Problem::DuplicateGroup("g".into()),
        ]
    );
    assert_eq!(problems[4].to_string(), "track 0, clip 1: length must be zero or more");
    assert_eq!(problems[8].to_string(), "track 0: clips 0 and 1 overlap");
    assert_eq!(
        mix.voices(0.5).len(),
        1,
        "a track in a missing group plays as if in no group"
    );
}

#[test]
fn mix_round_trips_through_json_with_defaults() {
    let mix: Mix = serde_json::from_str(r#"{"tracks": [{"name": "a", "clips": [{"source": "a.ogg", "length": 2}]}]}"#)
        .expect("a short mix reads");
    assert_eq!(
        mix.tracks[0].clips[0],
        Clip {
            length: 2.0,
            ..Clip::new("a.ogg")
        }
    );
    let text = serde_json::to_string(&mix).expect("the mix writes");
    assert_eq!(serde_json::from_str::<Mix>(&text).expect("and reads back"), mix);
}

#[test]
fn check_lists_effects_out_of_range() {
    use crate::effects::{Effect, Invalid};
    let mut track = Track {
        effects: vec![Effect::Reverb {
            size: 2.0,
            damping: 0.5,
            mix: 0.5,
        }],
        ..Track::new("a")
    };
    track.clips.push(Clip {
        effects: vec![
            Effect::LowPass {
                cutoff: 800.0,
                resonance: 0.707,
            },
            Effect::Echo {
                delay: 0.2,
                feedback: 1.2,
                mix: 0.5,
            },
        ],
        ..Clip::new("a.ogg")
    });
    let mix = Mix {
        tracks: vec![track],
        ..Mix::default()
    };
    let problems = mix.check();
    assert_eq!(
        problems,
        vec![
            Problem::Effect {
                place: "track 0".into(),
                error: Invalid {
                    effect: "reverb",
                    field: "size"
                },
            },
            Problem::Effect {
                place: "track 0, clip 0".into(),
                error: Invalid {
                    effect: "echo",
                    field: "feedback"
                },
            },
        ]
    );
    assert_eq!(
        problems[1].to_string(),
        "track 0, clip 0: the echo feedback is out of range"
    );
    let json = serde_json::to_value(&mix).unwrap();
    assert_eq!(json["tracks"][0]["clips"][0]["effects"][0]["kind"], "low_pass");
    assert!(serde_json::to_value(Mix::default()).unwrap().get("effects").is_none());
}

proptest::proptest! {
    /// The equal-power law keeps the total power of a pan at that of one side fully panned, and moves sound from
    /// left to right as the pan goes up.
    #[test]
    fn panning_keeps_the_power_and_moves_the_sound(pan in -1.0f64..=1.0, more in 0.0f64..=1.0) {
        let (left, right) = pan_law(pan);
        proptest::prop_assert!((left * left + right * right - 1.0).abs() < 1e-12);
        proptest::prop_assert!(left >= -1e-12 && right >= -1e-12);
        let (further_left, further_right) = pan_law((pan + more).min(1.0));
        proptest::prop_assert!(further_left <= left + 1e-12 && further_right >= right - 1e-12);
    }
}
