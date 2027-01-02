use super::*;
use crate::phira;

#[test]
fn partial_multi_hit_packs_never_claim_all_notes() {
    let files = ["flick_mh.png", "flick.ogg", "info.yml", "unrelated.png"];
    let candidates = phira::assets(files);
    assert_eq!(candidates.len(), 2);
    assert_eq!(candidates[&Slot::note(Part::Flick, true)], "flick_mh.png");
    assert_eq!(candidates[&Slot::normal(Part::FlickSound)], "flick.ogg");
    for part in [Part::Tap, Part::Hold, Part::Drag, Part::Flick] {
        assert!(!candidates.contains_key(&Slot::normal(part)));
        assert_eq!(candidates.contains_key(&Slot::note(part, true)), part == Part::Flick);
    }
    assert!(phira::parts(files).contains(&crate::conversion::Part::Simultaneous));
    let all = phira::assets(phira::NOTE_IMAGES);
    assert_eq!(all.len(), 8);
    assert_eq!(all[&Slot::note(Part::Hold, true)], "hold_mh.png");
    assert_eq!(all[&Slot::normal(Part::Drag)], "drag.png");
}

#[test]
fn nested_conflicts_count_each_note_once_and_keep_unseen_choices() {
    let flick = Slot::note(Part::Flick, true);
    let counts = BTreeMap::from([(flick, 46), (Slot::normal(Part::Flick), 3)]);
    let mut preset = Mix::default();
    let notes = Scope::Component(Component::Notes);
    for (scope, id) in [
        (Scope::Part(Part::Flick), "blue"),
        (Scope::Variant(flick), "rose"),
        (Scope::Part(Part::Hold), "missing"),
        (Scope::Component(Component::Theme), "menu"),
        (Scope::Part(Part::TapSound), "sounds"),
    ] {
        preset.assign(scope, id, Decision::Keep, &counts).unwrap();
    }
    let before = preset.clone();
    let conflicts = preset.assign(notes, "stars", Decision::Ask, &counts).unwrap_err();
    assert_eq!(conflicts.affected, 49);
    assert_eq!(conflicts.settings.len(), 3);
    assert_eq!(preset, before);
    preset.assign(notes, "stars", Decision::Replace, &counts).unwrap();
    assert_eq!(preset.selected(Scope::Variant(flick)), Some("stars"));
    assert_eq!(preset.explicit(Scope::Part(Part::TapSound)), Some("sounds"));
    preset
        .assign(Scope::Whole, "night", Decision::Replace, &counts)
        .unwrap();
    assert_eq!(preset.selected(Scope::Variant(flick)), Some("night"));
    assert_eq!(preset.selected(Scope::Component(Component::Theme)), Some("menu"));
}

#[test]
fn matching_variant_under_a_conflicting_part_stays_pinned_and_is_not_counted() {
    let multi = Slot::note(Part::Flick, true);
    let counts = BTreeMap::from([(multi, 46), (Slot::normal(Part::Flick), 3)]);
    let notes = Scope::Component(Component::Notes);
    let flick = Scope::Part(Part::Flick);
    let mut preset = Mix::default();
    preset.assign(flick, "rose", Decision::Keep, &counts).unwrap();
    preset
        .assign(Scope::Variant(multi), "blue", Decision::Keep, &counts)
        .unwrap();
    let conflicts = preset.assign(notes, "blue", Decision::Ask, &counts).unwrap_err();
    assert_eq!(conflicts.settings, [flick]);
    assert_eq!(conflicts.affected, 3);
    preset.assign(notes, "blue", Decision::Replace, &counts).unwrap();
    assert_eq!(preset.explicit(Scope::Variant(multi)), Some("blue"));
    assert_eq!(preset.explicit(flick), None);
}

