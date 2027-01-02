use proptest::prelude::*;
use urg_urc::ChartFormat;

use super::*;

/// A ring chart from the notes of a Simai chart at 120 BPM in quarter notes, so that each comma is 0.5 s.
fn chart(notes: &str) -> Chart {
    urg_format_simai::Simai
        .import(format!("&first=0\n&inote_5=(120){{4}}{notes},E\n").as_bytes())
        .expect("the chart reads")
        .document
        .charts
        .remove(0)
}

#[test]
fn demo_settles_each_path_once_and_never_invents_a_hidden_head() {
    use crate::demo::{Demo, Target, Value};
    use urg_urc::PlayfieldKind;

    let chart = chart("1-5[4:1]*-3[4:2],2?-6[4:1],3b/4h[4:1],Ch[4:1]/B1");
    let demo = Demo::new(&chart, PlayfieldKind::Ring).unwrap();
    assert_eq!(demo.hits().len(), 8);
    assert_eq!(demo.at(-0.01).combo, 0);
    assert_eq!(demo.at(0.0).combo, 1);
    assert_eq!(demo.at(0.5).combo, 1);
    assert_eq!(demo.at(1.0).combo, 3);
    let chord = demo.settled(1.0, 1.5);
    assert_eq!(chord.len(), 4);
    assert!(chord.iter().any(|hit| matches!(
        hit.target,
        Target::Ring { part: Part::Path(1), .. } if hit.start == 0.5 && hit.at == 1.5
    )));
    assert!(demo.settled(1.5, 1.5).is_empty());
    assert!(demo.settled(1.5, 0.0).is_empty());
    assert_eq!(demo.at(2.0).score, Value::Achievement(101.0));
    assert_eq!(demo.at(0.0).last, demo.hits().first().copied());
    assert_eq!(Demo::new(&chart, PlayfieldKind::Lines), None);
}

#[test]
fn demo_chords_do_not_lose_parts_on_overlapping_keys() {
    use crate::demo::{Demo, Value};
    use urg_urc::PlayfieldKind;

    let chart = chart("1h[4:2]/1,1,1/1");
    let demo = Demo::new(&chart, PlayfieldKind::Ring).unwrap();
    let middle = demo.at(0.5);
    assert_eq!(middle.combo, 2);
    assert_eq!(demo.at(1.0).combo, 5);
    assert_eq!(demo.at(1.0).score, Value::Achievement(100.0));
    assert_eq!(demo.at(0.5), middle);
}

fn grades(judge: &KeyJudge) -> Vec<(u64, Part, Grade)> {
    judge
        .judgments()
        .iter()
        .map(|judgment| (judgment.id.0, judgment.part, judgment.grade))
        .collect()
}

#[test]
fn held_holds_are_listed_until_judged() {
    let mut judge = KeyJudge::new(&chart("1h[2:1],2"), 1.0, Schemes::AUTO).unwrap();
    assert_eq!(judge.holding().count(), 0);
    judge.press(1, 0.0).unwrap();
    judge.advance(0.2);
    let held: Vec<_> = judge.holding().collect();
    assert_eq!(held.len(), 1, "the Hold is held");
    judge.release(1, 1.0).unwrap();
    judge.advance(1.5);
    assert_eq!(judge.holding().count(), 0, "the Hold is judged once let go");
    assert!(judge.judgments().iter().any(|judgment| judgment.id == held[0]));
    let mut auto = KeyJudge::new(&chart("Ch[2:1]"), 1.0, Schemes::AUTO).unwrap();
    auto.advance(0.5);
    assert_eq!(
        auto.holding().count(),
        1,
        "a Touch Hold played for the player is held while it lasts"
    );
    auto.advance(1.5);
    assert_eq!(auto.holding().count(), 0);
}

#[test]
fn taps_take_the_earliest_note_of_their_key() {
    let mut judge = KeyJudge::new(&chart("1,1,2"), 1.0, Schemes::AUTO).unwrap();
    // Far from every note, a press hits nothing.
    judge.press(1, -1.0).unwrap();
    judge.release(1, -0.9).unwrap();
    judge.press(1, 0.01).unwrap();
    // A key that is already down does not press again.
    judge.press(1, 0.02).unwrap();
    judge.release(1, 0.03).unwrap();
    judge.release(1, 0.04).unwrap();
    judge.press(1, 0.54).unwrap();
    judge.release(1, 0.6).unwrap();
    assert!(!judge.is_down(1));
    judge.finish();
    assert_eq!(
        grades(&judge),
        [
            (1, Part::Note, Grade::CriticalPerfect),
            (2, Part::Note, Grade::Perfect3),
            (3, Part::Note, Grade::Miss),
        ]
    );
    let early = judge.judgments()[1];
    assert_eq!(early.timing, Some(Timing::Late));
    assert!((early.offset.unwrap() - 0.04).abs() < 1e-9);
    assert!((judge.judgments()[2].at - (1.0 + 9.0 * FRAME)).abs() < 1e-9);
}

#[test]
fn stricter_judges_lower_the_grades_they_do_not_keep() {
    let expected = [
        (Strictness::Normal, Grade::Perfect3, Grade::Great2),
        (Strictness::Maji, Grade::Great1, Grade::Good),
        (Strictness::Gachi, Grade::Good, Grade::Miss),
        (Strictness::Gori, Grade::Miss, Grade::Miss),
    ];
    for (strictness, late, great) in expected {
        let mut judge = KeyJudge::new(&chart("1,2,3"), 1.0, Schemes::AUTO)
            .unwrap()
            .with_strictness(strictness);
        judge.press(1, 0.01).unwrap();
        judge.press(2, 0.54).unwrap();
        judge.press(3, 1.0 + 4.5 * FRAME).unwrap();
        judge.finish();
        assert_eq!(
            grades(&judge),
            [
                (1, Part::Note, Grade::CriticalPerfect),
                (2, Part::Note, late),
                (3, Part::Note, great),
            ],
            "{strictness:?}"
        );
        // The offset and timing stay as the press gave them.
        assert_eq!(judge.judgments()[1].timing, Some(Timing::Late));
    }
}

