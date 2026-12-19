use std::io::{Cursor, Write};

use super::*;

fn archive(files: &[(&str, &[u8])]) -> Vec<u8> {
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let options = zip::write::SimpleFileOptions::default();
    for (name, bytes) in files {
        zip.start_file(*name, options).unwrap();
        zip.write_all(bytes).unwrap();
    }
    zip.finish().unwrap().into_inner()
}

const DESCRIPTION: &[u8] = br#"{
    "id": "pad",
    "version": "0.2.0",
    "permissions": ["devices"],
    "entries": [
        {"kind": "wasm", "path": "modules/pad.wasm"},
        {"kind": "native", "path": "native/pad.dll", "platforms": ["windows-x86_64"]},
        {"kind": "native", "path": "native/libpad.so", "platforms": ["linux-x86_64", "android-aarch64"]}
    ]
}"#;

#[test]
fn packages_list_their_files_and_entries_by_platform() {
    let bytes = archive(&[
        (MANIFEST_FILE, DESCRIPTION),
        ("modules/pad.wasm", b"\0asm"),
        ("native/pad.dll", b"MZ"),
        ("native/libpad.so", b"ELF"),
        ("resources/icon.png", b"png"),
    ]);
    let contents = read_archive(Cursor::new(bytes), Limits::default()).unwrap();
    assert!(contents.check().is_empty());
    assert_eq!(contents.files.len(), 5);
    assert_eq!(contents.description.manifest.id, "pad");
    let paths = |platform, allows_native| -> Vec<&str> {
        contents
            .entries_for(platform, allows_native)
            .iter()
            .map(|entry| entry.path.as_str())
            .collect()
    };
    assert_eq!(paths("linux-x86_64", true), ["modules/pad.wasm", "native/libpad.so"]);
    assert_eq!(paths("linux-x86_64", false), ["modules/pad.wasm"]);
    assert_eq!(paths(WEB, true), ["modules/pad.wasm"]);
    assert_eq!(paths("macos-aarch64", true), ["modules/pad.wasm"]);
}

/// Replaces each placeholder name, which the zip library writes without the UTF-8 mark, by the bytes given.
fn renamed(mut bytes: Vec<u8>, names: &[(&str, &[u8])]) -> Vec<u8> {
    for (placeholder, name) in names {
        assert_eq!(placeholder.len(), name.len());
        let mut at = 0;
        while let Some(found) = bytes[at..]
            .windows(name.len())
            .position(|window| window == placeholder.as_bytes())
        {
            bytes[at + found..at + found + name.len()].copy_from_slice(name);
            at += found + name.len();
        }
    }
    bytes
}

#[test]
fn unmarked_names_are_read_as_utf8_and_other_names_are_skipped() {
    let bytes = archive(&[
        (MANIFEST_FILE, DESCRIPTION),
        ("QQQQQQ/pad.wasm", b"\0asm"),
        ("ZZZZ.lua", b""),
    ]);
    let bytes = renamed(bytes, &[("QQQQQQ", "模块".as_bytes()), ("ZZZZ", b"\xc4\xa3\xbf\xe9")]);
    let contents = read_archive(Cursor::new(bytes), Limits::default()).unwrap();
    assert_eq!(
        contents.files.iter().collect::<Vec<_>>(),
        [MANIFEST_FILE, "模块/pad.wasm"]
    );
    assert_eq!(contents.skipped.len(), 1);
    assert!(contents.skipped[0].ends_with(".lua"));
}

#[test]
fn backslashes_separate_folders_and_clashing_files_are_refused() {
    let bytes = archive(&[
        (MANIFEST_FILE, DESCRIPTION),
        ("modules\\", b""),
        ("modules\\pad.wasm", b"\0asm"),
    ]);
    let contents = read_archive(Cursor::new(bytes), Limits::default()).unwrap();
    assert_eq!(
        contents.files.iter().collect::<Vec<_>>(),
        ["modules/pad.wasm", MANIFEST_FILE]
    );
    for (first, second) in [("a\\b.lua", "a/b.lua"), ("Main.lua", "main.LUA"), ("lib", "lib/x.so")] {
        let bytes = archive(&[(MANIFEST_FILE, DESCRIPTION), (first, b""), (second, b"")]);
        assert!(
            matches!(
                read_archive(Cursor::new(bytes), Limits::default()),
                Err(PackageError::ClashingFiles(..))
            ),
            "{first}, {second}"
        );
    }
}

