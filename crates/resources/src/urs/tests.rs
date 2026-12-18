use std::io::{Cursor, Write};

use super::*;

fn neon() -> Description {
    let mut description = Description::new("neon", "Neon");
    description.author = "Ada".to_owned();
    description.version = "2.1".to_owned();
    description.license = Some("CC-BY-4.0".to_owned());
    let mut tap = Look::image("notes/tap.png");
    tap.frames = 4;
    tap.tint = Some(Rgb::new(255, 0, 128));
    description.parts.insert(Part::Tap, tap);
    description.parts.insert(Part::TapSound, Look::sound("sounds/tap.ogg"));
    description.hud.insert(Widget::Combo, Placement::at(Anchor::Top));
    description
}

fn packed(description: &Description, files: &[(&str, &[u8])]) -> Contents {
    let mut bytes = Cursor::new(Vec::new());
    write_archive(description, files.iter().copied(), &mut bytes).unwrap();
    read_archive(Cursor::new(bytes.into_inner()), Limits::default()).unwrap()
}

#[test]
fn packs_round_trip_and_say_what_they_provide() {
    let description = neon();
    let contents = packed(&description, &[("notes/tap.png", b"png"), ("sounds/tap.ogg", b"ogg")]);
    assert_eq!(contents.description, description);
    assert!(contents.check().is_empty());
    assert_eq!(contents.files.len(), 3);
    let provides: Vec<_> = description.pack().provides.into_iter().collect();
    assert_eq!(provides, [Component::Notes, Component::HitSounds, Component::Hud]);
    let text = serde_json::to_string(&description).unwrap();
    assert!(text.contains(r##""tint":"#FF0080""##) || text.contains(r##""tint":"#ff0080""##));
}

#[test]
fn unmarked_names_are_read_as_utf8_and_other_names_are_skipped() {
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let options = zip::write::SimpleFileOptions::default();
    zip.start_file(DESCRIPTION_FILE, options).unwrap();
    zip.write_all(&serde_json::to_vec(&neon()).unwrap()).unwrap();
    for name in ["QQQQQQ/tap.png", "ZZZZ.png"] {
        zip.start_file(name, options).unwrap();
        zip.write_all(b"png").unwrap();
    }
    let mut bytes = zip.finish().unwrap().into_inner();
    // The zip library writes ASCII names without the UTF-8 mark, so the names put in their place are unmarked: one
    // in UTF-8, as most tools write it, and one in GBK.
    for (placeholder, name) in [(&b"QQQQQQ"[..], "音符".as_bytes()), (b"ZZZZ", b"\xd2\xf4\xb7\xfb")] {
        let mut at = 0;
        while let Some(found) = bytes[at..].windows(name.len()).position(|window| window == placeholder) {
            bytes[at + found..at + found + name.len()].copy_from_slice(name);
            at += found + name.len();
        }
    }
    let contents = read_archive(Cursor::new(bytes), Limits::default()).unwrap();
    assert!(contents.files.contains("音符/tap.png"), "{:?}", contents.files);
    assert_eq!(contents.skipped.len(), 1);
    assert!(
        contents.check().contains(&Problem::Skipped {
            path: contents.skipped[0].clone()
        }),
        "{:?}",
        contents.check()
    );
}

#[test]
fn backslashes_separate_folders_and_clashing_files_are_refused() {
    let archive = |files: &[(&str, &[u8])]| {
        let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
        let options = zip::write::SimpleFileOptions::default();
        zip.start_file(DESCRIPTION_FILE, options).unwrap();
        zip.write_all(&serde_json::to_vec(&neon()).unwrap()).unwrap();
        for (name, bytes) in files {
            zip.start_file(*name, options).unwrap();
            zip.write_all(bytes).unwrap();
        }
        zip.finish().unwrap().into_inner()
    };
    let bytes = archive(&[("notes\\", b""), ("notes\\tap.png", b"png"), ("sounds/tap.ogg", b"ogg")]);
    let contents = read_archive(Cursor::new(bytes), Limits::default()).unwrap();
    assert!(contents.files.contains("notes/tap.png"));
    assert!(contents.check().is_empty());
    for (first, second) in [
        ("a\\b.png", "a/b.png"),
        ("Tap.png", "tap.PNG"),
        ("notes", "notes/x.png"),
    ] {
        let bytes = archive(&[(first, b""), (second, b"")]);
        assert!(
            matches!(
                read_archive(Cursor::new(bytes), Limits::default()),
                Err(PackError::ClashingFiles(..))
            ),
            "{first}, {second}"
        );
    }
}

#[test]
fn problems_name_the_part_or_widget() {
    let mut description = neon();
    description.format = FORMAT_VERSION + 1;
    description.name = String::new();
    description.parts.insert(Part::FlickSound, Look::image("x.png"));
    description.parts.get_mut(&Part::Tap).unwrap().anchor = [1.5, 0.0];
    let mut combo = Placement::at(Anchor::Top);
    combo.scale = 0.0;
    description.hud.insert(Widget::Combo, combo);
    description.theme = Some(Theme {
        blur: -1.0,
        ..Theme::default()
    });
    let contents = packed(&description, &[("notes/tap.png", b"png")]);
    assert_eq!(
        contents.check(),
        vec![
            Problem::Format {
                format: FORMAT_VERSION + 1
            },
            Problem::Name,
            Problem::Look { part: Part::Tap },
            Problem::MissingFile {
                path: "sounds/tap.ogg".to_owned()
            },
            Problem::MissingFile {
                path: "x.png".to_owned()
            },
            Problem::WrongKind { part: Part::FlickSound },
            Problem::Placement { widget: Widget::Combo },
            Problem::Theme,
        ]
    );
}

#[test]
fn copies_keep_the_credit() {
    let copy = neon().copy_as("neon-pink", "Neon Pink");
    assert_eq!(copy.id, "neon-pink");
    assert_eq!(copy.author, "Ada");
    assert_eq!(copy.license.as_deref(), Some("CC-BY-4.0"));
    assert_eq!(copy.based_on, "Neon 2.1 (neon)");
    assert!(copy.version.is_empty());
    let again = copy.copy_as("neon-pinker", "Pinker");
    assert_eq!(again.based_on, "Neon Pink (neon-pink), based on Neon 2.1 (neon)");
}

#[test]
fn widgets_land_on_any_screen() {
    let mut score = Placement::at(Anchor::TopRight);
    score.offset = [-0.05, 0.05];
    let [x, y] = score.position(1920.0, 1080.0);
    assert!((x - (1920.0 - 54.0)).abs() < 1e-9 && (y - 54.0).abs() < 1e-9);
    assert_eq!(Placement::at(Anchor::BottomLeft).position(100.0, 200.0), [0.0, 200.0]);
}

#[test]
fn bad_packs_and_paths_are_refused() {
    let mut bytes = Cursor::new(Vec::new());
    for name in ["", "pack.json", "../x", "a//b", "/abs", "a\\b"] {
        let result = write_archive(&neon(), [(name, b"".as_slice())], &mut bytes);
        assert!(matches!(result, Err(PackError::Path(_))), "{name}");
    }
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    zip.start_file("tap.png", zip::write::SimpleFileOptions::default())
        .unwrap();
    let empty = zip.finish().unwrap().into_inner();
    assert!(matches!(
        read_archive(Cursor::new(empty), Limits::default()),
        Err(PackError::NoDescription)
    ));
    let mut bytes = Cursor::new(Vec::new());
    write_archive(&neon(), [("a", b"1".as_slice()), ("b", b"2".as_slice())], &mut bytes).unwrap();
    let small = Limits {
        max_files: 2,
        max_total_size: 1 << 20,
    };
    assert!(matches!(
        read_archive(Cursor::new(bytes.into_inner()), small),
        Err(PackError::TooLarge)
    ));
}

#[test]
fn folders_are_passed_over_and_paths_that_leave_the_pack_are_skipped() {
    let options = zip::write::SimpleFileOptions::default();
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    zip.add_directory("notes/", options).unwrap();
    zip.start_file("notes/tap.png", options).unwrap();
    zip.write_all(b"png").unwrap();
    zip.start_file("../outside.png", options).unwrap();
    zip.write_all(b"png").unwrap();
    zip.start_file(DESCRIPTION_FILE, options).unwrap();
    zip.write_all(serde_json::to_string(&neon()).unwrap().as_bytes())
        .unwrap();
    let bytes = zip.finish().unwrap().into_inner();
    let contents = read_archive(Cursor::new(bytes.clone()), Limits::default()).unwrap();
    assert_eq!(
        contents.files.iter().map(String::as_str).collect::<Vec<_>>(),
        ["notes/tap.png", DESCRIPTION_FILE]
    );
    assert_eq!(contents.skipped, ["../outside.png"]);
    let skipped = Problem::Skipped {
        path: "../outside.png".into(),
    };
    assert!(contents.check().contains(&skipped));
    assert_eq!(
        skipped.to_string(),
        "../outside.png was left out because its path leaves the pack"
    );

    // The sizes of the files count, not how many there are.
    let tight = Limits {
        max_total_size: 4,
        ..Limits::default()
    };
    assert!(matches!(
        read_archive(Cursor::new(bytes), tight),
        Err(PackError::TooLarge)
    ));
}

#[test]
fn a_description_larger_than_the_limit_is_refused() {
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    zip.start_file(DESCRIPTION_FILE, zip::write::SimpleFileOptions::default())
        .unwrap();
    let padding = " ".repeat(usize::try_from(MAX_DESCRIPTION_SIZE).unwrap());
    zip.write_all(format!("{{}}{padding}").as_bytes()).unwrap();
    let bytes = zip.finish().unwrap().into_inner();
    let error = read_archive(Cursor::new(bytes), Limits::default()).unwrap_err();
    assert!(matches!(error, PackError::DescriptionSize));
    assert_eq!(
        error.to_string(),
        format!("pack.json is larger than {MAX_DESCRIPTION_SIZE} bytes")
    );
}
