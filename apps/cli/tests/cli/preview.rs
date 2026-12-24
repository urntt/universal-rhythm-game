//! Acceptance cases where the encoder can lose information after a successful playfield conversion.

use std::fs;

use super::{checked, json, path, urg, urg_with_stdin};

const PRECISE: &[u8] = b"&title=Test\n&first=0.1235\n&inote_2=(120){4}1,2,E\n";

#[test]
fn rpe_bpm_precision_loss_is_located_and_stops_strict_conversion() -> std::io::Result<()> {
    let dir = tempfile::tempdir()?;
    let output = dir.path().join("chart.json");
    let source = b"&inote_2=(120){4}1,(123.123456789123456789)2,E\n";
    let mut args = vec!["convert", "-", "--to", "rpe", "-o", path(&output), "--json"];
    args.extend(["--strategy", "strict"]);
    let stopped = urg_with_stdin(&args, source);
    assert_eq!(stopped.status.code(), Some(1));
    assert!(!output.exists());
    let warning = &json(&stopped)["diagnostics"][0];
    assert_eq!(warning["code"], "rpe.export.bpm_rounded");
    assert_eq!(warning["location"]["path"], "BPMList[1].bpm");
    let result = urg_with_stdin(&args[..args.len() - 2], source);
    assert!(result.status.success());
    assert!(output.is_file());
    assert_eq!(json(&result)["diagnostics"][0]["code"], "rpe.export.bpm_rounded");
    Ok(())
}

#[test]
fn reports_group_changes_by_code_and_fidelity_across_difficulties() -> std::io::Result<()> {
    let dir = tempfile::tempdir()?;
    let source = dir.path().join("maidata.txt");
    let output = dir.path().join("song.urc");
    let report = dir.path().join("report.json");
    let page = dir.path().join("report.html");
    fs::write(&source, "&inote_2=(120){4}1b,2,E\n&inote_3=(120){4}3b,4-8[4:1],E\n")?;
    let args = [
        "convert",
        path(&source),
        "--to",
        "urc",
        "--playfield",
        "lines",
        "-o",
        path(&output),
    ];
    let result = json(&checked(&[&args[..], &["--json", "--report", path(&report)]].concat()));
    let file: serde_json::Value = serde_json::from_slice(&fs::read(report)?)?;
    assert_eq!(file["by_code"]["convert.break_lost"]["lost"], 2);
    assert_eq!(file["by_code"]["convert.slide_to_drags"]["approximated"], 1);
    assert_eq!(file["by_code"], result["report"]["by_code"]);
    let text = checked(&[&args[..], &["--report", path(&page)]].concat());
    assert!(String::from_utf8_lossy(&text.stderr).contains("convert.break_lost: 0 approximated, 2 lost"));
    let html = fs::read_to_string(page)?;
    assert!(html.contains("convert.break_lost</td><td>0</td><td>2</td>"));
    Ok(())
}

#[test]
fn batch_discovery_failures_respect_input_order_and_fail_fast() -> std::io::Result<()> {
    let dir = tempfile::tempdir()?;
    let source = dir.path().join("maidata.txt");
    fs::write(&source, PRECISE)?;
    for (index, missing) in ["missing.urc", "*.adx", "[*.urc"].iter().enumerate() {
        let bad = dir.path().join(missing);
        let out = dir.path().join(format!("out{index}"));
        let mut args = vec![
            "batch",
            "convert",
            path(&bad),
            path(&source),
            "--to",
            "urc",
            "-o",
            path(&out),
            "--json",
        ];
        args.push("--fail-fast");
        let stopped = json(&urg(&args));
        assert_eq!(stopped["totals"]["failed"], 1, "{stopped}");
        assert_eq!(stopped["totals"]["not_run"], 1);
        assert!(!out.exists());
        args.pop();
        let continued = urg(&args);
        assert_eq!(continued.status.code(), Some(1));
        let result = json(&continued);
        assert_eq!(result["jobs"][0]["input"], path(&bad));
        assert_eq!(result["jobs"][0]["status"], "failed");
        assert_eq!(result["jobs"][1]["status"], "written");
        assert!(out.join("maidata.urc").is_file());
    }
    Ok(())
}

