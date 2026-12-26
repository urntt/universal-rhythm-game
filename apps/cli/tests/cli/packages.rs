//! CLI chart reads and repacks must stay within the selected song's directory.

use std::fs;
use std::io::Cursor;

use urg_urc::package::{ArchiveFiles, UnpackLimits, write_entries};

use super::{checked, codes, json, path, samples, urg, urg_with_stdin};

type Result = std::result::Result<(), Box<dyn std::error::Error>>;
const SIMAI: &[u8] = b"&title=Selected\n&inote_5=(120){4}1,2,3,E\n";

fn damaged(entries: &[(&str, &[u8])], name: &str) -> Vec<u8> {
    let mut data = Cursor::new(Vec::new());
    write_entries(entries.iter().copied(), &mut data).expect("fixture ZIP");
    let mut bytes = data.into_inner();
    let offset = bytes
        .windows(name.len())
        .rposition(|b| b == name.as_bytes())
        .expect("entry")
        - 46;
    assert_eq!(&bytes[offset..offset + 4], b"PK\x01\x02");
    bytes[offset + 16] ^= 1;
    bytes
}

#[test]
fn a_corrupt_original_does_not_hide_the_exported_chart_or_its_media() -> Result {
    let dir = tempfile::tempdir()?;
    let chart = fs::read(samples().join("rpe/features/chart.json"))?;
    let original = "Song/urg-source.json";
    let pez = damaged(
        &[
            ("Song/info.yml", b"name: Selected\nmusic: audio/track.ogg\n"),
            ("Song/chart.json", &chart),
            ("Song/audio/track.ogg", b"nested music"),
            (original, b"original"),
        ],
        original,
    );
    let adx = damaged(
        &[
            ("Song/maidata.txt", SIMAI),
            ("Song/track.ogg", b"nested music"),
            (original, b"original"),
        ],
        original,
    );
    for (kind, input, music) in [("pez", pez, "audio/track.ogg"), ("adx", adx, "track.ogg")] {
        let file = dir.path().join(format!("test.{kind}"));
        fs::write(&file, &input)?;
        let written = json(&checked(&["--json", "info", path(&file), "--as-written"]));
        assert_eq!(written["title"], "Selected");
        assert_eq!(written["source_format"], kind);
        assert_eq!(json(&checked(&["--json", "info", path(&file)])), written);
        let validate = |args: &[&str]| {
            let mut command = vec!["--json", "validate", path(&file)];
            command.extend_from_slice(args);
            codes(&json(&checked(&command)))
        };
        assert!(validate(&[]).contains(&"urc.source.invalid".to_owned()));
        assert!(!validate(&["--as-written"]).contains(&"urc.source.invalid".to_owned()));
        let output = dir.path().join(format!("{kind}.urc"));
        let converted = urg_with_stdin(&["convert", "-", "--to", "urc", "-o", path(&output)], &input);
        assert!(
            converted.status.success(),
            "{}",
            String::from_utf8_lossy(&converted.stderr)
        );
        let mut zip = ArchiveFiles::open(fs::File::open(output)?, UnpackLimits::default())?;
        assert_eq!(zip.read(music)?, b"nested music");
        assert!(zip.names().iter().all(|name| !name.starts_with("Song/")));
    }
    Ok(())
}

#[test]
fn loose_folders_and_archives_read_the_same_song_relative_paths() -> Result {
    let dir = tempfile::tempdir()?;
    for format in ["pez", "adx"] {
        let folder = dir.path().join(format);
        fs::create_dir_all(&folder)?;
        let chart = fs::read(samples().join("rpe/features/chart.json"))?;
        let entries: &[(&str, &[u8])] = if format == "pez" {
            &[
                ("info.yml", b"name: Selected\nmusic: media/track.ogg\n"),
                ("chart.json", &chart),
                ("media/track.ogg", b"\x89PNG\r\n\x1a\n"),
            ]
        } else {
            &[("Song/maidata.txt", SIMAI), ("Song/track.ogg", b"\x89PNG\r\n\x1a\n")]
        };
        for (name, bytes) in entries {
            let file = folder.join(name);
            fs::create_dir_all(file.parent().ok_or("parent")?)?;
            fs::write(file, bytes)?;
        }
        let archive = folder.with_extension(format);
        write_entries(entries.iter().copied(), fs::File::create(&archive)?)?;
        let inspect =
            |source: &std::path::Path| json(&checked(&["--json", "validate", path(source), "--format", format]));
        let unpacked = inspect(&folder);
        assert!(
            codes(&unpacked).contains(&"cli.resource_content".to_owned()),
            "{unpacked}"
        );
        assert_eq!(unpacked, inspect(&archive));
    }
    Ok(())
}

#[test]
fn an_archive_warns_once_for_each_missing_resource_after_restoration() -> Result {
    let dir = tempfile::tempdir()?;
    let input = dir.path().join("song.adx");
    let chart = samples().join("rpe/features/chart.json");
    checked(&[
        "convert",
        path(&chart),
        "--to",
        "adx",
        "--keep-source",
        "-o",
        path(&input),
    ]);
    let output = dir.path().join("result.pez");
    let result = json(&checked(&[
        "convert",
        path(&input),
        "--to",
        "pez",
        "-o",
        path(&output),
        "--json",
    ]));
    let batch = dir.path().join("batch");
    let missing = |item: &serde_json::Value| {
        item["diagnostics"]
            .as_array()
            .expect("diagnostics")
            .iter()
            .filter(|d| d["code"] == "cli.missing_resource")
            .map(|d| d["location"]["path"].clone())
            .collect::<Vec<_>>()
    };
    let paths = missing(&result);
    assert_eq!(paths.len(), 2, "{result}");
    assert!(paths.iter().all(|p| p.is_string()));
    assert_ne!(paths[0], paths[1]);
    for extra in [&["--dry-run"][..], &[]] {
        let mut args = vec![
            "--json",
            "batch",
            "convert",
            path(&input),
            "--to",
            "pez",
            "-o",
            path(&batch),
        ];
        args.extend_from_slice(extra);
        let report = json(&checked(&args));
        assert_eq!(missing(&report["jobs"][0]), paths);
    }
    Ok(())
}

