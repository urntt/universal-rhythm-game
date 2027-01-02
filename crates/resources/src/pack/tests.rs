use std::io::{Cursor, Write};

use super::*;
use crate::mix::Variant;

fn files(input: &[(&str, &str)]) -> Result<Pack, Error> {
    Pack::from_files(
        input
            .iter()
            .map(|(k, v)| ((*k).to_owned(), v.as_bytes().to_vec()))
            .collect(),
    )
}

fn archive(input: &[(&str, &str)]) -> Cursor<Vec<u8>> {
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for &(name, value) in input {
        zip.start_file(name, zip::write::SimpleFileOptions::default()).unwrap();
        zip.write_all(value.as_bytes()).unwrap();
    }
    Cursor::new(zip.finish().unwrap().into_inner())
}

const INFO: &str = "name: Mist\nauthor: Test\nhitFx: [2, 3]\nholdAtlas: [2, 3]\nholdAtlasMH: [4, 5]\n";

#[test]
fn wrapped_phira_pack_and_selected_files_read_only_provided_play_assets() {
    let input = [
        ("Mist/info.yml", INFO),
        ("Mist/flick_mh.png", "pink"),
        ("Mist/flick.ogg", "sound"),
        ("Mist/ending.ogg", "result"),
        ("Mist/hit_fx.png", ""),
        ("Mist/../click.png", "bad"),
        ("Mist/program.js", "unused"),
        ("__MACOSX/info.yml", "ignored"),
        ("click.png", "other folder"),
    ];
    for pack in [Pack::read(archive(&input)).unwrap(), files(&input).unwrap()] {
        assert_eq!(pack.metadata.format, Format::Phira);
        assert_eq!(pack.metadata.author, "Test");
        assert_eq!(pack.phira.as_ref().unwrap().hold_atlas_mh, [4, 5]);
        assert_eq!(pack.skipped, 1);
        assert_eq!(pack.files.len(), 2);
        assert_eq!(pack.slots().count(), 3);
        assert_eq!(pack.asset(Slot::normal(Part::HitEffect)), Err(Problem::Invalid));
        assert_eq!(pack.asset(Slot::normal(Part::Tap)), Err(Problem::Missing));
        assert_eq!(pack.asset(Slot::normal(Part::Flick)), Err(Problem::Missing));
        assert_eq!(pack.asset(Slot::note(Part::Flick, true)).unwrap().1, b"pink");
        assert_eq!(pack.asset(Slot::normal(Part::FlickSound)).unwrap().1, b"sound");
    }
}

#[test]
fn urs_keeps_valid_images_when_another_part_is_invalid_or_missing() {
    let mut d = urs::Description::new("iris", "Iris");
    d.license = Some("CC0-1.0".to_owned());
    let mut look = Look::image("notes/tap.png");
    look.anchor = [0.25, 0.875];
    look.frames = 5;
    d.parts.insert(crate::conversion::Part::Tap, look.clone());
    d.parts.insert(crate::conversion::Part::Drag, look.clone());
    d.parts.insert(crate::conversion::Part::Slide, Look::image("lost.png"));
    d.parts.insert(crate::conversion::Part::FlickSound, look.clone());
    d.parts.insert(crate::conversion::Part::Ring, Look::image("../bad.png"));
    let mut bytes = Cursor::new(Vec::new());
    urs::write_archive(&d, [("notes/tap.png", b"content")], &mut bytes).unwrap();
    let pack = Pack::read(Cursor::new(bytes.into_inner())).unwrap();
    assert_eq!(pack.metadata.license.as_deref(), Some("CC0-1.0"));
    assert_eq!(pack.metadata.format, Format::Urs);
    assert_eq!(pack.files.len(), 1);
    for part in [Part::Tap, Part::Drag] {
        let (image, bytes) = pack.asset(Slot::normal(part)).unwrap();
        assert_eq!(image.look, look);
        assert_eq!(bytes, b"content");
    }
    assert_eq!(pack.asset(Slot::normal(Part::Slide)), Err(Problem::Missing));
    assert_eq!(pack.asset(Slot::normal(Part::FlickSound)), Err(Problem::Invalid));
    assert_eq!(pack.asset(Slot::normal(Part::Ring)), Err(Problem::Invalid));
}

