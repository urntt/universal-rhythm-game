//! End-to-end tests that run the `urg` binary on test fixtures and official song packages.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

use serde_json::Value;

#[path = "cli/packages.rs"]
mod packages;
#[path = "cli/preview.rs"]
mod preview;
#[path = "cli/selection.rs"]
mod selection;
#[path = "cli/timing.rs"]
mod timing;
#[path = "cli/unary.rs"]
mod unary;

fn samples() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/samples")
}

fn urg(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_urg"))
        .args(args)
        .env_remove("URG_CONFIG")
        .output()
        .expect("the urg binary runs")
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

/// Runs `urg` with `input` on standard input.
fn urg_with_stdin(args: &[&str], input: &[u8]) -> Output {
    let mut child = Command::new(env!("CARGO_BIN_EXE_urg"))
        .args(args)
        .env_remove("URG_CONFIG")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("the urg binary runs");
    let mut stdin = child.stdin.take().expect("stdin is piped");
    let input = input.to_vec();
    // Write from another thread so a large output cannot block the child while it waits for more input.
    let writer = std::thread::spawn(move || stdin.write_all(&input));
    let output = child.wait_with_output().expect("urg finishes");
    writer
        .join()
        .expect("the writer thread finishes")
        .expect("stdin accepts the chart");
    output
}

fn path(path: &Path) -> &str {
    path.to_str().expect("test paths are UTF-8")
}

fn json(output: &Output) -> Value {
    serde_json::from_slice(&output.stdout).unwrap_or_else(|error| {
        panic!(
            "stdout is not JSON ({error}): {}",
            String::from_utf8_lossy(&output.stdout)
        )
    })
}

fn codes(value: &Value) -> Vec<String> {
    value["diagnostics"]
        .as_array()
        .map(|items| {
            items
                .iter()
                .filter_map(|item| item["code"].as_str().map(str::to_owned))
                .collect()
        })
        .unwrap_or_default()
}

#[test]
fn as_written_inspects_the_package_chart_without_restoring_the_original() -> std::io::Result<()> {
    let dir = tempfile::tempdir()?;
    for (format, sample, original, encoded) in [
        ("pez", "simai/features", "ring", "lines"),
        ("adx", "rpe/features/chart.json", "lines", "ring"),
    ] {
        let source = samples().join(sample);
        let archive = dir.path().join(format!("sample.{format}"));
        let converted = urg(&[
            "convert",
            path(&source),
            "--to",
            format,
            "--keep-source",
            "-o",
            path(&archive),
        ]);
        assert!(
            converted.status.success(),
            "{}",
            String::from_utf8_lossy(&converted.stderr)
        );
        let restored = urg(&["info", "--json", path(&archive)]);
        assert!(json(&restored)["charts"][0][original].is_object());
        let shown = urg(&["info", "--json", "--as-written", path(&archive)]);
        assert!(shown.status.success(), "{}", String::from_utf8_lossy(&shown.stderr));
        let actual = json(&shown);
        assert!(actual["charts"][0][encoded].is_object());
        assert!(actual["charts"][0][original].is_null());
        let piped = urg_with_stdin(&["info", "--json", "--as-written", "-"], &fs::read(&archive)?);
        assert_eq!(json(&piped), actual);
        let check = urg(&["validate", "--json", "--as-written", path(&archive)]);
        assert!(!codes(&json(&check)).iter().any(|code| code.starts_with("urc.source.")));
        let diff = urg(&["diff", "--as-written", path(&source), path(&archive)]);
        assert_eq!(diff.status.code(), Some(1));
        let batch = dir.path().join(format!("batch-{format}"));
        let output = urg(&[
            "batch",
            "convert",
            path(&archive),
            "--as-written",
            "--to",
            "urc",
            "-o",
            path(&batch),
        ]);
        assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
        let reread = urg(&["info", "--json", path(&batch.join("sample.urc"))]);
        assert_eq!(json(&reread)["charts"], actual["charts"]);
        let batch = urg(&["batch", "validate", "--json", "--as-written", path(&archive)]);
        assert_eq!(codes(&json(&batch)["jobs"][0]), codes(&json(&check)));
        let again = urg(&["info", "--json", path(&archive)]);
        assert_eq!(json(&again), json(&restored));
    }
    Ok(())
}

#[test]
fn piped_song_packages_keep_resources_with_explicit_and_detected_formats() -> std::io::Result<()> {
    let dir = tempfile::tempdir()?;
    for (to, sample, chart, audio) in [
        ("adx", "simai/features", "maidata.txt", "track.mp3"),
        ("pez", "rpe/features", "chart.json", "music.ogg"),
    ] {
        let source = dir.path().join(to);
        fs::create_dir(&source)?;
        fs::copy(samples().join(sample).join(chart), source.join(chart))?;
        let media: Vec<u8> = (0..128 * 1024).map(|index| (index % 251) as u8).collect();
        fs::write(source.join(audio), &media)?;
        let package = urg(&["convert", path(&source), "--to", to, "-o", "-"]);
        assert!(package.status.success(), "{}", String::from_utf8_lossy(&package.stderr));
        assert!(package.stdout.starts_with(b"PK\x03\x04"));
        let renamed = source.join("unknown.zip");
        fs::write(&renamed, &package.stdout)?;
        let from_file = urg(&["info", "--json", path(&renamed)]);
        assert!(
            from_file.status.success(),
            "{}",
            String::from_utf8_lossy(&from_file.stderr)
        );
        let from_pipe = urg_with_stdin(&["info", "--json", "-"], &package.stdout);
        assert!(
            from_pipe.status.success(),
            "{}",
            String::from_utf8_lossy(&from_pipe.stderr)
        );
        assert_eq!(json(&from_file), json(&from_pipe));
        let result = source.join("converted");
        let output = urg_with_stdin(&["import", "--format", to, "-", "-o", path(&result)], &package.stdout);
        assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
        assert_eq!(fs::read(result.join(audio))?, media);
    }
    Ok(())
}

#[test]
fn info_counts_simai_notes() {
    let output = urg(&["info", "--json", path(&samples().join("simai/features"))]);
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    let info = json(&output);
    assert_eq!(info["source_format"], "simai");
    let chart = &info["charts"][0];
    assert_eq!(chart["id"], "expert");
    assert_eq!(chart["level"], "7");
    assert_eq!(chart["ring"]["slides"], 5);
    assert_eq!(chart["ring"]["touch_holds"], 1);
    assert_eq!(chart["bpm_max"], "150");
}

#[test]
fn info_counts_rpe_lines() {
    let output = urg(&["info", "--json", path(&samples().join("rpe/features/chart.json"))]);
    assert!(output.status.success());
    let chart = &json(&output)["charts"][0];
    assert_eq!(chart["lines"]["lines"], 2);
    assert_eq!(chart["lines"]["fake"], 1);
    assert_eq!(chart["offset_seconds"], "0.12");
}

#[test]
fn stress_writes_a_chart_that_reads_back() {
    let dir = tempfile::tempdir().unwrap();
    let chart = dir.path().join("stress.json");
    let output = urg(&[
        "stress",
        "--playfield",
        "lines",
        "--seconds",
        "5",
        "--notes-per-second",
        "40",
        "--lines",
        "8",
        "--moves-per-beat",
        "2",
        "-o",
        path(&chart),
    ]);
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    let output = urg(&["info", "--json", path(&chart)]);
    assert!(output.status.success());
    assert_eq!(json(&output)["charts"][0]["lines"]["lines"], 8);

    let output = urg(&["stress", "--chord", "9", "-o", path(&dir.path().join("refused.json"))]);
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("chords must have 1 to 8 notes"));
}

#[test]
fn validate_locates_broken_json_and_fails() {
    let output = urg(&["validate", "--json", path(&samples().join("broken/truncated.json"))]);
    assert_eq!(output.status.code(), Some(1));
    let result = json(&output);
    assert_eq!(result["ok"], false);
    assert_eq!(codes(&result), ["format.unreadable"]);
    assert!(result["diagnostics"][0]["location"].is_object());
}

#[test]
fn validate_keeps_going_past_unreadable_simai_notes() {
    let output = urg(&["validate", "--json", path(&samples().join("broken"))]);
    assert!(output.status.success(), "unreadable notes are warnings");
    let found = codes(&json(&output));
    assert!(
        found.iter().filter(|code| *code == "simai.unreadable_note").count() >= 2,
        "{found:?}"
    );
    // The notes kept as raw text are counted apart from the notes that were read.
    let info = urg(&["info", path(&samples().join("broken"))]);
    assert!(info.status.success());
    let text = String::from_utf8_lossy(&info.stdout);
    assert!(
        text.contains("  Ring: 2 tap, 0 hold, 0 touch, 0 touch hold, 0 slide (0 break), 4 unreadable\n"),
        "{text}"
    );
    let info = json(&urg(&["info", "--json", path(&samples().join("broken"))]));
    assert_eq!(info["charts"][0]["ring"]["raw"], 4);
}

#[test]
fn validate_warns_about_newer_versions_and_unknown_fields() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("urc.json");
    fs::write(
        &file,
        r#"{"format":"urc","version":"0.7","metadata":{"title":"Song","subtitel":"typo"},"charts":[]}"#,
    )
    .unwrap();
    let output = urg(&["validate", "--json", path(&file)]);
    assert!(output.status.success(), "a newer minor version is still read");
    let result = json(&output);
    assert_eq!(codes(&result), ["urc.newer_version", "urc.unknown_field"]);
    assert_eq!(result["diagnostics"][1]["location"]["path"], "metadata.subtitel");
}

#[test]
fn converting_and_repacking_a_newer_urc_keeps_the_unrecognized_fields() {
    let dir = tempfile::tempdir().unwrap();
    let chart = br#"{"format":"urc","version":"0.7","metadata":{"title":"Song","ruby":"future"},
        "charts":[{"id":"normal","timing":{"tempo":[{"beat":"0","bpm":"120"}]},
        "ring":{"notes":[{"id":1,"beat":"1","type":"tap","key":3,"trail":{"width":2}}]}}]}"#;
    let archive = dir.path().join("converted.urc");
    let result = urg_with_stdin(
        &[
            "convert",
            "-",
            "--to",
            "urc",
            "--playfield",
            "lines",
            "-o",
            path(&archive),
        ],
        chart,
    );
    assert!(result.status.success(), "{}", String::from_utf8_lossy(&result.stderr));
    let folder = dir.path().join("song");
    let result = urg(&["unpack", path(&archive), "-o", path(&folder)]);
    assert!(result.status.success(), "{}", String::from_utf8_lossy(&result.stderr));
    let again = dir.path().join("again.urc");
    let result = urg(&["pack", path(&folder), "-o", path(&again)]);
    assert!(result.status.success(), "{}", String::from_utf8_lossy(&result.stderr));
    let result = urg(&["convert", path(&again), "--to", "urc", "-o", "-"]);
    assert!(result.status.success(), "{}", String::from_utf8_lossy(&result.stderr));
    let saved = json(&result);
    assert_eq!(saved["version"], "0.7");
    assert_eq!(saved["metadata"]["ruby"], "future");
    assert_eq!(saved["charts"][0]["ring"]["notes"][0]["trail"]["width"], 2);
    assert!(saved["charts"][0]["lines"].is_object());
}

#[test]
fn validate_warns_about_stretches_that_need_more_fingers() {
    // A hold on key 1 for a whole note while three taps are hit together.
    let chart = b"&first=0\n&inote_5=(120){4}1h[1:1],2/3/4,,,,5/6,E\n";
    let output = urg_with_stdin(&["validate", "--json", "--fingers", "3", "-"], chart);
    assert!(output.status.success(), "a crowded stretch is only a warning");
    let result = json(&output);
    assert_eq!(codes(&result), ["cli.fingers.crowded"]);
    assert_eq!(
        result["diagnostics"][0]["message"],
        "chart `master` needs 4 fingers at once at 0.500 s"
    );
    assert_eq!(result["diagnostics"][0]["location"]["text"]["section"], "inote_5");
    let output = urg_with_stdin(&["validate", "--json", "--fingers", "1", "-"], chart);
    assert_eq!(codes(&json(&output)), ["cli.fingers.crowded", "cli.fingers.crowded"]);
    let output = urg_with_stdin(&["validate", "--json", "--fingers", "4", "-"], chart);
    assert!(codes(&json(&output)).is_empty());
}

#[test]
fn a_simai_folder_is_read_whatever_the_case_of_its_chart_file() {
    let dir = tempfile::tempdir().unwrap();
    let song = dir.path().join("packs").join("Song");
    fs::create_dir_all(&song).unwrap();
    fs::write(song.join("Maidata.TXT"), "&title=Case\n&inote_5=(120){4}1,E\n").unwrap();
    fs::write(song.join("Track.MP3"), "").unwrap();
    let output = urg(&["info", "--json", path(&song)]);
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    let value = json(&output);
    assert_eq!(value["title"], "Case");
    assert_eq!(value["resources"][0]["path"], "Track.MP3");
    // The packs folder reads as an unpacked AstroDX package, and a batch search finds the song.
    let output = urg(&["info", "--json", path(&dir.path().join("packs"))]);
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    let output = urg(&["--json", "batch", "validate", path(dir.path())]);
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    assert_eq!(json(&output)["jobs"].as_array().map(Vec::len), Some(1));
}

#[test]
fn batch_validate_warns_about_stretches_that_need_more_fingers() {
    let dir = tempfile::tempdir().unwrap();
    let song = dir.path().join("song");
    fs::create_dir(&song).unwrap();
    fs::write(
        song.join("maidata.txt"),
        "&first=0\n&inote_5=(120){4}1h[1:1],2/3/4,,,,5/6,E\n",
    )
    .unwrap();
    let output = urg(&["--json", "batch", "validate", "--fingers", "3", path(dir.path())]);
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    let value = json(&output);
    let crowded = |value: &serde_json::Value| -> Vec<serde_json::Value> {
        value["jobs"][0]["diagnostics"]
            .as_array()
            .expect("diagnostics")
            .iter()
            .filter(|diagnostic| diagnostic["code"] == "cli.fingers.crowded")
            .cloned()
            .collect()
    };
    let found = crowded(&value);
    assert_eq!(found.len(), 1);
    assert_eq!(found[0]["location"]["text"]["section"], "inote_5");
    let output = urg(&["--json", "batch", "validate", path(dir.path())]);
    assert!(crowded(&json(&output)).is_empty());
}

