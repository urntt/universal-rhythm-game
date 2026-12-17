use std::io::{Cursor, Write};

use serde_json::json;

use super::*;
use crate::notes::Problem as NoteProblem;

fn presentation() -> Template {
    serde_json::from_value(json!({
        "name": "Flash",
        "params": [
            {"name": "image", "kind": {"type": "texture", "default": "art/flash.png"}},
            {"name": "sound", "kind": {"type": "sound", "default": "sfx/boom.ogg"}}
        ],
        "content": {"image": {"$param": "image"}, "sound": {"$param": "sound"}}
    }))
    .unwrap()
}

fn round_trip(description: &Description, files: &[(&str, &[u8])]) -> Contents {
    let mut bytes = Cursor::new(Vec::new());
    write_archive(description, files.iter().copied(), &mut bytes).unwrap();
    read_archive(Cursor::new(bytes.into_inner()), UnpackLimits::default()).unwrap()
}

#[test]
fn every_kind_of_item_round_trips() {
    let mut note = NoteTemplate::new("Swipe");
    note.steps.push(crate::notes::Step {
        at: 0.0,
        interaction: crate::notes::Interaction::Press,
        after: Vec::new(),
    });
    note.scoring = urg_gameplay::compound::Note::new(note.stage_count());
    for item in [
        Item::Presentation(presentation()),
        Item::Note(note),
        Item::Clip(Clip::default()),
    ] {
        let mut description = Description::new("id", "Name", item);
        description.author = "Someone".to_owned();
        description.license = Some("CC0-1.0".to_owned());
        let contents = round_trip(&description, &[("art/flash.png", b"png"), ("sfx/boom.ogg", b"ogg")]);
        assert_eq!(contents.description, description);
        assert!(contents.check().is_empty(), "{:?}", contents.check());
    }
}

#[test]
fn missing_files_and_item_problems_are_listed() {
    let mut description = Description::new(" ", "Flash", Item::Presentation(presentation()));
    description.format = FORMAT_VERSION + 1;
    let contents = round_trip(&description, &[("art/flash.png", b"png")]);
    assert_eq!(
        contents.check(),
        [
            Problem::Format {
                format: FORMAT_VERSION + 1
            },
            Problem::Name,
            Problem::MissingFile {
                path: "sfx/boom.ogg".to_owned()
            },
        ]
    );
    let empty = Description::new("id", "Empty", Item::Note(NoteTemplate::new("Empty")));
    let problems = round_trip(&empty, &[]).check();
    assert!(problems.contains(&Problem::Note {
        problem: NoteProblem::StepCount
    }));
}

#[test]
fn bad_paths_are_not_written() {
    let description = Description::new("id", "Name", Item::Clip(Clip::default()));
    for name in [DESCRIPTION_FILE, "../up.png", "/root.png", "a\\b.png", "a//b.png", ""] {
        let result = write_archive(&description, [(name, b"x".as_slice())], Cursor::new(Vec::new()));
        assert!(matches!(result, Err(UrtError::Path(_))), "{name:?}");
    }
}

#[test]
fn archives_without_or_with_bad_descriptions_are_refused() {
    let archive = |files: &[(&str, &[u8])]| {
        let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
        for (name, bytes) in files {
            zip.start_file(*name, zip::write::SimpleFileOptions::default()).unwrap();
            zip.write_all(bytes).unwrap();
        }
        zip.finish().unwrap().into_inner()
    };
    let read = |bytes: Vec<u8>| read_archive(Cursor::new(bytes), UnpackLimits::default());
    assert!(matches!(
        read(archive(&[("a.png", b"x")])),
        Err(UrtError::NoDescription)
    ));
    assert!(matches!(
        read(archive(&[(DESCRIPTION_FILE, b"{}")])),
        Err(UrtError::Description(_))
    ));
    assert!(matches!(read(archive(&[("../evil", b"x")])), Err(UrtError::Archive(_))));
    let large = vec![b' '; MAX_DESCRIPTION_SIZE as usize + 1];
    assert!(matches!(
        read(archive(&[(DESCRIPTION_FILE, &large)])),
        Err(UrtError::DescriptionSize)
    ));
    assert!(matches!(read(b"not a zip".to_vec()), Err(UrtError::Archive(_))));
}

#[test]
fn the_item_is_tagged_by_kind() {
    let description = Description::new("id", "Name", Item::Clip(Clip::default()));
    let value = serde_json::to_value(&description).unwrap();
    assert_eq!(value["item"]["kind"], "clip");
    assert!(value["item"]["body"].is_object());
}