#[test]
fn an_old_preset_and_equal_explicit_choices_survive_a_round_trip() {
    let counts = BTreeMap::new();
    let mut preset: Mix = serde_json::from_str(r#"{"components":{"notes":"blue"}}"#).unwrap();
    let tap = Scope::Variant(Slot::normal(Part::Tap));
    preset.assign(tap, "blue", Decision::Ask, &counts).unwrap();
    let mut preset: Mix = serde_json::from_slice(&serde_json::to_vec(&preset).unwrap()).unwrap();
    preset.inherit(Scope::Component(Component::Notes));
    assert_eq!(preset.selected(tap), Some("blue"));
    preset.inherit(tap);
    assert_eq!(preset, Mix::default());
}

#[test]
fn resolve_only_the_requested_asset_and_keep_choices_across_reinstallation() {
    let slot = Slot::normal(Part::TapSound);
    let mut preset = Mix::default();
    preset
        .assign(Scope::Whole, "click", Decision::Ask, &BTreeMap::new())
        .unwrap();
    let chart = Priority::default();
    let player = Priority::whole(Prefer::Player);
    let valid = |pack: &str, id| {
        assert_eq!((pack, id), ("click", slot));
        Ok(())
    };
    let picked = preset.resolve(slot, Some(Ok(())), &chart, |_, _| panic!("unexpected player access"));
    assert_eq!(picked.choice.source, Source::Chart);
    assert_eq!(preset.resolve(slot, None, &chart, valid).choice.source, Source::Player);
    let broken = preset.resolve(slot, Some(Err(Problem::Invalid)), &chart, valid);
    assert_eq!(broken.choice.source, Source::Player);
    assert_eq!(broken.chart_problem, Some(Problem::Invalid));
    for issue in [
        Problem::Uninstalled,
        Problem::Missing,
        Problem::Invalid,
        Problem::Incompatible,
    ] {
        let fallback = preset.resolve(slot, Some(Ok(())), &player, |_, _| Err(issue));
        assert_eq!(fallback.choice.source, Source::Chart);
        assert_eq!(fallback.player_problem, Some(issue));
        let builtin = preset.resolve(slot, Some(Err(Problem::Missing)), &player, |_, _| Err(issue));
        assert_eq!(builtin.choice.source, Source::Default);
        assert_eq!(builtin.chart_problem, Some(Problem::Missing));
        assert_eq!(builtin.player_problem, Some(issue));
    }
    assert_eq!(
        preset
            .resolve(slot, Some(Ok(())), &player, valid)
            .choice
            .pack
            .as_deref(),
        Some("click")
    );
    let mut custom = Priority::default();
    custom.components.insert(Component::HitSounds, Prefer::Player);
    assert_eq!(
        preset.resolve(slot, Some(Ok(())), &custom, valid).choice.source,
        Source::Player
    );
    assert_eq!(
        preset
            .resolve(Slot::normal(Part::Hold), Some(Ok(())), &custom, valid)
            .choice
            .source,
        Source::Chart
    );
}

#[test]
fn conflict_uses_distinct_notes_when_multiple_art_layers_change() {
    let tap = Slot::normal(Part::Tap);
    let multi = Slot::note(Part::Tap, true);
    let ex = Slot {
        variant: Variant::Ex,
        ..tap
    };
    let mut uses = Counts::default();
    uses.record(&[tap], 3);
    uses.record(&[tap, ex, ex], 2);
    uses.record(&[multi, ex], 4);
    uses.record(&[multi, ex], 1);
    uses.record(&[], 99);
    assert_eq!(uses.uses(Scope::Variant(tap)), 5);
    assert_eq!(uses.uses(Scope::Variant(ex)), 7);
    assert_eq!(uses.totals()[&ex], 7);
    assert_eq!(uses.uses(Scope::Part(Part::Tap)), 10);

    let mut mix = Mix::whole("A");
    for slot in [tap, ex] {
        mix.assign(Scope::Variant(slot), "B", Decision::Keep, &uses).unwrap();
    }
    let before = mix.clone();
    let target = Scope::Component(Component::Notes);
    let conflict = mix.assign(target, "C", Decision::Ask, &uses).unwrap_err();
    assert_eq!(conflict.affected, 10);
    assert_eq!(conflict.settings.len(), 2);
    assert_eq!(mix, before);
    mix.assign(Scope::Variant(ex), "C", Decision::Keep, &uses).unwrap();
    assert_eq!(mix.conflicts(target, "C", &uses).affected, 5);
}

#[test]
fn legacy_part_names_round_trip_without_adding_layers_to_the_conversion_api() {
    use crate::conversion::Playfield;
    for field in [Playfield::Falling, Playfield::Ring] {
        for &standard in field.needs() {
            let part = Part::from(standard);
            assert_eq!(part.standard(), Some(standard));
            assert_eq!(part.component(), standard.component());
            assert_eq!(part.is_sound(), standard.is_sound());
            assert_eq!(
                serde_json::to_value(part).unwrap(),
                serde_json::to_value(standard).unwrap()
            );
        }
    }
    for part in Part::FAN_BANDS
        .into_iter()
        .chain(Part::TOUCH_HOLD_CORNERS)
        .chain([Part::TouchPoint, Part::TouchHoldBorder])
    {
        let value = serde_json::to_value(part).unwrap();
        assert!(serde_json::from_value::<crate::conversion::Part>(value.clone()).is_err());
        assert_eq!(serde_json::from_value::<Part>(value).unwrap(), part);
        assert_eq!(part.standard(), None);
    }
}

#[test]
fn saved_mixes_keep_standard_and_player_only_names_in_the_same_profile() {
    let saved = serde_json::json!({
        "parts": { "touch": "legacy", "touch_hold_top": "corner" },
        "variants": { "fan11": { "simultaneous": "stripe" } }
    });
    let decoded: Mix = serde_json::from_value(saved.clone()).unwrap();
    assert_eq!(
        decoded.selected(Scope::Variant(Slot::normal(Part::Touch))),
        Some("legacy")
    );
    assert_eq!(decoded.explicit(Scope::Part(Part::TouchHoldTop)), Some("corner"));
    assert_eq!(
        decoded.selected(Scope::Variant(Slot::note(Part::Fan11, true))),
        Some("stripe")
    );
    assert_eq!(serde_json::to_value(decoded).unwrap(), saved);
}
