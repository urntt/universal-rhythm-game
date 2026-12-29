//! Compare each of Unary's independently authored charts with its own export.

use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};

use urg_format_rpe::Rpe;
use urg_renderer::lines::{LineScene, Played};
use urg_urc::ChartFormat;

use super::{checked, codes, json, path, urg, zip_names};

fn song() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/songs/unary")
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

fn round_trip(
    format: &str,
    field: &str,
    folder: &str,
    charts: &[(&str, &str, u64)],
    player_check: (&str, usize),
) -> std::io::Result<()> {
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
    let (id, judgments) = player_check;
    for package in [source, result] {
        assert_judgments(Path::new(package), id, judgments);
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
    round_trip("pez", "lines", "", &[("chart", "IN Lv.14", 1024)], ("chart", 1024))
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
        ("remaster", 1111),
    )
}

// Compare our simulated runs to the totals observed in docs/compatibility/player-checks.md.
fn assert_judgments(package: &Path, chart: &str, expected: usize) {
    let run = json(&checked(&[
        "judge",
        path(package),
        "--chart",
        chart,
        "--as-written",
        "--json",
    ]));
    assert_eq!(run["judgments"].as_array().expect("judgments").len(), expected);
    assert_eq!(run["score"]["max_combo"], expected);
    if run["playfield"] == "ring" {
        assert_eq!(run["score"]["max_dx_score"], expected * 3);
    }
}

#[test]
fn unary_conversions_match_player_judgment_counts() -> std::io::Result<()> {
    let dir = tempfile::tempdir()?;
    let lines = song().join("Unary.pez");
    let ring = song().join("Unary.adx");
    let presentation = dir.path().join("presentation.pez");
    let converted = dir.path().join("converted.adx");

    // Phira excludes the 234 fake notes used for presentation from the combo.
    checked(&[
        "convert",
        path(&ring),
        "--as-written",
        "--chart",
        "remaster",
        "--strategy",
        "presentation",
        "--to",
        "pez",
        "-o",
        path(&presentation),
    ]);
    let info = json(&checked(&["info", path(&presentation), "--as-written", "--json"]));
    assert_eq!(info["charts"][0]["lines"]["fake"], 234);
    assert_judgments(&presentation, "chart", 1770);
    assert_touch_lifetimes(&asset(&presentation, "chart.json")?);

    // MajdataPlay counts each slide path and each visible slide head separately.
    checked(&[
        "convert",
        path(&lines),
        "--as-written",
        "--to",
        "adx",
        "-o",
        path(&converted),
    ]);
    assert_judgments(&converted, "easy", 964);
    Ok(())
}

fn assert_touch_lifetimes(rpe: &[u8]) {
    let imported = Rpe.import(rpe).expect("read the exported RPE");
    let chart = &imported.document.charts[0];
    let lines = &chart.lines.as_ref().expect("lines").lines;
    let scene = LineScene::new(chart).expect("scene");
    // The opening C and B7 are half a beat apart at 102 BPM. Each shows three fake
    // pieces for about 0.8 s. Both approaches overlap, then each must disappear at its hit.
    for (time, expected) in [
        (1.55, 0),
        (1.57, 3),
        (1.84, 3),
        (1.86, 6),
        (2.33, 6),
        (2.36, 6),
        (2.362, 3),
        (2.654, 3),
        (2.657, 0),
        (5.2, 0),
        (18.7, 3),
        (60.0, 0),
        (162.5, 0),
    ] {
        for frame in [scene.frame(time, |_| Played::Waiting), scene.auto_frame(time)] {
            let pieces: Vec<_> = frame
                .notes
                .iter()
                .filter_map(|note| {
                    let line = &lines[note.line];
                    if !line.name.starts_with("touch ") {
                        return None;
                    }
                    let fake = line.notes.iter().find(|n| n.id == note.id && n.is_fake)?;
                    Some(chart.timing.audio_seconds_at(fake.beat).expect("touch timing").to_f64())
                })
                .collect();
            assert_eq!(pieces.len(), expected, "fake touch pieces at {time}s");
            if time < 3.0 {
                for hit in [2.361, 2.361 + 30.0 / 102.0] {
                    let count = pieces.iter().filter(|at| (**at - hit).abs() < 1e-6).count();
                    let visible = (hit - 0.803..hit).contains(&time);
                    assert_eq!(count, if visible { 3 } else { 0 }, "touch at {hit}s seen at {time}s");
                }
            }
        }
    }
}

fn report_sections(report: &serde_json::Value) -> Vec<String> {
    report["entries"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|entry| entry["diagnostic"]["location"]["text"]["section"].as_str())
        .map(str::to_owned)
        .collect()
}