#[test]
fn wider_windows_grade_offsets_as_if_they_were_smaller() {
    for (windows, close, late) in [(2.0, 0.02, 0.08), (0.5, 0.005, 0.02)] {
        let rules = Rules {
            windows,
            ..Rules::default()
        };
        let mut judge = KeyJudge::with_rules(&chart("1,2,3"), 1.0, Schemes::AUTO, rules).unwrap();
        judge.press(1, close).unwrap();
        judge.press(2, 0.5 + late).unwrap();
        judge.finish();
        assert_eq!(
            grades(&judge),
            [
                (1, Part::Note, Grade::CriticalPerfect),
                (2, Part::Note, Grade::Perfect3),
                (3, Part::Note, Grade::Miss),
            ],
            "{windows}"
        );
        // Offsets stay real, and the missed note waits as long as its scaled window.
        assert!((judge.judgments()[1].offset.unwrap() - late).abs() < 1e-9);
        assert!((judge.judgments()[2].at - (1.0 + 9.0 * FRAME * windows)).abs() < 1e-9);
    }
    let strict = Rules {
        strictness: Strictness::Gori,
        ..Rules::default()
    };
    let mut judge = KeyJudge::with_rules(&chart("1"), 1.0, Schemes::AUTO, strict).unwrap();
    judge.press(1, 0.04).unwrap();
    assert_eq!(grades(&judge), [(1, Part::Note, Grade::Miss)]);
    for windows in [0.0, -1.0, f64::NAN, f64::INFINITY] {
        let rules = Rules {
            windows,
            ..Rules::default()
        };
        assert!(matches!(
            KeyJudge::with_rules(&chart("1"), 1.0, Schemes::AUTO, rules),
            Err(JudgeError::InvalidWindows(_))
        ));
    }
}

#[test]
fn grades_keep_fewer_bands_at_each_strictness() {
    use Grade::*;
    let grades = [CriticalPerfect, Perfect2, Perfect3, Great1, Great2, Great3, Good, Miss];
    let table = [
        (Strictness::Normal, grades),
        (
            Strictness::Maji,
            [CriticalPerfect, Perfect2, Great1, Good, Good, Good, Miss, Miss],
        ),
        (
            Strictness::Gachi,
            [CriticalPerfect, Great1, Good, Miss, Miss, Miss, Miss, Miss],
        ),
        (
            Strictness::Gori,
            [CriticalPerfect, Miss, Miss, Miss, Miss, Miss, Miss, Miss],
        ),
    ];
    for (strictness, under) in table {
        for (grade, expected) in grades.iter().zip(under) {
            assert_eq!(grade.under(strictness), expected, "{grade:?} under {strictness:?}");
        }
    }
}

#[test]
fn ex_notes_hit_are_critical_and_presses_outside_the_window_miss() {
    let mut judge = KeyJudge::new(&chart("1x,2"), 1.0, Schemes::AUTO).unwrap();
    judge.press(1, 0.14).unwrap();
    judge.press(2, 0.5 - 0.16).unwrap();
    judge.finish();
    assert_eq!(
        grades(&judge),
        [(1, Part::Note, Grade::CriticalPerfect), (2, Part::Note, Grade::Miss)]
    );
}

#[test]
fn holds_are_graded_by_how_long_the_key_was_down() {
    // Each Hold lasts 0.5 s, so the key is checked from 0.1 s to 0.3 s after its start.
    let hold = chart("1h[4:1]");
    let play = |inputs: &[(bool, f64)]| {
        let mut judge = KeyJudge::new(&hold, 1.0, Schemes::AUTO).unwrap();
        for &(is_press, at) in inputs {
            if is_press {
                judge.press(1, at).unwrap();
            } else {
                judge.release(1, at).unwrap();
            }
        }
        judge.finish();
        let judgment = judge.judgments()[0];
        (judgment.grade, judgment.timing)
    };
    assert_eq!(play(&[(true, 0.0)]), (Grade::CriticalPerfect, None));
    assert_eq!(play(&[(true, 0.0), (false, 0.31)]), (Grade::CriticalPerfect, None));
    // Up for 2 frames or less is forgiven.
    assert_eq!(
        play(&[(true, 0.0), (false, 0.15), (true, 0.18)]),
        (Grade::CriticalPerfect, None)
    );
    assert_eq!(
        play(&[(true, 0.0), (false, 0.15), (true, 0.25)]),
        (Grade::Great2, Some(Timing::Late))
    );
    assert_eq!(
        play(&[(true, 0.0), (false, 0.12), (true, 0.165)]),
        (Grade::Perfect2, Some(Timing::Late))
    );
    assert_eq!(play(&[(true, 0.0), (false, 0.2)]), (Grade::Great2, Some(Timing::Late)));
    assert_eq!(play(&[(true, 0.0), (false, 0.1)]), (Grade::Good, Some(Timing::Late)));
    // An early Great head is held to the end.
    assert_eq!(play(&[(true, -0.08)]), (Grade::Great1, Some(Timing::Fast)));
    // A missed head held for long enough is a Good.
    assert_eq!(play(&[(true, 0.2)]), (Grade::Good, Some(Timing::Late)));
    assert_eq!(play(&[(true, 0.295)]), (Grade::Miss, None));
    assert_eq!(play(&[]), (Grade::Miss, None));
}

#[test]
fn a_hold_is_judged_at_its_end() {
    let mut judge = KeyJudge::new(&chart("1h[4:1]"), 1.0, Schemes::AUTO).unwrap();
    judge.press(1, 0.0).unwrap();
    judge.advance(0.49);
    assert!(judge.judgments().is_empty());
    judge.advance(0.51);
    assert_eq!(judge.judgments()[0].at, 0.5);
}

#[test]
fn short_holds_take_the_grade_of_their_head() {
    let mut judge = KeyJudge::new(&chart("{32}1h[32:1],,,,,,,,2h[32:1]"), 1.0, Schemes::AUTO).unwrap();
    judge.press(1, 0.03).unwrap();
    judge.finish();
    // The second Hold ends before its head can miss.
    assert_eq!(
        grades(&judge),
        [(1, Part::Note, Grade::Perfect2), (2, Part::Note, Grade::Miss)]
    );
}

#[test]
fn mines_must_not_be_pressed() {
    let mut judge = KeyJudge::new(&chart("1m,2m,3mh[4:1],4mh[4:1]"), 1.0, Schemes::AUTO).unwrap();
    judge.press(1, 0.02).unwrap();
    // Pressed 4 frames early, the mine is not set off.
    judge.press(2, 0.5 - 4.0 * FRAME).unwrap();
    // Pressed after its window, a mine Hold is set off while it lasts.
    judge.press(3, 1.2).unwrap();
    judge.finish();
    assert_eq!(
        grades(&judge),
        [
            (1, Part::Note, Grade::Miss),
            (2, Part::Note, Grade::CriticalPerfect),
            (3, Part::Note, Grade::Miss),
            (4, Part::Note, Grade::CriticalPerfect),
        ]
    );
    let score = judge.score();
    assert_eq!(score.count(Grade::Miss), 2);
}

