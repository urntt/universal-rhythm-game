//! Compare each of Unary's independently authored charts with its own export.

use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::Output;

use super::{json, path, urg, zip_names};

fn song() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/songs/unary")
}

fn checked(args: &[&str]) -> Output {
    let output = urg(args);
    assert!(
        output.status.success(),
        "{args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    output
}

fn asset(package: &Path, name: &str) -> std::io::Result<Vec<u8>> {
    let mut zip = zip::ZipArchive::new(fs::File::open(package)?)?;
    let mut bytes = Vec::new();
    zip.by_name(name)?.read_to_end(&mut bytes)?;
    assert!(!bytes.is_empty(), "{name}");
    Ok(bytes)
}

#[test]
fn official_packages_share_the_audio_and_publish_only_the_expected_files() -> std::io::Result<()> {
    let pez = song().join("Unary.pez");
    let adx = song().join("Unary.adx");
    assert_eq!(zip_names(&pez), ["bg.png", "chart.json", "info.yml", "track.ogg"]);
    assert_eq!(
        zip_names(&adx),
        ["Unary/bg.png", "Unary/maidata.txt", "Unary/track.ogg"]
    );
    assert!(asset(&pez, "track.ogg")? == asset(&adx, "Unary/track.ogg")?);
    assert!(asset(&pez, "bg.png")? == fs::read(song().join("cover.png"))?);
    Ok(())
}

fn round_trip(format: &str, field: &str, folder: &str, charts: &[(&str, &str, u64)]) -> std::io::Result<()> {
    let dir = tempfile::tempdir()?;
    let original = song().join(format!("Unary.{format}"));
    let urc = dir.path().join("song.urc");
    let exported = dir.path().join(format!("again.{format}"));
    let source = path(&original);
    let result = path(&exported);
    let info = json(&checked(&["info", source, "--as-written", "--json"]));
    assert_eq!(info["title"], "Unary");
    assert_eq!(info["artist"], "urntt");
    assert_eq!(info["charts"].as_array().expect("chart list").len(), charts.len());
    checked(&["import", source, "--as-written", "-o", path(&urc)]);
    checked(&["export", path(&urc), "--to", format, "-o", result]);
    for package in [source, result] {
        let check = json(&checked(&["validate", package, "--as-written", "--json"]));
        assert_eq!(check["diagnostics"], serde_json::json!([]));
    }
    for file in ["bg.png", "track.ogg"] {
        let name = format!("{folder}{file}");
        assert!(asset(&original, &name)? == asset(&exported, &name)?, "{name}");
    }
    for (index, &(id, level, count)) in charts.iter().enumerate() {
        let chart = &info["charts"][index];
        assert_eq!(chart["id"], id);
        assert_eq!(chart["level"], level);
        assert_eq!(chart["designer"], "urntt");
        assert_eq!(chart["bpm_min"], "102");
        assert_eq!(chart["bpm_max"], "102");
        let timing = json(&checked(&[
            "diff",
            source,
            result,
            "--as-written",
            "--timing",
            field,
            "--before-chart",
            id,
            "--after-chart",
            id,
            "--tolerance-ms",
            "0",
            "--json",
        ]));
        assert_eq!(timing["status"], "matched", "{timing}");
        assert_eq!(timing["before"]["judged"], count);
        assert_eq!(timing["before"]["raw"], 0);
        // PEZ starts at beat 4 after 8 ms. Simai starts at beat 0 after 2.361 s.
        let first = timing["before"]["first_start_seconds"].as_f64().expect("first note");
        assert!((first - 2.361).abs() < 0.000_1, "{id}: {first}");
    }
    Ok(())
}

#[test]
fn phira_in_preserves_timing_and_media() -> std::io::Result<()> {
    round_trip("pez", "lines", "", &[("chart", "IN Lv.14", 1024)])
}

#[test]
fn astrodx_preserves_all_five_difficulties_and_media() -> std::io::Result<()> {
    round_trip(
        "adx",
        "ring",
        "Unary/",
        &[
            ("basic", "3", 217),
            ("advanced", "7", 321),
            ("expert", "10+", 514),
            ("master", "13", 823),
            ("remaster", "14", 1022),
        ],
    )
}