#[test]
fn problems_name_the_entries() {
    let description = br#"{"id": "x", "version": "1.0.0", "entries": [
        {"kind": "lua", "path": "main.luac"},
        {"kind": "native", "path": "lib.so"},
        {"kind": "native", "path": "lib.so", "platforms": ["web", "windows-x86_64"]}
    ]}"#;
    let bytes = archive(&[(MANIFEST_FILE, description), ("main.luac", b""), ("../evil.lua", b"")]);
    let contents = read_archive(Cursor::new(bytes), Limits::default()).unwrap();
    let path = |path: &str| path.to_owned();
    assert_eq!(
        contents.check(),
        vec![
            Problem::Extension {
                path: path("main.luac")
            },
            Problem::MissingFile { path: path("lib.so") },
            Problem::NativePlatform { path: path("lib.so") },
            Problem::MissingFile { path: path("lib.so") },
            Problem::NativePlatform { path: path("lib.so") },
            Problem::Extension { path: path("lib.so") },
            Problem::Skipped {
                path: path("../evil.lua")
            },
        ]
    );
    let empty = br#"{"id": "x", "version": "1.0.0"}"#;
    let contents = read_archive(Cursor::new(archive(&[(MANIFEST_FILE, empty)])), Limits::default()).unwrap();
    assert_eq!(contents.check(), vec![Problem::NoEntry]);
}

#[test]
fn bad_packages_are_refused() {
    let read = |files: &[(&str, &[u8])], limits| read_archive(Cursor::new(archive(files)), limits);
    assert!(matches!(
        read(&[("main.lua", b"")], Limits::default()),
        Err(PackageError::NoManifest)
    ));
    assert!(matches!(
        read(&[(MANIFEST_FILE, b"{}")], Limits::default()),
        Err(PackageError::Manifest(_))
    ));
    let small = Limits {
        max_files: 1,
        max_total_size: 1 << 20,
    };
    assert!(matches!(
        read(&[(MANIFEST_FILE, DESCRIPTION), ("a", b"")], small),
        Err(PackageError::TooLarge)
    ));
    let tiny = Limits {
        max_files: 10,
        max_total_size: 4,
    };
    assert!(matches!(
        read(&[(MANIFEST_FILE, DESCRIPTION)], tiny),
        Err(PackageError::TooLarge)
    ));
    let big = vec![b' '; MAX_MANIFEST_SIZE as usize + 1];
    assert!(matches!(
        read(&[(MANIFEST_FILE, &big)], Limits::default()),
        Err(PackageError::ManifestSize)
    ));
}

#[test]
fn folders_read_like_packages() {
    let folder = tempfile::tempdir().unwrap();
    fs::write(
        folder.path().join(MANIFEST_FILE),
        br#"{"id": "f", "version": "1.0.0", "entries": [
        {"kind": "lua", "path": "scripts/main.lua"}
    ]}"#,
    )
    .unwrap();
    fs::create_dir(folder.path().join("scripts")).unwrap();
    fs::write(folder.path().join("scripts/main.lua"), b"return {}").unwrap();
    let contents = read_folder(folder.path(), Limits::default()).unwrap();
    assert!(contents.check().is_empty());
    assert_eq!(
        contents.files.iter().collect::<Vec<_>>(),
        [MANIFEST_FILE, "scripts/main.lua"]
    );
    let tight = Limits {
        max_files: 1,
        max_total_size: 1 << 20,
    };
    assert!(matches!(read_folder(folder.path(), tight), Err(PackageError::TooLarge)));
    assert!(matches!(
        read_folder(&folder.path().join("scripts"), Limits::default()),
        Err(PackageError::NoManifest)
    ));
}

#[cfg(unix)]
#[test]
fn unpacked_folders_skip_links_and_nonportable_names_and_refuse_clashes() {
    let folder = tempfile::tempdir().unwrap();
    let root = folder.path();
    fs::write(root.join(MANIFEST_FILE), DESCRIPTION).unwrap();
    fs::write(root.join("intro:effect"), "test").unwrap();
    fs::write(root.join("main"), "test").unwrap();
    std::os::unix::fs::symlink("main", root.join("link")).unwrap();
    let contents = read_folder(root, Limits::default()).unwrap();
    assert_eq!(contents.skipped, ["intro:effect", "link"]);
    if !root.join("MAIN").exists() {
        fs::write(root.join("MAIN"), "test").unwrap();
        assert!(matches!(
            read_folder(root, Limits::default()),
            Err(PackageError::ClashingFiles(..))
        ));
    }
}

