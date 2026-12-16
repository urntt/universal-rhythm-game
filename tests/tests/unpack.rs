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
fn an_archive_without_a_document_is_refused() {
    let error = refused(&[("audio/track.ogg", b"ogg")], UnpackLimits::default());
    assert!(matches!(error, PackageError::MissingDocument), "{error}");
}