#[test]
fn garbage_input_fails_without_crashing() {
    let dir = tempfile::tempdir().unwrap();
    for (name, bytes) in [
        ("chart.json", &b"\xff\xfe\x00garbage{{{"[..]),
        ("chart.urc", &b"PK\x03\x04not really a zip"[..]),
        ("maidata.txt", &b"&inote_1=((((((((((((((((((({{{{{{{[[[[[[[[["[..]),
    ] {
        let file = dir.path().join(name);
        fs::write(&file, bytes).unwrap();
        let output = urg(&["validate", path(&file)]);
        assert_ne!(
            output.status.code(),
            Some(101),
            "{name} made urg panic: {}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
}

#[test]
fn simai_to_rpe_report_points_back_to_the_slides() {
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("out.json");
    let report = dir.path().join("report.json");
    let output = urg(&[
        "convert",
        path(&samples().join("simai/features")),
        "--to",
        "rpe",
        "-o",
        path(&out),
        "--report",
        path(&report),
    ]);
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    let report: Value = serde_json::from_slice(&fs::read(report).unwrap()).unwrap();
    let slide = report["entries"]
        .as_array()
        .unwrap()
        .iter()
        .find(|entry| entry["diagnostic"]["code"] == "convert.slide_to_drags")
        .expect("a slide entry");
    assert_eq!(slide["diagnostic"]["location"]["text"]["section"], "inote_4");
    let chart: Value = serde_json::from_slice(&fs::read(out).unwrap()).unwrap();
    assert!(chart["judgeLineList"][0]["notes"].as_array().unwrap().len() > 30);
}

#[test]
fn report_named_html_is_written_as_a_page() {
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("out.json");
    let report = dir.path().join("Report.HTML");
    let output = urg(&[
        "convert",
        path(&samples().join("simai/features")),
        "--to",
        "rpe",
        "-o",
        path(&out),
        "--report",
        path(&report),
    ]);
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    let page = fs::read_to_string(report).unwrap();
    assert!(page.starts_with("<!DOCTYPE html>"));
    assert!(page.contains("<title>Conversion report: features</title>"));
    assert!(page.contains("Converted to judgment lines"));
    assert!(page.contains("<code>convert.slide_to_drags</code>"));
    assert!(page.contains("inote_4"), "entries point back at the source");
}

#[test]
fn file_outputs_cannot_replace_their_chart_or_recorded_inputs() -> std::io::Result<()> {
    let temp = tempfile::tempdir()?;
    let root = temp.path();
    let chart = root.join("song.json");
    let media = root.join("music.ogg");
    let inputs = root.join("inputs.json");
    let frame = root.join("frame.svg");
    let original = fs::read(samples().join("rpe/features/chart.json"))?;
    fs::write(&chart, &original)?;
    fs::write(&media, b"original music")?;
    fs::write(&inputs, b"[]")?;
    let cases = [
        vec!["convert", path(&chart), "--to", "pgr", "-o", path(&chart)],
        vec!["import", path(&chart), "-o", path(&chart)],
        vec!["frame", path(&chart), "--at", "2", "-o", path(&media)],
        vec!["judge", path(&chart), "--record", path(&chart)],
        vec![
            "judge",
            path(&chart),
            "--record",
            path(&inputs),
            "--inputs",
            path(&inputs),
        ],
        vec![
            "frame",
            path(&chart),
            "--at",
            "2",
            "--inputs",
            path(&inputs),
            "-o",
            path(&inputs),
        ],
        vec![
            "frame",
            path(&chart),
            "--at",
            "2",
            "--record",
            path(&frame),
            "-o",
            path(&frame),
        ],
    ];
    for args in cases {
        let run = urg(&args);
        assert_eq!(run.status.code(), Some(1), "{args:?} {run:?}");
        assert!(String::from_utf8_lossy(&run.stderr).contains("conflict"));
        assert_eq!(fs::read(&chart)?, original);
        assert_eq!(fs::read(&media)?, b"original music");
        assert_eq!(fs::read(&inputs)?, b"[]");
        assert!(!frame.exists());
    }
    let sibling = root.join("sibling.json");
    fs::write(&sibling, b"replace this result")?;
    assert!(
        urg(&["convert", path(&chart), "--to", "pgr", "-o", path(&sibling)])
            .status
            .success()
    );
    assert!(urg(&["validate", path(&sibling)]).status.success());
    Ok(())
}

#[test]
fn package_conversions_keep_the_archive_they_read_even_with_overwrite() -> std::io::Result<()> {
    let temp = tempfile::tempdir()?;
    let root = temp.path();
    let source = samples().join("rpe/features/chart.json");
    for to in ["pez", "adx", "urc"] {
        let archive = root.join(format!("same.{to}"));
        let run = urg(&["convert", path(&source), "--to", to, "-o", path(&archive)]);
        assert!(run.status.success(), "{run:?}");
        let original = fs::read(&archive)?;
        for extra in [&["--dry-run"][..], &[]] {
            let mut args = vec![
                "--json",
                "batch",
                "convert",
                path(&archive),
                "--to",
                to,
                "-o",
                path(root),
                "--name",
                "same",
                "--existing",
                "overwrite",
            ];
            args.extend_from_slice(extra);
            let run = urg(&args);
            assert_eq!(run.status.code(), Some(1), "{args:?} {}", json(&run));
            assert!(
                json(&run)["jobs"][0]["error"]
                    .as_str()
                    .is_some_and(|e| e.contains("conflict"))
            );
            assert_eq!(fs::read(&archive)?, original);
        }
        let run = urg(&["convert", path(&archive), "--to", to, "-o", path(&archive)]);
        assert_eq!(run.status.code(), Some(1));
        assert_eq!(fs::read(&archive)?, original);
    }
    Ok(())
}

#[test]
fn unpacked_song_outputs_distinguish_shared_music_from_the_chart() -> std::io::Result<()> {
    let temp = tempfile::tempdir()?;
    let input = temp.path().join("source.json");
    let out = temp.path();
    let chart = out.join("chart.json");
    let music = out.join("music.ogg");
    fs::copy(samples().join("rpe/features/chart.json"), &input)?;
    fs::write(&music, b"keep this audio")?;
    let first = urg(&["convert", path(&input), "--to", "rpe", "-o", path(out)]);
    assert!(first.status.success(), "{first:?}");
    assert_eq!(fs::read(&music)?, b"keep this audio");
    let before = fs::read(&chart)?;
    let collision = urg(&["convert", path(&chart), "--to", "pgr", "-o", path(out)]);
    assert_eq!(collision.status.code(), Some(1));
    assert_eq!(fs::read(&chart)?, before);
    assert_eq!(fs::read(&music)?, b"keep this audio");
    Ok(())
}

#[test]
fn report_must_not_replace_the_input_or_one_of_its_resources() -> std::io::Result<()> {
    let temp = tempfile::tempdir()?;
    let input = temp.path().join("input");
    let chart = input.join("source.json");
    let audio = input.join("music.ogg");
    let alias = temp.path().join("linked.json");
    let output = temp.path().join("result.pez");
    fs::create_dir(&input)?;
    fs::copy(samples().join("rpe/features/chart.json"), &chart)?;
    fs::write(&audio, b"original audio")?;
    let mut cases = vec![(&chart, &chart), (&input, &chart), (&chart, &audio)];
    match fs::hard_link(&chart, &alias) {
        Ok(()) => cases.push((&chart, &alias)),
        Err(error)
            if matches!(
                error.kind(),
                std::io::ErrorKind::PermissionDenied | std::io::ErrorKind::Unsupported
            ) => {}
        Err(error) => return Err(error),
    }
    let original = fs::read(&chart)?;

    for (source, report) in cases {
        let run = urg(&[
            "convert",
            path(source),
            "--to",
            "pez",
            "-o",
            path(&output),
            "--report",
            path(report),
        ]);
        assert_eq!(fs::read(&chart)?, original);
        if report == &alias {
            assert_eq!(fs::read(&alias)?, original);
        }
        assert_eq!(fs::read(&audio)?, b"original audio");
        assert_eq!(run.status.code(), Some(1), "{run:?}");
        assert!(String::from_utf8_lossy(&run.stderr).contains("report"));
        assert!(!output.exists());
    }
    Ok(())
}

#[test]
fn report_must_not_replace_chart_outputs_or_turn_them_into_folders() -> std::io::Result<()> {
    let temp = tempfile::tempdir()?;
    let input = temp.path().join("input");
    fs::create_dir(&input)?;
    fs::copy(samples().join("rpe/features/chart.json"), input.join("chart.json"))?;
    fs::write(input.join("music.ogg"), b"original audio")?;
    let run = |to: &str, output: &Path, report: &Path| {
        urg(&[
            "convert",
            path(&input),
            "--to",
            to,
            "-o",
            path(output),
            "--report",
            path(report),
        ])
    };
    let output = temp.path().join("out");
    let archive = temp.path().join("out.pez");
    for (to, chart, report) in [
        ("pez", &archive, archive.clone()),
        ("pez", &archive, input.join("../out.pez")),
        ("pez", &archive, archive.join("report.html")),
        ("pez", &output, output.join("chart.json")),
        ("pez", &output, output.join("info.yml")),
        ("pez", &output, output.join("music.ogg")),
        ("simai", &output, output.join("track.ogg")),
        ("simai", &output, output.join("maidata.txt")),
        ("pbc", &output, output.join("chart.pbc")),
    ] {
        let result = run(to, chart, &report);
        assert_eq!(result.status.code(), Some(1), "{to} {report:?} {result:?}");
        assert!(String::from_utf8_lossy(&result.stderr).contains("report"));
        assert!(!chart.exists(), "conflict found too late for {report:?}");
    }
    #[cfg(any(windows, target_os = "macos"))]
    assert!(!run("pez", &archive, &temp.path().join("OUT.PEZ")).status.success());
    fs::create_dir(&output)?;
    fs::write(output.join("chart.json"), b"old chart")?;
    assert!(!run("pez", &output, &output.join("chart.json")).status.success());
    assert_eq!(fs::read(output.join("chart.json"))?, b"old chart");
    let report = output.join("report.html");
    assert!(run("pez", &output, &report).status.success());
    assert!(fs::read_to_string(&report)?.contains("<html"));
    assert_eq!(fs::read(output.join("music.ogg"))?, b"original audio");
    Ok(())
}

/// The first output must not change what a later job reads. A failed preview must predict the same job.
fn check_batch_conflict(args: &[&str], original: &Path) -> std::io::Result<()> {
    let before = fs::read(original)?;
    for extra in [&["--dry-run"][..], &[]] {
        let mut command = vec!["--json", "batch"];
        command.extend_from_slice(args);
        command.extend(["--existing", "overwrite", "--fail-fast"]);
        command.extend_from_slice(extra);
        let result = urg(&command);
        let log = json(&result);
        assert_eq!(result.status.code(), Some(1), "{log}");
        assert_eq!(log["jobs"][0]["status"], "failed", "{log}");
        assert_eq!(log["totals"]["not_run"], 1, "{log}");
        assert!(
            log["jobs"][0]["error"].as_str().is_some_and(|e| e.contains("conflict")),
            "{log}"
        );
        assert_eq!(fs::read(original)?, before);
    }
    Ok(())
}

#[test]
fn bare_input_names_use_the_current_directory_for_resources_and_batch_planning() -> std::io::Result<()> {
    let temp = tempfile::tempdir()?;
    let dir = temp.path();
    let run = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_urg"))
            .current_dir(dir)
            .args(args)
            .env_remove("URG_CONFIG")
            .output()
    };
    fs::copy(samples().join("simai/features/maidata.txt"), dir.join("maidata.txt"))?;
    fs::copy(samples().join("rpe/features/chart.json"), dir.join("other.json"))?;
    fs::write(dir.join("track.ogg"), b"audio")?;
    fs::write(dir.join("bg.png"), b"cover")?;
    fs::create_dir(dir.join("nested"))?;
    fs::write(dir.join("nested/track.mp3"), b"not part of this song")?;
    for (input, target) in [
        ("maidata.txt", "bare.adx"),
        ("./maidata.txt", "explicit.adx"),
        (".", "folder.adx"),
    ] {
        let result = run(&["--json", "convert", input, "--to", "adx", "-o", target])?;
        assert!(result.status.success(), "{result:?}");
        assert_eq!(
            zip_names(&dir.join(target)),
            [
                "URG Sample Features/bg.png",
                "URG Sample Features/maidata.txt",
                "URG Sample Features/track.ogg"
            ]
        );
    }
    for extra in [&["--dry-run"][..], &[]] {
        let mut args = vec![
            "--json",
            "batch",
            "convert",
            "maidata.txt",
            "other.json",
            "--to",
            "adx",
            "-o",
            "out",
        ];
        args.extend_from_slice(extra);
        let result = run(&args)?;
        assert!(result.status.success(), "{}", json(&result));
        assert_eq!(json(&result)["jobs"].as_array().map(Vec::len), Some(2));
    }
    assert_eq!(
        zip_names(&dir.join("bare.adx")),
        zip_names(&dir.join("out/maidata.adx"))
    );
    Ok(())
}

#[test]
fn batch_cannot_overwrite_a_later_input_archive_named_by_title() -> std::io::Result<()> {
    let temp = tempfile::tempdir()?;
    let root = temp.path();
    let source = samples().join("simai/features");
    let other = samples().join("rpe/features/chart.json");
    let archive = root.join("URG Sample Features.pez");
    assert!(
        urg(&["convert", path(&other), "--to", "pez", "-o", path(&archive)])
            .status
            .success()
    );
    let args = [
        "convert",
        path(&source),
        path(&archive),
        "--to",
        "pez",
        "-o",
        path(root),
        "--name",
        "{title}",
    ];
    check_batch_conflict(&args, &archive)?;
    let previous = fs::read(&archive)?;
    for (policy, status) in [("skip", "skipped"), ("rename", "written")] {
        let mut command = vec!["--json", "batch"];
        command.extend(args);
        command.extend(["--existing", policy]);
        let run = urg(&command);
        assert!(run.status.success(), "{}", json(&run));
        assert_eq!(json(&run)["jobs"][0]["status"], status);
        assert_eq!(fs::read(&archive)?, previous);
    }
    assert!(root.join("URG Sample Features (2).pez").is_file());
    Ok(())
}

#[test]
fn batch_reports_and_loose_files_protect_other_charts_and_their_music() -> std::io::Result<()> {
    let temp = tempfile::tempdir()?;
    let root = temp.path();
    let first = root.join("alpha.json");
    let out = root.join("out");
    let folder = out.join("alpha");
    let chart = folder.join("chart.json");
    let next = folder.join("second.json");
    let music = folder.join("music.ogg");
    let report = out.join("alpha.report.json");
    fs::create_dir_all(&folder)?;
    fs::copy(samples().join("rpe/features/chart.json"), &first)?;
    fs::write(root.join("music.ogg"), b"music from the first chart")?;
    fs::write(&music, b"music still needed by another chart")?;
    fs::copy(&first, &report)?;
    fs::copy(&first, &chart)?;
    fs::copy(&first, &next)?;
    let original = fs::read(&chart)?;
    for other in [&report, &chart, &next] {
        let args = [
            "convert",
            path(&first),
            path(other),
            "--to",
            "rpe",
            "-o",
            path(&out),
            "--reports",
            "json",
        ];
        check_batch_conflict(&args, other)?;
        assert_eq!(fs::read(&chart)?, original);
        assert_eq!(fs::read(&music)?, b"music still needed by another chart");
        assert_eq!(fs::read(&report)?, original);
    }
    Ok(())
}

#[test]
fn batch_protects_processed_inputs_and_reserves_missing_references() -> std::io::Result<()> {
    let temp = tempfile::tempdir()?;
    let input = temp.path().join("source");
    let folder = temp.path().join("out/alpha");
    let out = temp.path().join("out");
    fs::create_dir_all(&folder)?;
    fs::create_dir_all(&input)?;
    let alpha = input.join("alpha.json");
    let next = folder.join("beta.json");
    fs::copy(samples().join("rpe/features/chart.json"), &alpha)?;
    fs::copy(&alpha, &next)?;
    fs::write(input.join("music.ogg"), b"do not inject into beta")?;
    for (first, last, status) in [(&alpha, &next, 0), (&next, &alpha, 1)] {
        for extra in [&["--dry-run"][..], &[]] {
            let mut args = vec![
                "--json",
                "batch",
                "convert",
                path(first),
                path(last),
                "--to",
                "rpe",
                "-o",
                path(&out),
                "--existing",
                "overwrite",
            ];
            args.extend_from_slice(extra);
            let run = urg(&args);
            let log = json(&run);
            assert_eq!(run.status.code(), Some(1), "{log}");
            assert_eq!(log["jobs"][status]["status"], "failed", "{log}");
            assert!(
                log["jobs"][status]["error"]
                    .as_str()
                    .is_some_and(|e| e.contains("music.ogg"))
            );
            assert_eq!(log["totals"]["failed"], 1);
            assert!(!folder.join("music.ogg").exists());
            assert!(!folder.join("chart.json").exists());
        }
    }
    assert!(out.join("beta/chart.json").is_file());
    Ok(())
}

#[test]
fn batch_does_not_replace_hard_links_to_another_input() -> std::io::Result<()> {
    let temp = tempfile::tempdir()?;
    let out = temp.path().join("out");
    fs::create_dir(&out)?;
    let first = temp.path().join("a.json");
    let second = temp.path().join("b.json");
    let report = out.join("a.report.json");
    fs::copy(samples().join("rpe/features/chart.json"), &first)?;
    fs::copy(&first, &second)?;
    match fs::hard_link(&second, &report) {
        Ok(()) => {}
        Err(e)
            if matches!(
                e.kind(),
                std::io::ErrorKind::PermissionDenied | std::io::ErrorKind::Unsupported
            ) =>
        {
            return Ok(());
        }
        Err(e) => return Err(e),
    }
    let args = [
        "convert",
        path(&first),
        path(&second),
        "--to",
        "pez",
        "-o",
        path(&out),
        "--reports",
        "json",
    ];
    check_batch_conflict(&args, &report)?;
    assert!(same_file::is_same_file(&report, &second)?);
    assert!(!out.join("a.pez").exists());
    Ok(())
}

#[test]
fn batch_pack_protects_resources_of_other_folders() -> std::io::Result<()> {
    let temp = tempfile::tempdir()?;
    let first = temp.path().join("alpha");
    let second = temp.path().join("second");
    let input = samples().join("rpe/features/chart.json");
    for folder in [&first, &second] {
        assert!(urg(&["import", path(&input), "-o", path(folder)]).status.success());
    }
    let manifest = second.join("urc.json");
    let data = fs::read_to_string(&manifest)?;
    assert!(data.contains("music.ogg"));
    fs::write(manifest, data.replace("music.ogg", "alpha.urc"))?;
    let media = second.join("alpha.urc");
    fs::write(&media, b"preserve original resource")?;
    check_batch_conflict(&["pack", path(&first), path(&second), "-o", path(&second)], &media)?;
    Ok(())
}

#[test]
fn batch_unpack_cannot_overwrite_a_second_source_inside_the_first_output() -> Result<(), Box<dyn std::error::Error>> {
    let temp = tempfile::tempdir()?;
    let out = temp.path().join("output");
    let first = temp.path().join("one.urc");
    let folder = out.join("one");
    let second = folder.join("two.urc");
    fs::create_dir_all(&folder)?;
    let chart = samples().join("rpe/features/chart.json");
    assert!(urg(&["import", path(&chart), "-o", path(&second)]).status.success());
    let mut zip = zip::ZipWriter::new(fs::File::create(&first)?);
    let options = zip::write::SimpleFileOptions::default();
    zip.start_file("urc.json", options)?;
    zip.write_all(br#"{"format":"urc","version":"0.1"}"#)?;
    zip.start_file("two.urc", options)?;
    zip.write_all(b"would replace a second archive")?;
    zip.finish()?;
    check_batch_conflict(&["unpack", path(&first), path(&second), "-o", path(&out)], &second)?;
    assert!(!folder.join("urc.json").exists());
    Ok(())
}

#[test]
fn batch_existing_policy_covers_the_report_even_when_the_chart_is_absent() -> std::io::Result<()> {
    let temp = tempfile::tempdir()?;
    let input = samples().join("rpe/features/chart.json");
    let out = temp.path();
    let report = out.join("chart.report.html");
    fs::write(&report, b"previous report")?;
    let run = |to: &str, extra: &[&str]| {
        let mut args = vec![
            "--json",
            "batch",
            "convert",
            path(&input),
            "--to",
            to,
            "-o",
            path(out),
            "--reports",
            "html",
        ];
        args.extend_from_slice(extra);
        urg(&args)
    };
    for dry in [true, false] {
        for policy in ["error", "skip", "rename"] {
            let mut extra = vec!["--existing", policy];
            if dry {
                extra.push("--dry-run");
            }
            let result = run("pez", &extra);
            let job = &json(&result)["jobs"][0];
            assert_eq!(result.status.success(), policy != "error", "{job}");
            match policy {
                "error" => {
                    assert_eq!(job["status"], "failed");
                    assert!(job["error"].as_str().is_some_and(|e| e.contains("chart.report.html")));
                }
                "skip" => assert_eq!(job["status"], "skipped"),
                _ => {
                    assert_eq!(job["status"], if dry { "checked" } else { "written" });
                    assert_eq!(job["output"], path(&out.join("chart (2).pez")));
                    assert_eq!(out.join("chart (2).report.html").is_file(), !dry);
                }
            }
            assert_eq!(fs::read(&report)?, b"previous report");
            assert!(!out.join("chart.pez").exists());
        }
    }
    assert!(run("urc", &[]).status.success(), "no conversion means no report");
    assert!(out.join("chart.urc").is_file());
    assert_eq!(fs::read(&report)?, b"previous report");
    assert!(run("pez", &["--existing", "overwrite"]).status.success());
    assert!(fs::read_to_string(&report)?.contains("<html"));
    assert!(out.join("chart.pez").is_file());
    assert_eq!(run("pez", &["--dry-run"]).status.code(), Some(1));
    Ok(())
}

#[test]
fn batch_previews_see_a_file_blocking_a_later_folder_in_either_order() -> std::io::Result<()> {
    let chart = samples().join("rpe/features/chart.json");
    for (nested, to, first_is_folder) in [
        ("a.report.json", "rpe", false),
        ("a.report.json", "rpe", true),
        ("a.pez", "pez", false),
        ("a.pez", "pez", true),
        ("a/chart.json", "rpe", false),
        ("a/chart.json", "rpe", true),
    ] {
        let dir = tempfile::tempdir()?;
        let root = dir.path();
        let parent = root.join("outer");
        let child = root.join("inner");
        let out = root.join("out");
        fs::create_dir(&parent)?;
        fs::create_dir_all(child.join(nested))?;
        fs::copy(&chart, parent.join("a.json"))?;
        fs::copy(&chart, child.join(nested).join("b.json"))?;
        let (first, second) = if first_is_folder {
            (&child, &parent)
        } else {
            (&parent, &child)
        };
        for extra in [&["--dry-run"][..], &[]] {
            let mut args = vec![
                "--json",
                "batch",
                "convert",
                path(first),
                path(second),
                "--to",
                to,
                "-o",
                path(&out),
                "--reports",
                "json",
                "--existing",
                "overwrite",
            ];
            args.extend_from_slice(extra);
            let run = urg(&args);
            let data = json(&run);
            assert_eq!(run.status.code(), Some(1), "{args:?} {data}");
            assert_eq!(data["totals"]["failed"], 1, "{data}");
            assert_eq!(data["jobs"][1]["status"], "failed", "{data}");
            if !extra.is_empty() {
                assert!(!out.exists());
            }
        }
        assert_eq!(out.join(nested).is_dir(), first_is_folder);
    }
    Ok(())
}

#[test]
fn batch_reserves_nested_resource_names_even_for_unpacked_archives() -> Result<(), Box<dyn std::error::Error>> {
    let temp = tempfile::tempdir()?;
    let first = temp.path().join("alpha.urc");
    let children = temp.path().join("children");
    let second = children.join("alpha/beta.urc");
    let out = temp.path().join("out");
    fs::create_dir_all(children.join("alpha"))?;
    let chart = samples().join("rpe/features/chart.json");
    assert!(urg(&["import", path(&chart), "-o", path(&second)]).status.success());
    let mut zip = zip::ZipWriter::new(fs::File::create(&first)?);
    let options = zip::write::SimpleFileOptions::default();
    zip.start_file("urc.json", options)?;
    zip.write_all(br#"{"format":"urc","version":"0.1"}"#)?;
    zip.start_file("beta/urc.json", options)?;
    zip.write_all(b"keep the first output")?;
    zip.finish()?;
    for extra in [&["--dry-run"][..], &[]] {
        let mut args = vec![
            "--json",
            "batch",
            "unpack",
            path(&first),
            path(&children),
            "-o",
            path(&out),
            "--existing",
            "overwrite",
        ];
        args.extend_from_slice(extra);
        let run = urg(&args);
        let data = json(&run);
        assert_eq!(run.status.code(), Some(1), "{data}");
        assert_eq!(data["jobs"][1]["status"], "failed", "{data}");
    }
    assert_eq!(fs::read(out.join("alpha/beta/urc.json"))?, b"keep the first output");
    Ok(())
}

#[test]
fn preview_and_write_agree_on_implicit_parent_folders_and_sibling_outputs() -> std::io::Result<()> {
    let chart = samples().join("rpe/features/chart.json");
    for (policy, status) in [
        ("rename", "written"),
        ("skip", "skipped"),
        ("overwrite", "written"),
        ("error", "failed"),
    ] {
        let dir = tempfile::tempdir()?;
        let input = dir.path().join("input");
        let out = dir.path().join("out");
        fs::create_dir_all(input.join("a"))?;
        fs::copy(&chart, input.join("a.json"))?;
        fs::copy(&chart, input.join("a/b.json"))?;
        let mut args = vec![
            "--json",
            "batch",
            "convert",
            path(&input),
            "--to",
            "rpe",
            "-o",
            path(&out),
            "--reports",
            "json",
            "--existing",
            policy,
            "--dry-run",
        ];
        let preview = json(&urg(&args));
        assert!(!out.exists());
        args.pop();
        let actual = json(&urg(&args));
        let original = &preview["jobs"][1];
        let saved = &actual["jobs"][1];
        assert_eq!(original["output"], saved["output"], "{policy} {preview} {actual}");
        assert_eq!(
            original["status"],
            if status == "written" { "checked" } else { status },
            "{policy}"
        );
        assert_eq!(saved["status"], status, "{policy} {actual}");
        assert!(out.join("a/b/chart.json").is_file());
        if policy == "rename" {
            assert!(out.join("a (2)/chart.json").is_file());
            assert!(out.join("a (2).report.json").is_file());
        } else {
            assert_eq!(out.join("a/chart.json").is_file(), policy == "overwrite");
        }
    }
    Ok(())
}

#[cfg(any(unix, windows))]
#[test]
fn a_name_template_cannot_write_through_a_link_below_the_output_root() -> std::io::Result<()> {
    #[cfg(unix)]
    use std::os::unix::fs::symlink as link_directory;
    #[cfg(windows)]
    use std::os::windows::fs::symlink_dir as link_directory;

    let temp = tempfile::tempdir()?;
    let root = temp.path();
    let out = root.join("out");
    let other = root.join("other");
    fs::create_dir(&out)?;
    fs::create_dir(&other)?;
    match link_directory(&other, out.join("album")) {
        Ok(()) => {}
        Err(e)
            if matches!(
                e.kind(),
                std::io::ErrorKind::PermissionDenied | std::io::ErrorKind::Unsupported
            ) || cfg!(windows) && e.raw_os_error() == Some(1314) =>
        {
            return Ok(());
        }
        Err(e) => return Err(e),
    }
    let chart = samples().join("rpe/features/chart.json");
    for extra in [&["--dry-run"][..], &[]] {
        let mut args = vec![
            "--json",
            "batch",
            "convert",
            path(&chart),
            "--to",
            "pez",
            "-o",
            path(&out),
            "--name",
            "album/{stem}",
            "--reports",
            "json",
            "--existing",
            "rename",
        ];
        args.extend_from_slice(extra);
        let run = urg(&args);
        assert_eq!(run.status.code(), Some(1), "{}", json(&run));
        assert_eq!(fs::read_dir(&other)?.count(), 0);
    }
    Ok(())
}

#[test]
fn blocked_intermediate_folders_fail_even_when_the_last_name_is_free() -> std::io::Result<()> {
    let dir = tempfile::tempdir()?;
    let out = dir.path();
    let chart = samples().join("rpe/features/chart.json");
    fs::write(out.join("old"), b"keep this file")?;
    for extra in [&["--dry-run"][..], &[]] {
        let mut args = vec![
            "--json",
            "batch",
            "convert",
            path(&chart),
            "--to",
            "urc",
            "-o",
            path(out),
            "--name",
            "old/new/{title}",
            "--existing",
            "rename",
        ];
        args.extend_from_slice(extra);
        let run = urg(&args);
        assert_eq!(run.status.code(), Some(1), "{}", json(&run));
        assert_eq!(fs::read(out.join("old"))?, b"keep this file");
    }
    Ok(())
}

#[test]
fn batch_report_directory_is_rejected_before_any_overwrite() -> std::io::Result<()> {
    let temp = tempfile::tempdir()?;
    let out = temp.path();
    fs::create_dir(out.join("chart.report.json"))?;
    let target = out.join("chart.pez");
    fs::write(&target, b"previous package")?;
    for extra in [&["--dry-run"][..], &[]] {
        let input = samples().join("rpe/features/chart.json");
        let mut args = vec![
            "--json",
            "batch",
            "convert",
            path(&input),
            "--to",
            "pez",
            "-o",
            path(out),
            "--reports",
            "json",
            "--existing",
            "overwrite",
        ];
        args.extend_from_slice(extra);
        let result = urg(&args);
        assert_eq!(result.status.code(), Some(1));
        assert_eq!(fs::read(&target)?, b"previous package");
        assert!(out.join("chart.report.json").is_dir());
    }
    Ok(())
}

#[test]
fn reports_keep_read_and_write_warnings_without_counting_them_as_playfield_changes() {
    let dir = tempfile::tempdir().unwrap();
    let source = samples().join("rpe/features/chart.json");
    for extension in ["html", "json"] {
        let file = dir.path().join(format!("conversion.{extension}"));
        let output = dir.path().join("chart.pez");
        let single = urg(&[
            "--json",
            "convert",
            path(&source),
            "--to",
            "pez",
            "--pez-format",
            "pbc",
            "--report",
            path(&file),
            "-o",
            path(&output),
        ]);
        assert!(single.status.success(), "{}", String::from_utf8_lossy(&single.stderr));
        let outcome = json(&single);
        let folder = dir.path().join(extension);
        let batch = urg(&[
            "--json",
            "batch",
            "convert",
            path(&source),
            "--to",
            "pez",
            "--pez-format",
            "pbc",
            "--reports",
            extension,
            "-o",
            path(&folder),
        ]);
        assert!(batch.status.success(), "{}", String::from_utf8_lossy(&batch.stderr));
        for report in [file, folder.join(format!("chart.report.{extension}"))] {
            let text = fs::read_to_string(report).unwrap();
            assert!(
                text.contains("pbc.export.time_rounded"),
                "the writer's warning is missing"
            );
            assert!(text.contains("cli.missing_resource"), "the input warning is missing");
            if extension == "html" {
                assert!(!text.contains("Nothing changed"));
                assert!(!text.contains("0 object(s) became 0"));
                assert!(text.contains("object #1"));
            } else {
                let saved: Value = serde_json::from_str(&text).unwrap();
                assert_eq!(saved["summary"], outcome["report"]["summary"]);
                assert_eq!(saved["entries"], outcome["report"]["entries"]);
                assert_eq!(saved["diagnostics"], outcome["diagnostics"]);
            }
        }
    }
}

#[test]
fn rpe_to_simai_writes_a_folder_and_lists_lost_animation() {
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("simai");
    let output = urg(&[
        "convert",
        "--json",
        path(&samples().join("rpe/features")),
        "--to",
        "simai",
        "-o",
        path(&out),
    ]);
    assert!(output.status.success());
    let result = json(&output);
    let lost: Vec<&Value> = result["report"]["entries"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|entry| entry["diagnostic"]["code"] == "convert.line_animation_lost")
        .collect();
    assert_eq!(lost.len(), 2, "one entry for each moving line");
    let maidata = fs::read_to_string(out.join("maidata.txt")).unwrap();
    assert!(maidata.contains("&inote_1="), "{maidata}");
}

#[test]
fn strict_conversion_fails_on_approximation() {
    let dir = tempfile::tempdir().unwrap();
    let output = urg(&[
        "convert",
        path(&samples().join("rpe/features")),
        "--to",
        "simai",
        "--strategy",
        "strict",
        "-o",
        path(&dir.path().join("out")),
    ]);
    assert_eq!(output.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&output.stderr).contains("strict conversion stopped"));
    assert!(
        !dir.path().join("out").exists(),
        "nothing is written when strict conversion stops"
    );
}

#[test]
fn rpe_round_trip_keeps_unknown_fields() {
    let dir = tempfile::tempdir().unwrap();
    let urc = dir.path().join("chart.urc");
    let back = dir.path().join("back.json");
    assert!(
        urg(&["import", path(&samples().join("rpe/features")), "-o", path(&urc)])
            .status
            .success()
    );
    assert!(
        urg(&["export", path(&urc), "--to", "rpe", "-o", path(&back)])
            .status
            .success()
    );
    let chart: Value = serde_json::from_slice(&fs::read(back).unwrap()).unwrap();
    assert_eq!(chart["futureRootField"], serde_json::json!([1, 2, 3]));
    assert_eq!(chart["judgeLineList"][1]["futureField"]["kept"], true);
    assert_eq!(chart["BPMList"][1]["startTime"], serde_json::json!([16, 0, 1]));
}

#[test]
fn resources_travel_through_pack_and_unpack() {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("song");
    fs::create_dir(&source).unwrap();
    fs::copy(samples().join("simai/features/maidata.txt"), source.join("maidata.txt")).unwrap();
    fs::write(source.join("track.mp3"), b"fake audio").unwrap();
    fs::write(source.join("bg.png"), b"fake image").unwrap();

    let urc = dir.path().join("song.urc");
    let output = urg(&["import", "--json", path(&source), "-o", path(&urc)]);
    assert!(output.status.success());
    assert!(codes(&json(&output)).is_empty(), "{:?}", codes(&json(&output)));

    let unpacked = dir.path().join("unpacked");
    assert!(urg(&["unpack", path(&urc), "-o", path(&unpacked)]).status.success());
    let document: Value = serde_json::from_slice(&fs::read(unpacked.join("urc.json")).unwrap()).unwrap();
    for resource in document["resources"].as_array().unwrap() {
        let file = unpacked.join(resource["path"].as_str().unwrap());
        assert!(file.is_file(), "{} was packed", file.display());
    }

    let repacked = dir.path().join("again.urc");
    assert!(urg(&["pack", path(&unpacked), "-o", path(&repacked)]).status.success());
    let rpe = dir.path().join("rpe");
    assert!(
        urg(&["convert", path(&repacked), "--to", "rpe", "-o", path(&rpe)])
            .status
            .success()
    );
    let chart: Value = serde_json::from_slice(&fs::read(rpe.join("chart.json")).unwrap()).unwrap();
    let song = chart["META"]["song"].as_str().unwrap();
    assert_eq!(fs::read(rpe.join(song)).unwrap(), b"fake audio");
}

#[test]
fn resources_named_in_a_legacy_code_page_are_read_from_a_urc_archive() {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("song");
    fs::create_dir(&source).unwrap();
    fs::copy(samples().join("simai/features/maidata.txt"), source.join("maidata.txt")).unwrap();
    fs::write(source.join("track.mp3"), b"fake audio").unwrap();
    let folder = dir.path().join("folder");
    assert!(urg(&["import", path(&source), "-o", path(&folder)]).status.success());
    let mut document: Value = serde_json::from_slice(&fs::read(folder.join("urc.json")).unwrap()).unwrap();
    let music = document["resources"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|resource| resource["kind"] == "music")
        .unwrap();
    music["path"] = Value::from("曲.mp3");

    // A tool on a Chinese system stores the name 曲.mp3 in GBK without the UTF-8 flag. The entry is written under a
    // placeholder of the same length, which is then replaced by those bytes.
    let placeholder = b"QZXQZX";
    let mut writer = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let options = zip::write::SimpleFileOptions::default();
    writer.start_file("urc.json", options).unwrap();
    writer.write_all(&serde_json::to_vec(&document).unwrap()).unwrap();
    writer
        .start_file(std::str::from_utf8(placeholder).unwrap(), options)
        .unwrap();
    writer.write_all(b"fake audio").unwrap();
    let mut bytes = writer.finish().unwrap().into_inner();
    let mut at = 0;
    while let Some(found) = bytes[at..]
        .windows(placeholder.len())
        .position(|window| window == placeholder)
    {
        bytes[at + found..at + found + placeholder.len()].copy_from_slice(b"\xc7\xfa.mp3");
        at += found + placeholder.len();
    }
    let urc = dir.path().join("legacy.urc");
    fs::write(&urc, bytes).unwrap();

    let rpe = dir.path().join("rpe");
    let output = urg(&["convert", "--json", path(&urc), "--to", "rpe", "-o", path(&rpe)]);
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    let chart: Value = serde_json::from_slice(&fs::read(rpe.join("chart.json")).unwrap()).unwrap();
    let song = chart["META"]["song"].as_str().unwrap();
    assert_eq!(fs::read(rpe.join(song)).unwrap(), b"fake audio");
}

#[test]
fn pack_and_its_dry_run_reject_clashing_paths_without_changing_the_output() {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("songs").join("one");
    fs::create_dir_all(&source).unwrap();
    let chart = serde_json::json!({
        "format": "urc", "version": "0.1", "resources": [
            {"id": "music", "kind": "music", "path": "audio.ogg"},
            {"id": "other", "kind": "other", "path": "AUDIO.OGG"}
        ]
    });
    fs::write(source.join("urc.json"), chart.to_string()).unwrap();
    fs::write(source.join("audio.ogg"), b"audio").unwrap();
    let output = dir.path().join("song.urc");
    fs::write(&output, b"previous").unwrap();
    for extra in [&[][..], &["--embed", "other"]] {
        let mut args = vec!["pack", path(&source), "-o", path(&output)];
        args.extend_from_slice(extra);
        let result = urg(&args);
        assert!(!result.status.success());
        assert!(String::from_utf8_lossy(&result.stderr).contains("AUDIO.OGG"));
        assert_eq!(fs::read(&output).unwrap(), b"previous");
    }
    let target = dir.path().join("archives");
    let songs = source.parent().unwrap();
    for extra in [&["--dry-run"][..], &[]] {
        let mut args = vec!["--json", "batch", "pack", path(songs), "-o", path(&target)];
        args.extend_from_slice(extra);
        let result = urg(&args);
        assert!(!result.status.success());
        assert_eq!(json(&result)["totals"]["failed"], 1);
        assert!(!target.exists());
    }
}

#[test]
fn a_shared_reference_is_not_distributed_under_a_second_id() {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("source");
    fs::create_dir(&source).unwrap();
    let chart = serde_json::json!({
        "format": "urc", "version": "0.1", "resources": [
            {"id": "music", "kind": "music", "path": "audio.ogg"},
            {"id": "preview", "kind": "music", "path": "audio.ogg"}
        ]
    });
    fs::write(source.join("urc.json"), chart.to_string()).unwrap();
    fs::write(source.join("audio.ogg"), b"audio").unwrap();
    let archive = dir.path().join("song.urc");
    let mut args = vec![
        "--json",
        "pack",
        path(&source),
        "-o",
        path(&archive),
        "--reference",
        "music",
    ];
    let result = urg(&args);
    assert!(result.status.success(), "{}", String::from_utf8_lossy(&result.stderr));
    assert!(json(&result).to_string().contains("urc.pack.shared_reference"));
    let bytes = fs::read(&archive).unwrap();
    let file = zip::ZipArchive::new(std::io::Cursor::new(&bytes)).unwrap();
    assert_eq!(file.file_names().collect::<Vec<_>>(), ["urc.json"]);
    args.extend(["--embed", "music"]);
    assert!(!urg(&args).status.success());
    assert_eq!(fs::read(&archive).unwrap(), bytes);
}

#[test]
fn packing_can_keep_resources_out_of_the_archive() {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("song");
    fs::create_dir(&source).unwrap();
    fs::copy(samples().join("simai/features/maidata.txt"), source.join("maidata.txt")).unwrap();
    fs::write(source.join("track.mp3"), b"fake audio").unwrap();
    fs::write(source.join("bg.png"), b"fake image").unwrap();
    let folder = dir.path().join("folder");
    assert!(urg(&["import", path(&source), "-o", path(&folder)]).status.success());
    let document: Value = serde_json::from_slice(&fs::read(folder.join("urc.json")).unwrap()).unwrap();
    let resources = document["resources"].as_array().unwrap();
    let music = resources.iter().find(|resource| resource["kind"] == "music").unwrap();
    let music_id = music["id"].as_str().unwrap();
    let music_path = music["path"].as_str().unwrap();

    // Imported resources have no rights yet, so `--keep-out` leaves them all for the receiver to provide, except
    // the one the charter embeds.
    let urc = dir.path().join("kept.urc");
    let output = urg(&[
        "pack",
        "--json",
        path(&folder),
        "-o",
        path(&urc),
        "--keep-out",
        "--embed",
        music_id,
        "--reference",
        "nothing",
    ]);
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    let codes = codes(&json(&output));
    assert!(codes.iter().any(|code| code == "urc.pack.kept_out"), "{codes:?}");
    assert!(
        codes.iter().any(|code| code == "urc.pack.embeds_not_distributable"),
        "{codes:?}"
    );
    assert!(
        codes.iter().any(|code| code == "urc.pack.unknown_resource"),
        "{codes:?}"
    );
    let unpacked = dir.path().join("unpacked");
    assert!(urg(&["unpack", path(&urc), "-o", path(&unpacked)]).status.success());
    let mut names: Vec<_> = fs::read_dir(&unpacked)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    let mut expected = vec!["urc.json".to_owned(), music_path.to_owned()];
    expected.sort();
    assert_eq!(names, expected);
}

#[test]
fn resources_outside_the_chart_folder_are_not_copied() {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("song");
    fs::create_dir(&source).unwrap();
    fs::copy(samples().join("simai/features/maidata.txt"), source.join("maidata.txt")).unwrap();
    fs::write(source.join("track.mp3"), b"fake audio").unwrap();
    let urc = dir.path().join("song.urc");
    assert!(urg(&["import", path(&source), "-o", path(&urc)]).status.success());
    let unpacked = dir.path().join("unpacked");
    assert!(urg(&["unpack", path(&urc), "-o", path(&unpacked)]).status.success());

    // A hand-edited document that points outside its folder, next to a file that really is there.
    let document_path = unpacked.join("urc.json");
    let mut document: Value = serde_json::from_slice(&fs::read(&document_path).unwrap()).unwrap();
    document["resources"][0]["path"] = "../secret.mp3".into();
    fs::write(&document_path, serde_json::to_vec(&document).unwrap()).unwrap();
    fs::write(dir.path().join("secret.mp3"), b"not for the chart").unwrap();

    let out = dir.path().join("out");
    fs::create_dir(&out).unwrap();
    let output = urg(&[
        "convert",
        "--json",
        path(&unpacked),
        "--to",
        "rpe",
        "-o",
        path(&out.join("rpe")),
    ]);
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    let codes = codes(&json(&output));
    assert!(codes.iter().any(|code| code == "cli.unsafe_resource"), "{codes:?}");
    assert!(!out.join("secret.mp3").exists());
    let names: Vec<_> = fs::read_dir(out.join("rpe"))
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    assert_eq!(names, ["chart.json"]);
}

#[test]
fn unpack_refuses_a_non_empty_folder() {
    let dir = tempfile::tempdir().unwrap();
    let urc = dir.path().join("a.urc");
    assert!(
        urg(&["import", path(&samples().join("simai/features")), "-o", path(&urc)])
            .status
            .success()
    );
    let target = dir.path().join("busy");
    fs::create_dir(&target).unwrap();
    fs::write(target.join("keep.txt"), b"mine").unwrap();
    assert_eq!(urg(&["unpack", path(&urc), "-o", path(&target)]).status.code(), Some(1));
    assert_eq!(fs::read(target.join("keep.txt")).unwrap(), b"mine");
}

#[test]
fn urc_output_keeps_both_playfields() {
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("both.json");
    let input = samples().join("rpe/features");
    let output = urg(&[
        "convert",
        path(&input),
        "--to",
        "urc",
        "--playfield",
        "ring",
        "-o",
        path(&out),
    ]);
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    let document: Value = serde_json::from_slice(&fs::read(&out).unwrap()).unwrap();
    let chart = &document["charts"][0];
    assert!(chart["ring"]["notes"].as_array().is_some_and(|notes| !notes.is_empty()));
    assert_eq!(
        chart["lines"]["lines"].as_array().map(Vec::len),
        Some(2),
        "the original lines stay"
    );

    let info = json(&urg(&["info", "--json", path(&out)]));
    assert!(info["charts"][0]["ring"].is_object() && info["charts"][0]["lines"].is_object());

    let simai = dir.path().join("simai");
    let refused = urg(&[
        "convert",
        path(&input),
        "--to",
        "simai",
        "--playfield",
        "lines",
        "-o",
        path(&simai),
    ]);
    assert_eq!(refused.status.code(), Some(1), "Simai cannot hold judgment lines");
}

#[test]
fn info_prints_a_readable_summary() {
    let output = urg(&["info", path(&samples().join("simai/features"))]);
    assert!(output.status.success());
    let text = String::from_utf8_lossy(&output.stdout);
    for line in [
        "Title:  URG Sample Features",
        "Format: simai (URC 0.1)",
        "  Level: 7",
        "  BPM 120-150 (1 change(s)), offset 0.5 s, length 12.90 s",
        "  Ring: 20 tap, 3 hold, 3 touch, 1 touch hold, 5 slide (1 break)",
    ] {
        assert!(text.lines().any(|found| found == line), "{line:?} not in\n{text}");
    }

    let output = urg(&["info", path(&samples().join("rpe/features/chart.json"))]);
    assert!(output.status.success());
    let text = String::from_utf8_lossy(&output.stdout);
    for line in [
        "Resource music: music.ogg (music)",
        "  Level: IN Lv.10",
        "  Lines: 2 line(s), 8 event(s); 4 tap, 1 hold, 1 flick, 1 drag, 1 fake",
    ] {
        assert!(text.lines().any(|found| found == line), "{line:?} not in\n{text}");
    }
}

#[test]
fn errors_are_not_repeated() {
    let folder = tempfile::tempdir().expect("a temporary folder");
    let missing = folder.path().join("missing.urc");
    let output = urg(&["unpack", path(&missing), "-o", path(&folder.path().join("out"))]);
    assert!(!output.status.success());
    let text = String::from_utf8_lossy(&output.stderr);
    let line = text.lines().next().expect("an error line");
    assert!(line.starts_with("error: "), "{text}");
    let reason = line.rsplit(": ").next().expect("a reason");
    assert_eq!(line.matches(reason).count(), 1, "{line}");
}

#[test]
fn conversion_choices_change_what_flicks_and_drags_become() {
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("simai");
    let output = urg(&[
        "convert",
        "--json",
        path(&samples().join("rpe/features")),
        "--to",
        "simai",
        "-o",
        path(&out),
        "--lanes",
        "line",
        "--lane-width",
        "150",
        "--drags",
        "tap",
        "--flicks",
        "tap",
    ]);
    assert!(output.status.success());
    let result = json(&output);
    let messages: Vec<String> = result["report"]["entries"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| entry["diagnostic"]["message"].as_str().unwrap().to_owned())
        .collect();
    assert!(
        messages
            .iter()
            .any(|message| message.contains("flick(s)") && message.ends_with("became taps"))
    );
    assert!(!messages.iter().any(|message| message.contains("slides along the ring")));

    let refused = urg(&[
        "convert",
        path(&samples().join("rpe/features")),
        "--to",
        "simai",
        "-o",
        path(&dir.path().join("other")),
        "--lane-width",
        "-3",
    ]);
    assert!(!refused.status.success());
}

// Relative input (Simai songs are folders) and the expected {artist}/{title} stem, before conflict resolution.
const BATCH_SAMPLES: &[(&str, &str)] = &[
    ("broken", "broken/Broken"),
    ("ma2/features/chart.ma2", "chart/chart"),
    ("majsimai/features", "URG contributors/URG Sample Paths"),
    ("pbc/features/chart.pbc", "chart/chart"),
    ("pec/features/chart.pec", "chart/chart"),
    ("pgr/features/chart.json", "chart/chart"),
    ("rpe/features/chart.json", "URG contributors/URG Sample Lines"),
    ("simai/features", "URG contributors/URG Sample Features"),
    ("simai/tempo", "URG contributors/URG Sample Tempo"),
];

#[test]
fn batch_validate_finds_every_sample() {
    let output = urg(&["--json", "batch", "validate", path(&samples())]);
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    let value = json(&output);
    let inputs: Vec<&str> = value["jobs"]
        .as_array()
        .expect("jobs")
        .iter()
        .filter_map(|job| job["input"].as_str())
        .collect();
    assert_eq!(inputs.len(), BATCH_SAMPLES.len(), "{inputs:?}");
    for &(sample, _) in BATCH_SAMPLES {
        assert!(
            inputs.iter().any(|input| Path::new(input).ends_with(sample)),
            "{sample}: {inputs:?}"
        );
    }
    assert_eq!(value["totals"]["checked"], BATCH_SAMPLES.len());
}

#[test]
fn batch_convert_mirrors_folders_and_respects_existing_outputs() {
    let temp = tempfile::tempdir().expect("a temp folder");
    let out = temp.path().join("out");
    let samples = samples();
    let run = |extra: &[&str]| {
        let mut args = vec![
            "--json",
            "batch",
            "convert",
            path(&samples),
            "--to",
            "simai",
            "-o",
            path(&out),
        ];
        args.extend_from_slice(extra);
        urg(&args)
    };

    let dry = run(&["--dry-run"]);
    assert!(dry.status.success(), "{}", String::from_utf8_lossy(&dry.stderr));
    assert_eq!(json(&dry)["totals"]["checked"], BATCH_SAMPLES.len());
    assert!(!out.exists(), "a dry run writes nothing");

    let first = run(&[]);
    assert!(first.status.success(), "{}", String::from_utf8_lossy(&first.stderr));
    assert_eq!(json(&first)["totals"]["written"], BATCH_SAMPLES.len());
    for &(sample, _) in BATCH_SAMPLES {
        let folder = Path::new(sample).with_extension("");
        assert!(out.join(folder).join("maidata.txt").is_file(), "{sample}");
    }
    let rpe_job = json(&first)["jobs"]
        .as_array()
        .expect("jobs")
        .iter()
        .find(|job| {
            job["input"]
                .as_str()
                .is_some_and(|input| Path::new(input).ends_with("rpe/features/chart.json"))
        })
        .cloned()
        .expect("the RPE chart");
    assert!(
        rpe_job["conversion"]["source_objects"]
            .as_u64()
            .is_some_and(|count| count > 0)
    );

    let again = run(&[]);
    assert!(!again.status.success(), "existing outputs fail by default");
    assert_eq!(json(&again)["totals"]["failed"], BATCH_SAMPLES.len());

    let skipped = run(&["--existing", "skip"]);
    assert!(skipped.status.success());
    assert_eq!(json(&skipped)["totals"]["skipped"], BATCH_SAMPLES.len());

    let overwritten = run(&["--existing", "overwrite"]);
    assert!(overwritten.status.success());
    assert_eq!(json(&overwritten)["totals"]["written"], BATCH_SAMPLES.len());
}

#[test]
fn batch_convert_names_outputs_from_a_template_and_renames_on_conflict() {
    let temp = tempfile::tempdir().expect("a temp folder");
    let out = temp.path().join("out");
    let samples = samples();
    let run = |extra: &[&str]| {
        let mut args = vec![
            "--json",
            "batch",
            "convert",
            path(&samples),
            "--to",
            "urc",
            "-o",
            path(&out),
            "--name",
            "{artist}/{title}",
        ];
        args.extend_from_slice(extra);
        urg(&args)
    };

    let first = run(&[]);
    // Four untitled files fall back to "chart/chart". The first succeeds and each further collision fails.
    let mut occurrences = std::collections::BTreeMap::new();
    for &(_, stem) in BATCH_SAMPLES {
        assert!(out.join(format!("{stem}.urc")).is_file(), "{stem}");
        *occurrences.entry(stem).or_insert(0usize) += 1;
    }
    assert_eq!(first.status.code(), Some(1));
    assert_eq!(json(&first)["totals"]["written"], occurrences.len());
    assert_eq!(
        json(&first)["totals"]["failed"],
        BATCH_SAMPLES.len() - occurrences.len()
    );

    let renamed = run(&["--existing", "rename", "--playfield", "ring", "--reports", "json"]);
    assert!(renamed.status.success(), "{}", String::from_utf8_lossy(&renamed.stderr));
    assert_eq!(json(&renamed)["totals"]["written"], BATCH_SAMPLES.len());
    for (stem, count) in occurrences {
        for copy in 2..=count + 1 {
            let base = format!("{stem} ({copy})");
            assert!(out.join(format!("{base}.urc")).is_file(), "{base}");
        }
    }
    assert!(
        out.join("URG contributors/URG Sample Lines (2).report.json").is_file(),
        "the report follows the new name"
    );

    let bad = urg(&[
        "batch",
        "convert",
        path(&samples),
        "--to",
        "urc",
        "-o",
        path(&out),
        "--name",
        "{nope}",
    ]);
    assert_eq!(bad.status.code(), Some(2));
    assert!(
        String::from_utf8_lossy(&bad.stderr).contains("{title}"),
        "the error lists the known values"
    );
}

#[test]
fn batch_convert_writes_a_report_per_converted_chart() {
    let temp = tempfile::tempdir().expect("a temp folder");
    let out = temp.path().join("out");
    let samples = samples();
    let run = |extra: &[&str]| {
        let mut args = vec![
            "--json",
            "batch",
            "convert",
            path(&samples),
            "--to",
            "simai",
            "-o",
            path(&out),
        ];
        args.extend_from_slice(extra);
        urg(&args)
    };
    let dry = run(&["--reports", "json", "--dry-run"]);
    assert!(dry.status.success(), "{}", String::from_utf8_lossy(&dry.stderr));
    assert!(!out.exists(), "a dry run writes no reports either");

    let output = run(&["--reports", "json"]);
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    let report = out.join("rpe/features/chart.report.json");
    let written: Value = serde_json::from_slice(&fs::read(&report).expect("the report")).expect("JSON");
    assert!(written["entries"].as_array().is_some_and(|entries| !entries.is_empty()));
    let reported: Vec<_> = json(&output)["jobs"]
        .as_array()
        .expect("jobs")
        .iter()
        .filter_map(|job| job["report"].as_str().map(PathBuf::from))
        .collect();
    assert_eq!(
        reported.len(),
        BATCH_SAMPLES.len(),
        "every chart gets a report, even when nothing changed: {reported:?}"
    );
    for &(sample, _) in BATCH_SAMPLES {
        let expected = out.join(sample).with_extension("report.json");
        assert!(
            expected.is_file() && reported.contains(&expected),
            "{sample}: {reported:?}"
        );
    }
}

fn two_difficulties(root: &Path) -> std::io::Result<PathBuf> {
    let song = root.join("two");
    fs::create_dir(&song)?;
    fs::write(
        song.join("maidata.txt"),
        "&title=Two\n&first=0\n&inote_4=(120){4}1,2,3,4,E\n&inote_5=(120){4}5,6,7,8,E\n",
    )?;
    fs::write(song.join("track.ogg"), b"both charts use this audio")?;
    Ok(song)
}

#[test]
fn batch_multiple_charts_keep_unrelated_generic_files_and_copy_resources_once() -> std::io::Result<()> {
    let temp = tempfile::tempdir()?;
    let song = two_difficulties(temp.path())?;
    for (to, extension) in [
        ("rpe", "json"),
        ("pgr", "json"),
        ("pec", "pec"),
        ("pbc", "pbc"),
        ("ma2", "ma2"),
    ] {
        let out = temp.path().join(to);
        let folder = out.join("two");
        let generic = folder.join(format!("chart.{extension}"));
        fs::create_dir_all(&folder)?;
        fs::write(&generic, b"another chart")?;
        let run = urg(&[
            "--json",
            "batch",
            "convert",
            path(&song),
            "--to",
            to,
            "-o",
            path(&out),
            "--existing",
            "overwrite",
        ]);
        assert!(run.status.success(), "{}", json(&run));
        assert_eq!(fs::read(&generic)?, b"another chart");
        assert_eq!(fs::read(folder.join("track.ogg"))?, b"both charts use this audio");
        for id in ["expert", "master"] {
            assert!(folder.join(format!("{id}.{extension}")).is_file());
        }
        assert_eq!(fs::read_dir(&folder)?.count(), 4);
    }
    Ok(())
}

#[test]
fn batch_chart_folders_can_look_like_file_names() -> std::io::Result<()> {
    let temp = tempfile::tempdir()?;
    let song = two_difficulties(temp.path())?;
    let out = temp.path().join("out");
    for (to, name, files) in [
        ("rpe", "song.json", &["expert.json", "master.json"][..]),
        ("simai", "notes.txt", &["maidata.txt"][..]),
        ("ma2", "music.urc", &["expert.ma2", "master.ma2"][..]),
    ] {
        let run = urg(&[
            "--json",
            "batch",
            "convert",
            path(&song),
            "--to",
            to,
            "-o",
            path(&out),
            "--name",
            name,
        ]);
        assert!(run.status.success(), "{}", json(&run));
        assert!(out.join(name).is_dir());
        assert!(out.join(name).join("track.ogg").is_file());
        for file in files {
            assert!(out.join(name).join(file).is_file());
        }
    }
    Ok(())
}

#[test]
fn batch_distinct_ids_survive_file_name_sanitizing_and_case_folding() -> std::io::Result<()> {
    let temp = tempfile::tempdir()?;
    let song = two_difficulties(temp.path())?;
    let urc = temp.path().join("source.json");
    let imported = urg(&["import", path(&song), "-o", path(&urc)]);
    assert!(imported.status.success());
    let mut doc: Value = serde_json::from_slice(&fs::read(&urc)?)?;
    doc["charts"][0]["id"] = "First?Second".into();
    doc["charts"][1]["id"] = "first#second".into();
    fs::write(&urc, serde_json::to_vec(&doc)?)?;
    let out = temp.path().join("out");
    let run = |extra: &[&str]| {
        let mut args = vec![
            "--json",
            "batch",
            "convert",
            path(&urc),
            "--to",
            "ma2",
            "-o",
            path(&out),
        ];
        args.extend_from_slice(extra);
        urg(&args)
    };
    let dry = run(&["--dry-run"]);
    assert!(dry.status.success(), "{}", json(&dry));
    assert!(
        json(&dry)["jobs"][0]["diagnostics"]
            .as_array()
            .is_some_and(|items| items.iter().any(|item| item["code"] == "cli.chart_renamed"))
    );
    assert!(!out.exists());
    let output = run(&[]);
    assert!(output.status.success(), "{}", json(&output));
    let first = fs::read_to_string(out.join("source/First_Second.ma2"))?;
    let second = fs::read_to_string(out.join("source/first_second (2).ma2"))?;
    assert!(first.contains("NMTAP\t0\t0\t0\n"));
    assert!(second.contains("NMTAP\t0\t0\t4\n"));
    assert_eq!(
        json(&dry)["jobs"][0]["diagnostics"],
        json(&output)["jobs"][0]["diagnostics"]
    );

    doc["charts"][1]["id"] = "First?Second".into();
    fs::write(&urc, serde_json::to_vec(&doc)?)?;
    let duplicate = run(&["--existing", "overwrite"]);
    assert_eq!(duplicate.status.code(), Some(1));
    assert!(
        json(&duplicate)["jobs"][0]["error"]
            .as_str()
            .is_some_and(|e| e.contains("duplicate chart ID"))
    );
    assert_eq!(fs::read_to_string(out.join("source/First_Second.ma2"))?, first);
    assert_eq!(fs::read_to_string(out.join("source/first_second (2).ma2"))?, second);
    Ok(())
}

#[test]
fn batch_chart_output_paths_cannot_replace_resources() -> std::io::Result<()> {
    let temp = tempfile::tempdir()?;
    let song = two_difficulties(temp.path())?;
    let urc = temp.path().join("source.json");
    assert!(urg(&["import", path(&song), "-o", path(&urc)]).status.success());
    let mut doc: Value = serde_json::from_slice(&fs::read(&urc)?)?;
    doc["resources"][0]["path"] = "expert.ma2".into();
    fs::write(&urc, serde_json::to_vec(&doc)?)?;
    fs::write(temp.path().join("expert.ma2"), b"precious audio")?;
    let out = temp.path().join("out");
    for extra in [&["--dry-run"][..], &[]] {
        let mut args = vec![
            "--json",
            "batch",
            "convert",
            path(&urc),
            "--to",
            "ma2",
            "-o",
            path(&out),
        ];
        args.extend_from_slice(extra);
        let result = urg(&args);
        assert_eq!(result.status.code(), Some(1), "{}", json(&result));
        assert!(
            json(&result)["jobs"][0]["error"]
                .as_str()
                .is_some_and(|e| e.contains("expert.ma2"))
        );
        assert!(!out.join("source").exists());
    }
    Ok(())
}

#[test]
fn batch_convert_writes_one_file_per_judgment_line_chart() {
    let temp = tempfile::tempdir().expect("a temp folder");
    let song = temp.path().join("songs/two");
    fs::create_dir_all(&song).expect("folders");
    fs::write(
        song.join("maidata.txt"),
        "&title=Two\n&first=0\n&inote_4=(120){4}1,2,3,4,E\n&inote_5=(120){4}5,6,7,8,E\n",
    )
    .expect("the chart");
    for (to, extension) in [("rpe", "json"), ("pec", "pec"), ("pgr", "json")] {
        let out = temp.path().join(format!("out-{to}"));
        let output = urg(&[
            "batch",
            "convert",
            path(&temp.path().join("songs")),
            "--to",
            to,
            "-o",
            path(&out),
        ]);
        assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
        let mut files: Vec<String> = fs::read_dir(out.join("two"))
            .expect("the output folder")
            .filter_map(|entry| entry.ok()?.file_name().into_string().ok())
            .collect();
        files.sort();
        assert_eq!(
            files,
            vec![format!("expert.{extension}"), format!("master.{extension}")]
        );
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(stderr.contains("[1/1]") && stderr.contains("1 written."), "{stderr}");
    }
}

#[test]
fn batch_fail_fast_stops_at_the_first_broken_chart() {
    let temp = tempfile::tempdir().expect("a temp folder");
    let songs = temp.path().join("songs");
    fs::create_dir_all(&songs).expect("folders");
    fs::write(songs.join("a.urc"), b"not a zip").expect("a broken archive");
    fs::copy(samples().join("rpe/features/chart.json"), songs.join("b.json")).expect("a good chart");

    let keep_going = urg(&["--json", "batch", "validate", path(&songs)]);
    assert!(!keep_going.status.success());
    let value = json(&keep_going);
    assert_eq!(
        (value["totals"]["failed"].as_u64(), value["totals"]["checked"].as_u64()),
        (Some(1), Some(1))
    );
    assert!(value["jobs"][0]["error"].as_str().is_some());

    let fast = urg(&["--json", "batch", "validate", "--fail-fast", path(&songs)]);
    let value = json(&fast);
    assert_eq!(
        (value["totals"]["failed"].as_u64(), value["totals"]["not_run"].as_u64()),
        (Some(1), Some(1))
    );
}

#[test]
fn convert_reads_standard_input_and_writes_standard_output() {
    let simai = fs::read(samples().join("simai/features/maidata.txt")).unwrap();
    let output = urg_with_stdin(&["convert", "-", "--to", "rpe", "-o", "-"], &simai);
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    let chart: Value = serde_json::from_slice(&output.stdout).expect("standard output holds only the chart");
    assert!(chart["judgeLineList"][0]["notes"].as_array().unwrap().len() > 30);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("Converted"),
        "the report still goes to standard error: {stderr}"
    );
    assert!(!stderr.contains("Wrote"));

    // The RPE text read back from standard input converts to Simai on standard output.
    let back = urg_with_stdin(&["convert", "-", "--to", "simai", "-o", "-"], &output.stdout);
    assert!(back.status.success(), "{}", String::from_utf8_lossy(&back.stderr));
    assert!(String::from_utf8_lossy(&back.stdout).contains("&inote_"));
}

#[test]
fn a_urc_archive_on_standard_input_keeps_its_resources() {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("source");
    fs::create_dir(&source).unwrap();
    fs::copy(samples().join("rpe/features/chart.json"), source.join("chart.json")).unwrap();
    fs::write(source.join("music.ogg"), b"not really audio").unwrap();
    let archive = dir.path().join("features.urc");
    let packed = urg(&["import", path(&source), "-o", path(&archive)]);
    assert!(packed.status.success(), "{}", String::from_utf8_lossy(&packed.stderr));
    let folder = dir.path().join("out");
    let output = urg_with_stdin(
        &["--json", "import", "-", "-o", path(&folder)],
        &fs::read(&archive).unwrap(),
    );
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    assert!(folder.join("urc.json").is_file());
    assert_eq!(fs::read(folder.join("music.ogg")).unwrap(), b"not really audio");
}

#[test]
fn standard_output_warns_about_resources_and_refuses_json() {
    let dir = tempfile::tempdir().unwrap();
    let output = urg(&["import", path(&samples().join("rpe/features")), "-o", "-"]);
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    let document: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(document["format"], "urc");
    assert!(String::from_utf8_lossy(&output.stderr).contains("cli.resources_not_written"));

    let refused = urg(&["--json", "import", path(&samples().join("rpe/features")), "-o", "-"]);
    assert_eq!(refused.status.code(), Some(1));
    assert_eq!(json(&refused)["diagnostics"][0]["code"], "cli.failed");

    let batch = urg(&["batch", "convert", "-", "--to", "urc", "-o", path(dir.path())]);
    assert_eq!(batch.status.code(), Some(1));
}

#[test]
fn completions_are_printed_for_each_shell() {
    for shell in ["bash", "zsh", "fish", "powershell", "elvish"] {
        let output = urg(&["completions", shell]);
        assert!(
            output.status.success(),
            "{shell}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        let script = String::from_utf8_lossy(&output.stdout);
        assert!(script.contains("urg"), "{shell}");
        assert!(script.contains("convert"), "{shell} completes subcommands");
    }
    assert_eq!(
        urg(&["completions", "tcsh"]).status.code(),
        Some(2),
        "usage errors exit with 2"
    );
}

#[test]
fn config_presets_are_layered_under_flags() {
    let dir = tempfile::tempdir().unwrap();
    let config = dir.path().join("urg.toml");
    fs::write(
        &config,
        "[convert]\nstrategy = \"strict\"\n\n[presets.loose]\nstrategy = \"best-effort\"\n",
    )
    .unwrap();
    let input = samples().join("simai/features");
    let out = dir.path().join("out.json");
    let convert = |extra: &[&str]| {
        let mut args = vec![
            "convert",
            path(&input),
            "--to",
            "rpe",
            "-o",
            path(&out),
            "--config",
            path(&config),
        ];
        args.extend_from_slice(extra);
        urg(&args)
    };

    let strict = convert(&[]);
    assert_eq!(
        strict.status.code(),
        Some(1),
        "the file's [convert] table makes the conversion strict"
    );
    assert!(String::from_utf8_lossy(&strict.stderr).contains("strict conversion stopped"));
    assert!(
        convert(&["--preset", "loose"]).status.success(),
        "the preset wins over [convert]"
    );
    let flag = convert(&["--preset", "loose", "--strategy", "strict"]);
    assert_eq!(flag.status.code(), Some(1), "a flag wins over the preset");

    let unknown = convert(&["--preset", "fast"]);
    assert_eq!(unknown.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&unknown.stderr).contains("loose"));

    let from_env = Command::new(env!("CARGO_BIN_EXE_urg"))
        .args(["convert", path(&input), "--to", "rpe", "-o", path(&out)])
        .env("URG_CONFIG", &config)
        .output()
        .unwrap();
    assert_eq!(from_env.status.code(), Some(1), "URG_CONFIG names the config file");

    fs::write(&config, "[convert]\nstrategy = \"careful\"\n").unwrap();
    let invalid = convert(&[]);
    assert_eq!(invalid.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&invalid.stderr).contains("not a valid urg config file"));
}

