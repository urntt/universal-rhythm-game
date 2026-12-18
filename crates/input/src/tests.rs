use proptest::prelude::*;

use super::*;

fn codes(bindings: &Bindings, action: Action) -> Vec<String> {
    bindings.keys_for(action).into_iter().map(str::to_owned).collect()
}

#[test]
fn ring_presets_bind_every_ring_key_once() {
    for bindings in [Bindings::ring_letters(), Bindings::ring_numpad()] {
        assert!(bindings.check().is_empty());
        for key in 1..=8 {
            assert_eq!(bindings.keys_for(Action::Ring { key }).len(), 1);
        }
        assert_eq!(bindings.keys_for(Action::Pause), ["Escape"]);
        assert_eq!(bindings.keys_for(Action::Retry), ["Backquote"]);
    }
    assert_eq!(Bindings::ring_letters().action("KeyQ"), Some(Action::Ring { key: 8 }));
    assert_eq!(Bindings::ring_numpad().action("Numpad3"), Some(Action::Ring { key: 4 }));
}

#[test]
fn zone_presets_spread_from_the_middle() {
    let zone_codes = |count| {
        let bindings = Bindings::zones(count);
        assert!(bindings.check().is_empty());
        (0..count.min(MAX_PRESET_ZONES))
            .map(|zone| codes(&bindings, Action::Zone { zone }).join(""))
            .collect::<Vec<_>>()
    };
    assert_eq!(zone_codes(1), ["Space"]);
    assert_eq!(zone_codes(4), ["KeyD", "KeyF", "KeyJ", "KeyK"]);
    assert_eq!(
        zone_codes(8),
        ["KeyA", "KeyS", "KeyD", "KeyF", "KeyJ", "KeyK", "KeyL", "Semicolon"]
    );
    assert_eq!(zone_codes(9)[4], "Space");
    assert_eq!(zone_codes(16).len(), 9);
    assert!(Bindings::zones(0).keys_for(Action::Zone { zone: 0 }).is_empty());
}

#[test]
fn full_screen_keys_all_play_any() {
    let bindings = Bindings::full_screen();
    assert_eq!(bindings.keys_for(Action::Any).len(), 5);
    assert!(bindings.check().is_empty());
}

#[test]
fn binding_a_key_again_replaces_its_action() {
    let mut bindings = Bindings::ring_letters();
    assert_eq!(
        bindings.bind("KeyW", Action::Ring { key: 2 }),
        Some(Action::Ring { key: 1 })
    );
    assert_eq!(bindings.keys_for(Action::Ring { key: 2 }), ["KeyW", "KeyE"]);
    assert_eq!(bindings.check(), [Problem::RingKeyUnbound { key: 1 }]);
    assert_eq!(bindings.unbind("KeyW"), Some(Action::Ring { key: 2 }));
    assert_eq!(bindings.unbind("KeyW"), None);
    assert_eq!(bindings.bind("KeyY", Action::Ring { key: 1 }), None);
    assert!(bindings.check().is_empty());
}

#[test]
fn check_finds_keys_and_zones_that_do_not_exist() {
    let mut bindings = Bindings::new();
    bindings.bind("KeyA", Action::Ring { key: 9 });
    bindings.bind("KeyB", Action::Zone { zone: 16 });
    bindings.bind("KeyC", Action::Zone { zone: 2 });
    let problems = bindings.check();
    assert!(problems.contains(&Problem::NoSuchRingKey {
        code: "KeyA".to_owned(),
        key: 9
    }));
    assert!(problems.contains(&Problem::NoSuchZone {
        code: "KeyB".to_owned(),
        zone: 16
    }));
    assert!(problems.contains(&Problem::ZoneUnbound { zone: 0 }));
    assert!(problems.contains(&Problem::ZoneUnbound { zone: 1 }));
    // Ring key 9 is no ring key, so no ring key is bound and none is reported missing.
    assert!(
        !problems
            .iter()
            .any(|problem| matches!(problem, Problem::RingKeyUnbound { .. }))
    );
    assert_eq!(
        Problem::RingKeyUnbound { key: 3 }.to_string(),
        "no key plays ring key 3"
    );
}