#[test]
fn a_manifest_that_grows_after_the_size_check_is_still_bounded() {
    let mut source = std::io::repeat(0).take(MAX_MANIFEST_SIZE + 100);
    assert!(matches!(
        read_manifest(&mut source, MAX_MANIFEST_SIZE),
        Err(PackageError::ManifestSize)
    ));
    assert_eq!(source.limit(), 99);
    assert!(
        matches!(read_manifest(&mut source, 1), Err(PackageError::Io(e)) if e.kind() == std::io::ErrorKind::InvalidData)
    );
    assert_eq!(source.limit(), 97);
    assert!(matches!(read_manifest(&b"{}"[..], 3), Err(PackageError::Io(_))));
    let mut exact = std::io::repeat(0).take(MAX_MANIFEST_SIZE);
    assert_eq!(
        read_manifest(&mut exact, MAX_MANIFEST_SIZE).expect("fits").len() as u64,
        MAX_MANIFEST_SIZE
    );
}

#[test]
fn unpacked_folder_budget_counts_empty_directories_and_files_at_every_depth() -> std::io::Result<()> {
    let folder = tempfile::tempdir()?;
    let root = folder.path();
    fs::write(root.join(MANIFEST_FILE), DESCRIPTION)?;
    fs::create_dir_all(root.join("a/b"))?;
    fs::create_dir(root.join("empty"))?;
    fs::write(root.join("a/b/one"), b"a")?;
    let mut limits = Limits {
        max_files: 5,
        max_total_size: DESCRIPTION.len() as u64 + 1,
    };
    assert_eq!(read_folder(root, limits).expect("at both limits").files.len(), 2);
    let bytes = archive(&[
        (MANIFEST_FILE, DESCRIPTION),
        ("a/", b""),
        ("a/b/", b""),
        ("empty/", b""),
        ("a/b/one", b"a"),
    ]);
    assert_eq!(
        read_archive(Cursor::new(&bytes), limits).expect("same zip").files.len(),
        2
    );
    limits.max_files -= 1;
    assert!(matches!(
        read_archive(Cursor::new(&bytes), limits),
        Err(PackageError::TooLarge)
    ));
    assert!(matches!(read_folder(root, limits), Err(PackageError::TooLarge)));
    limits.max_files += 1;
    limits.max_total_size -= 1;
    assert!(matches!(read_folder(root, limits), Err(PackageError::TooLarge)));
    Ok(())
}

#[cfg(unix)]
#[test]
fn skipped_folder_entries_consume_the_budget_without_following_links() -> std::io::Result<()> {
    let folder = tempfile::tempdir()?;
    let root = folder.path();
    fs::write(root.join(MANIFEST_FILE), DESCRIPTION)?;
    std::os::unix::fs::symlink(root, root.join("loop"))?;
    fs::write(root.join("intro:effect"), b"ignored")?;
    let mut limits = Limits {
        max_files: 3,
        max_total_size: DESCRIPTION.len() as u64 + 7,
    };
    let result = read_folder(root, limits).expect("links are not followed");
    assert_eq!(result.skipped, ["intro:effect", "loop"]);
    limits.max_files = 2;
    assert!(matches!(read_folder(root, limits), Err(PackageError::TooLarge)));
    limits.max_files = 3;
    limits.max_total_size -= 1;
    assert!(matches!(read_folder(root, limits), Err(PackageError::TooLarge)));
    Ok(())
}

#[test]
fn case_sensitive_folders_detect_portable_file_directory_conflicts() -> std::io::Result<()> {
    let folder = tempfile::tempdir()?;
    let root = folder.path();
    fs::write(root.join(MANIFEST_FILE), DESCRIPTION)?;
    fs::write(root.join("data"), b"file")?;
    if root.join("DATA").try_exists()? {
        return Ok(());
    }
    fs::create_dir_all(root.join("DATA/lua"))?;
    fs::write(root.join("DATA/lua/script"), b"script")?;
    assert!(matches!(
        read_folder(root, Limits::default()),
        Err(PackageError::ClashingFiles(first, second)) if first == "DATA/lua/script" && second == "data"
    ));
    Ok(())
}

#[test]
fn this_platform_has_a_name() {
    let name = platform();
    assert!(name.contains('-'));
    assert_eq!(native_extension("windows-x86_64"), "dll");
    assert_eq!(native_extension("ios-aarch64"), "dylib");
    assert_eq!(native_extension("android-aarch64"), "so");
}