/// Build a valid document with one damaged ZIP entry, either the music or an unrelated attachment.
fn damaged_archive(root: &Path, damaged: &str) -> Result<PathBuf, Box<dyn std::error::Error>> {
    let source = samples().join("rpe/features/chart.json");
    let manifest = root.join("document.json");
    assert!(urg(&["import", path(&source), "-o", path(&manifest)]).status.success());
    let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let options = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    zip.start_file("urc.json", options)?;
    zip.write_all(&fs::read(manifest)?)?;
    zip.start_file("illustration.png", options)?;
    zip.write_all(b"new artwork")?;
    for name in ["notes.txt", "music.ogg"] {
        zip.start_file(name, options)?;
        write!(zip, "original {name}")?;
    }
    let mut bytes = zip.finish()?.into_inner();
    let entry = format!("original {damaged}");
    let at = bytes
        .windows(entry.len())
        .position(|s| s == entry.as_bytes())
        .ok_or("missing test entry")?;
    bytes[at] ^= 1;
    let input = root.join("broken.urc");
    fs::write(&input, bytes)?;
    Ok(input)
}

#[test]
fn a_damaged_song_resource_aborts_folder_and_package_exports_before_replacing_files()
-> Result<(), Box<dyn std::error::Error>> {
    let temp = tempfile::tempdir()?;
    let input = damaged_archive(temp.path(), "music.ogg")?;
    let validation = urg(&["--json", "validate", path(&input)]);
    assert_eq!(validation.status.code(), Some(1));
    let report = json(&validation);
    assert_eq!(codes(&report), ["cli.unreadable_resource"]);
    assert_eq!(report["diagnostics"][0]["location"]["path"], "music.ogg");
    let out = temp.path().join("out");
    let folder = out.join("broken");
    let report = out.join("broken.report.json");
    fs::create_dir_all(&folder)?;
    fs::write(folder.join("chart.json"), b"old chart")?;
    fs::write(folder.join("illustration.png"), b"old artwork")?;
    fs::write(&report, b"old report")?;
    for (to, suffix) in [("rpe", ""), ("pez", ".pez"), ("adx", ".adx"), ("urc", ".urc")] {
        let target = out.join(format!("broken{suffix}"));
        if !suffix.is_empty() {
            fs::write(&target, b"old archive")?;
        }
        for extra in [&["--dry-run"][..], &[]] {
            let mut args = vec![
                "--json",
                "batch",
                "convert",
                path(&input),
                "--to",
                to,
                "-o",
                path(&out),
                "--reports",
                "json",
                "--existing",
                "overwrite",
            ];
            args.extend_from_slice(extra);
            let run = urg(&args);
            assert_eq!(run.status.code(), Some(1), "{to} {extra:?} {}", json(&run));
            let value = json(&run);
            assert!(
                value["jobs"][0]["error"]
                    .as_str()
                    .is_some_and(|error| error.contains("music.ogg")),
                "{value}"
            );
            assert_eq!(fs::read(&report)?, b"old report");
            assert_eq!(fs::read(folder.join("chart.json"))?, b"old chart");
            assert_eq!(fs::read(folder.join("illustration.png"))?, b"old artwork");
            assert_eq!(fs::read_dir(&folder)?.count(), 2);
            if !suffix.is_empty() {
                assert_eq!(fs::read(&target)?, b"old archive");
            }
        }
    }
    let fresh = temp.path().join("fresh");
    let single = urg(&["convert", path(&input), "--to", "simai", "-o", path(&fresh)]);
    assert_eq!(single.status.code(), Some(1));
    assert!(!fresh.exists());
    let previous = out.join("broken.urc");
    let repack = urg(&["convert", path(&input), "--to", "urc", "-o", path(&previous)]);
    assert_eq!(repack.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&repack.stderr).contains("music.ogg"));
    assert_eq!(fs::read(previous)?, b"old archive");
    Ok(())
}

