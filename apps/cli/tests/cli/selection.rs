//! Difficulty selection must agree across conversion, mods, reporting and output.

use std::fs;

use serde_json::Value;

use super::{checked, codes, json, path, urg};

const TWO: &str = "&title=Two\n&inote_2=(120){4}1b,E\n&inote_6=(120){4}3,4,E\n";

#[test]
fn urc_selection_limits_strict_conversion_and_preserves_both_playfields() -> std::io::Result<()> {
    let dir = tempfile::tempdir()?;
    let source = dir.path().join("maidata.txt");
    let archive = dir.path().join("selected.urc");
    fs::write(&source, TWO)?;
    // Basic's break cannot be converted exactly. Neither its loss nor its notes belong in this report.
    let output = checked(&[
        "convert",
        path(&source),
        "--to",
        "urc",
        "--playfield",
        "lines",
        "--strategy",
        "strict",
        "--chart",
        "remaster",
        "-o",
        path(&archive),
        "--json",
    ]);
    assert_eq!(json(&output)["report"]["summary"]["source_objects"], 2);
    let info = json(&checked(&["info", path(&archive), "--json"]));
    let charts = info["charts"].as_array().expect("chart list");
    assert_eq!(charts.len(), 1);
    assert_eq!(charts[0]["id"], "remaster");
    assert!(charts[0]["ring"].is_object() && charts[0]["lines"].is_object());

    let report = dir.path().join("result.json");
    fs::write(&report, b"existing")?;
    let previous = fs::read(&archive)?;
    let missing = urg(&[
        "convert",
        path(&source),
        "--to",
        "urc",
        "--playfield",
        "lines",
        "--chart",
        "absent",
        "--report",
        path(&report),
        "-o",
        path(&archive),
    ]);
    assert!(!missing.status.success());
    assert!(String::from_utf8_lossy(&missing.stderr).contains("absent"));
    assert_eq!(fs::read(&report)?, b"existing");
    assert_eq!(fs::read(&archive)?, previous);
    Ok(())
}

#[test]
fn urc_selection_works_without_conversion_and_rejects_missing_ids_before_writing() -> std::io::Result<()> {
    let dir = tempfile::tempdir()?;
    let source = dir.path().join("maidata.txt");
    let all = dir.path().join("all.json");
    fs::write(&source, TWO)?;
    checked(&["convert", path(&source), "--to", "urc", "-o", path(&all)]);
    let mut document: Value = serde_json::from_slice(&fs::read(&all)?)?;
    assert_eq!(document["charts"].as_array().expect("all charts").len(), 2);
    document["charts"][0]["future_field"] = "basic".into();
    document["charts"][1]["future_field"] = "remaster".into();
    fs::write(&all, serde_json::to_vec(&document)?)?;
    for command in ["convert", "export"] {
        let selected = json(&checked(&[
            command,
            path(&all),
            "--to",
            "urc",
            "--chart",
            "remaster",
            "-o",
            "-",
        ]));
        assert_eq!(selected["charts"], serde_json::json!([document["charts"][1]]));
        let missing = dir.path().join("missing.urc");
        let output = urg(&[
            command,
            path(&all),
            "--to",
            "urc",
            "--chart",
            "unknown",
            "-o",
            path(&missing),
        ]);
        assert!(!output.status.success());
        assert!(String::from_utf8_lossy(&output.stderr).contains("unknown"));
        assert!(!missing.exists());
    }
    Ok(())
}

#[test]
fn an_unselected_line_chart_cannot_block_rotation_of_a_ring_chart() -> std::io::Result<()> {
    let dir = tempfile::tempdir()?;
    let song = dir.path().join("mixed.json");
    let svg = dir.path().join("frame.svg");
    let ma2 = dir.path().join("out.ma2");
    let source = dir.path().join("maidata.txt");
    fs::write(&source, TWO)?;
    let mut mixed = json(&checked(&[
        "convert",
        path(&source),
        "--to",
        "urc",
        "--playfield",
        "lines",
        "-o",
        "-",
    ]));
    mixed["charts"][0].as_object_mut().expect("basic").remove("ring");
    mixed["charts"][1].as_object_mut().expect("remaster").remove("lines");
    fs::write(&song, serde_json::to_vec(&mixed)?)?;
    checked(&["validate", path(&song)]);
    for (command, extra) in [
        ("convert", &["--to", "ma2", "-o", path(&ma2)][..]),
        ("frame", &["--playfield", "ring", "--at", "0", "-o", path(&svg)]),
        ("judge", &["--playfield", "ring"]),
        ("judge", &[]),
    ] {
        let mut args = vec![command, path(&song), "--chart", "remaster", "--rotate", "1"];
        args.extend_from_slice(extra);
        checked(&args);
    }
    let all = urg(&["convert", path(&song), "--to", "urc", "--rotate", "1", "-o", "-"]);
    assert!(!all.status.success());
    assert!(String::from_utf8_lossy(&all.stderr).contains("basic"));
    Ok(())
}

#[test]
fn batch_pez_mods_only_visit_the_first_written_chart() -> std::io::Result<()> {
    let dir = tempfile::tempdir()?;
    let source = dir.path().join("maidata.txt");
    let out = dir.path().join("out");
    fs::write(&source, TWO)?;
    for (format, count) in [("pez", 1), ("rpe", 3)] {
        let result = json(&checked(&[
            "batch",
            "convert",
            path(&source),
            "--to",
            format,
            "--line-sway",
            "7",
            "--json",
            "-o",
            path(&out.join(format)),
        ]));
        let job = &result["jobs"][0];
        assert_eq!(job["conversion"]["source_objects"], count, "{result}");
        assert!(!codes(job).iter().any(|code| code == "cli.mods.no_lines"));
    }
    Ok(())
}