#[test]
fn majdata_distinguishes_heads_arrows_and_individual_grades() {
    let pack = files(&[
        ("Pale\\TapSkins\\tap_each.PNG", "tap"),
        ("Pale/SlideSkins/slide.png", "arrow"),
        ("Pale/StarSkins/star.png", "star"),
        ("Pale/HoldSkins/hold.png", "hold"),
        ("Pale/JudgeTextSkins/judge_text_cPerfect.png", "cp"),
        ("Pale/SubBackgourd.png", "menu"),
    ])
    .unwrap();
    assert_eq!(pack.metadata.format, Format::Majdata);
    assert_eq!(pack.metadata.name, "Pale");
    assert_eq!(pack.slots().count(), 5);
    assert_eq!(pack.asset(Slot::note(Part::Tap, true)).unwrap().1, b"tap");
    assert_eq!(pack.asset(Slot::normal(Part::SlidePath)).unwrap().1, b"arrow");
    assert_eq!(pack.asset(Slot::normal(Part::Slide)).unwrap().1, b"star");
    assert_eq!(pack.asset(Slot::normal(Part::Hold)).unwrap().0.borders, [58.0, 58.0]);
    let slot = Slot {
        part: Part::JudgementText,
        variant: Variant::CriticalPerfect,
    };
    assert_eq!(pack.asset(slot).unwrap().1, b"cp");
}

#[test]
fn astro_skin_keeps_ppu_borders_pivots_and_default_paths_separate() {
    let manifest = r#"{
        "name":"Cloud","designer":"D",
        "hold":{"path":"images/middle.png","ppu":125,"pivot_x":0.2,"pivot_y":0.75,"top":12,"bottom":14},
        "tap":{"path":"../bad.png"},"tap_each":{"ppu":0},"star":{"path":"missing.png"}
    }"#;
    let pack = Pack::read(archive(&[
        ("Cloud/skin.json", manifest),
        ("Cloud/images/middle.png", "hold"),
        ("Cloud/arrow_break.png", "arrow"),
        ("Cloud/tap.png", "unused"),
        ("Cloud/ring.png", "ring"),
    ]))
    .unwrap();
    assert_eq!(pack.metadata.format, Format::AstroDx);
    assert_eq!(pack.metadata.author, "D");
    let hold = pack.asset(Slot::normal(Part::Hold)).unwrap().0;
    assert_eq!(hold.borders, [12.0, 14.0]);
    assert_eq!(hold.look.anchor, [0.2, 0.25]);
    assert_eq!(hold.pixels_per_unit, Some(125.0));
    assert_eq!(
        pack.asset(Slot::normal(Part::Ring)).unwrap().0.pixels_per_unit,
        Some(115.0)
    );
    assert_eq!(pack.asset(Slot::normal(Part::Tap)), Err(Problem::Invalid));
    assert_eq!(pack.asset(Slot::note(Part::Tap, true)), Err(Problem::Invalid));
    assert_eq!(pack.asset(Slot::normal(Part::Slide)), Err(Problem::Missing));
    let arrow = Slot {
        part: Part::SlidePath,
        variant: Variant::Break,
    };
    assert_eq!(pack.asset(arrow).unwrap().1, b"arrow");
}

