//! Compare only the timed, judged notes of explicitly selected playfields.

use std::fs;

use super::{json, path, samples, urg, urg_with_stdin};

#[test]
fn timing_diff_ranks_holds_separately_and_accepts_an_inclusive_tolerance() -> std::io::Result<()> {
    let dir = tempfile::tempdir()?;
    let before = dir.path().join("before.txt");
    let after = dir.path().join("after.txt");
    fs::write(&before, "&first=-1\n&inote_5=(120){4}1h[4:4],2,3,E\n")?;
    fs::write(&after, "&first=-1.25\n&inote_2=(120){4}1h[4:6],2,3,E\n")?;
    let args = ["diff", path(&before), path(&after), "--timing", "ring"];
    let output = urg(&args);
    assert_eq!(output.status.code(), Some(1));
    let text = String::from_utf8_lossy(&output.stdout);
    assert!(text.contains("master -> basic"), "{text}");
    assert!(text.contains("rank 3 (1 s -> 1.75 s)"), "{text}");
    let mut args = args.to_vec();
    args.push("--json");
    let diff = json(&urg(&args));
    assert_eq!(diff["status"], "shifted");
    assert_eq!(diff["field"], "ring");
    assert_eq!(diff["before"]["first_start_seconds"], -1.0);
    assert_eq!(diff["starts"]["rank"], 1);
    assert_eq!(diff["starts"]["delta_seconds"], -0.25);
    assert_eq!(diff["ends"]["rank"], 3);
    assert_eq!(diff["ends"]["delta_seconds"], 0.75);
    for (limit, matches) in [("749.999", false), ("750", true), ("751", true)] {
        let output = urg(&[args.as_slice(), &["--tolerance-ms", limit]].concat());
        assert_eq!(output.status.success(), matches);
        assert_eq!(json(&output)["status"], if matches { "matched" } else { "shifted" });
    }
    Ok(())
}

#[test]
fn timing_diff_selects_difficulties_and_never_matches_incomparable_counts() -> std::io::Result<()> {
    let dir = tempfile::tempdir()?;
    let multi = dir.path().join("multi.txt");
    fs::write(&multi, "&inote_1=(120){4}2,E\n&inote_4=(120){4}3,4,E\n&inote_5=E\n")?;
    let args = ["diff", path(&multi), path(&multi), "--timing", "ring"];
    let error = urg(&args);
    assert!(String::from_utf8_lossy(&error.stderr).contains("--before-chart"));
    let error = urg(&[args.as_slice(), &["--before-chart", "easy"]].concat());
    assert!(String::from_utf8_lossy(&error.stderr).contains("--after-chart"));
    for (a, b, status) in [
        ("expert", "expert", "matched"),
        ("easy", "expert", "count_mismatch"),
        ("master", "master", "empty"),
    ] {
        let output = urg(&[args.as_slice(), &["--json", "--before-chart", a, "--after-chart", b]].concat());
        assert_eq!(output.status.success(), status == "matched");
        let result = json(&output);
        assert_eq!(result["status"], status);
        assert_eq!(result["before_chart"], a);
        assert_eq!(result["after_chart"], b);
        assert_eq!(result["starts"].is_null(), status != "matched");
    }
    let piped = urg_with_stdin(
        &[
            "diff",
            "--json",
            "-",
            path(&multi),
            "--timing",
            "ring",
            "--after-chart",
            "easy",
        ],
        b"&inote_3=(120){4}5,E\n",
    );
    assert_eq!(json(&piped)["status"], "matched");
    assert!(piped.status.success());
    for extra in [
        vec!["--timing", "lines"],
        vec!["--timing", "lines", "--before-chart", "easy"],
        vec!["--timing", "ring", "--before-chart", "unknown"],
    ] {
        let result = urg(&[&["--json", "diff", path(&multi), path(&multi)][..], extra.as_slice()].concat());
        assert_eq!(result.status.code(), Some(1));
        assert_eq!(json(&result)["ok"], false);
    }
    for extra in [
        vec!["--before-chart", "easy"],
        vec!["--after-chart", "easy"],
        vec!["--tolerance-ms", "0"],
        vec!["--timing", "ring", "--tolerance-ms=NaN"],
        vec!["--timing", "ring", "--tolerance-ms=-1"],
        vec!["--timing", "ring", "--tolerance-ms=inf"],
    ] {
        let result = urg(&[&["diff", path(&multi), path(&multi)][..], extra.as_slice()].concat());
        assert_eq!(result.status.code(), Some(2));
    }
    Ok(())
}

#[test]
fn timing_diff_checks_the_pbc_bytes_even_when_the_package_has_a_restorable_source() -> std::io::Result<()> {
    let dir = tempfile::tempdir()?;
    let source = samples().join("simai/features");
    let converted = dir.path().join("before.json");
    let package = dir.path().join("after.pez");
    let mut args = vec!["convert", path(&source), "--strategy", "presentation"];
    let result = urg(&[
        args.as_slice(),
        &["--to", "urc", "--playfield", "lines", "-o", path(&converted)],
    ]
    .concat());
    assert!(result.status.success(), "{}", String::from_utf8_lossy(&result.stderr));
    args.extend([
        "--to",
        "pez",
        "--pez-format",
        "pbc",
        "--keep-source",
        "-o",
        path(&package),
    ]);
    let result = urg(&args);
    assert!(result.status.success(), "{}", String::from_utf8_lossy(&result.stderr));

    let restored = urg(&["diff", "--timing", "ring", "--json", path(&source), path(&package)]);
    assert_eq!(json(&restored)["after_restored"], true);
    let text = urg(&["diff", "--timing", "ring", path(&source), path(&package)]);
    assert!(String::from_utf8_lossy(&text.stdout).contains("--as-written"));

    let args = [
        "diff",
        path(&converted),
        path(&package),
        "--timing",
        "lines",
        "--as-written",
        "--json",
    ];
    let diff = json(&urg(&args));
    assert_eq!(diff["status"], "shifted");
    assert_eq!(diff["after_restored"], false);
    assert_eq!(diff["starts"]["rank"], 68);
    assert_eq!(diff["before"]["judged"], 124);
    assert_eq!(diff["after"]["judged"], 124);
    for (limit, matched) in [("0", false), ("0.499999", false), ("0.5", true)] {
        let result = urg(&[args.as_slice(), &["--tolerance-ms", limit]].concat());
        assert_eq!(
            result.status.success(),
            matched,
            "{}",
            String::from_utf8_lossy(&result.stdout)
        );
    }
    Ok(())
}