#[test]
fn repacking_skips_unreferenced_media_but_unpacking_checks_every_entry() -> Result<(), Box<dyn std::error::Error>> {
    let temp = tempfile::tempdir()?;
    let input = damaged_archive(temp.path(), "notes.txt")?;
    assert!(codes(&json(&checked(&["--json", "validate", path(&input)]))).is_empty());
    let batch = temp.path().join("batch");
    let single = temp.path().join("single.urc");
    let piped = temp.path().join("piped.urc");
    checked(&["convert", path(&input), "--to", "urc", "-o", path(&single)]);
    let run = urg_with_stdin(&["convert", "-", "--to", "urc", "-o", path(&piped)], &fs::read(&input)?);
    assert!(run.status.success(), "{}", String::from_utf8_lossy(&run.stderr));
    for extra in [&["--dry-run"][..], &[]] {
        let mut args = vec![
            "--json",
            "batch",
            "convert",
            path(&input),
            "--to",
            "urc",
            "-o",
            path(&batch),
        ];
        args.extend_from_slice(extra);
        let run = checked(&args);
        assert_eq!(json(&run)["totals"]["failed"], 0);
        assert_eq!(batch.exists(), extra.is_empty());
    }
    for file in [single, piped, batch.join("broken.urc")] {
        let mut archive = urg_urc::package::ArchiveFiles::open(fs::File::open(file)?, Default::default())?;
        assert_eq!(archive.names().len(), 3);
        assert_eq!(archive.read("illustration.png")?, b"new artwork");
        assert_eq!(archive.read("music.ogg")?, b"original music.ogg");
        urg_urc::package::parse_document(&archive.read("urc.json")?)?;
    }
    let unpacked = temp.path().join("unpacked");
    let run = urg(&["unpack", path(&input), "-o", path(&unpacked)]);
    assert_eq!(run.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&run.stderr).contains("notes.txt"));
    assert!(!unpacked.exists());
    Ok(())
}