#[test]
fn converting_one_unary_difficulty_reports_only_that_chart() -> std::io::Result<()> {
    let dir = tempfile::tempdir()?;
    let source = song().join("Unary.adx");
    let remaster = dir.path().join("remaster.pez");
    let report = dir.path().join("remaster.json");
    checked(&[
        "convert",
        path(&source),
        "--as-written",
        "--chart",
        "remaster",
        "--line-sway",
        "7",
        "--keep-source",
        "--to",
        "pez",
        "-o",
        path(&remaster),
        "--report",
        path(&report),
    ]);
    let remaster_report: serde_json::Value = serde_json::from_slice(&fs::read(&report)?)?;
    assert_eq!(remaster_report["summary"]["source_objects"], 1022);
    assert!(codes(&remaster_report).iter().any(|code| code == "pez.export.lead_in"));
    assert!(!codes(&remaster_report).iter().any(|code| code == "cli.mods.no_lines"));
    let sections = report_sections(&remaster_report);
    assert!(!sections.is_empty());
    assert!(
        sections.iter().all(|section| section == "inote_6"),
        "remaster report mentioned {sections:?}"
    );
    // Only the projection in the PEZ receives the new origin. Restore all five original
    // difficulties, including the selected one, without depending on their order.
    let hashes = |file: &Path| {
        let data = json(&checked(&["info", path(file), "--json"]));
        data["charts"]
            .as_array()
            .unwrap()
            .iter()
            .map(|chart| {
                (
                    chart["id"].as_str().unwrap().to_owned(),
                    chart["content_hash"].as_str().unwrap().to_owned(),
                )
            })
            .collect::<std::collections::BTreeMap<_, _>>()
    };
    let original = hashes(&source);
    assert_eq!(original.len(), 5);
    assert_eq!(hashes(&remaster), original);
    let info = json(&checked(&["info", path(&remaster), "--as-written", "--json"]));
    assert_eq!(info["charts"][0]["level"], "Re:Master Lv.14");
    // A PEZ package holds one chart, which Phira reads as `chart`. Remaster converts to far more notes than Basic.
    assert_eq!(info["charts"].as_array().expect("chart list").len(), 1);
    assert!(
        info["charts"][0]["lines"]["taps"].as_u64().expect("taps") > 800,
        "{}",
        info["charts"][0]
    );

    let default = dir.path().join("default.pez");
    let default_report = dir.path().join("default.json");
    checked(&[
        "convert",
        path(&source),
        "--as-written",
        "--to",
        "pez",
        "-o",
        path(&default),
        "--report",
        path(&default_report),
    ]);
    let default_sections = report_sections(&serde_json::from_slice(&fs::read(&default_report)?)?);
    assert!(!default_sections.is_empty());
    assert!(
        default_sections.iter().all(|section| section == "inote_2"),
        "default PEZ report mentioned {default_sections:?}"
    );

    let strict = urg(&[
        "convert",
        path(&source),
        "--as-written",
        "--chart",
        "remaster",
        "--to",
        "pez",
        "--strategy",
        "strict",
        "-o",
        path(&dir.path().join("strict.pez")),
    ]);
    let stderr = String::from_utf8_lossy(&strict.stderr);
    assert!(!strict.status.success(), "{stderr}");
    assert!(stderr.contains("inote_6"), "{stderr}");
    assert!(!stderr.contains("inote_2"), "{stderr}");
    Ok(())
}

#[test]
fn writing_pbc_from_the_exported_phigros_chart_preserves_the_last_hold() -> std::io::Result<()> {
    let dir = tempfile::tempdir()?;
    let pgr = dir.path().join("official.pez");
    let pbc = dir.path().join("via-official.pez");
    let report = dir.path().join("via-official.json");
    checked(&[
        "convert",
        path(&song().join("Unary.adx")),
        "--chart",
        "remaster",
        "--strategy",
        "presentation",
        "--to",
        "pez",
        "--pez-format",
        "pgr",
        "--keep-source",
        "-o",
        path(&pgr),
    ]);
    // Ignore the preserved Simai source. The long final Hold outlasts the last onset by more than a second.
    checked(&[
        "convert",
        path(&pgr),
        "--as-written",
        "--to",
        "pez",
        "--pez-format",
        "pbc",
        "-o",
        path(&pbc),
        "--report",
        path(&report),
    ]);
    let data: serde_json::Value = serde_json::from_slice(&fs::read(report)?)?;
    assert_eq!(codes(&data), ["pbc.export.time_rounded"]);
    let timing = json(&checked(&[
        "diff",
        path(&pgr),
        path(&pbc),
        "--as-written",
        "--timing",
        "lines",
        "--tolerance-ms",
        "0.5",
        "--json",
    ]));
    assert_eq!(timing["status"], "matched", "{timing}");
    assert_eq!(timing["after"]["fake"], 0);
    assert!(
        timing["after"]["last_end_seconds"]
            .as_f64()
            .is_some_and(|end| end > 161.77)
    );
    assert_judgments(&pbc, "chart", 1770);
    Ok(())
}