#[test]
fn a_mine_hold_shorter_than_its_window_is_avoided_once_the_window_passes() {
    let mut judge = KeyJudge::new(&chart("1mh[64:1],2mh[64:1]"), 1.0, Schemes::AUTO).unwrap();
    // Held from before the first one starts, so it goes off as soon as its window passes.
    judge.press(1, -1.0).unwrap();
    // Pressed once the second one has ended, which sets nothing off.
    judge.press(2, 1.0).unwrap();
    judge.finish();
    assert_eq!(
        grades(&judge),
        [(1, Part::Note, Grade::Miss), (2, Part::Note, Grade::CriticalPerfect)]
    );
}

#[test]
fn touches_and_slide_paths_are_played_for_the_player() {
    let mut judge = KeyJudge::new(&chart("1-5[4:1],C"), 1.0, Schemes::AUTO).unwrap();
    judge.press(1, 0.0).unwrap();
    judge.finish();
    let judged: Vec<_> = judge
        .judgments()
        .iter()
        .map(|judgment| (judgment.part, judgment.grade, judgment.at))
        .collect();
    assert_eq!(
        judged,
        [
            (Part::Head, Grade::CriticalPerfect, 0.0),
            (Part::Note, Grade::CriticalPerfect, 0.5),
            (Part::Path(0), Grade::CriticalPerfect, 1.0),
        ]
    );
}

#[test]
fn every_part_is_judged_once_and_scored() {
    let chart = chart("1,2b,3h[4:1],1-5[4:1],2?-6[4:1],3b-7[4:1]b,Ch[4:1],B1");
    let mut judge = KeyJudge::new(&chart, 1.0, Schemes::AUTO).unwrap();
    let mut kinds = Kind::of_chart(&chart);
    assert_eq!(judge.part_count(), kinds.len());
    judge.finish();
    assert_eq!(judge.judgments().len(), kinds.len());
    let mut judged: Vec<_> = judge.judgments().iter().map(|judgment| judgment.kind).collect();
    let key = |kind: &Kind| kind.base();
    kinds.sort_by_key(key);
    judged.sort_by_key(key);
    assert_eq!(judged, kinds);
    let score = judge.score();
    assert_eq!(score.count(Grade::Miss), 5);
    assert_eq!(score.count(Grade::CriticalPerfect), 5);
}

#[test]
fn windows_are_in_real_seconds() {
    let tap = chart("1");
    let grade_at = |rate: f64, at: f64| {
        let mut judge = KeyJudge::new(&tap, rate, Schemes::AUTO).unwrap();
        judge.press(1, at).unwrap();
        judge.finish();
        judge.judgments()[0].grade
    };
    assert_eq!(grade_at(1.0, 0.03), Grade::Perfect2);
    assert_eq!(grade_at(0.5, 0.03), Grade::Great1);
    assert_eq!(grade_at(2.0, 0.25), Grade::Good);
}

#[test]
fn bad_inputs_are_errors() {
    assert!(matches!(
        KeyJudge::new(&chart("1"), 0.0, Schemes::AUTO),
        Err(JudgeError::InvalidRate(_))
    ));
    let mut judge = KeyJudge::new(&chart("1"), 1.0, Schemes::AUTO).unwrap();
    assert!(matches!(judge.press(0, 0.0), Err(JudgeError::InvalidKey(0))));
    assert!(matches!(judge.release(9, 0.0), Err(JudgeError::InvalidKey(9))));
    assert!(matches!(judge.press(1, f64::NAN), Err(JudgeError::NotFinite(_))));
    judge.advance(1.0);
    assert!(matches!(judge.press(1, 0.5), Err(JudgeError::InputInThePast { .. })));
    assert!(!judge.is_down(1));
    assert!(!judge.is_down(9));
}

proptest! {
    /// The same inputs give the same judgments however often the judge is updated in between, and every part is
    /// judged once.
    #[test]
    fn judgments_do_not_depend_on_when_the_judge_updates(
        notes in proptest::collection::vec((0u32..30, 1u8..=8, 0u8..11, 1u32..4), 1..24),
        presses in proptest::collection::vec((1u8..=8, 0.0f64..0.4, 0.0f64..0.6), 0..60),
        random_updates in proptest::collection::vec(0.0f64..20.0, 0..30),
        rate in prop_oneof![Just(1.0), Just(0.5), Just(1.5)],
        touch in prop_oneof![Just(TouchScheme::Auto), Just(TouchScheme::AnyKey), Just(TouchScheme::Keys)],
        slide in prop_oneof![Just(SlideScheme::Auto), Just(SlideScheme::HoldAnyKey), Just(SlideScheme::Keys)],
        mode in prop_oneof![Just(JudgeMode::Modern), Just(JudgeMode::Classic)],
        buttons in prop_oneof![Just(ButtonScheme::Keys), Just(ButtonScheme::AnyKey)],
    ) {
        let schemes = Schemes { buttons, touch, slide };
        let mut slots = vec![Vec::new(); 30];
        for (slot, key, kind, length) in notes {
            slots[slot as usize].push(match kind {
                0 => format!("{key}"),
                1 => format!("{key}b"),
                2 => format!("{key}h[8:{length}]"),
                3 => format!("{key}m"),
                4 => format!("{key}mh[8:{length}]"),
                5 => format!("{key}x"),
                6 => format!("B{key}"),
                7 => format!("Ch[8:{length}]"),
                8 => format!("E{key}m"),
                9 => format!("{key}-{}[8:{length}]", (key + 3) % 8 + 1),
                _ => format!("A{key}h[8:{length}]"),
            });
        }
        let text: Vec<String> = slots.iter().map(|notes| notes.join("/")).collect();
        let chart = chart(&text.join(","));
        let mut inputs = Vec::new();
        let mut time = 0.0;
        for (key, gap, held) in presses {
            time += gap;
            inputs.push((time, key, true));
            inputs.push((time + held, key, false));
        }
        inputs.sort_by(|a, b| a.0.total_cmp(&b.0));
        let play = |updates: &[f64]| {
            let mut judge = KeyJudge::with_mode(&chart, rate, schemes, mode).unwrap();
            let mut updates = updates.to_vec();
            updates.sort_by(f64::total_cmp);
            let mut next = 0;
            for &(at, key, is_press) in &inputs {
                while next < updates.len() && updates[next] <= at {
                    judge.advance(updates[next]);
                    next += 1;
                }
                if is_press {
                    judge.press(key, at).unwrap();
                } else {
                    judge.release(key, at).unwrap();
                }
            }
            for &update in &updates[next..] {
                judge.advance(update);
            }
            judge.finish();
            (judge.part_count(), judge.judgments().to_vec())
        };
        let (parts, expected) = play(&[]);
        prop_assert_eq!(expected.len(), parts);
        let frames = |per_second: u32| {
            (0..20 * per_second).map(|frame| f64::from(frame) / f64::from(per_second)).collect::<Vec<_>>()
        };
        prop_assert_eq!(&play(&frames(60)).1, &expected);
        prop_assert_eq!(&play(&frames(240)).1, &expected);
        prop_assert_eq!(&play(&random_updates).1, &expected);
    }
}