#[test]
fn missing_archive_resources_are_warnings_in_previews_and_exports() -> Result<(), Box<dyn std::error::Error>> {
    let temp = tempfile::tempdir()?;
    let input = temp.path().join("external.urc");
    let out = temp.path().join("out");
    let source = samples().join("rpe/features/chart.json");
    let manifest = temp.path().join("urc.json");
    assert!(urg(&["import", path(&source), "-o", path(&manifest)]).status.success());
    let mut zip = zip::ZipWriter::new(fs::File::create(&input)?);
    zip.start_file("urc.json", zip::write::SimpleFileOptions::default())?;
    zip.write_all(&fs::read(manifest)?)?;
    zip.finish()?;
    assert_eq!(
        codes(&json(&checked(&["--json", "validate", path(&input)]))),
        ["cli.missing_resource", "cli.missing_resource"]
    );
    for extra in [&["--dry-run"][..], &[]] {
        let mut args = vec![
            "--json",
            "batch",
            "convert",
            path(&input),
            "--to",
            "pez",
            "-o",
            path(&out),
        ];
        args.extend_from_slice(extra);
        let result = urg(&args);
        assert!(result.status.success(), "{}", json(&result));
        assert_eq!(
            codes(&json(&result)["jobs"][0])
                .iter()
                .filter(|c| *c == "cli.missing_resource")
                .count(),
            2
        );
        assert_eq!(out.exists(), extra.is_empty());
    }
    let mut zip = zip::ZipArchive::new(fs::File::open(out.join("external.pez"))?)?;
    assert_eq!(zip.len(), 2);
    assert!(zip.by_name("chart.json").is_ok());
    assert!(zip.by_name("info.yml").is_ok());
    let packed = temp.path().join("repacked");
    for extra in [&["--dry-run"][..], &[]] {
        let mut args = vec![
            "--json",
            "batch",
            "convert",
            path(&input),
            "--to",
            "urc",
            "-o",
            path(&packed),
        ];
        args.extend_from_slice(extra);
        let run = checked(&args);
        let warnings = codes(&json(&run)["jobs"][0]);
        assert_eq!(warnings.iter().filter(|c| *c == "urc.pack.missing_resource").count(), 2);
        assert_eq!(packed.exists(), extra.is_empty());
    }
    Ok(())
}

#[test]
fn blocked_resource_destination_preserves_existing_charts_and_reports() -> std::io::Result<()> {
    let temp = tempfile::tempdir()?;
    let root = temp.path();
    let source = root.join("input");
    fs::create_dir(&source)?;
    fs::copy(samples().join("rpe/features/chart.json"), source.join("song.json"))?;
    fs::write(source.join("music.ogg"), b"new music")?;
    fs::write(source.join("illustration.png"), b"new art")?;
    let out = root.join("out");
    let folder = out.join("song");
    fs::create_dir_all(folder.join("music.ogg"))?;
    let chart = folder.join("chart.json");
    let cover = folder.join("illustration.png");
    fs::write(&chart, b"old chart")?;
    fs::write(&cover, b"old artwork")?;
    for extra in [&["--dry-run"][..], &[]] {
        let song = source.join("song.json");
        let mut args = vec![
            "--json",
            "batch",
            "convert",
            path(&song),
            "--to",
            "rpe",
            "-o",
            path(&out),
            "--reports",
            "html",
            "--existing",
            "overwrite",
        ];
        args.extend_from_slice(extra);
        let run = urg(&args);
        assert_eq!(run.status.code(), Some(1), "{}", json(&run));
        assert_eq!(fs::read(&chart)?, b"old chart");
        assert_eq!(fs::read(&cover)?, b"old artwork");
        assert!(folder.join("music.ogg").is_dir());
        assert!(!out.join("song.report.html").exists());
    }
    Ok(())
}

#[test]
fn batch_unpack_overwrite_checks_every_target_before_touching_old_files() -> Result<(), Box<dyn std::error::Error>> {
    let temp = tempfile::tempdir()?;
    let root = temp.path();
    let out = root.join("out");
    let song = out.join("song");
    fs::create_dir_all(&song)?;
    fs::write(song.join("a.ogg"), b"previous music")?;
    fs::write(song.join("urc.json"), b"previous chart")?;
    fs::write(song.join("z"), b"unrelated file")?;

    for source_collision in [false, true] {
        let source = if source_collision {
            song.join("song.urc")
        } else {
            root.join("song.urc")
        };
        let mut zip = zip::ZipWriter::new(fs::File::create(&source)?);
        let options = zip::write::SimpleFileOptions::default();
        zip.start_file("urc.json", options)?;
        zip.write_all(br#"{"format":"urc","version":"0.1"}"#)?;
        zip.start_file("a.ogg", options)?;
        zip.write_all(b"updated music")?;
        zip.start_file(if source_collision { "song.urc" } else { "z/cover.png" }, options)?;
        zip.write_all(b"some bytes")?;
        zip.finish()?;
        let before = fs::read(&source)?;
        for extra in [&["--dry-run"][..], &[]] {
            let mut args = vec![
                "--json",
                "batch",
                "unpack",
                path(&source),
                "-o",
                path(&out),
                "--existing",
                "overwrite",
            ];
            args.extend_from_slice(extra);
            let result = urg(&args);
            assert_eq!(result.status.code(), Some(1), "{args:?} {}", json(&result));
            assert_eq!(fs::read(&source)?, before);
            assert_eq!(fs::read(song.join("a.ogg"))?, b"previous music");
            assert_eq!(fs::read(song.join("urc.json"))?, b"previous chart");
            assert_eq!(fs::read(song.join("z"))?, b"unrelated file");
        }
    }
    Ok(())
}

#[test]
fn batch_unpack_checks_the_last_resource_in_dry_runs_and_preserves_old_files() {
    let dir = tempfile::tempdir().unwrap();
    let inputs = dir.path().join("archives");
    let outputs = dir.path().join("folders");
    fs::create_dir(&inputs).unwrap();
    fs::create_dir_all(outputs.join("one")).unwrap();
    let old_file = outputs.join("one/urc.json");
    fs::write(&old_file, b"keep this").unwrap();

    let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let stored = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    zip.start_file("urc.json", stored).unwrap();
    zip.write_all(br#"{"format":"urc","version":"0.1"}"#).unwrap();
    zip.start_file("last.ogg", stored).unwrap();
    let sound = b"original audio";
    zip.write_all(sound).unwrap();
    let mut damaged = zip.finish().unwrap().into_inner();
    let start = damaged.windows(sound.len()).position(|data| data == sound).unwrap();
    damaged[start] ^= 1;
    fs::write(inputs.join("one.urc"), damaged).unwrap();

    for extra in [&["--dry-run"][..], &[]] {
        let mut args = vec![
            "--json",
            "batch",
            "unpack",
            path(&inputs),
            "-o",
            path(&outputs),
            "--existing",
            "overwrite",
        ];
        args.extend_from_slice(extra);
        let result = urg(&args);
        assert_eq!(result.status.code(), Some(1));
        let report = json(&result);
        assert_eq!(report["totals"]["failed"], 1);
        assert!(report.to_string().contains("last.ogg"));
        assert_eq!(fs::read(&old_file).unwrap(), b"keep this");
        assert!(!outputs.join("one/last.ogg").exists());
    }
}

#[test]
fn batch_pack_and_unpack_mirror_the_folders() {
    let dir = tempfile::tempdir().unwrap();
    let songs = dir.path().join("songs");
    for (name, sample) in [("first", "simai/features"), ("more/second", "rpe/features")] {
        let imported = urg(&["import", path(&samples().join(sample)), "-o", path(&songs.join(name))]);
        assert!(
            imported.status.success(),
            "{}",
            String::from_utf8_lossy(&imported.stderr)
        );
    }
    // A Simai folder is a chart but not a URC folder, so packing leaves it out.
    fs::create_dir_all(songs.join("simai")).unwrap();
    fs::copy(
        samples().join("simai/features/maidata.txt"),
        songs.join("simai/maidata.txt"),
    )
    .unwrap();

    let archives = dir.path().join("archives");
    let dry = urg(&[
        "--json",
        "batch",
        "pack",
        path(&songs),
        "-o",
        path(&archives),
        "--dry-run",
    ]);
    assert!(dry.status.success(), "{}", String::from_utf8_lossy(&dry.stderr));
    assert_eq!(json(&dry)["totals"]["checked"], 2);
    assert!(!archives.exists(), "a dry run writes nothing");

    let packed = urg(&["--json", "batch", "pack", path(&songs), "-o", path(&archives)]);
    assert!(packed.status.success(), "{}", String::from_utf8_lossy(&packed.stderr));
    assert_eq!(json(&packed)["totals"]["written"], 2);
    assert!(archives.join("first.urc").is_file());
    assert!(archives.join("more/second.urc").is_file());

    let folders = dir.path().join("folders");
    let unpacked = urg(&["--json", "batch", "unpack", path(&archives), "-o", path(&folders)]);
    assert!(
        unpacked.status.success(),
        "{}",
        String::from_utf8_lossy(&unpacked.stderr)
    );
    assert!(folders.join("first/urc.json").is_file());
    assert!(folders.join("more/second/urc.json").is_file());

    // Unpacking again fails by default, and overwriting keeps files the archive does not hold.
    let again = urg(&["--json", "batch", "unpack", path(&archives), "-o", path(&folders)]);
    assert_eq!(again.status.code(), Some(1));
    assert_eq!(json(&again)["totals"]["failed"], 2);
    fs::write(folders.join("first/notes.txt"), b"mine").unwrap();
    let overwrite = urg(&[
        "batch",
        "unpack",
        path(&archives),
        "-o",
        path(&folders),
        "--existing",
        "overwrite",
    ]);
    assert!(
        overwrite.status.success(),
        "{}",
        String::from_utf8_lossy(&overwrite.stderr)
    );
    assert_eq!(fs::read(folders.join("first/notes.txt")).unwrap(), b"mine");

    let file = urg(&["batch", "pack", path(&archives.join("first.urc")), "-o", path(&folders)]);
    assert_eq!(file.status.code(), Some(1), "batch pack takes folders");
}

#[test]
fn batch_inputs_can_be_patterns() {
    let dir = tempfile::tempdir().unwrap();
    for name in ["a", "b"] {
        let imported = urg(&[
            "import",
            path(&samples().join("rpe/features")),
            "-o",
            path(&dir.path().join(format!("{name}.urc"))),
        ]);
        assert!(
            imported.status.success(),
            "{}",
            String::from_utf8_lossy(&imported.stderr)
        );
    }
    // Passed through Command, the pattern reaches urg unexpanded, as it does from the Windows command prompt.
    let pattern = dir.path().join("*.urc");
    let output = urg(&["--json", "batch", "validate", path(&pattern)]);
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    assert_eq!(json(&output)["totals"]["checked"], 2);
    let nothing = urg(&["batch", "validate", path(&dir.path().join("*.txt"))]);
    assert_eq!(nothing.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&nothing.stderr).contains("matches nothing"));
}

#[test]
fn presentation_strategy_adds_effect_lines_and_flags_turn_them_off() {
    let dir = tempfile::tempdir().unwrap();
    let line_count = |extra: &[&str]| {
        let out = dir.path().join(format!("chart{}.json", extra.join("")));
        let source = samples().join("simai/features");
        let mut args = vec!["convert", path(&source), "--to", "rpe", "-o", path(&out)];
        args.extend_from_slice(extra);
        let output = urg(&args);
        assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
        let chart: Value = serde_json::from_slice(&fs::read(&out).unwrap()).unwrap();
        chart["judgeLineList"].as_array().unwrap().len()
    };
    assert_eq!(line_count(&[]), 1);
    assert_eq!(line_count(&["--strategy", "gameplay"]), 1);
    let shown = line_count(&["--strategy", "presentation"]);
    assert!(shown > 1);
    let fewer = line_count(&["--strategy", "presentation", "--stars", "plain", "--fireworks", "none"]);
    assert!(fewer > 1 && fewer < shown, "{fewer} < {shown}");
    assert_eq!(
        line_count(&[
            "--strategy",
            "presentation",
            "--stars",
            "plain",
            "--fireworks",
            "none",
            "--touches",
            "hover"
        ]),
        1
    );
}

#[test]
fn convert_turns_slide_heads_or_ends_into_flicks() {
    let simai = samples().join("simai/features/maidata.txt");
    let flicks = |extra: &[&str]| {
        let mut args = vec!["convert", path(&simai), "--to", "rpe", "-o", "-"];
        args.extend_from_slice(extra);
        let output = urg(&args);
        assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
        let chart: Value = serde_json::from_slice(&output.stdout).unwrap();
        chart["judgeLineList"]
            .as_array()
            .unwrap()
            .iter()
            .flat_map(|line| line["notes"].as_array().cloned().unwrap_or_default())
            .filter(|note| note["type"] == 3)
            .count()
    };
    let plain = flicks(&[]);
    assert!(flicks(&["--slide-flicks", "head"]) > plain);
    assert!(flicks(&["--slide-flicks", "end"]) > plain);
    assert_eq!(flicks(&["--slide-flicks", "none"]), plain);
}

/// The names of the files in a zip archive.
fn zip_names(archive: &Path) -> Vec<String> {
    let zip = zip::ZipArchive::new(fs::File::open(archive).expect("the archive opens")).expect("a zip archive");
    let mut names: Vec<String> = zip.file_names().map(str::to_owned).collect();
    names.sort();
    names
}

#[test]
fn phira_encodings_write_the_selected_chart_in_folders_archives_and_batch_previews() {
    let dir = tempfile::tempdir().unwrap();
    let input = samples().join("rpe/features/chart.json");
    let native = dir.path().join("native.json");
    let imported = urg(&["import", path(&input), "-o", path(&native)]);
    assert!(
        imported.status.success(),
        "{}",
        String::from_utf8_lossy(&imported.stderr)
    );
    for (format, filename) in [
        ("rpe", "chart.json"),
        ("pgr", "chart.json"),
        ("pec", "chart.pec"),
        ("pbc", "chart.pbc"),
    ] {
        let folder = dir.path().join(format);
        let output = urg(&[
            "export",
            path(&native),
            "--to",
            "pez",
            "--pez-format",
            format,
            "-o",
            path(&folder),
        ]);
        assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
        let info = fs::read_to_string(folder.join("info.yml")).unwrap();
        assert!(info.contains(&format!("chart: {filename}\n")), "{info}");
        assert!(info.contains(&format!("format: {format}\n")), "{info}");
        assert!(folder.join(filename).is_file());
        let output = urg(&[
            "convert",
            path(&input),
            "--to",
            "pez",
            "--pez-format",
            format,
            "-o",
            "-",
        ]);
        assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
        let back = urg_with_stdin(&["info", "--json", "-"], &output.stdout);
        assert!(back.status.success(), "{}", String::from_utf8_lossy(&back.stderr));
        assert_eq!(json(&back)["source_format"], "pez");
        let out = dir.path().join(format!("batch-{format}"));
        let run = |extra: &[&str]| {
            let mut args = vec![
                "--json",
                "batch",
                "convert",
                path(&input),
                "--to",
                "pez",
                "--pez-format",
                format,
                "-o",
                path(&out),
            ];
            args.extend_from_slice(extra);
            let output = urg(&args);
            assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
            json(&output)
        };
        let checked = run(&["--dry-run"]);
        assert!(!out.exists());
        let written = run(&[]);
        assert_eq!(codes(&checked["jobs"][0]), codes(&written["jobs"][0]));
        if format == "pbc" {
            assert!(codes(&checked["jobs"][0]).contains(&"pbc.export.time_rounded".to_owned()));
        }
        assert!(zip_names(&out.join("chart.pez")).contains(&filename.to_owned()));
    }
}

#[test]
fn phira_embedded_source_tracks_the_selected_binary_instead_of_a_fixed_json_name() {
    let dir = tempfile::tempdir().unwrap();
    let input = samples().join("simai/features");
    let folder = dir.path().join("pez");
    let output = urg(&[
        "convert",
        path(&input),
        "--to",
        "pez",
        "--pez-format",
        "pbc",
        "--keep-source",
        "-o",
        path(&folder),
    ]);
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    assert!(!folder.join("chart.json").exists());
    let checked = || json(&urg(&["--json", "validate", path(&folder)]));
    assert!(codes(&checked()).contains(&"urc.source.restored".to_owned()));
    fs::copy(samples().join("pbc/features/chart.pbc"), folder.join("chart.pbc")).unwrap();
    assert!(codes(&checked()).contains(&"urc.source.outdated".to_owned()));
}

#[test]
fn pez_format_requires_a_phira_package_even_in_dry_runs() {
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("never");
    for command in [&["convert"][..], &["export"], &["batch", "convert", "--dry-run"]] {
        let mut args = command.to_vec();
        args.extend(["missing", "--to", "rpe", "--pez-format", "pbc", "-o", path(&out)]);
        let output = urg(&args);
        assert_eq!(output.status.code(), Some(2));
        assert!(String::from_utf8_lossy(&output.stderr).contains("--pez-format requires --to pez"));
        assert!(!out.exists());
    }
    let output = urg(&[
        "convert",
        "missing",
        "--to",
        "pez",
        "--pez-format",
        "simai",
        "-o",
        path(&out),
    ]);
    assert_eq!(output.status.code(), Some(2));
    assert!(!out.exists());
}

#[test]
fn phira_packages_convert_in_and_out() {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("Song");
    fs::create_dir(&source).unwrap();
    fs::copy(samples().join("rpe/features/chart.json"), source.join("chart.json")).unwrap();
    fs::write(source.join("song.ogg"), b"audio").unwrap();
    fs::write(
        source.join("info.yml"),
        "name: Packaged\ncomposer: Someone\nmusic: song.ogg\noffset: 0.5\npreviewStart: 12\n",
    )
    .unwrap();

    // An unpacked folder reads as a package, and its offset adds to the chart's.
    let output = urg(&["info", "--json", path(&source)]);
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    let info = json(&output);
    assert_eq!(info["source_format"], "pez");
    assert_eq!(info["charts"][0]["offset_seconds"], "0.62");

    let archive = dir.path().join("packed.pez");
    let output = urg(&["convert", path(&source), "--to", "pez", "-o", path(&archive)]);
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    assert_eq!(zip_names(&archive), ["chart.json", "info.yml", "song.ogg"]);

    // The archive reads back by its extension and from standard input.
    let output = urg(&["info", "--json", path(&archive)]);
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    assert_eq!(json(&output)["charts"][0]["offset_seconds"], "0.62");
    let output = urg_with_stdin(&["info", "--json", "-"], &fs::read(&archive).unwrap());
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    assert_eq!(json(&output)["source_format"], "pez");

    // Writing to a folder unpacks the package, keeping fields URC has no place for.
    let unpacked = dir.path().join("unpacked");
    let output = urg(&["convert", path(&archive), "--to", "pez", "-o", path(&unpacked)]);
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    let info = fs::read_to_string(unpacked.join("info.yml")).unwrap();
    assert!(
        info.contains("name: Packaged") && info.contains("previewStart: 12"),
        "{info}"
    );
    assert!(!info.contains("offset"), "{info}");
    assert_eq!(fs::read(unpacked.join("song.ogg")).unwrap(), b"audio");

    // A URC archive made from the package keeps the audio.
    let urc = dir.path().join("song.urc");
    let output = urg(&["convert", path(&archive), "--to", "urc", "-o", path(&urc)]);
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    assert!(zip_names(&urc).contains(&"song.ogg".to_owned()));

    // Batch conversion finds packages and names its outputs `.pez`.
    let out = dir.path().join("batch");
    let output = urg(&[
        "batch",
        "convert",
        path(&source),
        path(&archive),
        "--to",
        "pez",
        "-o",
        path(&out),
    ]);
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    assert!(out.join("Song.pez").is_file() && out.join("packed.pez").is_file());
}

#[test]
fn extensions_are_read_in_any_letter_case() {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("Song");
    fs::create_dir(&source).unwrap();
    fs::copy(samples().join("simai/features/maidata.txt"), source.join("maidata.txt")).unwrap();
    for (to, name) in [("adx", "PACKED.ADX"), ("pez", "Packed.Pez")] {
        let archive = dir.path().join(name);
        let output = urg(&["convert", path(&source), "--to", to, "-o", path(&archive)]);
        assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
        assert!(archive.is_file(), "{name} is written as an archive, not a folder");
        let output = urg(&["info", "--json", path(&archive)]);
        assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
        assert_eq!(json(&output)["source_format"], to);
    }
    let output = urg(&["--json", "batch", "validate", path(dir.path())]);
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    assert_eq!(json(&output)["jobs"].as_array().map(Vec::len), Some(3));
}

#[test]
fn astrodx_packages_convert_in_and_out() {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("Song");
    fs::create_dir(&source).unwrap();
    fs::copy(samples().join("simai/features/maidata.txt"), source.join("maidata.txt")).unwrap();
    fs::write(source.join("track.mp3"), b"audio").unwrap();
    fs::write(source.join("bg.png"), b"cover").unwrap();

    // A Simai folder writes as an archive that holds one level folder named after the title.
    let archive = dir.path().join("packed.adx");
    let output = urg(&["convert", path(&source), "--to", "adx", "-o", path(&archive)]);
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    let names = zip_names(&archive);
    assert_eq!(names.len(), 3, "{names:?}");
    let level = names[0].split_once('/').expect("a level folder").0.to_owned();
    assert_eq!(
        names,
        [
            format!("{level}/bg.png"),
            format!("{level}/maidata.txt"),
            format!("{level}/track.mp3")
        ]
    );

    // The archive reads back by its extension, by its contents and from standard input.
    let output = urg(&["info", "--json", path(&archive)]);
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    let info = json(&output);
    assert_eq!(info["source_format"], "adx");
    assert!(codes(&info).is_empty(), "{info}");
    let renamed = dir.path().join("packed.zip");
    fs::copy(&archive, &renamed).unwrap();
    let output = urg(&["info", "--json", path(&renamed)]);
    assert_eq!(json(&output)["source_format"], "adx");
    let output = urg_with_stdin(&["info", "--json", "-"], &fs::read(&archive).unwrap());
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    assert_eq!(json(&output)["source_format"], "adx");

    // Writing to a folder unpacks the level with its files.
    let unpacked = dir.path().join("unpacked");
    let output = urg(&["convert", path(&archive), "--to", "adx", "-o", path(&unpacked)]);
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    assert_eq!(fs::read(unpacked.join(&level).join("track.mp3")).unwrap(), b"audio");
    assert!(unpacked.join(&level).join("maidata.txt").is_file());

    // An RPE chart converts to a level. Its audio file is missing, so the level holds only the chart.
    let from_rpe = dir.path().join("from_rpe.adx");
    let output = urg(&[
        "convert",
        path(&samples().join("rpe/features/chart.json")),
        "--to",
        "adx",
        "-o",
        path(&from_rpe),
    ]);
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    let names = zip_names(&from_rpe);
    assert!(names.len() == 1 && names[0].ends_with("/maidata.txt"), "{names:?}");

    // Batch conversion finds packages and names its outputs `.adx`.
    let out = dir.path().join("batch");
    let output = urg(&["batch", "convert", path(&archive), "--to", "adx", "-o", path(&out)]);
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    assert!(out.join("packed.adx").is_file());
}

#[test]
fn astrodx_levels_are_listed_and_picked_by_folder() {
    let dir = tempfile::tempdir().unwrap();
    let unpacked = dir.path().join("collection");
    let chart = fs::read_to_string(samples().join("simai/features/maidata.txt")).unwrap();
    let second: String = chart
        .lines()
        .map(|line| {
            if line.starts_with("&title=") {
                "&title=Second"
            } else {
                line
            }
        })
        .map(|line| format!("{line}\n"))
        .collect();
    for (folder, text) in [("First", &chart), ("Second", &second)] {
        fs::create_dir_all(unpacked.join(folder)).unwrap();
        fs::write(unpacked.join(folder).join("maidata.txt"), text).unwrap();
    }
    let archive = dir.path().join("collection.adx");
    let mut zip = zip::ZipWriter::new(fs::File::create(&archive).unwrap());
    for (folder, text) in [("First", &chart), ("Second", &second)] {
        zip.start_file(
            format!("{folder}/maidata.txt"),
            zip::write::SimpleFileOptions::default(),
        )
        .unwrap();
        std::io::Write::write_all(&mut zip, text.as_bytes()).unwrap();
    }
    zip.finish().unwrap();

    // Timing comparisons must not silently select a different song.
    let base = ["diff", path(&archive), path(&unpacked), "--timing", "ring"];
    for (options, needed) in [
        (vec![], "--before-level"),
        (vec!["--before-level", "First"], "--after-level"),
    ] {
        let result = urg(&[base.as_slice(), options.as_slice()].concat());
        assert!(String::from_utf8_lossy(&result.stderr).contains(needed));
    }
    let result = urg(&[base.as_slice(), &["--before-level", "Second", "--after-level", "First"]].concat());
    assert!(result.status.success(), "{}", String::from_utf8_lossy(&result.stderr));

    // Both the archive and the unpacked folder read the first level and name the others.
    for package in [&archive, &unpacked] {
        let output = urg(&["info", path(package)]);
        assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
        let text = String::from_utf8_lossy(&output.stdout);
        assert!(text.contains("Title:  URG Sample Features"), "{text}");
        assert!(
            text.contains("Package levels: First/, Second/ (reading First/; pick one with --level)"),
            "{text}"
        );
        assert!(String::from_utf8_lossy(&output.stderr).contains("adx.more_levels"));
        let output = urg(&["--json", "info", "--level", "Second", path(package)]);
        let info = json(&output);
        assert_eq!(info["title"], "Second");
        assert_eq!(info["package_levels"], serde_json::json!(["First/", "Second/"]));
        assert_eq!(info["package_level"], "Second/");
    }

    // Picking a level silences the warning, and conversion writes only that level.
    let output = urg(&["--json", "validate", "--level", "Second/", path(&archive)]);
    assert!(!codes(&json(&output)).contains(&"adx.more_levels".to_owned()));
    let out = dir.path().join("second.adx");
    let output = urg(&[
        "convert",
        path(&archive),
        "--level",
        "Second",
        "--to",
        "adx",
        "-o",
        path(&out),
    ]);
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    assert_eq!(zip_names(&out), ["Second/maidata.txt"]);
    let imported = dir.path().join("second.urc");
    let output = urg(&["import", "--level", "Second", path(&archive), "-o", path(&imported)]);
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    assert_eq!(json(&urg(&["--json", "info", path(&imported)]))["title"], "Second");

    // A package with one level prints no level line, and the JSON leaves the list out for other formats.
    let output = urg(&["info", path(&out)]);
    assert!(!String::from_utf8_lossy(&output.stdout).contains("Package levels"));
    let output = urg(&["--json", "info", path(&samples().join("simai/features/maidata.txt"))]);
    assert!(json(&output).get("package_levels").is_none());

    // Batch jobs take each level of an archive on its own, named after its folder.
    let out = dir.path().join("batch");
    let output = urg(&[
        "--json",
        "batch",
        "convert",
        path(&archive),
        "--to",
        "simai",
        "-o",
        path(&out),
    ]);
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    let result = json(&output);
    let levels: Vec<&str> = result["jobs"]
        .as_array()
        .unwrap()
        .iter()
        .map(|job| job["level"].as_str().unwrap())
        .collect();
    assert_eq!(levels, ["First/", "Second/"]);
    assert!(
        result["jobs"].as_array().unwrap().iter().all(|job| job["diagnostics"]
            .as_array()
            .unwrap()
            .iter()
            .all(|d| d["code"] != "adx.more_levels")),
        "{result}"
    );
    let second = fs::read_to_string(out.join("collection/Second/maidata.txt")).unwrap();
    assert!(second.contains("&title=Second"), "{second}");
    assert!(out.join("collection/First/maidata.txt").is_file());
    let output = urg(&["batch", "validate", path(&archive)]);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("collection.adx (level Second/): ok"), "{stderr}");
    // A package with one level stays one job with no level.
    let output = urg(&["--json", "batch", "validate", path(&dir.path().join("second.adx"))]);
    assert!(json(&output)["jobs"][0].get("level").is_none());
    // A level at the top of the package keeps the package's own name, and `.` reads it back.
    let mixed = dir.path().join("mixed.adx");
    let mut zip = zip::ZipWriter::new(fs::File::create(&mixed).unwrap());
    for (name, text) in [("maidata.txt", &chart), ("Extra/maidata.txt", &second)] {
        zip.start_file(name, zip::write::SimpleFileOptions::default()).unwrap();
        std::io::Write::write_all(&mut zip, text.as_bytes()).unwrap();
    }
    zip.finish().unwrap();
    let out = dir.path().join("mixed-out");
    let output = urg(&[
        "--json",
        "batch",
        "convert",
        path(&mixed),
        "--to",
        "simai",
        "-o",
        path(&out),
    ]);
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    let result = json(&output);
    let levels: Vec<&str> = result["jobs"]
        .as_array()
        .unwrap()
        .iter()
        .map(|job| job["level"].as_str().unwrap())
        .collect();
    assert_eq!(levels, [".", "Extra/"]);
    assert!(
        !fs::read_to_string(out.join("mixed/maidata.txt"))
            .unwrap()
            .contains("&title=Second")
    );
    assert!(
        fs::read_to_string(out.join("mixed/Extra/maidata.txt"))
            .unwrap()
            .contains("&title=Second")
    );

    // A level that is not there is named with the ones that are, and `--level` needs a package.
    let output = urg(&["info", "--level", ".", path(&archive)]);
    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("no level `.`; it has `First/`, `Second/`"), "{stderr}");
    let output = urg(&[
        "info",
        "--level",
        "First",
        path(&samples().join("simai/features/maidata.txt")),
    ]);
    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("--level only applies to AstroDX packages"), "{stderr}");
}

