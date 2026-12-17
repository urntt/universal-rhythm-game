use super::*;

const TAP: Note = Note { time: 5.0, end: None };
const HOLD: Note = Note {
    time: 10.0,
    end: Some(12.0),
};

fn hit(at: f64, released: Option<f64>) -> Outcome {
    Outcome::Hit { at, released }
}

#[test]
fn key_sounds_follow_the_hit_and_stay_silent_on_a_miss() {
    let rule = Rule::default();
    let play = plan(&rule, TAP, hit(4.97, None)).unwrap();
    assert_eq!(
        play,
        Play {
            start: 4.97,
            stop: None,
            fade_out: DEFAULT_FADE_OUT
        }
    );
    assert_eq!(plan(&rule, TAP, Outcome::Miss), None);
    // Whole sounds ignore the release.
    assert_eq!(plan(&rule, HOLD, hit(10.0, Some(10.5))).unwrap().stop, None);
}

#[test]
fn chart_trigger_keeps_the_music_in_time() {
    let rule = Rule {
        trigger: Trigger::Chart,
        ..Rule::default()
    };
    assert_eq!(plan(&rule, TAP, hit(5.08, None)).unwrap().start, 5.0);
    assert_eq!(plan(&rule, TAP, Outcome::Miss), None);
    let played = Rule {
        on_miss: OnMiss::Play,
        ..rule
    };
    assert_eq!(plan(&played, TAP, Outcome::Miss).unwrap().start, 5.0);
}

#[test]
fn held_sounds_stop_on_release_or_at_the_end() {
    let rule = Rule {
        length: Length::Held,
        fade_out: 0.1,
        ..Rule::default()
    };
    assert_eq!(plan(&rule, HOLD, hit(10.01, Some(11.0))).unwrap().stop, Some(11.0));
    assert_eq!(plan(&rule, HOLD, hit(10.01, None)).unwrap().stop, Some(12.0));
    assert_eq!(plan(&rule, HOLD, hit(10.01, Some(13.0))).unwrap().stop, Some(12.0));
    assert_eq!(plan(&rule, HOLD, hit(10.01, Some(11.0))).unwrap().fade_out, 0.1);
    // Taps have no length to hold.
    assert_eq!(plan(&rule, TAP, hit(5.0, Some(5.1))).unwrap().stop, None);
    // A missed hold played anyway lasts as long as the hold.
    let played = Rule {
        on_miss: OnMiss::Play,
        ..rule
    };
    assert_eq!(plan(&played, HOLD, Outcome::Miss).unwrap().stop, Some(12.0));
    // Letting go before a chart-timed sound starts plays nothing.
    let chart = Rule {
        trigger: Trigger::Chart,
        ..rule
    };
    assert_eq!(plan(&chart, HOLD, hit(9.95, Some(9.99))), None);
}

#[test]
fn the_assist_sound_marks_chart_time() {
    assert_eq!(plan(&Rule::ASSIST, TAP, hit(5.1, None)).unwrap().start, 5.0);
    assert_eq!(plan(&Rule::ASSIST, HOLD, Outcome::Miss).unwrap().stop, None);
}

#[test]
fn broken_times_play_nothing() {
    let rule = Rule::default();
    assert_eq!(
        plan(
            &rule,
            Note {
                time: f64::NAN,
                end: None
            },
            hit(1.0, None)
        ),
        None
    );
    assert_eq!(plan(&rule, HOLD, hit(f64::INFINITY, None)), None);
    assert_eq!(plan(&rule, HOLD, hit(10.0, Some(f64::NAN))), None);
    assert_eq!(
        plan(
            &rule,
            Note {
                time: 1.0,
                end: Some(f64::NAN)
            },
            hit(1.0, None)
        ),
        None
    );
    let loud = Rule { fade_out: 9.0, ..rule };
    assert!(!loud.is_valid());
    assert_eq!(plan(&loud, TAP, hit(5.0, None)).unwrap().fade_out, MAX_FADE_OUT);
    assert!(rule.is_valid() && Rule::ASSIST.is_valid());
}

#[test]
fn modulation_moves_evenly_along_the_slide() {
    let pitch = Modulation {
        target: Target::Pitch,
        from: -2.0,
        to: 2.0,
    };
    assert!(pitch.is_valid());
    assert_eq!(pitch.at(0.0), -2.0);
    assert_eq!(pitch.at(0.25), -1.0);
    assert_eq!(pitch.at(1.0), 2.0);
    assert_eq!(pitch.at(-1.0), -2.0);
    assert_eq!(pitch.at(3.0), 2.0);
    assert_eq!(pitch.at(f64::NAN), -2.0);
    let wild = Modulation {
        target: Target::Volume,
        from: 0.0,
        to: 2.0,
    };
    assert!(!wild.is_valid());
    assert_eq!(wild.at(1.0), 1.0);
    assert_eq!(Target::Pan.range(), (-1.0, 1.0));
}

#[test]
fn rules_and_outcomes_round_trip_through_json() {
    let rule: Rule = serde_json::from_str(r#"{"length": "held"}"#).unwrap();
    assert_eq!(rule.trigger, Trigger::Input);
    assert_eq!(rule.fade_out, DEFAULT_FADE_OUT);
    let json = serde_json::to_value(Rule::ASSIST).unwrap();
    assert_eq!(json["trigger"], "chart");
    assert_eq!(json["on_miss"], "play");
    let outcome: Outcome = serde_json::from_str(r#"{"kind": "hit", "at": 1.5}"#).unwrap();
    assert_eq!(outcome, hit(1.5, None));
    assert_eq!(
        serde_json::to_value(Outcome::Miss).unwrap(),
        serde_json::json!({"kind": "miss"})
    );
}
