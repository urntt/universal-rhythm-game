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
    d.parts.insert(Part::Tap, look.clone());
    d.parts.insert(Part::Drag, look.clone());
    d.parts.insert(Part::Slide, Look::image("lost.png"));
    d.parts.insert(Part::FlickSound, look.clone());
    d.parts.insert(Part::Ring, Look::image("../bad.png"));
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