#[test]
fn phira_packages_with_unreadable_charts_are_refused() {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("Song");
    fs::create_dir(&source).unwrap();
    fs::write(source.join("info.yml"), "chart: chart.pbc\n").unwrap();
    fs::write(source.join("chart.pbc"), b"\x00\x01binary").unwrap();
    let output = urg(&["info", path(&source)]);
    assert_eq!(output.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&output.stderr).contains("Phira binary chart"));
}

const PEC_CHART: &str = "150\nbp 0.00 120.00\ncp 0 0.00 1024 700\ncd 0 0 0\nca 0 0.00 255\ncv 0 0.00 7.00\n\
                         n1 0 4.00 512 1 0\n# 1.00\n& 1.00\nn2 0 5.00 6.00 -512 1 0\n";

#[test]
fn exporting_an_incomplete_pec_adds_stationary_tracks_without_moving_notes() {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("incomplete.pec");
    let out = dir.path().join("fixed.pec");
    fs::write(&source, "150\nbp 0 120\nn1 0 1 0 1 0\n").unwrap();
    let converted = urg(&["convert", path(&source), "--to", "pec", "-o", path(&out)]);
    assert!(
        converted.status.success(),
        "{}",
        String::from_utf8_lossy(&converted.stderr)
    );
    let text = fs::read_to_string(&out).unwrap();
    for command in ["cp 0 0 1024 700", "cd 0 0 0", "ca 0 0 0", "cv 0 0 0"] {
        assert!(text.lines().any(|line| line == command), "{text}");
    }
    let result = urg(&[
        "diff",
        path(&source),
        path(&out),
        "--timing",
        "lines",
        "--tolerance-ms",
        "0",
    ]);
    assert!(result.status.success(), "{}", String::from_utf8_lossy(&result.stdout));
}

#[test]
fn pec_charts_read_and_convert() {
    let dir = tempfile::tempdir().unwrap();
    let chart = dir.path().join("chart.pec");
    fs::write(&chart, PEC_CHART).unwrap();
    let output = urg(&["info", "--json", path(&chart)]);
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    let info = json(&output);
    assert_eq!(info["source_format"], "pec");
    assert_eq!(info["charts"][0]["offset_seconds"], "0");

    // A folder with only a PEC chart reads it, and the chart converts to RPE and to a Phira package.
    let rpe = dir.path().join("rpe");
    let output = urg(&["convert", path(dir.path()), "--to", "rpe", "-o", path(&rpe)]);
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    let written: Value = serde_json::from_slice(&fs::read(rpe.join("chart.json")).unwrap()).unwrap();
    assert_eq!(written["judgeLineList"][0]["notes"].as_array().unwrap().len(), 2);
    let archive = dir.path().join("packed.pez");
    let output = urg(&["convert", path(&chart), "--to", "pez", "-o", path(&archive)]);
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));

    // A Phira package that holds a PEC chart reads too.
    let package = dir.path().join("Package");
    fs::create_dir(&package).unwrap();
    fs::write(
        package.join("info.yml"),
        "name: PEC song\nchart: chart.pec\nformat: pec\n",
    )
    .unwrap();
    fs::write(package.join("chart.pec"), PEC_CHART).unwrap();
    let output = urg(&["info", "--json", path(&package)]);
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    assert_eq!(json(&output)["title"], "PEC song");

    // Writing PEC keeps every note and event.
    let again = dir.path().join("out.pec");
    let output = urg(&["convert", path(&chart), "--to", "pec", "-o", path(&again)]);
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    let output = urg(&["diff", path(&chart), path(&again)]);
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stdout));
}

#[cfg(unix)]
#[test]
fn files_with_names_that_are_not_utf8_are_reported_in_a_package_folder() {
    use std::os::unix::ffi::OsStrExt;
    let dir = tempfile::tempdir().unwrap();
    let package = dir.path().join("Package");
    fs::create_dir(&package).unwrap();
    fs::write(package.join("info.yml"), "name: Song\nchart: chart.pec\n").unwrap();
    fs::write(package.join("chart.pec"), PEC_CHART).unwrap();
    // 曲.mp3 in GBK, as an archive tool may leave it.
    let name = std::ffi::OsStr::from_bytes(b"\xc7\xfa.mp3");
    if fs::write(package.join(name), b"audio").is_err() {
        // The file system takes only UTF-8 names, so nothing can be left out.
        return;
    }
    let output = urg(&["--json", "validate", path(&package)]);
    let found = codes(&json(&output));
    assert!(found.contains(&"cli.unreadable_name".to_owned()), "{found:?}");
}

#[test]
fn phira_binary_charts_read_and_convert() {
    let dir = tempfile::tempdir().unwrap();
    let bytes = fs::read(samples().join("pbc/features/chart.pbc")).unwrap();
    let chart = dir.path().join("chart.pbc");
    fs::write(&chart, &bytes).unwrap();
    // A different extension, a folder and standard input are told apart by content.
    let renamed = dir.path().join("chart.bin");
    fs::write(&renamed, &bytes).unwrap();
    let folder = dir.path().join("folder");
    fs::create_dir(&folder).unwrap();
    fs::write(folder.join("level.pbc"), &bytes).unwrap();
    for input in [&chart, &renamed, &folder] {
        let output = urg(&["info", "--json", path(input)]);
        assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
        let info = json(&output);
        assert_eq!(info["source_format"], "pbc");
        assert_eq!(info["charts"][0]["offset_seconds"], "0.25");
    }
    let output = urg_with_stdin(&["info", "--json", "-"], &bytes);
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    assert_eq!(json(&output)["source_format"], "pbc");

    let rpe = dir.path().join("chart.json");
    let output = urg(&["convert", path(&chart), "--to", "rpe", "-o", path(&rpe)]);
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    let written: Value = serde_json::from_slice(&fs::read(&rpe).unwrap()).unwrap();
    assert_eq!(written["judgeLineList"].as_array().unwrap().len(), 3);
    assert_eq!(written["judgeLineList"][0]["notes"].as_array().unwrap().len(), 2);

    // Writing PBC again keeps the notes and the motion.
    let again = dir.path().join("out.pbc");
    let output = urg(&["convert", path(&chart), "--to", "pbc", "-o", path(&again)]);
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    let output = urg(&["info", "--json", path(&again)]);
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    assert_eq!(json(&output)["source_format"], "pbc");
    let output = urg(&["diff", path(&chart), path(&again)]);
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stdout));

    // An RPE chart writes as PBC into a folder too.
    let folder = dir.path().join("written");
    let rpe = samples().join("rpe/features/chart.json");
    let output = urg(&["convert", path(&rpe), "--to", "pbc", "-o", path(&folder)]);
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    assert!(folder.join("chart.pbc").is_file());
}

#[test]
fn ma2_charts_read_convert_and_write() {
    let dir = tempfile::tempdir().unwrap();
    let bytes = fs::read(samples().join("ma2/features/chart.ma2")).unwrap();
    let chart = dir.path().join("chart.ma2");
    fs::write(&chart, &bytes).unwrap();
    // A different extension, a folder and standard input are told apart by content.
    let renamed = dir.path().join("chart.txt");
    fs::write(&renamed, &bytes).unwrap();
    let folder = dir.path().join("folder");
    fs::create_dir(&folder).unwrap();
    fs::write(folder.join("level.ma2"), &bytes).unwrap();
    for input in [&chart, &renamed, &folder] {
        let output = urg(&["info", "--json", path(input)]);
        assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
        assert_eq!(json(&output)["source_format"], "ma2");
    }
    let output = urg_with_stdin(&["info", "--json", "-"], &bytes);
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    assert_eq!(json(&output)["source_format"], "ma2");

    let again = dir.path().join("again.ma2");
    let output = urg(&["convert", path(&chart), "--to", "ma2", "-o", path(&again)]);
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    assert_eq!(fs::read(&again).unwrap(), bytes);

    let simai = dir.path().join("simai");
    let output = urg(&["convert", path(&chart), "--to", "simai", "-o", path(&simai)]);
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    let back = dir.path().join("back");
    let output = urg(&[
        "convert",
        path(&simai.join("maidata.txt")),
        "--to",
        "ma2",
        "-o",
        path(&back),
    ]);
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    let text = fs::read_to_string(back.join("chart.ma2")).unwrap();
    assert!(
        text.starts_with("VERSION\t") && text.contains("NMSTR\t3\t0\t0\n"),
        "{text}"
    );
}

#[test]
fn batch_convert_writes_one_ma2_file_per_chart() {
    let temp = tempfile::tempdir().expect("a temp folder");
    let song = temp.path().join("songs/two");
    fs::create_dir_all(&song).expect("folders");
    fs::write(
        song.join("maidata.txt"),
        "&title=Two\n&first=0\n&inote_4=(120){4}1,2,3,4,E\n&inote_5=(120){4}5,6,7,8,E\n",
    )
    .expect("the chart");
    let out = temp.path().join("out");
    let output = urg(&[
        "batch",
        "convert",
        path(&temp.path().join("songs")),
        "--to",
        "ma2",
        "-o",
        path(&out),
    ]);
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    let mut files: Vec<String> = fs::read_dir(out.join("two"))
        .expect("the output folder")
        .filter_map(|entry| entry.ok()?.file_name().into_string().ok())
        .collect();
    files.sort();
    assert_eq!(files, vec!["expert.ma2", "master.ma2"]);
    let master = fs::read_to_string(out.join("two/master.ma2")).unwrap();
    assert!(master.contains("NMTAP\t0\t0\t4\n"), "{master}");
}

#[test]
fn pec_charts_write_back_as_a_file_or_a_folder() {
    let dir = tempfile::tempdir().unwrap();
    let chart = samples().join("pec/features/chart.pec");
    let file = dir.path().join("again.pec");
    let output = urg(&["convert", path(&chart), "--to", "pec", "-o", path(&file)]);
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    let output = urg(&["diff", path(&chart), path(&file)]);
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stdout));
    assert!(String::from_utf8_lossy(&output.stdout).contains("No differences."));

    // RPE has features PEC lacks: the chart is still written, with a warning for each kind of loss.
    let folder = dir.path().join("folder");
    let rpe = samples().join("rpe/features/chart.json");
    let output = urg(&["convert", path(&rpe), "--to", "pec", "-o", path(&folder)]);
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    let text = fs::read_to_string(folder.join("chart.pec")).unwrap();
    assert!(text.lines().any(|line| line.starts_with("bp ")), "{text}");
    assert!(String::from_utf8_lossy(&output.stderr).contains("pec.export."));
}

#[test]
fn official_phigros_charts_read_and_convert() {
    let dir = tempfile::tempdir().unwrap();
    let chart = dir.path().join("official.json");
    let text = r#"{"formatVersion": 3, "offset": 0.5, "judgeLineList": [{"bpm": 120,
        "speedEvents": [{"startTime": 0, "endTime": 1e9, "value": 1}],
        "notesAbove": [{"type": 1, "time": 32, "positionX": 1, "holdTime": 0, "speed": 1, "floorPosition": 0}],
        "notesBelow": [{"type": 3, "time": 64, "positionX": -1, "holdTime": 32, "speed": 1, "floorPosition": 0}]}]}"#;
    fs::write(&chart, text).unwrap();
    let output = urg(&["info", "--json", path(&chart)]);
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    let info = json(&output);
    assert_eq!(info["source_format"], "pgr");
    assert_eq!(info["charts"][0]["offset_seconds"], "0.5");

    let rpe = dir.path().join("chart.rpe.json");
    let output = urg(&["convert", path(&chart), "--to", "rpe", "-o", path(&rpe)]);
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    let written: Value = serde_json::from_slice(&fs::read(&rpe).unwrap()).unwrap();
    assert_eq!(written["judgeLineList"][0]["notes"].as_array().unwrap().len(), 2);

    // Writing an official chart keeps the notes.
    let again = dir.path().join("out.json");
    let output = urg(&["convert", path(&chart), "--to", "pgr", "-o", path(&again)]);
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    let output = urg(&["info", "--json", path(&again)]);
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    let info = json(&output);
    assert_eq!(info["source_format"], "pgr");
    assert_eq!(info["charts"][0]["offset_seconds"], "0.5");
    let written: Value = serde_json::from_slice(&fs::read(&again).unwrap()).unwrap();
    assert_eq!(written["judgeLineList"][0]["notesBelow"][0]["holdTime"], 32.0);
}

