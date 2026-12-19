//! Shared package rules. Exercise the actual readers and writers, including their different error policies.

use std::io::{Cursor, Write};

use urg_editor::{clipboard::Clip, urt};
use urg_plugin::package as urp;
use urg_resources::urs;
use urg_urc::package as urc;
use zip::write::SimpleFileOptions;

fn template() -> urt::Description {
    urt::Description::new("clip", "Clip", urt::Item::Clip(Clip::default()))
}

fn skin() -> urs::Description {
    urs::Description::new("neon", "Neon")
}

/// All four readers see exactly the same bytes. None of the descriptions refers to the extra test files.
fn archive(names: &[&str], link: Option<&str>) -> Vec<u8> {
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let options = SimpleFileOptions::default();
    for (name, data) in [
        (urc::DOCUMENT_FILE, br#"{"format":"urc","version":"0.1"}"#.to_vec()),
        (
            urp::MANIFEST_FILE,
            br#"{"id":"pad","version":"1.0.0","entries":[]}"#.to_vec(),
        ),
        (urs::DESCRIPTION_FILE, serde_json::to_vec(&skin()).unwrap()),
        (urt::DESCRIPTION_FILE, serde_json::to_vec(&template()).unwrap()),
    ] {
        zip.start_file(name, options).unwrap();
        zip.write_all(&data).unwrap();
    }
    for &name in names {
        zip.start_file(name, options).unwrap();
        zip.write_all(b"data").unwrap();
    }
    if let Some(name) = link {
        zip.add_symlink(name, "asset", options).unwrap();
    }
    zip.finish().unwrap().into_inner()
}

#[test]
fn readers_agree_on_separators_case_and_file_directory_collisions() {
    let bytes = archive(&["音符\\tap.png", "audio", "audio.ogg", "art/style"], None);
    let source = || Cursor::new(&bytes);
    let names = urc::ArchiveFiles::open(source(), Default::default()).unwrap().names();
    assert!(names.contains(&"音符/tap.png".to_owned()));
    let expected = names.into_iter().collect::<std::collections::BTreeSet<_>>();
    assert_eq!(urt::read_archive(source(), Default::default()).unwrap().files, expected);
    assert_eq!(urs::read_archive(source(), Default::default()).unwrap().files, expected);
    assert_eq!(urp::read_archive(source(), Default::default()).unwrap().files, expected);

    for names in [
        ["音符\\Tap.png", "音符/tap.png"],
        ["FoO", "foo/bar"],
        ["Mix/音.ogg", "MIX"],
        ["NOTES", "notes"],
    ] {
        let bytes = archive(&names, None);
        let source = || Cursor::new(&bytes);
        assert!(urc::read_archive(source(), Default::default()).is_err());
        assert!(urt::read_archive(source(), Default::default()).is_err());
        assert!(urs::read_archive(source(), Default::default()).is_err());
        assert!(urp::read_archive(source(), Default::default()).is_err());
    }
}

#[test]
fn links_and_nonportable_paths_are_not_listed_as_usable_files() {
    for (names, link) in [
        (vec![], Some("shortcut")),
        (vec!["nested/c:/file"], None),
        (vec!["bad\0name"], None),
    ] {
        let bytes = archive(&names, link);
        let source = || Cursor::new(&bytes);
        let plugin = urp::read_archive(source(), Default::default()).unwrap();
        let pack = urs::read_archive(source(), Default::default()).unwrap();
        assert_eq!(plugin.skipped.len(), 1, "{names:?} {link:?}");
        assert_eq!(pack.skipped, plugin.skipped);
        assert_eq!(plugin.files.len(), 4);
        assert_eq!(pack.files, plugin.files);
        assert!(urc::read_archive(source(), Default::default()).is_err());
        assert!(urt::read_archive(source(), Default::default()).is_err());
    }
}

#[test]
fn each_writer_checks_the_whole_list_before_touching_the_destination() {
    for pair in [
        ["song", "song/files"],
        ["Music/intro", "music"],
        ["Song", "song"],
        ["song", "song"],
        ["song", "C:/other"],
        ["song", "folder/drive:x"],
        ["song", "name\0file"],
    ] {
        let files = pair.map(|name| (name, b"data"));
        let mut dest = Cursor::new(Vec::new());
        assert!(urs::write_archive(&skin(), files, &mut dest).is_err(), "{pair:?}");
        assert!(dest.get_ref().is_empty());
        assert!(urt::write_archive(&template(), files, &mut dest).is_err(), "{pair:?}");
        assert!(dest.get_ref().is_empty());
        assert!(urc::write_entries(files, &mut dest).is_err(), "{pair:?}");
        assert!(dest.get_ref().is_empty());
    }
}

#[test]
fn package_descriptions_obey_their_own_limits_before_writing() {
    let mut dest = Cursor::new(Vec::new());
    let mut pack = skin();
    pack.author = "\n".repeat(urs::MAX_DESCRIPTION_SIZE as usize / 2);
    let empty = std::iter::empty::<(&str, &[u8])>();
    assert!(matches!(
        urs::write_archive(&pack, empty.clone(), &mut dest),
        Err(urs::PackError::DescriptionSize)
    ));
    let mut clip = template();
    clip.name = "a".repeat(urt::MAX_DESCRIPTION_SIZE as usize);
    assert!(matches!(
        urt::write_archive(&clip, empty, &mut dest),
        Err(urt::UrtError::DescriptionSize)
    ));
    assert!(dest.get_ref().is_empty());
}

#[test]
fn a_small_read_limit_does_not_affect_the_next_entry() {
    let bytes = archive(&["asset"], None);
    let mut files = urc::ArchiveFiles::open(Cursor::new(bytes), Default::default()).unwrap();
    assert!(matches!(
        files.read_limited("asset", 3),
        Err(urc::PackageError::TooLarge(_))
    ));
    assert_eq!(files.read_limited("asset", 4).unwrap(), b"data");
    assert!(files.read(urc::DOCUMENT_FILE).is_ok());
}

#[test]
fn writers_reserve_the_description_as_a_file_in_every_case() {
    let mut dest = Cursor::new(Vec::new());
    for suffix in ["", "/other"] {
        let files = [(format!("PACK.JSON{suffix}"), b"extra")];
        assert!(urs::write_archive(&skin(), files, &mut dest).is_err());
        let files = [(format!("Template.json{suffix}"), b"extra")];
        assert!(urt::write_archive(&template(), files, &mut dest).is_err());
        assert!(dest.get_ref().is_empty());
    }
}
