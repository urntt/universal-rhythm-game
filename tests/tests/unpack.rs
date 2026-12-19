//! `.urc` archives come from strangers, so unpacking refuses entries that leave the target folder, archives that
//! expand beyond the limits, and archives without a document, before it writes anything.

use std::io::Write;
use std::path::Path;

use urg_urc::package::{PackageError, UnpackLimits, unpack};
use zip::write::SimpleFileOptions;

const DOCUMENT: &[u8] = br#"{"format": "urc", "version": "0.1", "metadata": {"title": "x"}, "charts": []}"#;

fn archive(folder: &Path, entries: &[(&str, &[u8])]) -> std::path::PathBuf {
    let path = folder.join("song.urc");
    let mut zip = zip::ZipWriter::new(std::fs::File::create(&path).expect("create"));
    for (name, bytes) in entries {
        zip.start_file(*name, SimpleFileOptions::default()).expect("entry");
        zip.write_all(bytes).expect("write");
    }
    zip.finish().expect("finish");
    path
}

fn refused(entries: &[(&str, &[u8])], limits: UnpackLimits) -> PackageError {
    let folder = tempfile::tempdir().expect("a temporary folder");
    let path = archive(folder.path(), entries);
    let target = folder.path().join("out");
    let error = unpack(&path, &target, limits).expect_err("the archive is refused");
    assert!(!target.exists(), "nothing is written before the archive is checked");
    error
}

#[test]
fn a_valid_archive_unpacks() {
    let folder = tempfile::tempdir().expect("a temporary folder");
    let path = archive(folder.path(), &[("urc.json", DOCUMENT), ("audio/track.ogg", b"ogg")]);
    let target = folder.path().join("out");
    let document = unpack(&path, &target, UnpackLimits::default()).expect("unpacks");
    assert_eq!(document.metadata.title, "x");
    assert_eq!(std::fs::read(target.join("audio/track.ogg")).expect("copied"), b"ogg");
}

#[test]
fn entries_that_leave_the_folder_are_refused() {
    for name in ["../evil.txt", "/etc/evil", "a/../../evil"] {
        let error = refused(&[("urc.json", DOCUMENT), (name, b"x")], UnpackLimits::default());
        assert!(matches!(error, PackageError::UnsafeEntry(_)), "{name}: {error}");
    }
}

#[test]
fn archives_beyond_the_limits_are_refused() {
    let entries: &[(&str, &[u8])] = &[("urc.json", DOCUMENT), ("a.bin", &[0; 64]), ("b.bin", &[0; 64])];
    let defaults = UnpackLimits::default();
    for limits in [
        UnpackLimits {
            max_entries: 2,
            ..defaults
        },
        UnpackLimits {
            max_entry_size: 32,
            ..defaults
        },
        UnpackLimits {
            max_total_size: 150,
            ..defaults
        },
    ] {
        let error = refused(entries, limits);
        assert!(matches!(error, PackageError::TooLarge(_)), "{limits:?}: {error}");
    }
}

#[test]
fn reading_the_document_also_checks_the_other_entries_and_the_total_limits() {
    use urg_urc::package::{inspect, read_archive};

    let folder = tempfile::tempdir().unwrap();
    for name in ["URC.JSON", "../other", "urc.json/audio"] {
        let path = archive(folder.path(), &[("urc.json", DOCUMENT), (name, b"test")]);
        let file = std::fs::File::open(&path).unwrap();
        let limits = UnpackLimits::default();
        assert!(inspect(&path, limits).is_err());
        assert!(read_archive(file, limits).is_err(), "{name}");
    }
    let path = archive(folder.path(), &[("urc.json", DOCUMENT), ("other", b"test")]);
    for limits in [
        UnpackLimits {
            max_entries: 1,
            ..UnpackLimits::default()
        },
        UnpackLimits {
            max_total_size: DOCUMENT.len() as u64,
            ..UnpackLimits::default()
        },
    ] {
        let file = std::fs::File::open(&path).unwrap();
        assert!(matches!(read_archive(file, limits), Err(PackageError::TooLarge(_))));
    }
}

#[test]
fn invalid_document_after_a_resource_leaves_the_destination_untouched() {
    let error = refused(
        &[("track.ogg", b"test"), ("urc.json", b"invalid")],
        UnpackLimits::default(),
    );
    assert!(matches!(error, PackageError::Json(_)));
}

#[test]
fn damage_late_in_the_archive_is_reported_without_leaving_partial_files() {
    use urg_urc::package::{extract, inspect};

    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("damaged.urc");
    let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let marker = b"original bytes here".as_slice();
    for (name, data) in [("urc.json", DOCUMENT), ("early", b"first"), ("late", marker)] {
        zip.start_file(
            name,
            SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored),
        )
        .unwrap();
        zip.write_all(data).unwrap();
    }
    let mut bytes = zip.finish().unwrap().into_inner();
    let offset = bytes.windows(marker.len()).position(|s| s == marker).unwrap();
    bytes[offset] ^= 1;
    std::fs::write(&path, bytes).unwrap();

    let limits = UnpackLimits::default();
    let empty = folder.path().join("empty");
    let absent = folder.path().join("absent");
    std::fs::create_dir(&empty).unwrap();
    assert!(unpack(&path, &empty, limits).is_err());
    assert_eq!(empty.read_dir().unwrap().count(), 0);
    assert!(extract(&path, &absent, limits).is_err());
    assert!(!absent.exists());
    assert!(inspect(&path, limits).is_err());
    assert_eq!(folder.path().read_dir().unwrap().count(), 2);
}

#[test]
fn a_valid_archive_can_fill_an_existing_empty_folder_or_create_missing_parents() {
    let folder = tempfile::tempdir().unwrap();
    let path = archive(folder.path(), &[("sound/audio", b"test"), ("urc.json", DOCUMENT)]);
    let empty = folder.path().join("empty");
    std::fs::create_dir(&empty).unwrap();
    for target in [empty, folder.path().join("missing/child")] {
        unpack(&path, &target, UnpackLimits::default()).unwrap();
        assert_eq!(std::fs::read(target.join("sound/audio")).unwrap(), b"test");
        assert_eq!(std::fs::read(target.join("urc.json")).unwrap(), DOCUMENT);
    }
}

#[test]
fn an_archive_without_a_document_is_refused() {
    let error = refused(&[("audio/track.ogg", b"ogg")], UnpackLimits::default());
    assert!(matches!(error, PackageError::MissingDocument), "{error}");
}