#[test]
fn diff_finds_nothing_after_a_round_trip_and_lists_a_moved_note() {
    let dir = tempfile::tempdir().unwrap();
    let source = samples().join("simai/features");
    let urc = dir.path().join("chart.urc");
    assert!(urg(&["import", path(&source), "-o", path(&urc)]).status.success());
    let same = urg(&["diff", path(&source), path(&urc)]);
    assert!(same.status.success(), "{}", String::from_utf8_lossy(&same.stdout));
    assert_eq!(String::from_utf8_lossy(&same.stdout).trim(), "No differences.");

    let text = fs::read_to_string(source.join("maidata.txt")).unwrap();
    let edited = dir.path().join("edited");
    fs::create_dir(&edited).unwrap();
    let moved = text.replacen("1,", "8,", 1);
    assert_ne!(moved, text, "the sample starts with a tap on key 1");
    fs::write(edited.join("maidata.txt"), moved).unwrap();
    let output = urg(&["--json", "diff", path(&source.join("maidata.txt")), path(&edited)]);
    assert_eq!(output.status.code(), Some(1));
    let value = json(&output);
    assert_eq!(value["summary"]["changed"], 1);
    assert_eq!(value["entries"][0]["change"], "changed");

    let both = urg(&["diff", "-", "-"]);
    assert_eq!(both.status.code(), Some(1));
}

#[test]
fn packages_can_carry_the_original_chart() {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("Song");
    fs::create_dir(&source).unwrap();
    fs::copy(samples().join("simai/features/maidata.txt"), source.join("maidata.txt")).unwrap();
    fs::write(source.join("track.mp3"), b"audio").unwrap();

    // A Simai song converted to a Phira package keeps its ring charts next to the converted chart.
    let archive = dir.path().join("song.pez");
    let output = urg(&[
        "convert",
        path(&source),
        "--to",
        "pez",
        "--keep-source",
        "--mirror",
        "left-right",
        "-o",
        path(&archive),
    ]);
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    assert!(zip_names(&archive).contains(&"urg-source.json".to_owned()));
    let output = urg(&["--json", "validate", path(&archive)]);
    let result = json(&output);
    assert_eq!(codes(&result), ["urc.source.restored"], "{result}");
    let output = urg(&["diff", path(&archive), path(&source)]);
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stdout));

    // The source is the original chart from before both conversion and mirroring.
    let actual = urg(&["import", path(&archive), "--as-written", "-o", "-"]);
    let written = json(&actual);
    let first = &written["charts"][0]["lines"]["lines"][0]["notes"][0];
    assert!(first["position_x"].as_f64().unwrap() > 0.0, "{first}");

    // Once another tool edits the chart, the package reads as it is.
    // Not `song`: on case-insensitive file systems that is the source folder `Song`.
    let folder = dir.path().join("edited");
    let output = urg(&[
        "convert",
        path(&source),
        "--to",
        "pez",
        "--keep-source",
        "-o",
        path(&folder),
    ]);
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    let mut chart = fs::read(folder.join("chart.json")).unwrap();
    chart.push(b'\n');
    fs::write(folder.join("chart.json"), chart).unwrap();
    let output = urg(&["--json", "validate", path(&folder)]);
    let result = json(&output);
    assert!(codes(&result).contains(&"urc.source.outdated".to_owned()), "{result}");
    let output = urg(&["info", "--json", path(&folder)]);
    assert!(
        json(&output)["charts"][0]["lines"].is_object(),
        "the converted chart is read"
    );

    // AstroDX levels carry it too, and batch conversion writes it on request.
    let level = dir.path().join("song.adx");
    let output = urg(&[
        "convert",
        path(&samples().join("rpe/features/chart.json")),
        "--to",
        "adx",
        "--keep-source",
        "-o",
        path(&level),
    ]);
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    // The RPE sample names audio and a cover that it does not ship, so the package has neither.
    let output = urg(&["--json", "validate", path(&level)]);
    assert_eq!(
        codes(&json(&output)),
        ["urc.source.restored", "cli.missing_resource", "cli.missing_resource"]
    );
    // Only the resource names differ: AstroDX levels name them `track` and `bg`.
    let output = urg(&["diff", path(&level), path(&samples().join("rpe/features/chart.json"))]);
    let differences = String::from_utf8_lossy(&output.stdout);
    assert!(differences.contains("2 changed"), "{differences}");
    assert!(
        differences
            .lines()
            .filter(|line| line.starts_with('~'))
            .all(|line| line.starts_with("~ resources.")),
        "{differences}"
    );
    let out = dir.path().join("batch");
    let output = urg(&[
        "batch",
        "convert",
        path(&source),
        "--to",
        "pez",
        "--keep-source",
        "-o",
        path(&out),
    ]);
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    assert!(zip_names(&out.join("Song.pez")).contains(&"urg-source.json".to_owned()));

    // Other formats cannot hold it.
    let output = urg(&[
        "--json",
        "convert",
        path(&source),
        "--to",
        "rpe",
        "--keep-source",
        "-o",
        path(&dir.path().join("chart.json")),
    ]);
    assert!(codes(&json(&output)).contains(&"cli.source_not_kept".to_owned()));
}

#[test]
fn folders_are_searched_by_kind_and_refused_when_they_hold_no_chart() {
    let dir = tempfile::tempdir().unwrap();
    // JSON that is no chart is passed over, and PEC comes before Phira binary and MA2 charts.
    let mixed = dir.path().join("mixed");
    fs::create_dir(&mixed).unwrap();
    fs::write(mixed.join("notes.json"), b"{}").unwrap();
    fs::copy(samples().join("ma2/features/chart.ma2"), mixed.join("a.ma2")).unwrap();
    fs::copy(samples().join("pbc/features/chart.pbc"), mixed.join("b.pbc")).unwrap();
    fs::copy(samples().join("pec/features/chart.pec"), mixed.join("c.pec")).unwrap();
    let official = dir.path().join("official");
    fs::create_dir(&official).unwrap();
    fs::copy(samples().join("pgr/features/chart.json"), official.join("level.json")).unwrap();
    for (folder, format) in [(&mixed, "pec"), (&official, "pgr")] {
        let output = urg(&["info", "--json", path(folder)]);
        assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
        assert_eq!(json(&output)["source_format"], format);
    }
    let empty = dir.path().join("empty");
    fs::create_dir(&empty).unwrap();
    fs::write(empty.join("notes.json"), b"[]").unwrap();
    let output = urg(&["info", path(&empty)]);
    assert_eq!(output.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&output.stderr).contains("holds no urc.json"));
}

#[test]
fn urc_documents_and_packages_pass_through_standard_streams_and_archives() {
    let dir = tempfile::tempdir().unwrap();
    let document = urg(&["import", path(&samples().join("rpe/features")), "-o", "-"]);
    assert!(
        document.status.success(),
        "{}",
        String::from_utf8_lossy(&document.stderr)
    );
    let output = urg_with_stdin(&["info", "--json", "-"], &document.stdout);
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    assert_eq!(json(&output)["source_format"], "urc");

    let chart = samples().join("rpe/features/chart.json");
    let package = urg(&["convert", path(&chart), "--to", "pez", "-o", "-"]);
    assert!(package.status.success(), "{}", String::from_utf8_lossy(&package.stderr));
    assert!(package.stdout.starts_with(b"PK\x03\x04"));

    // A URC archive written again as an archive keeps its resources.
    let source = dir.path().join("source");
    fs::create_dir(&source).unwrap();
    fs::copy(&chart, source.join("chart.json")).unwrap();
    fs::write(source.join("music.ogg"), b"not really audio").unwrap();
    let first = dir.path().join("first.urc");
    let output = urg(&["import", path(&source), "-o", path(&first)]);
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    let second = dir.path().join("second.urc");
    let output = urg(&["convert", path(&first), "--to", "urc", "-o", path(&second)]);
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    let unpacked = dir.path().join("unpacked");
    let output = urg(&["unpack", path(&second), "-o", path(&unpacked)]);
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    assert_eq!(fs::read(unpacked.join("music.ogg")).unwrap(), b"not really audio");
}

#[test]
fn batch_progress_names_each_outcome() {
    let dir = tempfile::tempdir().unwrap();
    let songs = dir.path().join("songs");
    fs::create_dir(&songs).unwrap();
    fs::copy(samples().join("pec/features/chart.pec"), songs.join("good.pec")).unwrap();
    fs::write(songs.join("bad.pec"), b"not a chart").unwrap();
    let stderr = |output: &Output| String::from_utf8_lossy(&output.stderr).into_owned();

    let output = urg(&["batch", "validate", path(&songs)]);
    assert_eq!(output.status.code(), Some(1));
    let text = stderr(&output);
    assert!(
        text.contains("[1/2]") && text.contains(": failed") && text.contains("    error:"),
        "{text}"
    );
    assert!(text.contains(": ok"), "{text}");

    fs::remove_file(songs.join("bad.pec")).unwrap();
    let out = dir.path().join("out");
    let convert = |existing: &str| {
        urg(&[
            "batch",
            "convert",
            path(&songs),
            "--to",
            "rpe",
            "-o",
            path(&out),
            "--existing",
            existing,
            "--reports",
            "json",
        ])
    };
    let output = convert("error");
    assert!(output.status.success(), "{}", stderr(&output));
    assert!(stderr(&output).contains("    report: "), "{}", stderr(&output));
    let output = convert("skip");
    assert!(output.status.success(), "{}", stderr(&output));
    assert!(
        stderr(&output).contains("skipped, output exists"),
        "{}",
        stderr(&output)
    );

    let empty = dir.path().join("empty");
    fs::create_dir(&empty).unwrap();
    let output = urg(&["batch", "validate", path(&empty)]);
    assert!(stderr(&output).contains("No charts found."), "{}", stderr(&output));
}

#[test]
fn batch_paths_must_exist_and_patterns_must_be_valid() {
    let dir = tempfile::tempdir().unwrap();
    let output = urg(&["batch", "validate", path(&dir.path().join("missing"))]);
    assert_eq!(output.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&output.stderr).contains("does not exist"));
    let output = urg(&["batch", "validate", path(&dir.path().join("[*.urc"))]);
    assert_eq!(output.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&output.stderr).contains("is not a valid pattern"));

    // `.` is named after the folder it stands for.
    let song = dir.path().join("song");
    fs::create_dir(&song).unwrap();
    fs::copy(samples().join("simai/features/maidata.txt"), song.join("maidata.txt")).unwrap();
    let out = dir.path().join("out");
    let output = Command::new(env!("CARGO_BIN_EXE_urg"))
        .args(["--json", "batch", "convert", ".", "--to", "urc", "-o", path(&out)])
        .current_dir(&song)
        .env_remove("URG_CONFIG")
        .output()
        .unwrap();
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    assert!(out.join("song.urc").is_file());
}

#[test]
fn convert_mirrors_rotates_and_changes_notes() {
    let simai = samples().join("simai/features/maidata.txt");
    let plain = urg(&["convert", path(&simai), "--to", "simai", "-o", "-"]);
    assert!(plain.status.success(), "{}", String::from_utf8_lossy(&plain.stderr));
    let mirrored = urg(&[
        "convert",
        path(&simai),
        "--to",
        "simai",
        "-o",
        "-",
        "--mirror",
        "left-right",
    ]);
    assert!(
        mirrored.status.success(),
        "{}",
        String::from_utf8_lossy(&mirrored.stderr)
    );
    assert_ne!(mirrored.stdout, plain.stdout);
    let back = urg_with_stdin(
        &["convert", "-", "--to", "simai", "-o", "-", "--mirror", "left-right"],
        &mirrored.stdout,
    );
    assert_eq!(back.stdout, plain.stdout, "mirroring twice gives the chart back");
    let turned = urg(&["convert", path(&simai), "--to", "simai", "-o", "-", "--rotate", "-4"]);
    let both = urg_with_stdin(
        &["convert", "-", "--to", "simai", "-o", "-", "--mirror", "up-down"],
        &mirrored.stdout,
    );
    assert_eq!(turned.stdout, both.stdout, "two mirrors make a half turn");

    let random = || urg(&["convert", path(&simai), "--to", "simai", "-o", "-", "--random", "3"]);
    let (first, second) = (random(), random());
    assert!(first.status.success(), "{}", String::from_utf8_lossy(&first.stderr));
    assert_eq!(first.stdout, second.stdout, "the same seed picks the same way");
    assert_ne!(first.stdout, plain.stdout);

    let shuffled = || urg(&["convert", path(&simai), "--to", "simai", "-o", "-", "--shuffle", "3"]);
    let (first, second) = (shuffled(), shuffled());
    assert!(first.status.success(), "{}", String::from_utf8_lossy(&first.stderr));
    assert_eq!(first.stdout, second.stdout, "the same seed shuffles the same way");
    assert_ne!(first.stdout, plain.stdout);

    let phrased = |seed| {
        urg(&[
            "convert",
            path(&simai),
            "--to",
            "simai",
            "-o",
            "-",
            "--phrase-shuffle",
            seed,
        ])
    };
    let (first, second) = (phrased("3"), phrased("3"));
    assert!(first.status.success(), "{}", String::from_utf8_lossy(&first.stderr));
    assert_eq!(
        first.stdout, second.stdout,
        "the same seed turns the phrases the same way"
    );
    assert!(
        ["1", "2", "3", "4", "5"]
            .into_iter()
            .any(|seed| phrased(seed).stdout != plain.stdout),
        "some seed turns a phrase"
    );

    let typed = || {
        urg(&[
            "convert",
            path(&simai),
            "--to",
            "simai",
            "-o",
            "-",
            "--random-types",
            "3",
        ])
    };
    let (first, second) = (typed(), typed());
    assert!(first.status.success(), "{}", String::from_utf8_lossy(&first.stderr));
    assert_eq!(first.stdout, second.stdout, "the same seed picks the same note types");
    assert_ne!(first.stdout, plain.stdout);

    let rpe = samples().join("rpe/features/chart.json");
    for seed in ["1", "2", "3"] {
        let turned = urg(&["convert", path(&rpe), "--to", "rpe", "-o", "-", "--random", seed]);
        assert!(turned.status.success(), "{}", String::from_utf8_lossy(&turned.stderr));
    }
    let refused = urg(&["convert", path(&rpe), "--to", "rpe", "-o", "-", "--rotate", "2"]);
    assert!(!refused.status.success());
    assert!(String::from_utf8_lossy(&refused.stderr).contains("half a circle"));

    let dir = tempfile::tempdir().expect("a temp folder");
    let output = dir.path().join("broken.urc.json");
    let changed = urg_with_stdin(
        &[
            "--json",
            "convert",
            "-",
            "--to",
            "urc",
            "-o",
            path(&output),
            "--notes",
            "all-break",
        ],
        b"&first=0\n&inote_5=(120){4}1,?raw?,E\n",
    );
    assert!(changed.status.success(), "{}", String::from_utf8_lossy(&changed.stderr));
    assert!(codes(&json(&changed)).contains(&"cli.mods.raw_notes".to_owned()));
    let document: Value = serde_json::from_slice(&fs::read(&output).expect("the output")).expect("JSON");
    assert_eq!(document["charts"][0]["ring"]["notes"][0]["modifiers"]["is_break"], true);

    let tapped = urg_with_stdin(
        &[
            "--json",
            "convert",
            "-",
            "--to",
            "simai",
            "-o",
            path(&dir.path().join("tapped.txt")),
            "--notes",
            "touch-to-tap",
        ],
        b"&first=0\n&inote_5=(120){4}1/A1,B2,C,E\n",
    );
    assert!(tapped.status.success(), "{}", String::from_utf8_lossy(&tapped.stderr));
    let tapped = codes(&json(&tapped));
    assert!(tapped.contains(&"cli.mods.removed_notes".to_owned()));
    assert!(tapped.contains(&"cli.mods.skipped_notes".to_owned()));
    let lines = dir.path().join("lines.json");
    let none = urg(&[
        "--json",
        "convert",
        path(&simai),
        "--to",
        "rpe",
        "-o",
        path(&lines),
        "--notes",
        "no-slide-heads",
    ]);
    assert!(none.status.success(), "{}", String::from_utf8_lossy(&none.stderr));
    assert!(codes(&json(&none)).contains(&"cli.mods.no_ring_notes".to_owned()));
    let simple = dir.path().join("simple.txt");
    let simplified = urg_with_stdin(
        &[
            "--json",
            "convert",
            "-",
            "--to",
            "simai",
            "-o",
            path(&simple),
            "--notes",
            "simplify",
        ],
        b"&first=0\n&inote_5=(120){4}1-5[4:1]*-3[4:1],2w6[4:1],E\n",
    );
    assert!(
        simplified.status.success(),
        "{}",
        String::from_utf8_lossy(&simplified.stderr)
    );
    assert!(codes(&json(&simplified)).contains(&"cli.mods.tracks_removed".to_owned()));
    let written = fs::read_to_string(&simple).expect("the output");
    assert!(!written.contains('*') && !written.contains('w'), "{written}");
}

#[test]
fn convert_sways_judgment_lines_by_a_seed() {
    let rpe = samples().join("rpe/features/chart.json");
    let plain = urg(&["convert", path(&rpe), "--to", "rpe", "-o", "-"]);
    assert!(plain.status.success(), "{}", String::from_utf8_lossy(&plain.stderr));
    let swayed = || urg(&["convert", path(&rpe), "--to", "rpe", "-o", "-", "--line-sway", "5"]);
    let (first, second) = (swayed(), swayed());
    assert!(first.status.success(), "{}", String::from_utf8_lossy(&first.stderr));
    assert_eq!(first.stdout, second.stdout, "the same seed sways the same way");
    assert_ne!(first.stdout, plain.stdout);
    let simai = samples().join("simai/features/maidata.txt");
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("maidata.txt");
    let ring = urg(&[
        "--json",
        "convert",
        path(&simai),
        "--to",
        "simai",
        "-o",
        path(&out),
        "--line-sway",
        "5",
    ]);
    assert!(ring.status.success(), "{}", String::from_utf8_lossy(&ring.stderr));
    assert!(codes(&json(&ring)).contains(&"cli.mods.no_lines".to_owned()));
}

#[test]
fn convert_changes_the_note_speed_by_a_seed() {
    for (input, to) in [
        ("rpe/features/chart.json", "rpe"),
        ("simai/features/maidata.txt", "urc"),
    ] {
        let input = samples().join(input);
        let plain = urg(&["convert", path(&input), "--to", to, "-o", "-"]);
        assert!(plain.status.success(), "{}", String::from_utf8_lossy(&plain.stderr));
        let changed = || urg(&["convert", path(&input), "--to", to, "-o", "-", "--dynamic-speed", "5"]);
        let (first, second) = (changed(), changed());
        assert!(first.status.success(), "{}", String::from_utf8_lossy(&first.stderr));
        assert_eq!(first.stdout, second.stdout, "the same seed picks the same speeds");
        assert_ne!(first.stdout, plain.stdout, "{to}");
    }
}

#[test]
fn analyze_measures_each_chart() {
    let output = urg(&["analyze", "--json", path(&samples().join("simai/features"))]);
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    let charts = json(&output);
    assert_eq!(charts[0]["chart"], "expert");
    assert_eq!(charts[0]["analysis"]["notes"], 32);
    assert_eq!(charts[0]["analysis"]["bpm_max"], 150.0);
    assert!(charts[0]["radar"]["holds"].as_f64().is_some_and(|holds| holds > 0.0));
    assert!(charts[0]["flashes"].as_array().is_some_and(Vec::is_empty));
    assert!(charts[0]["sweeps"].as_array().is_some());
    let text = urg(&["analyze", path(&samples().join("simai/features"))]);
    assert!(String::from_utf8_lossy(&text.stdout).contains("Radar:"));
    let missing = urg(&["analyze", "--chart", "nope", path(&samples().join("simai/features"))]);
    assert!(!missing.status.success());
    assert!(String::from_utf8_lossy(&missing.stderr).contains("nope"));
}