#[test]
fn bindings_save_as_json() {
    let bindings = Bindings::ring_letters();
    let json = serde_json::to_string(&bindings).unwrap();
    assert!(json.starts_with(r#"[{"code":"Escape","action":"pause"}"#));
    assert!(json.contains(r#"{"code":"KeyW","action":"ring","key":1}"#));
    assert_eq!(serde_json::from_str::<Bindings>(&json).unwrap(), bindings);
    let doubled: Vec<Binding> =
        serde_json::from_str(r#"[{"code":"KeyA","action":"any"},{"code":"KeyA","action":"zone","zone":1}]"#).unwrap();
    assert_eq!(Bindings::from_list(doubled).list().len(), 1);
}

#[test]
fn keyboard_ignores_repeats_and_unbound_keys() {
    let bindings = Bindings::ring_letters();
    let mut keyboard = Keyboard::new();
    assert_eq!(keyboard.press(&bindings, "KeyP"), None);
    assert!(keyboard.is_down("KeyP"));
    assert_eq!(keyboard.release("KeyP"), None);
    assert_eq!(keyboard.release("KeyW"), None);
    assert_eq!(keyboard.press(&bindings, "KeyW"), Some(Action::Ring { key: 1 }));
    assert_eq!(keyboard.press(&bindings, "KeyW"), None);
}

#[test]
fn losing_focus_lets_go_of_every_key() {
    let bindings = Bindings::ring_letters();
    let mut keyboard = Keyboard::new();
    keyboard.press(&bindings, "KeyA");
    keyboard.press(&bindings, "KeyW");
    keyboard.press(&bindings, "Escape");
    assert_eq!(keyboard.ring_keys_down(), [1, 7]);
    let released = keyboard.release_all();
    assert_eq!(released.len(), 3);
    assert!(released.contains(&Action::Pause));
    assert!(keyboard.ring_keys_down().is_empty());
    assert_eq!(keyboard.press(&bindings, "KeyA"), Some(Action::Ring { key: 7 }));
}

#[test]
fn a_key_rebound_while_held_releases_what_it_pressed() {
    let mut bindings = Bindings::ring_letters();
    let mut keyboard = Keyboard::new();
    assert_eq!(keyboard.press(&bindings, "KeyD"), Some(Action::Ring { key: 3 }));
    assert_eq!(keyboard.press(&bindings, "KeyP"), None);
    bindings.bind("KeyD", Action::Ring { key: 5 });
    bindings.bind("KeyP", Action::Pause);
    assert_eq!(keyboard.ring_keys_down(), [3]);
    assert_eq!(keyboard.release("KeyD"), Some(Action::Ring { key: 3 }));
    assert_eq!(
        keyboard.release("KeyP"),
        None,
        "a key that pressed nothing releases nothing"
    );
    assert_eq!(keyboard.press(&bindings, "KeyD"), Some(Action::Ring { key: 5 }));
    bindings.unbind("KeyD");
    assert_eq!(keyboard.release_all(), [Action::Ring { key: 5 }]);
}

proptest! {
    #[test]
    fn presses_and_releases_pair_up(events in proptest::collection::vec((0_usize..10, any::<bool>()), 0..60)) {
        const CODES: [&str; 10] = [
            "KeyW", "KeyE", "KeyD", "KeyC", "KeyX", "KeyZ", "KeyA", "KeyQ", "KeyP", "Escape",
        ];
        let bindings = Bindings::ring_letters();
        let mut keyboard = Keyboard::new();
        let mut held = 0_i32;
        for (code, is_press) in events {
            let code = CODES[code];
            let action = if is_press { keyboard.press(&bindings, code) } else { keyboard.release(code) };
            if action.is_some() {
                held += if is_press { 1 } else { -1 };
            }
            prop_assert!(held >= 0);
        }
        prop_assert_eq!(keyboard.release_all().len(), usize::try_from(held).unwrap());
    }
}