const ANY: Schemes = Schemes {
    buttons: ButtonScheme::Keys,
    touch: TouchScheme::AnyKey,
    slide: SlideScheme::HoldAnyKey,
};

const KEYS: Schemes = Schemes {
    buttons: ButtonScheme::Keys,
    touch: TouchScheme::Keys,
    slide: SlideScheme::HoldAnyKey,
};

#[test]
fn touches_take_presses_that_hit_no_key_note() {
    let touches = chart("1/B3,C");
    let mut judge = KeyJudge::new(&touches, 1.0, ANY).unwrap();
    // The first press hits the Tap, the second the Touch.
    judge.press(1, 0.0).unwrap();
    judge.press(5, 0.19).unwrap();
    // A Touch can be hit up to 18 frames late, but only 9 frames early.
    judge.press(2, 0.5 - 0.16).unwrap();
    judge.press(3, 0.5 + 0.29).unwrap();
    judge.finish();
    assert_eq!(
        grades(&judge),
        [
            (1, Part::Note, Grade::CriticalPerfect),
            (2, Part::Note, Grade::Perfect3),
            (3, Part::Note, Grade::Good),
        ]
    );
    // By key, B3 takes only key 3, and the center any key.
    let mut judge = KeyJudge::new(&touches, 1.0, KEYS).unwrap();
    judge.press(5, 0.0).unwrap();
    judge.press(3, 0.01).unwrap();
    judge.press(6, 0.5).unwrap();
    judge.finish();
    assert_eq!(
        grades(&judge),
        [
            (2, Part::Note, Grade::CriticalPerfect),
            (1, Part::Note, Grade::Miss),
            (3, Part::Note, Grade::CriticalPerfect),
        ]
    );
}

#[test]
fn touch_holds_are_held_with_their_key() {
    // The checked stretch of a 0.5 s Touch Hold runs from 0.25 s to 0.3 s.
    let hold = chart("A2h[4:1]");
    let play = |schemes: Schemes, inputs: &[(u8, bool, f64)]| {
        let mut judge = KeyJudge::new(&hold, 1.0, schemes).unwrap();
        for &(key, is_press, at) in inputs {
            if is_press {
                judge.press(key, at).unwrap();
            } else {
                judge.release(key, at).unwrap();
            }
        }
        judge.finish();
        judge.judgments()[0].grade
    };
    assert_eq!(play(KEYS, &[(2, true, 0.0)]), Grade::CriticalPerfect);
    assert_eq!(play(KEYS, &[(2, true, 0.0), (2, false, 0.2)]), Grade::Good);
    // Another key held does not hold it by key, but does with any key.
    assert_eq!(
        play(KEYS, &[(2, true, 0.0), (5, true, 0.1), (2, false, 0.2)]),
        Grade::Good
    );
    assert_eq!(
        play(ANY, &[(2, true, 0.0), (5, true, 0.1), (2, false, 0.2)]),
        Grade::CriticalPerfect
    );
    assert_eq!(play(ANY, &[(2, true, 0.19)]), Grade::Perfect3);
}

#[test]
fn touch_mines_go_off_until_their_time() {
    let mut judge = KeyJudge::new(&chart("B1m,B2m"), 1.0, KEYS).unwrap();
    judge.press(1, -0.1).unwrap();
    judge.release(1, -0.05).unwrap();
    judge.press(2, 0.51).unwrap();
    judge.finish();
    assert_eq!(
        grades(&judge),
        [(1, Part::Note, Grade::Miss), (2, Part::Note, Grade::CriticalPerfect)]
    );
}

#[test]
fn slide_paths_are_held_with_any_key() {
    // The path moves from 0.5 s to 1 s.
    let slide = chart("1-5[4:1]");
    let play = |inputs: &[(bool, f64)]| {
        let mut judge = KeyJudge::new(&slide, 1.0, ANY).unwrap();
        for &(is_press, at) in inputs {
            if is_press {
                judge.press(7, at).unwrap();
            } else {
                judge.release(7, at).unwrap();
            }
        }
        judge.finish();
        let path = judge
            .judgments()
            .iter()
            .find(|judgment| judgment.part == Part::Path(0))
            .unwrap();
        (path.grade, path.at)
    };
    assert_eq!(play(&[(true, 0.4)]), (Grade::CriticalPerfect, 1.0));
    assert_eq!(play(&[(true, 0.5), (false, 0.9)]), (Grade::Perfect2, 1.0));
    assert_eq!(play(&[(true, 0.5), (false, 0.8)]), (Grade::Great2, 1.0));
    assert_eq!(play(&[(true, 0.5), (false, 0.6)]), (Grade::Good, 1.0));
    assert_eq!(play(&[]), (Grade::Miss, 1.0));
}

#[test]
fn auto_play_follows_slide_paths_by_key() {
    let trace = Schemes {
        buttons: ButtonScheme::Keys,
        touch: TouchScheme::Keys,
        slide: SlideScheme::Keys,
    };
    // A straight path, a path around the ring, a path through the center, a chain and a fan, apart in time.
    let slides = chart("1-5[4:1],,,3>7[8:3],,,,2p6[4:1],,,1-4[8:1]-7[8:1],,,4w8[4:1],,,");
    let auto = KeyJudge::new(&slides, 1.0, trace).unwrap();
    let mut judge = KeyJudge::new(&slides, 1.0, trace).unwrap();
    crate::replay::play(&mut judge, &auto.auto_inputs()).unwrap();
    judge.finish();
    let grades = grades(&judge);
    assert_eq!(
        grades
            .iter()
            .filter(|(_, part, _)| matches!(part, Part::Path(_)))
            .count(),
        5
    );
    assert!(
        grades.iter().all(|&(_, _, grade)| grade == Grade::CriticalPerfect),
        "{grades:?}"
    );
    // Paths followed by area through an inner area are left alone, since a replay holds only keys.
    let areas = Schemes {
        slide: SlideScheme::Areas,
        ..trace
    };
    let center = chart("1-5[4:1]");
    let auto = KeyJudge::new(&center, 1.0, areas).unwrap();
    assert_eq!(auto.auto_inputs().len(), 2, "only the head is pressed");
}