#[test]
fn strict_json_reports_the_original_code_and_location_in_single_and_batch_results() -> std::io::Result<()> {
    let dir = tempfile::tempdir()?;
    let source = dir.path().join("maidata.txt");
    fs::write(&source, "&inote_2=(120){4}1b,2,E\n")?;
    let out = dir.path().join("out");
    let args = [
        "convert",
        path(&source),
        "--to",
        "rpe",
        "--strategy",
        "strict",
        "-o",
        path(&out),
        "--json",
    ];
    let single = json(&urg(&args));
    let batch = json(&urg(&[&["batch"][..], &args].concat()));
    for result in [&single, &batch["jobs"][0]] {
        let issue = &result["diagnostics"][0];
        assert_eq!(issue["code"], "convert.break_lost", "{result}");
        assert_eq!(issue["severity"], "error");
        assert_eq!(issue["location"]["text"]["section"], "inote_2");
    }
    Ok(())
}

#[test]
fn strict_conversion_checks_the_actual_encoding_before_publishing() -> std::io::Result<()> {
    let dir = tempfile::tempdir()?;
    let report = dir.path().join("result.json");
    fs::write(&report, b"previous report")?;
    for (format, name, code) in [
        ("rpe", "chart.json", "rpe.export.offset_rounded"),
        ("ma2", "chart.ma2", "ma2.export.offset"),
    ] {
        let file = dir.path().join(name);
        fs::write(&file, b"previous chart")?;
        let folder = dir.path().join("song");
        for target in [path(&file), "-", path(&folder)] {
            let args = ["convert", "-", "--to", format, "--strategy", "strict", "-o", target];
            let result = urg_with_stdin(&[&args[..], &["--report", path(&report)]].concat(), PRECISE);
            assert_eq!(result.status.code(), Some(1), "{format} {target}");
            assert!(result.stdout.is_empty());
            let error = String::from_utf8_lossy(&result.stderr);
            assert!(
                error.contains("strict conversion stopped") && error.contains(code),
                "{error}"
            );
            assert_eq!(fs::read(&file)?, b"previous chart");
            assert_eq!(fs::read(&report)?, b"previous report");
            assert!(!folder.exists());
        }
        let permissive = urg_with_stdin(&["convert", "-", "--to", format, "-o", "-"], PRECISE);
        assert!(permissive.status.success());
        assert!(String::from_utf8_lossy(&permissive.stderr).contains(code));
    }
    // The PEZ writer stores the sub-millisecond remainder in info.yml.
    let package = urg_with_stdin(
        &["convert", "-", "--to", "pez", "--strategy", "strict", "-o", "-"],
        PRECISE,
    );
    assert!(package.status.success(), "{}", String::from_utf8_lossy(&package.stderr));
    assert!(package.stdout.starts_with(b"PK"));
    Ok(())
}

#[test]
fn strict_batch_and_dry_run_reject_the_same_encoding_loss() -> std::io::Result<()> {
    let dir = tempfile::tempdir()?;
    let source = dir.path().join("maidata.txt");
    fs::write(&source, PRECISE)?;
    let output = dir.path().join("out");
    for extra in [&["--dry-run"][..], &[]] {
        let mut args = vec!["batch", "convert", path(&source), "--to", "rpe", "-o", path(&output)];
        args.extend(["--strategy", "strict", "--reports", "json", "--json"]);
        args.extend_from_slice(extra);
        let result = urg(&args);
        assert_eq!(result.status.code(), Some(1));
        let job = &json(&result)["jobs"][0];
        assert_eq!(job["status"], "failed");
        assert!(
            job["error"]
                .as_str()
                .is_some_and(|e| e.contains("rpe.export.offset_rounded"))
        );
        assert!(!output.join("maidata").exists());
        assert!(!output.join("maidata.report.json").exists());
    }
    Ok(())
}

#[test]
fn dry_run_explains_each_change_and_points_at_the_source_without_writing() -> std::io::Result<()> {
    let dir = tempfile::tempdir()?;
    let source = dir.path().join("maidata.txt");
    fs::write(&source, "&inote_2=(120){4}1b,2,E\n")?;
    let output = dir.path().join("out");
    let mut args = vec![
        "batch",
        "convert",
        path(&source),
        "--to",
        "rpe",
        "-o",
        path(&output),
        "--dry-run",
    ];
    let text = checked(&args);
    let log = String::from_utf8_lossy(&text.stderr);
    assert!(log.contains("convert.break_lost") && log.contains("inote_2"), "{log}");
    args.push("--json");
    let dry = json(&checked(&args));
    let job = &dry["jobs"][0];
    assert_eq!(job["conversion"]["source_objects"], 2);
    assert_eq!(job["changes"][0]["diagnostic"]["code"], "convert.break_lost");
    assert_eq!(
        job["changes"][0]["diagnostic"]["location"]["text"]["section"],
        "inote_2"
    );
    assert!(!output.exists());
    Ok(())
}