#[test]
fn frame_draws_a_moment_of_a_chart_as_svg() {
    let dir = tempfile::tempdir().expect("a temporary folder");
    let picture = dir.path().join("frame.svg");
    let rpe = samples().join("rpe/features/chart.json");
    let output = urg(&["frame", path(&rpe), "--at", "1.5", "-o", path(&picture)]);
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    let svg = fs::read_to_string(&picture).expect("the picture is written");
    assert!(svg.starts_with("<svg ") && svg.trim_end().ends_with("</svg>"), "{svg}");
    assert_eq!(
        svg.matches(r#"width="4000""#).count(),
        1,
        "only the opaque line is drawn: {svg}"
    );
    assert!(svg.contains("<circle"), "auto play has just hit a note: {svg}");
    let stdout = urg(&["frame", path(&rpe), "--at", "-1", "-o", "-"]);
    assert!(stdout.status.success());
    assert!(String::from_utf8_lossy(&stdout.stdout).starts_with("<svg "));
    let ring = urg(&["frame", path(&samples().join("simai/features")), "--at", "1", "-o", "-"]);
    assert!(ring.status.success(), "{}", String::from_utf8_lossy(&ring.stderr));
    let ring = String::from_utf8_lossy(&ring.stdout);
    assert!(ring.starts_with(r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="-540 -540 1080 1080""#));
    let nan = urg(&["frame", path(&rpe), "--at", "NaN", "-o", "-"]);
    assert!(!nan.status.success());
}

#[test]
fn frame_draws_with_visual_mods_and_ring_speeds() {
    let rpe = samples().join("rpe/features/chart.json");
    let draw = |extra: &[&str]| {
        let mut arguments = vec!["frame", path(&rpe), "--at", "1.5", "-o", "-"];
        arguments.extend_from_slice(extra);
        let output = urg(&arguments);
        assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
        String::from_utf8_lossy(&output.stdout).into_owned()
    };
    assert!(draw(&[]).contains(r#"width="4000""#));
    let hidden = draw(&["--mods", r#"[{"mod": "hide_lines"}]"#]);
    assert!(!hidden.contains(r#"width="4000""#), "the lines are left out: {hidden}");
    let bad = urg(&["frame", path(&rpe), "--at", "1", "-o", "-", "--mods", "hidden"]);
    assert!(!bad.status.success());
    assert!(String::from_utf8_lossy(&bad.stderr).contains("--mods"));
    let zero = urg(&[
        "frame",
        path(&rpe),
        "--at",
        "1",
        "-o",
        "-",
        "--mods",
        r#"[{"mod": "note_size", "scale": 0}]"#,
    ]);
    assert!(!zero.status.success());
    let simai = samples().join("simai/features");
    let ring = |speed: &str| {
        let output = urg(&["frame", path(&simai), "--at", "0.9", "-o", "-", "--tap-speed", speed]);
        assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
        String::from_utf8_lossy(&output.stdout).into_owned()
    };
    assert_ne!(ring("2"), ring("9"), "the tap speed moves the notes");
    let slow = urg(&["frame", path(&simai), "--at", "1", "-o", "-", "--touch-speed", "0"]);
    assert!(!slow.status.success());
}

#[test]
fn frame_draws_an_animation_from_one_moment_to_another() {
    let rpe = samples().join("rpe/features/chart.json");
    let simai = samples().join("simai/features");
    for chart in [&rpe, &simai] {
        let output = urg(&[
            "frame",
            path(chart),
            "--at",
            "1",
            "--until",
            "2",
            "--fps",
            "10",
            "-o",
            "-",
        ]);
        assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
        let svg = String::from_utf8_lossy(&output.stdout);
        assert_eq!(
            svg.matches("<animate ").count(),
            11,
            "eleven frames, both ends included"
        );
        assert!(svg.contains(r#"dur="1.1s""#));
    }
    for wrong in [
        &["--until", "1"][..],
        &["--until", "2", "--fps", "0"][..],
        &["--until", "1000"][..],
    ] {
        let mut arguments = vec!["frame", path(&rpe), "--at", "1", "-o", "-"];
        arguments.extend_from_slice(wrong);
        assert!(!urg(&arguments).status.success(), "{wrong:?}");
    }
}

#[test]
fn frame_draws_line_textures_from_the_chart_folder() {
    let dir = tempfile::tempdir().expect("a temporary folder");
    let rpe = fs::read_to_string(samples().join("rpe/features/chart.json")).expect("the sample is read");
    let chart = dir.path().join("chart.json");
    fs::write(
        &chart,
        rpe.replace(r#""Texture": "line.png""#, r#""Texture": "glow.png""#),
    )
    .expect("the chart is written");
    let mut png = b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR".to_vec();
    png.extend_from_slice(&64u32.to_be_bytes());
    png.extend_from_slice(&8u32.to_be_bytes());
    png.extend_from_slice(&[8, 6, 0, 0, 0]);
    let draw = || {
        let output = urg(&["frame", path(&chart), "--at", "1.5", "-o", "-"]);
        assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
        String::from_utf8_lossy(&output.stdout).into_owned()
    };
    let missing = draw();
    assert!(
        !missing.contains("<image"),
        "a missing texture falls back to the bar: {missing}"
    );
    fs::write(dir.path().join("glow.png"), &png).expect("the texture is written");
    let svg = draw();
    assert!(
        svg.contains(r#"<image id="texture-0" href="data:image/png;base64,iVBORw0KGgo"#),
        "{svg}"
    );
    assert!(svg.contains(r#"x="-32" y="-4" width="64" height="8""#), "{svg}");
    assert!(svg.contains(r##"<use href="#texture-0""##), "{svg}");
}

#[test]
fn judge_scores_auto_play_and_recorded_runs() {
    let dir = tempfile::tempdir().expect("a temporary folder");
    let rpe = samples().join("rpe/features/chart.json");
    let simai = samples().join("simai/features");
    let auto = urg(&["judge", path(&rpe)]);
    assert!(auto.status.success(), "{}", String::from_utf8_lossy(&auto.stderr));
    let text = String::from_utf8_lossy(&auto.stdout);
    assert!(
        text.contains("1000000 points") && text.contains("All Perfect"),
        "{text}"
    );
    let json = |arguments: &[&str]| {
        let mut all = vec!["--json", "judge"];
        all.extend_from_slice(arguments);
        let output = urg(&all);
        assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
        serde_json::from_slice::<Value>(&output.stdout).expect("JSON")
    };
    let lines = json(&[path(&rpe)]);
    assert_eq!(lines["playfield"], "lines");
    assert_eq!(lines["score"]["status"], "all_perfect");
    assert_eq!(
        lines["judgments"].as_array().map(Vec::len),
        lines["score"]["perfect"].as_u64().map(|n| n as usize)
    );
    let record = dir.path().join("run.json");
    let human = json(&[
        path(&simai),
        "--spread",
        "0.03",
        "--seed",
        "7",
        "--record",
        path(&record),
    ]);
    assert_eq!(human["playfield"], "ring");
    assert!(human["score"]["achievement"].as_f64() < json(&[path(&simai)])["score"]["achievement"].as_f64());
    let replayed = json(&[path(&simai), "--inputs", path(&record)]);
    assert_eq!(replayed, human, "the recorded run judges the same again");
    let gori = json(&[path(&simai), "--inputs", path(&record), "--strictness", "gori"]);
    assert!(gori["score"]["counts"]["miss"].as_u64() > human["score"]["counts"]["miss"].as_u64());
    let mut piped = Command::new(env!("CARGO_BIN_EXE_urg"))
        .args(["--json", "judge", path(&simai), "--inputs", "-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .expect("urg starts");
    piped
        .stdin
        .take()
        .expect("standard input")
        .write_all(&fs::read(&record).expect("the record is written"))
        .expect("the inputs are sent");
    let piped = piped.wait_with_output().expect("urg finishes");
    assert_eq!(serde_json::from_slice::<Value>(&piped.stdout).expect("JSON"), human);
    for wrong in [
        &["--rate", "0"][..],
        &["--windows", "-1"][..],
        &["--spread", "0"][..],
        &["--spread", "0.1", "--inputs", "run.json"][..],
        &["--inputs", "missing.json"][..],
        &["--chart", "nope"][..],
        &["--record", "-"][..],
    ] {
        let mut arguments = vec!["judge", path(&simai)];
        arguments.extend_from_slice(wrong);
        assert!(!urg(&arguments).status.success(), "{wrong:?}");
    }
    let both = urg(&["judge", "-", "--inputs", "-"]);
    assert!(String::from_utf8_lossy(&both.stderr).contains("standard input"));
}

#[test]
fn judge_takes_every_scheme_and_rule_for_ring_charts() {
    let simai = samples().join("simai/features");
    for option in [
        ["--buttons", "any"],
        ["--touch", "any"],
        ["--touch", "keys"],
        ["--slide", "hold"],
        ["--slide", "keys"],
        ["--mode", "classic"],
        ["--strictness", "maji"],
        ["--strictness", "gachi"],
    ] {
        let output = urg(&["--json", "judge", path(&simai), option[0], option[1]]);
        assert!(
            output.status.success(),
            "{option:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        let result = json(&output);
        assert_eq!(result["playfield"], "ring", "{option:?}");
        let judgments = result["judgments"].as_array().unwrap();
        assert_eq!(judgments.len(), 38, "{option:?}");
        // The Hold on key 5 shares its key with the Tap of key 5 half way through, so it is let go of early; every
        // other note, slide paths followed by key included, is played.
        let missed: Vec<&Value> = judgments
            .iter()
            .filter(|judgment| judgment["grade"] == "miss")
            .collect();
        assert!(
            missed.iter().all(|judgment| judgment["id"] == 10),
            "{option:?}: {missed:?}"
        );
    }
    // A ring chart has no judgment lines to judge at given times.
    let lines_only = urg(&[
        "judge",
        path(&samples().join("rpe/features/chart.json")),
        "--playfield",
        "ring",
    ]);
    assert!(
        lines_only.status.success(),
        "{}",
        String::from_utf8_lossy(&lines_only.stderr)
    );
}

#[test]
fn judge_scores_a_converted_run_by_the_source_notes() {
    let rpe = samples().join("rpe/features/chart.json");
    let simai = samples().join("simai/features");
    let json = |arguments: &[&str]| {
        let mut all = vec!["--json", "judge"];
        all.extend_from_slice(arguments);
        let output = urg(&all);
        assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
        serde_json::from_slice::<Value>(&output.stdout).expect("JSON")
    };
    let on_lines = json(&[path(&simai), "--playfield", "lines"]);
    assert_eq!(on_lines["playfield"], "lines");
    assert_eq!(on_lines["source"]["playfield"], "ring");
    assert_eq!(on_lines["source"]["unplayed"], 0);
    assert_eq!(on_lines["source"]["score"]["full_combo"], "all_perfect_plus");
    let source_combo = on_lines["source"]["score"]["max_combo"].as_u64();
    let mixed = json(&[path(&simai), "--playfield", "lines", "--end-weight", "2"]);
    assert_eq!(mixed["source"]["end_weight"], 2);
    // In the mixed way each Drag of a slide path counts in the combo, as on the judgment lines.
    assert_eq!(mixed["source"]["score"]["max_combo"], on_lines["score"]["max_combo"]);
    assert!(mixed["source"]["score"]["max_combo"].as_u64() > source_combo);
    let on_ring = json(&[path(&rpe), "--playfield", "ring", "--spread", "0.04"]);
    assert_eq!(on_ring["playfield"], "ring");
    assert_eq!(on_ring["source"]["playfield"], "lines");
    assert!(on_ring["source"]["score"]["score"].as_u64() < Some(1_000_000));
    let text = urg(&["judge", path(&rpe), "--playfield", "ring"]);
    let text = String::from_utf8_lossy(&text.stdout);
    assert!(
        text.contains("SSS+") && text.contains("Source chart chart: 1000000 points"),
        "{text}"
    );
    // The chart's own playfield has no source notes to score by.
    assert!(json(&[path(&rpe), "--playfield", "lines"]).get("source").is_none());
    for wrong in [
        &["--end-weight", "2"][..],
        &["--playfield", "ring", "--end-weight", "2"][..],
        &["--end-weight", "0"][..],
    ] {
        let mut arguments = vec!["judge", path(&rpe)];
        arguments.extend_from_slice(wrong);
        assert!(!urg(&arguments).status.success(), "{wrong:?}");
    }
}

#[test]
fn frame_draws_a_recorded_run() {
    let dir = tempfile::tempdir().expect("a temporary folder");
    let none = dir.path().join("none.json");
    fs::write(&none, "[]").expect("the run is written");
    let rpe = samples().join("rpe/features/chart.json");
    let simai = samples().join("simai/features");
    let draw = |chart: &Path, extra: &[&str]| {
        let mut arguments = vec!["frame", path(chart), "-o", "-"];
        arguments.extend_from_slice(extra);
        let output = urg(&arguments);
        assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
        String::from_utf8_lossy(&output.stdout).into_owned()
    };
    assert!(
        draw(&rpe, &["--at", "1.5"]).contains("<circle"),
        "auto play hits the note"
    );
    let missed = draw(&rpe, &["--at", "1.5", "--inputs", path(&none)]);
    assert!(
        !missed.contains("<circle"),
        "a run that presses nothing leaves no effect: {missed}"
    );
    let record = dir.path().join("auto.json");
    let recorded = urg(&["judge", path(&simai), "--record", path(&record)]);
    assert!(recorded.status.success());
    assert_eq!(
        draw(&simai, &["--at", "5.5", "--inputs", path(&record)]),
        draw(&simai, &["--at", "5.5"]),
        "auto play's run draws as auto play"
    );
    assert_ne!(
        draw(&simai, &["--at", "7", "--inputs", path(&none)]),
        draw(&simai, &["--at", "7"]),
        "missed notes draw otherwise"
    );
    let lines_record = dir.path().join("lines.json");
    assert!(
        urg(&["judge", path(&rpe), "--record", path(&lines_record)])
            .status
            .success()
    );
    for at in ["1.5", "3", "6"] {
        assert_eq!(
            draw(&rpe, &["--at", at, "--inputs", path(&lines_record)]),
            draw(&rpe, &["--at", at]),
            "auto play's run on judgment lines draws as auto play at {at}"
        );
    }
    let again = dir.path().join("again.json");
    draw(
        &simai,
        &[
            "--at",
            "1",
            "--until",
            "2",
            "--spread",
            "0.02",
            "--record",
            path(&again),
        ],
    );
    assert!(
        fs::read_to_string(&again)
            .expect("the run is recorded")
            .contains("press")
    );
    let bad = urg(&["frame", path(&simai), "--at", "1", "-o", "-", "--spread", "-1"]);
    assert!(!bad.status.success());
}

#[test]
fn frame_draws_a_chart_in_the_other_playfield() {
    let simai = samples().join("simai/features");
    let falling = urg(&["frame", path(&simai), "--at", "1", "-o", "-", "--playfield", "lines"]);
    assert!(falling.status.success(), "{}", String::from_utf8_lossy(&falling.stderr));
    assert!(
        String::from_utf8_lossy(&falling.stdout).contains(r#"width="4000""#),
        "the ring chart is drawn on judgment lines"
    );
    assert!(
        String::from_utf8_lossy(&falling.stderr).contains("Converted"),
        "the report is shown"
    );
    let rpe = samples().join("rpe/features/chart.json");
    let ring = urg(&["frame", path(&rpe), "--at", "1", "-o", "-", "--playfield", "ring"]);
    assert!(ring.status.success(), "{}", String::from_utf8_lossy(&ring.stderr));
    assert!(String::from_utf8_lossy(&ring.stdout).contains(r#"viewBox="-540 -540 1080 1080""#));
    let mirrored = urg(&[
        "frame",
        path(&rpe),
        "--at",
        "1",
        "-o",
        "-",
        "--playfield",
        "ring",
        "--mirror",
        "left-right",
    ]);
    assert!(
        mirrored.status.success(),
        "{}",
        String::from_utf8_lossy(&mirrored.stderr)
    );
    assert_ne!(mirrored.stdout, ring.stdout, "the mirror is drawn");
}

#[test]
fn credits_list_licences_and_concerns() {
    let dir = tempfile::tempdir().expect("a temporary folder");
    let mut document = urg_urc::Document::new();
    document
        .charts
        .push(urg_urc::Chart::new("master", urg_core::Rational::from(120)));
    let mut rights = urg_urc::rights::Rights::new(urg_urc::rights::License::CcBy);
    rights.authors = vec!["Mapper".into()];
    document.metadata.rights = Some(rights);
    document.resources.push(urg_urc::Resource {
        id: "music".into(),
        kind: urg_urc::ResourceKind::Music,
        path: "track.ogg".into(),
        rights: Some(urg_urc::rights::Rights::new(
            urg_urc::rights::License::AllRightsReserved,
        )),
        extensions: Default::default(),
    });
    let file = dir.path().join("song.json");
    fs::write(&file, urg_urc::package::document_to_json(&document).unwrap()).unwrap();

    let text = urg(&["credits", "--redistribute", path(&file)]);
    assert!(text.status.success(), "{}", String::from_utf8_lossy(&text.stderr));
    let stdout = String::from_utf8_lossy(&text.stdout);
    assert!(
        stdout.contains("Charts\n  Authors: Mapper\n  License: CC BY https://creativecommons.org/licenses/by/4.0/")
    );
    assert!(stdout.contains("note: `music` may not be passed on"));
    let report = json(&urg(&["--json", "credits", path(&file)]));
    assert_eq!(report["credits"][1]["id"], "music");
    assert_eq!(report["concerns"].as_array().map(Vec::len), Some(0));
    assert_eq!(report["not_distributable"], serde_json::json!(["music"]));
}

#[test]
fn inspect_lists_package_problems_and_exits_with_their_status() {
    let folder = tempfile::tempdir().expect("a temporary folder");
    let write = |name: &str, files: &[(&str, &[u8])]| {
        let path = folder.path().join(name);
        let mut zip = zip::ZipWriter::new(fs::File::create(&path).expect("the package is writable"));
        for (file, bytes) in files {
            zip.start_file(*file, zip::write::SimpleFileOptions::default())
                .expect("the entry starts");
            zip.write_all(bytes).expect("the entry is written");
        }
        zip.finish().expect("the package is written");
        path
    };
    let good = write(
        "good.urt",
        &[(
            "template.json",
            br#"{"id": "intro", "name": "Intro", "item": {"kind": "clip", "body": {
            "ring_notes": [], "lines": [], "line_notes": [], "start": "0", "unparented": []
        }}}"#,
        )],
    );
    let output = urg(&["inspect", path(&good)]);
    assert!(output.status.success());
    assert!(String::from_utf8_lossy(&output.stdout).starts_with("Template package intro (Intro)"));

    let bad = write(
        "bad.urs",
        &[(
            "pack.json",
            br#"{"id": "neon", "name": "Neon", "parts": {"tap": {"image": "tap.png"}}}"#,
        )],
    );
    let output = urg(&["--json", "inspect", path(&bad)]);
    assert_eq!(output.status.code(), Some(1));
    let value = json(&output);
    assert_eq!(value["kind"], "resource_pack");
    assert_eq!(value["problems"][0]["message"], "tap.png is not in the pack");

    let plugin: &[u8] = br#"{"id": "pad", "version": "0.2.0", "entries": [{"kind": "wasm", "path": "pad.wasm"}]}"#;
    let archive = write("pad.urp", &[("plugin.json", plugin)]);
    let unpacked = folder.path().join("pad");
    fs::create_dir(&unpacked).expect("the folder is made");
    fs::write(unpacked.join("plugin.json"), plugin).expect("the description is written");
    for package in [&archive, &unpacked] {
        let output = urg(&["inspect", path(package)]);
        assert_eq!(output.status.code(), Some(1), "the entry is missing");
        let text = String::from_utf8_lossy(&output.stdout);
        assert!(
            text.starts_with("Plugin pad, version 0.2.0\n1 file\nproblem: "),
            "{text}"
        );
    }
    let none = write("none.zip", &[("readme.txt", b"hi")]);
    let both = write("both.zip", &[("plugin.json", plugin), ("template.json", b"{}")]);
    for (package, error) in [(&none, "holds no pack.json"), (&both, "more than one of")] {
        let output = urg(&["inspect", path(package)]);
        assert!(!output.status.success());
        assert!(String::from_utf8_lossy(&output.stderr).contains(error), "{error}");
    }
}

#[test]
fn validate_warns_when_a_resource_holds_the_wrong_kind_of_file() {
    let folder = tempfile::tempdir().expect("a temporary folder");
    fs::write(
        folder.path().join("maidata.txt"),
        "&title=Wrong\n&inote_1=(120){4}1,2,3,4,E\n",
    )
    .unwrap();
    fs::write(folder.path().join("track.mp3"), b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR").unwrap();
    fs::write(folder.path().join("bg.png"), b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR").unwrap();
    let output = urg(&["--json", "validate", path(folder.path())]);
    let result = json(&output);
    let warnings: Vec<_> = result["diagnostics"]
        .as_array()
        .expect("a list of diagnostics")
        .iter()
        .filter(|diagnostic| diagnostic["code"] == "cli.resource_content")
        .collect();
    assert_eq!(warnings.len(), 1, "{result}");
    assert!(
        warnings[0]["message"]
            .as_str()
            .unwrap()
            .contains("holds PNG image data"),
        "{result}"
    );
    assert!(output.status.success(), "a warning keeps the exit status");
}

#[test]
fn the_images_a_chart_folder_draws_its_lines_with_travel_with_every_conversion() -> std::io::Result<()> {
    // Phira refuses a package that names a line image it lacks, so a conversion has to carry the file (D821).
    let temp = tempfile::tempdir()?;
    let input = temp.path().join("song");
    fs::create_dir_all(input.join("art"))?;
    fs::write(
        input.join("chart.json"),
        r#"{"BPMList": [{"bpm": 120, "startTime": [0, 0, 1]}], "META": {"RPEVersion": 150, "offset": 0},
            "judgeLineList": [{"Texture": "art/glow.png", "notes": [{"type": 1, "startTime": [4, 0, 1],
                               "endTime": [4, 0, 1], "positionX": 0, "above": 1}]}]}"#,
    )?;
    fs::write(input.join("info.yml"), "name: Glow\nchart: chart.json\n")?;
    fs::write(input.join("art/glow.png"), b"\x89PNG\r\n\x1a\n")?;
    for (to, name) in [("pez", "out.pez"), ("urc", "out.urc")] {
        let out = temp.path().join(name);
        let result = urg(&["convert", path(&input), "--to", to, "-o", path(&out)]);
        assert!(result.status.success(), "{}", String::from_utf8_lossy(&result.stderr));
        assert!(
            zip_names(&out).iter().any(|entry| entry == "art/glow.png"),
            "{to}: {:?}",
            zip_names(&out)
        );
    }
    let out = temp.path().join("rpe");
    let result = urg(&["convert", path(&input), "--to", "rpe", "-o", path(&out)]);
    assert!(result.status.success(), "{}", String::from_utf8_lossy(&result.stderr));
    assert!(out.join("art/glow.png").is_file());

    fs::remove_file(input.join("art/glow.png"))?;
    let result = urg(&["info", path(&input)]);
    assert!(
        String::from_utf8_lossy(&result.stderr).contains("pez.texture.missing_file"),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    Ok(())
}