#[test]
fn slide_paths_are_followed_by_key() {
    let trace = Schemes {
        buttons: ButtonScheme::Keys,
        touch: TouchScheme::Keys,
        slide: SlideScheme::Keys,
    };
    // A straight path from key 1 to key 5 needs key 1 and then key 5.
    let slide = chart("1-5[4:1]");
    let judge = KeyJudge::new(&slide, 1.0, trace).unwrap();
    let path = judge
        .notes
        .iter()
        .position(|note| note.sensor == Sensor::Trace)
        .unwrap();
    let lanes = judge.traces[path].as_ref().unwrap().lanes.clone();
    assert_eq!(lanes, [vec![0, 4]]);
    let judge_at = judge.notes[path].time;
    assert!(judge_at > 0.5 && judge_at < 1.0, "{judge_at}");
    let play = |inputs: &[(u8, f64)]| {
        let mut judge = KeyJudge::new(&slide, 1.0, trace).unwrap();
        for &(key, at) in inputs {
            judge.press(key, at).unwrap();
        }
        judge.finish();
        let path = judge
            .judgments()
            .iter()
            .find(|judgment| judgment.part == Part::Path(0))
            .copied()
            .unwrap();
        (path.grade, path.timing)
    };
    // Key 1 held from the head counts, as does key 1 pressed again during the wait.
    assert_eq!(play(&[(1, 0.0), (5, judge_at)]), (Grade::CriticalPerfect, None));
    assert_eq!(
        play(&[(1, 0.3), (5, judge_at + 0.2)]),
        (Grade::Perfect3, Some(Timing::Late))
    );
    assert_eq!(
        play(&[(1, 0.3), (5, judge_at + 0.3)]),
        (Grade::Great1, Some(Timing::Late))
    );
    assert_eq!(play(&[(1, 0.0), (5, 0.1)]), (Grade::Good, Some(Timing::Fast)));
    // Key 5 before key 1 does not count; only the last key left is a Good.
    assert_eq!(play(&[(5, 0.5)]), (Grade::Miss, None));
    assert_eq!(play(&[(1, 0.0)]), (Grade::Good, Some(Timing::Late)));
    // Time runs out 36 frames after the star reaches the end of the path, not its judgment time.
    assert!(judge_at + 0.6 < 1.55, "{judge_at}");
    assert_eq!(play(&[(1, 1.55), (5, 1.55)]), (Grade::Good, Some(Timing::Late)));
    assert_eq!(play(&[(1, 1.65), (5, 1.65)]), (Grade::Miss, None));
    // A press of key 1 just before the head counts though the key is up again by the time of the head.
    let mut early = KeyJudge::new(&slide, 1.0, trace).unwrap();
    early.press(1, -0.04).unwrap();
    early.release(1, -0.01).unwrap();
    early.press(5, judge_at).unwrap();
    early.finish();
    assert!(early.judgments().iter().all(|judgment| judgment.grade != Grade::Miss));
    assert_eq!(
        early
            .judgments()
            .iter()
            .find(|judgment| judgment.part == Part::Path(0))
            .unwrap()
            .grade,
        Grade::CriticalPerfect
    );
    // Both keys down at the time of the slide finish it at once.
    assert_eq!(play(&[(1, -0.5), (5, -0.5)]).0, Grade::Good);
}

#[test]
fn paths_through_the_center_and_fans_take_the_ring_keys() {
    assert_eq!(chart_lanes("1v5[4:1]"), [vec![0, 4]]);
    let lanes = chart_lanes("1>3[4:1]");
    assert_eq!(lanes, [vec![0, 1, 2]]);
    // A fan is three lines, as MajdataPlay's wifi table has them: through B2 and B3 to A4, through B1 and the
    // center to A5, and through B8 and B7 to A6.
    let lanes = chart_lanes("1w5[4:1]");
    assert_eq!(lanes, [vec![0, 1, 2, 3], vec![0, 4], vec![0, 7, 6, 5]]);
    // A fan earlier in a connected slide is followed along its middle line.
    let lanes = chart_lanes("1w5-1[4:1]");
    assert_eq!(lanes.len(), 1);
}

#[test]
fn fans_need_all_three_lines() {
    let trace = Schemes {
        buttons: ButtonScheme::Keys,
        touch: TouchScheme::Keys,
        slide: SlideScheme::Keys,
    };
    let slide = chart("1w5[4:1]");
    let play = |inputs: &[u8], at: f64| {
        let mut judge = KeyJudge::new(&slide, 1.0, trace).unwrap();
        for &key in inputs {
            judge.press(key, at).unwrap();
            judge.release(key, at).unwrap();
        }
        judge.finish();
        judge
            .judgments()
            .iter()
            .find(|judgment| judgment.part == Part::Path(0))
            .map(|judgment| judgment.grade)
            .unwrap()
    };
    let all = [1, 2, 3, 4, 5, 8, 7, 6];
    assert!(
        matches!(
            play(&all, 0.9),
            Grade::CriticalPerfect | Grade::Perfect2 | Grade::Perfect3
        ),
        "{:?}",
        play(&all, 0.9)
    );
    // The middle line alone is not enough, and each outer line left with more than its last key is a Miss.
    assert_eq!(play(&[1, 5], 0.9), Grade::Miss);
    // With only the last key of the outer lines left, the late fan is a Good.
    assert_eq!(play(&[1, 2, 3, 5, 8, 7], 0.9), Grade::Good);
}