#[test]
fn ambiguous_or_invalid_packs_do_not_merge_sibling_assets() {
    assert!(matches!(
        files(&[("x/info.yml", INFO), ("y/skin.json", "{}")]),
        Err(Error::Multiple)
    ));
    assert!(matches!(
        files(&[("a/TapSkins/tap.png", "a"), ("b/outline.png", "b")]),
        Err(Error::Multiple)
    ));
    assert!(matches!(files(&[("info.yml", "abc")]), Err(Error::Phira(_))));
    assert!(matches!(files(&[("x/y/info.yml", INFO)]), Err(Error::Unknown)));
    assert!(matches!(files(&[("chart.json", "{}")]), Err(Error::Unknown)));
    assert!(matches!(
        files(&[("pack.json", r#"{"name":"x","id":"x","format":9999}"#)]),
        Err(Error::Description)
    ));
    let clash = [("skin.json", "{}"), ("Tap.png", "a"), ("tap.png", "b")];
    for result in [files(&clash), Pack::read(archive(&clash))] {
        assert!(matches!(result, Err(Error::Archive(PackError::ClashingFiles(_, _)))));
    }
    let big = " ".repeat(MAX_DESCRIPTION_SIZE as usize + 1);
    for result in [files(&[("info.yml", &big)]), Pack::read(archive(&[("info.yml", &big)]))] {
        assert!(matches!(result, Err(Error::Archive(PackError::TooLarge))));
    }
}

#[test]
fn selected_files_cannot_bypass_the_limits_or_folded_name_check() {
    let mut index = Index::default();
    let limits = Limits {
        max_files: 3,
        max_total_size: 12,
    };
    index.add(limits, 0, "a", 7, true).unwrap();
    index.add(limits, 1, "link", 5, false).unwrap();
    assert_eq!(index.skipped, ["link"]);
    assert!(matches!(index.add(limits, 2, "b", 1, true), Err(PackError::TooLarge)));
    assert!(matches!(index.add(limits, 3, "c", 0, true), Err(PackError::TooLarge)));
    let duplicate = [("skin.json", "{}"), ("a/b.png", "one"), ("a\\b.png", "two")];
    assert!(matches!(
        files(&duplicate),
        Err(Error::Archive(PackError::ClashingFiles(_, _)))
    ));
}

fn collect(folder: &str, input: &[(&str, &str)]) -> (Vec<String>, Vec<u8>) {
    let listing = input.iter().map(|(name, data)| ((*name).to_owned(), data.len() as u64));
    let mut copy = Folder::new(folder, listing).unwrap();
    let mut requested = Vec::new();
    while let Some(index) = copy.next_file() {
        let (name, bytes) = input[index];
        requested.push(name.to_owned());
        copy.append(bytes.as_bytes()).unwrap();
    }
    (requested, copy.finish().unwrap())
}

#[test]
fn the_portable_copy_reads_only_selected_media_and_attribution_in_stable_order() {
    let mut entries = [
        ("click.png", "solo"),
        ("info.yml", INFO),
        ("flick_mh.png", "multi"),
        ("flick.ogg", "sound"),
        ("LICENSE.txt", "CC BY"),
        ("editor.psd", "private"),
        ("photo.png", "unrelated"),
        ("draft/credits.txt", "unrelated"),
        ("../drag.png", "out of bounds"),
        ("hold\\bad.png", "backslash"),
    ];
    let (requests, first) = collect("Work", &entries);
    assert_eq!(
        requests,
        ["info.yml", "LICENSE.txt", "click.png", "flick.ogg", "flick_mh.png"]
    );
    entries.reverse();
    assert_eq!(collect("Elsewhere", &entries).1, first);
    let skin = Pack::read(Cursor::new(first)).unwrap();
    assert_eq!(skin.asset(Slot::note(Part::Flick, true)).unwrap().1, b"multi");
    assert_eq!(skin.metadata.name, "Mist");
    let nested = [
        ("Work/info.yml", INFO),
        ("Work/flick.ogg", "sound"),
        ("Work/credits.md", "author"),
        ("click.png", "unrelated"),
    ];
    assert_eq!(
        collect("Parent", &nested).0,
        ["Work/info.yml", "Work/credits.md", "Work/flick.ogg"]
    );
}

#[test]
fn manifestless_folders_keep_only_the_skin_name_and_match_their_wrapped_form() {
    let entries = [("TapSkins/tap_each.PNG", "dual"), ("other.png", "ignored")];
    let (requests, first) = collect("Pale", &entries);
    assert_eq!(requests, ["TapSkins/tap_each.PNG"]);
    assert_eq!(collect("Parent", &[("Pale/TapSkins/tap_each.PNG", "dual")]).1, first);
    let skin = Pack::read(Cursor::new(first)).unwrap();
    assert_eq!(skin.metadata.name, "Pale");
    assert_eq!(skin.asset(Slot::note(Part::Tap, true)).unwrap().1, b"dual");
}

#[test]
fn a_manifest_cannot_request_unrelated_documents_or_parent_paths_from_a_folder() {
    let mut desc = urs::Description::new("iris", "Iris");
    desc.parts
        .insert(crate::conversion::Part::Tap, Look::image("files/icon.png"));
    desc.parts
        .insert(crate::conversion::Part::Hold, Look::image("notes.txt"));
    desc.parts
        .insert(crate::conversion::Part::Drag, Look::image("../photo.png"));
    let text = serde_json::to_string(&desc).unwrap();
    let (requests, data) = collect(
        "Iris",
        &[
            ("pack.json", &text),
            ("files/icon.png", "tap"),
            ("notes.txt", "private"),
            ("../photo.png", "unrelated"),
        ],
    );
    assert_eq!(requests, ["pack.json", "files/icon.png"]);
    assert_eq!(Pack::read(Cursor::new(data)).unwrap().metadata.format, Format::Urs);
    let (requests, _) = collect(
        "Astro",
        &[
            (
                "skin.json",
                r#"{"name":"Mist","designer":"A","tap":{"path":"notes.txt"}}"#,
            ),
            ("notes.txt", "personal"),
            ("ring.png", "frame"),
        ],
    );
    assert_eq!(requests, ["skin.json", "ring.png"]);
}

#[test]
fn incomplete_and_oversized_folders_stop_before_the_next_read() {
    let layout = |n| {
        [
            ("info.yml".into(), INFO.len() as u64),
            ("click.png".into(), n),
            ("notes.txt".into(), u64::MAX),
        ]
    };
    let mut large = Folder::new("Sample", layout(MAX_ASSET_SIZE + 1)).unwrap();
    assert_eq!(large.next_file(), Some(0));
    assert!(matches!(
        large.append(INFO.as_bytes()),
        Err(Error::Archive(PackError::TooLarge))
    ));
    let mut small = Folder::new("Sample", layout(5)).unwrap();
    assert!(matches!(small.append(b""), Err(Error::Incomplete)));
    let mut copy = Folder::new("Sample", layout(5)).unwrap();
    copy.append(INFO.as_bytes()).unwrap();
    assert_eq!(copy.next_file(), Some(1));
    assert!(matches!(copy.finish(), Err(Error::Incomplete)));
    let clashing = [("info.yml".into(), 0), ("INFO.yml".into(), 0)];
    assert!(matches!(
        Folder::new("S", clashing),
        Err(Error::Archive(PackError::ClashingFiles(_, _)))
    ));
    let unsafe_label = [("TapSkins/tap.png".into(), 1)];
    assert!(matches!(Folder::new("../Data", unsafe_label), Err(Error::Description)));
}

#[test]
fn majdata_ex_and_break_ex_share_one_mask_without_charging_twice() {
    let pack = files(&[("TapSkins/tap_ex.png", "white")]).unwrap();
    let ex = Slot {
        part: Part::Tap,
        variant: Variant::Ex,
    };
    let bx = Slot {
        variant: Variant::BreakEx,
        ..ex
    };
    assert_eq!(pack.encoded_size(), 5);
    assert!(std::sync::Arc::ptr_eq(
        pack.shared_asset(ex).unwrap().1,
        pack.shared_asset(bx).unwrap().1
    ));
    assert_eq!(pack.asset(Slot::normal(Part::Tap)), Err(Problem::Missing));
}

#[test]
fn hold_states_and_mines_do_not_collide_across_majdata_and_astro_layouts() {
    let maj = files(&[
        ("HoldSkins/hold_off.png", "released"),
        ("HoldSkins/hold_each_on.png", "pressed"),
        ("TapSkins/tap_mine.png", "avoid"),
        ("StarSkins/star_break_double_mine.png", "head"),
        ("StarSkins/star_ex_double.png", "layer"),
    ])
    .unwrap();
    let astro = files(&[
        (
            "skin.json",
            r#"{"hold_each_active":{"path":"mine.png","top":21,"bottom":11}}"#,
        ),
        ("mine.png", "pressed"),
        ("tap_mine.png", "avoid"),
        ("hold_mine_active.png", "mine hold"),
        ("arrow_mine.png", "undeclared"),
    ])
    .unwrap();
    let each = Slot::note(Part::Hold, true);
    let active = each.held().unwrap();
    assert_eq!(active.resting(), Some(each));
    let mine = Slot {
        part: Part::Tap,
        variant: Variant::Mine,
    };
    assert_eq!(mine.held(), None);
    for pack in [&maj, &astro] {
        assert_eq!(pack.asset(active).unwrap().1, b"pressed");
        assert_eq!(pack.asset(mine).unwrap().1, b"avoid");
        assert_eq!(pack.asset(each), Err(Problem::Missing));
    }
    assert_eq!(maj.asset(active).unwrap().0.borders, [58.0; 2]);
    assert_eq!(astro.asset(active).unwrap().0.borders, [21.0, 11.0]);
    assert_eq!(
        astro.asset(Slot {
            part: Part::SlidePath,
            ..mine
        }),
        Err(Problem::Missing)
    );
    assert_eq!(
        maj.asset(Slot {
            part: Part::Hold,
            variant: Variant::Released
        })
        .unwrap()
        .1,
        b"released"
    );
    let star = |variant| Slot {
        part: Part::Slide,
        variant,
    };
    assert_eq!(maj.asset(star(Variant::DoubleBreakMine)).unwrap().1, b"head");
    for variant in [Variant::DoubleEx, Variant::DoubleBreakEx] {
        assert_eq!(maj.asset(star(variant)).unwrap().1, b"layer");
    }
}

#[test]
fn touch_corners_points_and_borders_keep_their_source_and_orientation() {
    let maj = files(&[
        ("TouchSkins/touch_break_point_mine.png", "point"),
        ("TouchHoldSkins/touchhold_0.png", "top"),
        ("TouchHoldSkins/touchhold_3.png", "left"),
        ("TouchHoldSkins/touchhold_break_mine_2.png", "bottom"),
        ("TouchHoldSkins/touchhold_break_border.png", "border"),
    ])
    .unwrap();
    let astro = files(&[
        ("skin.json", r#"{"touch_hold_break":{"path":"rare.png","ppu":144}}"#),
        ("touch_hold_tr.png", "top"),
        ("touch_hold_tl.png", "left"),
        ("rare.png", "rare"),
        ("touch_hold_break_bg.png", "border"),
    ])
    .unwrap();
    for pack in [&maj, &astro] {
        assert_eq!(pack.asset(Slot::normal(Part::TouchHoldTop)).unwrap().1, b"top");
        assert_eq!(pack.asset(Slot::normal(Part::TouchHoldLeft)).unwrap().1, b"left");
        assert_eq!(pack.asset(Slot::normal(Part::TouchHoldBottom)), Err(Problem::Missing));
        let border = Slot {
            part: Part::TouchHoldBorder,
            variant: Variant::Break,
        };
        assert_eq!(pack.asset(border).unwrap().1, b"border");
    }
    for part in Part::TOUCH_HOLD_CORNERS {
        let (sprite, data) = astro
            .asset(Slot {
                part,
                variant: Variant::Break,
            })
            .unwrap();
        assert_eq!(data, b"rare");
        assert_eq!(sprite.pixels_per_unit, Some(144.0));
    }
    let mine = |part| {
        maj.asset(Slot {
            part,
            variant: Variant::BreakMine,
        })
        .unwrap()
        .1
    };
    assert_eq!(mine(Part::TouchPoint), b"point");
    assert_eq!(mine(Part::TouchHoldBottom), b"bottom");
}

#[test]
fn all_eleven_fan_bands_use_zero_based_paths_and_independent_modifiers() {
    let variants = [
        ("", Variant::Normal),
        ("_each", Variant::Simultaneous),
        ("_break", Variant::Break),
        ("_mine", Variant::Mine),
        ("_break_mine", Variant::BreakMine),
    ];
    let mut input = Vec::new();
    for (suffix, _) in variants {
        for index in 0..11 {
            let path = format!("case/WifiSkins/wifi{suffix}_{index}.png");
            input.push((path.clone(), path.into_bytes()));
        }
    }
    input.push(("case/WifiSkins/wifi_11.png".into(), vec![0]));
    let pack = Pack::from_files(input).unwrap();
    assert_eq!(pack.slots().count(), 55);
    for (suffix, variant) in variants {
        for (index, part) in Part::FAN_BANDS.into_iter().enumerate() {
            let (_, data) = pack.asset(Slot { part, variant }).unwrap();
            assert_eq!(data, format!("case/WifiSkins/wifi{suffix}_{index}.png").as_bytes());
        }
    }
}

#[test]
fn touch_borders_preserve_each_and_mine_specific_file_names_and_alternate_spelling() {
    let three = Slot {
        part: Part::TouchThird,
        variant: Variant::Mine,
    };
    let each = Slot::note(Part::TouchSecond, true);
    let custom = files(&[
        ("TouchSkins/touch_border_2_each.png", "each"),
        ("TouchSkins/touch_mine_border_3_mine.png", "dev"),
        ("TouchSkins/touch_mine_border_3.png", "short"),
    ])
    .unwrap();
    assert_eq!(custom.asset(each).unwrap().1, b"each");
    assert_eq!(custom.asset(three).unwrap().1, b"dev");
    let alt = files(&[("TouchSkins/touch_mine_border_3.png", "short")]).unwrap();
    assert_eq!(alt.asset(three).unwrap().1, b"short");
    let shared = files(&[("skin.json", "{}"), ("touch_stack.png", "same")]).unwrap();
    for part in Part::TOUCH_LAYERS {
        assert_eq!(shared.asset(Slot::normal(part)).unwrap().1, b"same");
    }
}

#[test]
fn majdata_keeps_break_points_timing_and_shine_in_the_text_component() {
    let pack = files(&[
        ("JudgeTextSkins/judge_text_break_2600.png", "score"),
        ("JudgeTextSkins/judge_text_break_2600_shine.png", "shine"),
        ("JudgeTextSkins/judge_text_break_2550_fast.png", "early"),
        ("JudgeTextSkins/judge_text_break_1250_late.png", "late"),
        ("JudgeTextSkins/judge_text_break_0.png", "zero"),
        ("JudgeTextSkins/judge_text_break_0_late.png", "unused"),
        ("JudgeTextSkins/judge_text_cPerfect_break.png", "cp shine"),
        ("JudgeTextSkins/judge_text_perfect_break.png", "perfect shine"),
        ("JudgeTextSkins/judge_text_good_fast.png", "good fast"),
        ("JudgeTextSkins/judge_text_cPerfect_late.png", "cp late"),
    ])
    .unwrap();
    let expected = [
        (Part::Break2600, Variant::Normal, "score"),
        (Part::Break2600, Variant::Shine, "shine"),
        (Part::Break2550, Variant::Fast, "early"),
        (Part::Break1250, Variant::Late, "late"),
        (Part::Break0, Variant::Normal, "zero"),
        (Part::JudgementText, Variant::CriticalPerfectShine, "cp shine"),
        (Part::JudgementText, Variant::PerfectShine, "perfect shine"),
        (Part::JudgementText, Variant::GoodFast, "good fast"),
        (Part::JudgementText, Variant::CriticalPerfectLate, "cp late"),
    ];
    assert_eq!(pack.slots().count(), expected.len());
    for (part, variant, payload) in expected {
        assert_eq!(part.component(), crate::skin::Component::JudgementText);
        assert_eq!(pack.asset(Slot { part, variant }).unwrap().1, payload.as_bytes());
    }
}