#[test]
fn selecting_an_adx_level_still_checks_every_path_and_the_chosen_chart() -> Result {
    let dir = tempfile::tempdir()?;
    let archive = dir.path().join("collection.adx");
    let mut writer = zip::ZipWriter::new(fs::File::create(&archive)?);
    for name in ["A/maidata.txt", "B/../escape.txt"] {
        use std::io::Write;
        writer.start_file(name, zip::write::SimpleFileOptions::default())?;
        writer.write_all(SIMAI)?;
    }
    writer.finish()?;
    let info = || urg(&["info", path(&archive), "--level", "A", "--as-written"]);
    let unsafe_path = info();
    assert_eq!(unsafe_path.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&unsafe_path.stderr).contains("unsafe path"));
    fs::write(&archive, damaged(&[("A/maidata.txt", SIMAI)], "A/maidata.txt"))?;
    let bad_chart = info();
    assert_eq!(bad_chart.status.code(), Some(1));
    let message = String::from_utf8_lossy(&bad_chart.stderr);
    assert!(
        message.contains("maidata.txt") && message.to_ascii_lowercase().contains("checksum"),
        "{message}"
    );
    Ok(())
}

#[test]
fn adx_reads_only_the_selected_song_when_siblings_are_damaged() -> Result {
    let dir = tempfile::tempdir()?;
    let file = dir.path().join("two.adx");
    let input = damaged(
        &[
            ("Collection/AA/MAIDATA.TXT", SIMAI),
            ("Collection/AA/track.ogg", b"other music"),
            ("Collection/A/maidata.txt", SIMAI),
            ("Collection/A/track.ogg", b"selected music"),
        ],
        "Collection/AA/track.ogg",
    );
    fs::write(&file, &input)?;
    let level = "Collection/A";
    let info = json(&checked(&["info", path(&file), "--json", "--level", level]));
    assert_eq!(info["package_level"], "Collection/A/");
    assert_eq!(
        info["package_levels"],
        serde_json::json!(["Collection/A/", "Collection/AA/"])
    );
    let copy = dir.path().join("copy.adx");
    checked(&[
        "convert",
        path(&file),
        "--level",
        level,
        "--to",
        "adx",
        "-o",
        path(&copy),
    ]);
    let mut zip = ArchiveFiles::open(fs::File::open(copy)?, UnpackLimits::default())?;
    let track = zip
        .names()
        .into_iter()
        .find(|name| name.ends_with("/track.ogg"))
        .ok_or("music")?;
    assert_eq!(zip.read(&track)?, b"selected music");
    let folder = dir.path().join("folder");
    checked(&[
        "convert",
        path(&file),
        "--level",
        level,
        "--to",
        "simai",
        "-o",
        path(&folder),
    ]);
    assert_eq!(fs::read(folder.join("track.ogg"))?, b"selected music");
    let validation = json(&urg(&["--json", "batch", "validate", path(&file)]));
    assert_eq!(validation["totals"]["checked"], 1);
    assert_eq!(validation["totals"]["failed"], 1);
    let failed = &validation["jobs"][1];
    assert_eq!(failed["level"], "Collection/AA/");
    assert_eq!(codes(failed), ["cli.unreadable_resource"]);
    assert_eq!(failed["diagnostics"][0]["location"]["path"], "track.ogg");
    let damaged = urg(&["--json", "validate", path(&file), "--level", "Collection/AA"]);
    assert_eq!(damaged.status.code(), Some(1));
    assert_eq!(codes(&json(&damaged)), codes(failed));
    let batch = dir.path().join("batch");
    for extra in [&["--dry-run"][..], &[]] {
        let mut args = vec![
            "--json",
            "batch",
            "convert",
            path(&file),
            "--to",
            "urc",
            "-o",
            path(&batch),
        ];
        args.extend_from_slice(extra);
        let run = urg(&args);
        assert_eq!(run.status.code(), Some(1));
        let outcome = json(&run);
        let counts = &outcome["totals"];
        assert_eq!(counts["failed"], 1, "{outcome}");
        assert_eq!(
            counts[if extra.is_empty() { "written" } else { "checked" }],
            1,
            "{outcome}"
        );
        assert_eq!(batch.exists(), extra.is_empty());
    }
    let songs = batch.join("two/Collection");
    assert!(!songs.join("AA.urc").exists());
    let mut packed = ArchiveFiles::open(fs::File::open(songs.join("A.urc"))?, UnpackLimits::default())?;
    assert_eq!(packed.read("track.ogg")?, b"selected music");
    for to in ["urc", "adx", "pez"] {
        let target = dir.path().join(format!("old.{to}"));
        fs::write(&target, b"previous file")?;
        let failed = urg(&[
            "convert",
            path(&file),
            "--level",
            "Collection/AA",
            "--to",
            to,
            "-o",
            path(&target),
        ]);
        assert_eq!(failed.status.code(), Some(1));
        assert!(String::from_utf8_lossy(&failed.stderr).contains("track.ogg"));
        assert_eq!(fs::read(target)?, b"previous file");
    }
    Ok(())
}