#[test]
fn a_path_followed_by_key_says_how_far_it_is_passed() {
    let trace = Schemes {
        buttons: ButtonScheme::Keys,
        touch: TouchScheme::Keys,
        slide: SlideScheme::Keys,
    };
    let slide = chart("1-5[4:1]");
    let id = slide.ring.as_ref().unwrap().notes[0].id;
    let mut judge = KeyJudge::new(&slide, 1.0, trace).unwrap();
    assert_eq!(judge.path_passed(id, 0), Some(0.0));
    assert_eq!(judge.path_passed(id, 1), None);
    // Key 1 is done once the path leaves B1, about where it reaches the C area.
    judge.press(1, 0.0).unwrap();
    judge.advance(0.1);
    let passed = judge.path_passed(id, 0).unwrap();
    assert!(passed > 0.3 && passed < 0.45, "{passed}");
    judge.press(5, 0.9).unwrap();
    assert_eq!(judge.path_passed(id, 0), Some(1.0));
    assert_eq!(
        judge.paths_passed(),
        [PathPassed {
            id,
            track: 0,
            passed: 1.0
        }]
    );
    // A fan counts the line that is furthest behind.
    let fan = chart("1w5[4:1]");
    let fan_id = fan.ring.as_ref().unwrap().notes[0].id;
    let mut judge = KeyJudge::new(&fan, 1.0, trace).unwrap();
    for key in [1, 5] {
        judge.press(key, 0.5).unwrap();
        judge.release(key, 0.5).unwrap();
    }
    let passed = judge.path_passed(fan_id, 0).unwrap();
    assert!(passed > 0.0 && passed < 1.0, "{passed}");
    // A path played for the player or held with any key is drawn by time.
    let auto = KeyJudge::new(&slide, 1.0, ANY).unwrap();
    assert_eq!(auto.path_passed(id, 0), None);
    assert!(auto.paths_passed().is_empty());
}

fn chart_lanes(slide: &str) -> Vec<Vec<usize>> {
    let source = chart(slide);
    let note = &source.ring.as_ref().unwrap().notes[0];
    let RingNoteKind::Slide { key, tracks, .. } = &note.kind else {
        panic!("not a slide");
    };
    trace_lanes(*key, &tracks[0], note.beat, &source.timing.tempo, false).0
}

#[test]
fn classic_holds_are_graded_by_when_the_key_is_let_go() {
    // A Hold from 0 s to 1 s.
    let hold = chart("1h[2:1]");
    let play = |press: f64, release: Option<f64>| {
        let mut judge = KeyJudge::with_mode(&hold, 1.0, Schemes::AUTO, JudgeMode::Classic).unwrap();
        judge.press(1, press).unwrap();
        if let Some(release) = release {
            judge.release(1, release).unwrap();
        }
        judge.finish();
        let judgment = judge.judgments()[0];
        (judgment.grade, judgment.timing, judgment.at)
    };
    // Let go within 9 frames before or 14 frames after the end keeps the head's grade.
    assert_eq!(play(0.0, Some(1.0)), (Grade::CriticalPerfect, None, 1.0));
    assert_eq!(play(0.0, Some(0.86)), (Grade::CriticalPerfect, None, 0.86));
    assert_eq!(play(0.0, Some(1.2)), (Grade::CriticalPerfect, None, 1.2));
    assert_eq!(play(0.03, Some(1.0)).0, Grade::Perfect2);
    // Let go earlier or later is a Good; holding on ends the Hold 20 frames past its end.
    assert_eq!(play(0.0, Some(0.8)), (Grade::Good, Some(Timing::Fast), 0.8));
    assert_eq!(play(0.0, Some(1.25)), (Grade::Good, Some(Timing::Late), 1.25));
    let (grade, timing, at) = play(0.0, None);
    assert_eq!((grade, timing), (Grade::Good, Some(Timing::Late)));
    assert!((at - (1.0 + 20.0 / 60.0)).abs() < 1e-9, "{at}");
    // A missed head is a Miss, settled when the head is missed.
    let mut judge = KeyJudge::with_mode(&hold, 1.0, Schemes::AUTO, JudgeMode::Classic).unwrap();
    judge.finish();
    assert_eq!(judge.judgments()[0].grade, Grade::Miss);
    assert!(judge.judgments()[0].at < 0.2);
    // The modern mode keeps the head's grade for a Hold held to the end and past it.
    let mut judge = KeyJudge::new(&hold, 1.0, Schemes::AUTO).unwrap();
    judge.press(1, 0.0).unwrap();
    judge.finish();
    assert_eq!(judge.judgments()[0].grade, Grade::CriticalPerfect);
}

#[test]
fn classic_slide_paths_have_fixed_windows() {
    let trace = Schemes {
        buttons: ButtonScheme::Keys,
        touch: TouchScheme::Keys,
        slide: SlideScheme::Keys,
    };
    let slide = chart("1-5[4:1]");
    let judge_at = {
        let judge = KeyJudge::new(&slide, 1.0, trace).unwrap();
        let path = judge
            .notes
            .iter()
            .position(|note| note.sensor == Sensor::Trace)
            .unwrap();
        judge.notes[path].time
    };
    let play = |mode, at: f64| {
        let mut judge = KeyJudge::with_mode(&slide, 1.0, trace, mode).unwrap();
        judge.press(1, 0.0).unwrap();
        judge.press(5, at).unwrap();
        judge.finish();
        judge
            .judgments()
            .iter()
            .find(|judgment| judgment.part == Part::Path(0))
            .map(|judgment| judgment.grade)
            .unwrap()
    };
    let frames = |count: f64| judge_at + count / 60.0;
    assert_eq!(play(JudgeMode::Classic, frames(3.5)), Grade::CriticalPerfect);
    assert_eq!(play(JudgeMode::Classic, frames(-7.5)), Grade::Perfect2);
    assert_eq!(play(JudgeMode::Classic, frames(11.5)), Grade::Perfect3);
    assert_eq!(play(JudgeMode::Classic, frames(15.0)), Grade::Great1);
    assert_eq!(play(JudgeMode::Classic, frames(23.5)), Grade::Great3);
    assert_eq!(play(JudgeMode::Classic, frames(25.0)), Grade::Good);
    // The modern Perfect window is wider.
    assert_eq!(play(JudgeMode::Modern, frames(15.0)), Grade::Perfect3);
}

#[test]
fn resuming_after_a_pause_takes_the_keys_held_at_the_pause_point() {
    // A Hold of key 1 from 0 s to 4 s and a Tap of key 2 at 2 s, paused at 1.8 s with key 1 down.
    let notes = chart("1h[1:2],,,,2");
    let resume = |mode, keys: &[u8]| {
        let mut judge = KeyJudge::with_mode(&notes, 1.0, ANY, mode).unwrap();
        judge.press(1, 0.0).unwrap();
        judge.advance(1.8);
        judge.hold_keys(1.8, keys).unwrap();
        judge.finish();
        judge
            .judgments()
            .iter()
            .map(|judgment| (judgment.grade, judgment.timing))
            .collect::<Vec<_>>()
    };
    // Key 1 caught again keeps the Hold; key 2 held on resuming is no press, so the Tap is missed.
    assert_eq!(
        resume(JudgeMode::Modern, &[1, 2]),
        [(Grade::Miss, None), (Grade::CriticalPerfect, None)]
    );
    // Not caught, the Hold counts the time up, or in the classic mode ends early.
    assert!(matches!(
        resume(JudgeMode::Modern, &[])[1].0,
        Grade::Great1 | Grade::Great2 | Grade::Great3
    ));
    assert_eq!(
        resume(JudgeMode::Classic, &[]),
        [(Grade::Good, Some(Timing::Fast)), (Grade::Miss, None)]
    );
    // A mine Hold whose key is down on resuming goes off.
    let mine = chart("1mh[1:1]");
    let mut judge = KeyJudge::new(&mine, 1.0, Schemes::AUTO).unwrap();
    judge.advance(1.0);
    judge.hold_keys(1.0, &[1]).unwrap();
    judge.finish();
    assert_eq!(judge.judgments()[0].grade, Grade::Miss);
    assert!(judge.is_down(1));
    assert!(matches!(judge.hold_keys(1.0, &[9]), Err(JudgeError::InvalidKey(9))));
}

const FULL_SCREEN: Schemes = Schemes {
    buttons: ButtonScheme::AnyKey,
    touch: TouchScheme::AnyKey,
    slide: SlideScheme::HoldAnyKey,
};

#[test]
fn full_screen_presses_hit_the_earliest_note_of_any_key() {
    // Taps of keys 1 and 2 at 0 s, a Hold of key 3 from 0.5 s to 1.5 s and a Tap of key 4 at 2 s.
    let mut judge = KeyJudge::new(&chart("1/2,3h[2:1],,,4"), 1.0, FULL_SCREEN).unwrap();
    // Two notes at the same time take two new presses, of any keys.
    judge.press(8, 0.0).unwrap();
    judge.press(7, 0.0).unwrap();
    judge.release(8, 0.1).unwrap();
    judge.release(7, 0.1).unwrap();
    judge.press(5, 0.5).unwrap();
    // Another key keeps the Hold held when the first is let go.
    judge.press(6, 1.0).unwrap();
    judge.release(5, 1.1).unwrap();
    judge.release(6, 1.7).unwrap();
    judge.press(1, 2.0).unwrap();
    judge.finish();
    let mut grades = grades(&judge);
    grades.sort_by_key(|&(id, ..)| id);
    assert_eq!(
        grades,
        [
            (1, Part::Note, Grade::CriticalPerfect),
            (2, Part::Note, Grade::CriticalPerfect),
            (3, Part::Note, Grade::CriticalPerfect),
            (4, Part::Note, Grade::CriticalPerfect),
        ]
    );
}

#[test]
fn full_screen_mines_go_off_only_on_presses_that_hit_nothing() {
    // A Hold of key 1 and a mine Hold of key 2 from 0 s to 1 s, and a mine of key 3 at 0.5 s.
    let notes = chart("1h[2:1]/2mh[2:1],3m");
    let play = |stray: bool| {
        let mut judge = KeyJudge::new(&notes, 1.0, FULL_SCREEN).unwrap();
        judge.press(1, 0.0).unwrap();
        if stray {
            judge.press(4, 0.5).unwrap();
        }
        judge.release(1, 1.2).unwrap();
        judge.finish();
        let mut grades = grades(&judge);
        grades.sort_by_key(|&(id, ..)| id);
        grades.into_iter().map(|(.., grade)| grade).collect::<Vec<_>>()
    };
    // Holding a key for the Hold sets off neither mine, and the press for the Hold head does not set off the mine
    // Hold that starts with it.
    assert_eq!(play(false), [Grade::CriticalPerfect; 3]);
    // A press that hits nothing sets off the mine in its window and the mine Hold that lasts.
    assert_eq!(play(true), [Grade::CriticalPerfect, Grade::Miss, Grade::Miss]);
    // A mine at 0 s does not stand in the way of a Tap 3.75 frames after it: a press 4 frames before the mine is
    // outside the mine's window and hits the Tap.
    let mut judge = KeyJudge::new(&chart("{32}1m,2"), 1.0, FULL_SCREEN).unwrap();
    judge.press(3, -4.0 * FRAME).unwrap();
    judge.finish();
    let grades = grades(&judge);
    assert_eq!(grades[1], (1, Part::Note, Grade::CriticalPerfect));
    assert_eq!((grades[0].0, grades[0].1), (2, Part::Note));
    assert_ne!(grades[0].2, Grade::Miss);
}

fn area(name: &str) -> TouchArea {
    name.parse().unwrap()
}

const AREAS: Schemes = Schemes {
    buttons: ButtonScheme::Keys,
    touch: TouchScheme::Areas,
    slide: SlideScheme::Areas,
};

#[test]
fn a_key_s_a_area_presses_the_key() {
    let mut judge = KeyJudge::new(&chart("1,2h[4:1],3"), 1.0, Schemes::AUTO).unwrap();
    judge.press_area(area("A1"), 0.0).unwrap();
    judge.release_area(area("A1"), 0.05).unwrap();
    // Another area is not a key.
    judge.press_area(area("B2"), 0.5).unwrap();
    judge.press_area(area("A2"), 0.5).unwrap();
    // The key and its area held together are one key down: letting go of one keeps the Hold.
    judge.press(2, 0.6).unwrap();
    judge.release_area(area("A2"), 0.7).unwrap();
    assert!(judge.is_down(2) && !judge.is_area_down(area("A2")) && judge.is_area_down(area("B2")));
    judge.release(2, 1.0).unwrap();
    judge.press_area(area("B3"), 1.0).unwrap();
    judge.finish();
    assert_eq!(
        grades(&judge),
        [
            (1, Part::Note, Grade::CriticalPerfect),
            (2, Part::Note, Grade::CriticalPerfect),
            (3, Part::Note, Grade::Miss),
        ]
    );
}

#[test]
fn an_area_stays_down_until_every_finger_on_it_lifts() {
    let mut judge = KeyJudge::new(&chart("E4h[1:1]"), 1.0, AREAS).unwrap();
    // Two fingers on the area; lifting one keeps the Touch Hold.
    judge.press_area(area("E4"), 0.0).unwrap();
    judge.press_area(area("E4"), 0.1).unwrap();
    judge.release_area(area("E4"), 0.5).unwrap();
    assert!(judge.is_area_down(area("E4")));
    judge.release_area(area("E4"), 2.0).unwrap();
    // Lifting an area that is not down changes nothing.
    judge.release_area(area("E4"), 2.1).unwrap();
    assert!(!judge.is_area_down(area("E4")));
    judge.finish();
    assert_eq!(grades(&judge), [(1, Part::Note, Grade::CriticalPerfect)]);
}

#[test]
fn touches_by_area_take_only_their_own_area() {
    let mut judge = KeyJudge::new(&chart("B3,C,E4h[1:1]"), 1.0, AREAS).unwrap();
    judge.press(3, 0.0).unwrap();
    judge.press_area(area("A3"), 0.0).unwrap();
    judge.press_area(area("B3"), 0.02).unwrap();
    judge.press_area(area("C"), 0.5).unwrap();
    judge.press_area(area("E4"), 1.0).unwrap();
    // Sliding a finger out of the area and back counts the time it was out.
    judge.release_area(area("E4"), 1.5).unwrap();
    judge.press_area(area("E4"), 1.9).unwrap();
    judge.release_area(area("E4"), 3.0).unwrap();
    judge.finish();
    let found = grades(&judge);
    assert_eq!(found[0], (1, Part::Note, Grade::CriticalPerfect));
    assert_eq!(found[1], (2, Part::Note, Grade::CriticalPerfect));
    assert_eq!(found[2].0, 3);
    assert!(
        found[2].2 > Grade::CriticalPerfect && found[2].2 < Grade::Good,
        "{found:?}"
    );
    // Keys do not play Touches by area.
    let mut judge = KeyJudge::new(&chart("B3"), 1.0, AREAS).unwrap();
    judge.press(3, 0.0).unwrap();
    judge.finish();
    assert_eq!(grades(&judge), [(1, Part::Note, Grade::Miss)]);
}

#[test]
fn connected_slides_keep_distance_for_the_trail_and_time_for_judgment() {
    let judge = KeyJudge::new(&chart("1-5[4:1]-1[2:1]"), 1.0, AREAS).unwrap();
    let trace = judge.traces.iter().flatten().next().expect("a slide");
    // The final A1 starts 80% into the second diameter, after the 0.5 s wait and 0.5 s first leg.
    assert!((trace.judge_at - 1.8).abs() < 1e-9, "{}", trace.judge_at);
    let mut passed = trace.clone();
    passed.next[0] = 1;
    assert!((passed.passed() - 0.1).abs() < 1e-9);
}

#[test]
fn slide_paths_by_area_are_touched_area_after_area() {
    // `1-5` passes A1, B1, C, B5 and A5; the star leaves at 0.5 s, reaches A5 at 0.9 s and arrives at 1.0 s.
    let areas = ["A1", "B1", "C", "B5", "A5"];
    let times = [0.0, 0.6, 0.7, 0.85, 0.9];
    let mut judge = KeyJudge::new(&chart("1-5[4:1]"), 1.0, AREAS).unwrap();
    judge.press_area(area("A1"), 0.0).unwrap();
    for step in 1..areas.len() {
        judge.release_area(area(areas[step - 1]), times[step]).unwrap();
        judge.press_area(area(areas[step]), times[step]).unwrap();
    }
    judge.finish();
    assert_eq!(
        grades(&judge),
        [
            (1, Part::Head, Grade::CriticalPerfect),
            (1, Part::Path(0), Grade::CriticalPerfect)
        ]
    );
    // Keys do not follow a path by area.
    let mut judge = KeyJudge::new(&chart("1-5[4:1]"), 1.0, AREAS).unwrap();
    for key in [1, 5] {
        judge.press(key, 0.5).unwrap();
    }
    judge.finish();
    assert_eq!(judge.judgments()[1].grade, Grade::Miss);
    // One area may be skipped by touching the one after it, but not two in a row, and not with skipping off.
    let skipping = |skipped: &[&str], is_slide_skipping: bool| {
        let rules = Rules {
            is_slide_skipping,
            ..Rules::default()
        };
        let mut judge = KeyJudge::with_rules(&chart("1-5[4:1]"), 1.0, AREAS, rules).unwrap();
        for (name, at) in areas.iter().zip(times).filter(|(name, _)| !skipped.contains(name)) {
            judge.press_area(area(name), at).unwrap();
            judge.release_area(area(name), at + 0.01).unwrap();
        }
        judge.finish();
        judge.judgments()[1].grade
    };
    assert_eq!(skipping(&["C"], true), Grade::CriticalPerfect);
    assert_eq!(skipping(&["B1", "B5"], true), Grade::CriticalPerfect);
    assert_eq!(skipping(&["C", "B5"], true), Grade::Miss);
    assert_eq!(skipping(&["C"], false), Grade::Miss);
}

#[test]
fn held_areas_come_back_after_a_pause() {
    let mut judge = KeyJudge::new(&chart("Ch[2:1]"), 1.0, AREAS).unwrap();
    judge.press_area(area("C"), 0.0).unwrap();
    judge.hold_areas(0.5, &[]).unwrap();
    assert!(!judge.is_area_down(area("C")));
    judge.hold_areas(0.6, &[area("C")]).unwrap();
    judge.hold_keys(0.6, &[4]).unwrap();
    assert!(judge.is_area_down(area("C")) && judge.is_down(4));
    judge.finish();
    let grade = judge.judgments()[0].grade;
    assert!(grade < Grade::Good, "{grade:?}");
}

#[test]
fn seeking_recovers_each_ring_meter_at_a_break_chord() {
    use crate::demo::Demo;
    use urg_urc::PlayfieldKind;

    let demo = Demo::new(&chart("1,2b/3b,4b,5"), PlayfieldKind::Ring).unwrap();
    let before = demo.at(0.5_f64.next_down()).ring.unwrap();
    assert_eq!(before.from_base, 100.0);
    assert_eq!(before.classic_from_base, 100.0);
    let after = demo.at(0.5).ring.unwrap();
    assert!((after.from_base - (100.0 + 2.0 / 3.0)).abs() < 1e-9);
    assert!((after.classic - 5700.0 / 8500.0 * 100.0).abs() < 1e-9);
    assert!((after.classic_from_base - 8700.0 / 8500.0 * 100.0).abs() < 1e-9);
    assert_eq!(after.dx_rank.unwrap().stars, 5);
    assert_eq!(after.dx_loss, 0);
    assert_eq!(demo.at(2.0).ring.unwrap().from_base, 101.0);
    assert_eq!(demo.at(0.5).ring.unwrap(), after);
    assert_eq!(demo.at(0.0).ring.unwrap(), before);
}
