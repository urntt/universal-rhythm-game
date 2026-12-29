use std::io::Cursor;
use std::path::Path;

use urg_converter::{ConversionError, FlickMapping, Options, Strategy, Target};
use urg_core::Location;
use urg_urc::line::EventValue;
use urg_urc::package;

use crate::{
    ApiError, Chart, Format, History, JudgmentJson, MAX_HELD_KEYS, NoteSpanJson, RingJudgmentJson, RingRules,
    RingScoreJson, ScoreJson, detect, held_zones, parse_edits, parse_options, parse_target, parse_unit, play_inputs,
};

const SIMAI: &[u8] = include_bytes!("../../../tests/samples/simai/features/maidata.txt");
const RPE: &[u8] = include_bytes!("../../../tests/samples/rpe/features/chart.json");
const PEC: &[u8] = include_bytes!("../../../tests/samples/pec/features/chart.pec");
const PGR: &[u8] = include_bytes!("../../../tests/samples/pgr/features/chart.json");
const PBC: &[u8] = include_bytes!("../../../tests/samples/pbc/features/chart.pbc");
const MA2: &[u8] = include_bytes!("../../../tests/samples/ma2/features/chart.ma2");

#[test]
fn formats_are_detected_from_bytes() {
    assert_eq!(detect(SIMAI), Some(Format::Simai));
    assert_eq!(detect(RPE), Some(Format::Rpe));
    assert_eq!(detect(PEC), Some(Format::Pec));
    assert_eq!(detect(PGR), Some(Format::Pgr));
    assert_eq!(detect(PBC), Some(Format::Pbc));
    assert_eq!(detect(MA2), Some(Format::Ma2));
    assert_eq!(detect(b"PK\x03\x04rest"), Some(Format::Urc));
    assert_eq!(detect(b"hello"), None);
    assert!(matches!(Chart::read(b"hello", None), Err(ApiError::UndetectedFormat)));
    for format in [
        Format::Urc,
        Format::Simai,
        Format::Ma2,
        Format::Rpe,
        Format::Pec,
        Format::Pgr,
        Format::Pbc,
        Format::Pez,
        Format::Adx,
    ] {
        assert_eq!(Format::parse(format.name()).ok(), Some(format));
    }
    assert!(matches!(Format::parse("osu"), Err(ApiError::UnknownFormat(name)) if name == "osu"));
    assert!(matches!(parse_target("taiko"), Err(ApiError::UnknownTarget(_))));
}

#[test]
fn urc_reads_report_unknown_fields() {
    let chart = Chart::read(
        br#"{"format":"urc","version":"0.1","metadata":{"titel":"x"},"charts":[]}"#,
        None,
    )
    .expect("the document reads");
    let found: Vec<_> = chart
        .diagnostics()
        .iter()
        .map(|diagnostic| (diagnostic.code.as_str(), diagnostic.location.clone()))
        .collect();
    assert_eq!(
        found,
        [("urc.unknown_field", Some(Location::Path("metadata.titel".into())))]
    );
}

#[test]
fn urc_reads_back_from_json_and_from_an_archive() {
    let chart = Chart::read(RPE, None).expect("the RPE sample reads");
    let (json, diagnostics) = chart.export(Format::Urc, None).expect("URC exports");
    assert!(diagnostics.is_empty());
    let from_json = Chart::read(&json, None).expect("the URC JSON reads");
    assert_eq!(
        (from_json.format(), from_json.document()),
        (Format::Urc, chart.document())
    );

    let mut archive = Cursor::new(Vec::new());
    package::pack_to(chart.document(), Path::new("."), &mut archive).expect("the archive packs");
    let from_archive = Chart::read(archive.get_ref(), None).expect("the archive reads");
    assert_eq!(from_archive.document(), chart.document());
}

#[test]
fn reports_point_back_into_the_source_text() {
    let chart = Chart::read(SIMAI, None).expect("the Simai sample reads");
    let (lines, report) = chart
        .convert(Target::Lines, &Options::default())
        .expect("best effort converts");
    assert!(
        report
            .entries
            .iter()
            .any(|entry| matches!(entry.diagnostic.location, Some(Location::Text { .. })))
    );
    let (rpe, _) = lines.export(Format::Rpe, None).expect("RPE exports");
    assert_eq!(detect(&rpe), Some(Format::Rpe));
}

#[test]
fn strict_pec_checks_the_final_timing_in_both_containers() -> Result<(), ApiError> {
    use urg_core::{Rational, TempoMap};
    use urg_format_pez::ChartEncoding;

    for code in [
        "pec.export.offset_rounded",
        "pec.export.bpm_rounded",
        "pec.export.phira_beat_collision",
    ] {
        let source = if code == "pec.export.phira_beat_collision" {
            "150\nbp 0 120\nbp 64 0.00012\nbp 64.000001 120\nn1 0 65 0 1 0\n"
        } else {
            "150\nbp 0 120\nn1 0 4 0 1 0\n"
        };
        let mut document = Chart::read(source.as_bytes(), Some(Format::Pec))?.document().clone();
        let timing = &mut document.charts[0].timing;
        if code == "pec.export.offset_rounded" {
            timing.offset = Rational::new(1, 3).unwrap();
        } else if code == "pec.export.bpm_rounded" {
            timing.tempo = TempoMap::constant(Rational::new(360, 7).unwrap()).unwrap();
        }
        let chart = Chart::from_document(document);
        let (strict, _) = chart.convert(Target::Lines, &Options::from(Strategy::Strict))?;
        for result in [
            strict.export(Format::Pec, None),
            strict.export_pez(ChartEncoding::Pec, None, None),
        ] {
            assert!(matches!(
                result,
                Err(ApiError::Conversion(ConversionError::NotExact(entry))) if entry.diagnostic.code == code
            ));
        }
        let (bytes, diagnostics) = chart.export_pez(ChartEncoding::Pec, None, None)?;
        assert!(diagnostics.iter().any(|item| item.code == code));
        Chart::read(&bytes, Some(Format::Pez))?;
    }
    Ok(())
}

#[test]
fn strict_encoding_uses_the_final_package_precision() -> Result<(), ApiError> {
    // With no hit at beat zero, the package keeps the original grid and its exact remainder.
    let input = Chart::read(b"&first=0.1235\n&inote_2=(120){4},1,2,E\n", Some(Format::Simai))?;
    let (strict, _) = input.convert(Target::Lines, &Options::from(Strategy::Strict))?;
    assert!(matches!(
        strict.export(Format::Rpe, None),
        Err(ApiError::Conversion(ConversionError::NotExact(entry)))
            if entry.diagnostic.code == "rpe.export.offset_rounded"
    ));
    let (bytes, _) = strict.export(Format::Pez, None)?;
    let read = Chart::read(&bytes, Some(Format::Pez))?;
    assert_eq!(
        read.document().charts[0].timing.offset,
        input.document().charts[0].timing.offset
    );
    let (permissive, _) = input.convert(Target::Lines, &Options::default())?;
    assert!(permissive.export(Format::Rpe, None).is_ok());
    Ok(())
}

#[test]
fn strict_encoding_keeps_song_times_and_the_remainder_when_beat_zero_has_a_hit() -> Result<(), ApiError> {
    let input = Chart::read(b"&first=0.1235\n&inote_2=(120){4}1,2,E\n", Some(Format::Simai))?;
    let (strict, _) = input.convert(Target::Lines, &Options::from(Strategy::Strict))?;
    assert!(matches!(
        strict.export(Format::Rpe, None),
        Err(ApiError::Conversion(ConversionError::NotExact(entry)))
            if entry.diagnostic.code == "rpe.export.offset_rounded"
    ));
    let (bytes, diagnostics) = strict.export(Format::Pez, None)?;
    assert!(diagnostics.iter().any(|item| item.code == "pez.export.lead_in"));
    let read = Chart::read(&bytes, Some(Format::Pez))?;
    let comparison = strict.compare_timing(&read, Target::Lines, None, None)?;
    assert_eq!(comparison.before.offset_seconds, 0.1235);
    assert_eq!(comparison.after.offset_seconds, -0.0005);
    assert_eq!(comparison.after.judged, 2);
    assert_eq!(comparison.after.first_start_seconds, Some(0.1235));
    assert_eq!(comparison.after.last_end_seconds, Some(0.6235));
    assert_eq!(comparison.starts.expect("attacks").delta_seconds, 0.0);
    assert_eq!(comparison.ends.expect("releases").delta_seconds, 0.0);
    Ok(())
}

#[test]
fn strict_conversion_stops() {
    let chart = Chart::read(SIMAI, None).expect("the Simai sample reads");
    let strict = Options::from(Strategy::Strict);
    assert!(matches!(
        chart.convert(Target::Lines, &strict),
        Err(ApiError::Conversion(ConversionError::NotExact(_)))
    ));
}

#[test]
fn selective_conversion_preserves_other_playfields_and_the_original_source() -> Result<(), ApiError> {
    let song = Chart::read(b"&inote_2=(120){4}1b,E\n&inote_6=(120){4}3,4,E\n", Some(Format::Simai))?;
    let strict = Options::from(Strategy::Strict);
    let (converted, report) = song.convert_selected(Target::Lines, &strict, Some("remaster".into()))?;
    assert_eq!(report.summary.source_objects, 2);
    assert_eq!(converted.chart(Some("basic"))?, song.chart(Some("basic"))?);
    assert!(song.chart(Some("remaster"))?.lines.is_none());
    assert!(converted.chart(Some("remaster"))?.lines.is_some());
    let (bytes, _) = converted.export(Format::Urc, Some("remaster".into()))?;
    let written = Chart::read(&bytes, Some(Format::Urc))?;
    assert_eq!(written.document().charts, [converted.chart(Some("remaster"))?.clone()]);
    let (all, _) = converted.pack()?;
    assert_eq!(Chart::read(&all, None)?.document().charts.len(), 2);
    Ok(())
}

#[test]
fn options_read_from_partial_json() {
    let options = parse_options(r#"{"flicks": "tap", "lane_width": 150}"#).expect("valid options");
    assert_eq!(options.flicks, FlickMapping::Tap);
    assert_eq!(options.lane_width, Some(150.0));
    assert_eq!(options.strategy, Strategy::BestEffort);
    assert_eq!(parse_options("  ").expect("defaults"), Options::default());
    assert!(matches!(
        parse_options(r#"{"flicks": "spin"}"#),
        Err(ApiError::Options(_))
    ));
}

#[test]
fn problems_are_listed_rather_than_thrown() {
    let broken = b"&title=Broken\n&inote_5=(120){4}1,%%,2,E\n";
    let chart = Chart::read(broken, Some(Format::Simai)).expect("a damaged chart still reads");
    assert!(
        chart
            .diagnostics()
            .iter()
            .any(|diagnostic| diagnostic.code == "simai.unreadable_note")
    );
    assert!(
        chart
            .validate()
            .iter()
            .all(|diagnostic| diagnostic.code.starts_with("urc."))
    );
    assert!(matches!(
        Chart::read(b"{\"META\": ", Some(Format::Rpe)),
        Err(ApiError::Format(_))
    ));
    assert!(matches!(chart.export(Format::Rpe, None), Err(ApiError::Format(_))));
}

#[test]
fn pec_charts_read_and_export_as_rpe_and_pec() {
    let chart = Chart::read(PEC, None).expect("PEC reads");
    assert_eq!(chart.format(), Format::Pec);
    let (rpe, _) = chart.export(Format::Rpe, None).expect("RPE exports");
    assert_eq!(detect(&rpe), Some(Format::Rpe));
    let (pec, diagnostics) = chart.export(Format::Pec, None).expect("PEC exports");
    assert_eq!(detect(&pec), Some(Format::Pec));
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
}

#[test]
fn official_charts_read_and_export_as_official_charts() {
    let chart = Chart::read(PGR, None).expect("the official chart reads");
    assert_eq!(chart.format(), Format::Pgr);
    let (pgr, diagnostics) = chart.export(Format::Pgr, None).expect("the official chart exports");
    assert_eq!(detect(&pgr), Some(Format::Pgr));
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
}

#[test]
fn phira_binary_charts_read_and_write_back() {
    let chart = Chart::read(PBC, None).expect("PBC reads");
    assert_eq!(chart.format(), Format::Pbc);
    let (rpe, _) = chart.export(Format::Rpe, None).expect("RPE exports");
    assert_eq!(detect(&rpe), Some(Format::Rpe));
    let (pbc, diagnostics) = chart.export(Format::Pbc, None).expect("PBC exports");
    assert_eq!(detect(&pbc), Some(Format::Pbc));
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
}

#[test]
fn ma2_charts_read_and_write_back() {
    let chart = Chart::read(MA2, None).expect("MA2 reads");
    assert_eq!(chart.format(), Format::Ma2);
    let (ma2, diagnostics) = chart.export(Format::Ma2, None).expect("MA2 exports");
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
    assert_eq!(ma2, MA2);
    let (simai, _) = chart.export(Format::Simai, None).expect("Simai exports");
    assert_eq!(detect(&simai), Some(Format::Simai));
}

#[test]
fn diff_ignores_ids_and_lists_converted_content() {
    let chart = Chart::read(SIMAI, None).unwrap();
    let again = Chart::read(SIMAI, Some(Format::Simai)).unwrap();
    assert!(chart.diff(&again).is_empty());
    let (lines, _) = chart.convert(Target::Lines, &Options::default()).unwrap();
    let differences = chart.diff(&lines);
    // The conversion keeps the ring and adds the lines.
    assert!(
        differences
            .entries
            .iter()
            .any(|entry| entry.path.ends_with(".lines") && entry.change == urg_converter::diff::Change::Added)
    );
}

fn zip_of(files: &[(&str, &[u8])]) -> Vec<u8> {
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for (name, bytes) in files {
        zip.start_file(*name, zip::write::SimpleFileOptions::default())
            .expect("the entry starts");
        std::io::Write::write_all(&mut zip, bytes).expect("the entry is written");
    }
    zip.finish().expect("the archive is finished").into_inner()
}

#[test]
fn a_pez_suffix_only_resolves_archives_without_package_markers() {
    let name = Some("song.PeZ");
    for (path, chart) in [("Song/chart.json", RPE), ("file.pec", PEC), ("file.pbc", PBC)] {
        let bytes = zip_of(&[(path, chart)]);
        assert_eq!(detect(&bytes), Some(Format::Urc));
        for other in ["song.zip", "pez", "a.pez.zip", ".pez"] {
            assert_eq!(crate::detect_named(&bytes, Some(other)), Some(Format::Urc));
        }
        assert_eq!(crate::detect_named(&bytes, name), Some(Format::Pez));
    }
    let adx = zip_of(&[("Song/maidata.txt", SIMAI), ("Song/chart.json", RPE)]);
    let urc = zip_of(&[("urc.json", b"{}"), ("info.yml", b""), ("maidata.txt", SIMAI)]);
    assert_eq!(crate::detect_named(&adx, name), Some(Format::Adx));
    assert_eq!(crate::detect_named(&urc, name), Some(Format::Urc));
    assert_eq!(crate::detect_named(RPE, name), Some(Format::Rpe));
    assert_eq!(crate::detect_named(b"hello", name), None);
}

#[test]
fn packages_read_with_their_resources() {
    let pez = zip_of(&[
        (
            "Song/info.yml",
            b"name: Packed\nchart: chart.pec\nformat: pec\nmusic: song.ogg\n",
        ),
        ("Song/chart.pec", PEC),
        ("Song/song.ogg", b"audio"),
    ]);
    assert_eq!(detect(&pez), Some(Format::Pez));
    let chart = Chart::read(&pez, None).expect("the package reads");
    assert_eq!(chart.format(), Format::Pez);
    assert_eq!(chart.document().metadata.title, "Packed");
    let package = chart.package().expect("read from a package");
    assert_eq!((package.root.as_str(), package.levels.len()), ("Song/", 0));
    assert_eq!(chart.document().resources[0].path, "song.ogg");
    assert!(chart.document().charts[0].lines.is_some());

    let second = SIMAI
        .split(|byte| *byte == b'\n')
        .map(|line| {
            if line.starts_with(b"&title=") {
                &b"&title=Second"[..]
            } else {
                line
            }
        })
        .collect::<Vec<_>>()
        .join(&b'\n');
    let adx = zip_of(&[
        ("A/maidata.txt", SIMAI),
        ("A/track.mp3", b"audio"),
        ("B/maidata.txt", &second),
    ]);
    assert_eq!(detect(&adx), Some(Format::Adx));
    let first = Chart::read(&adx, None).expect("the first level reads");
    assert!(first.diagnostics().iter().any(|d| d.code == "adx.more_levels"));
    let package = first.package().expect("read from a package");
    assert_eq!(package.root, "A/");
    assert_eq!(package.levels, ["A/", "B/"]);
    let picked = Chart::read_level(&adx, None, Some("B")).expect("the second level reads");
    assert_eq!(picked.document().metadata.title, "Second");
    assert!(picked.diagnostics().iter().all(|d| d.code != "adx.more_levels"));
    assert!(matches!(
        Chart::read_level(&adx, None, Some("C")),
        Err(ApiError::Format(_))
    ));
    assert!(matches!(
        Chart::read_level(SIMAI, None, Some("A")),
        Err(ApiError::LevelOutsidePackage("simai"))
    ));
    assert!(chart.package().is_some() && Chart::read(SIMAI, None).unwrap().package().is_none());

    // The resource files come with the chart, and a missing one is reported.
    assert_eq!(chart.file_paths(), ["song.ogg"]);
    assert_eq!(first.file_paths(), ["track.mp3"]);
    assert!(picked.file_paths().is_empty());
    assert!(picked.diagnostics().iter().all(|d| d.code != "wasm.missing_resource"));
    let rpe = Chart::read(RPE, None).expect("the RPE sample reads");
    assert!(!rpe.document().resources.is_empty());
    let (urc, packed) = rpe.pack().expect("the archive packs without its files");
    assert!(packed.iter().all(|d| d.code == "urc.pack.missing_resource"));
    let without = Chart::read(&urc, None).expect("the archive reads without its files");
    assert!(without.diagnostics().iter().any(|d| d.code == "wasm.missing_resource"));
    assert!(without.file_paths().is_empty());

    // A zip that is neither still reads as URC.
    let (rpe, _) = chart.export(Format::Rpe, None).expect("the chart writes as RPE");
    assert_eq!(detect(&rpe), Some(Format::Rpe));
    let other = zip_of(&[("notes.txt", b"hello")]);
    assert_eq!(detect(&other), Some(Format::Urc));
    assert!(matches!(Chart::read(&other, None), Err(ApiError::Package(_))));
}

fn names_in(archive: &[u8]) -> Vec<String> {
    package::ArchiveFiles::open(Cursor::new(archive), package::UnpackLimits::default())
        .expect("the archive opens")
        .names()
}

fn file_in(archive: &[u8], name: &str) -> Vec<u8> {
    package::ArchiveFiles::open(Cursor::new(archive), package::UnpackLimits::default())
        .expect("the archive opens")
        .read(name)
        .expect("the file is in the archive")
}

#[test]
fn each_phira_encoding_keeps_resource_bytes_and_hashes_the_file_it_actually_writes() {
    use urg_format_pez::ChartEncoding;

    let ring = Chart::read(
        &zip_of(&[("Song/maidata.txt", SIMAI), ("Song/track.ogg", b"music")]),
        None,
    )
    .expect("sample level");
    let (lines, _) = ring
        .convert(Target::Lines, &Options::default())
        .expect("converted chart");
    for encoding in ChartEncoding::ALL {
        let (bytes, _) = lines.export_pez(encoding, None, None).expect("package writes");
        let name = encoding.chart_file();
        let mut names = names_in(&bytes);
        names.sort();
        assert_eq!(names, [name, "info.yml", "track.ogg"]);
        assert_eq!(file_in(&bytes, "track.ogg"), b"music");
        let info = String::from_utf8(file_in(&bytes, "info.yml")).expect("UTF-8 information file");
        assert!(info.contains(&format!("format: {}\n", encoding.id())), "{info}");
        let restored = Chart::read(&bytes, None).expect("written package");
        assert!(restored.document().charts[0].lines.is_some());
        let (kept, _) = lines
            .export_pez(encoding, None, Some(&ring))
            .expect("package with source");
        let actual = Chart::read_as_written(&kept, None, None, true).expect("target chart");
        assert_eq!(actual.document(), restored.document());
        assert_eq!(actual.file_paths(), ["track.ogg"]);
        assert!(actual.diagnostics().iter().all(|d| !d.code.starts_with("urc.source.")));
        let preview = Chart::read_as_written(&kept, None, None, false).expect("preview");
        assert_eq!(preview.document(), actual.document());
        assert!(preview.file_paths().is_empty());
        let restored = Chart::read(&kept, None).expect("restored original");
        assert!(restored.document().charts[0].ring.is_some());
        assert!(restored.diagnostics().iter().any(|d| d.code == "urc.source.restored"));
    }
}

#[test]
fn output_previews_keep_the_chart_and_resource_paths_but_not_media_bytes() -> Result<(), ApiError> {
    let adx = zip_of(&[
        ("A/maidata.txt", SIMAI),
        ("B/maidata.txt", SIMAI),
        ("B/track.mp3", b"audio"),
    ]);
    let level = Chart::read_as_written(&adx, None, Some("B"), true)?;
    let preview = Chart::read_as_written(&adx, None, Some("B"), false)?;
    assert_eq!(preview.document(), level.document());
    assert_eq!(preview.package(), level.package());
    assert_eq!(level.file_paths(), ["track.mp3"]);
    assert!(preview.file_paths().is_empty());
    let (urc, _) = level.pack()?;
    let preview = Chart::read_as_written(&urc, Some(Format::Urc), None, false)?;
    assert_eq!(preview.document(), level.document());
    assert!(preview.file_paths().is_empty());
    let (lines, _) = level.convert(Target::Lines, &Options::default())?;
    let (adx, _) = level.export_with_source(Format::Adx, None, Some(&lines))?;
    let preview = Chart::read_as_written(&adx, None, None, false)?;
    assert!(preview.document().charts.iter().all(|chart| chart.lines.is_none()));
    assert!(preview.diagnostics().iter().all(|d| !d.code.starts_with("urc.source.")));
    assert!(preview.file_paths().is_empty());
    assert!(matches!(
        Chart::read_as_written(RPE, None, Some("A"), false),
        Err(ApiError::LevelOutsidePackage(_))
    ));
    // Skipping media must not skip validation of the directory.
    let unsafe_adx = zip_of(&[("Song/maidata.txt", SIMAI), ("../track.mp3", b"audio")]);
    assert!(Chart::read_as_written(&unsafe_adx, None, None, false).is_err());
    Ok(())
}

#[test]
fn packages_are_written_with_the_files_the_chart_holds() {
    let adx = zip_of(&[("Song/maidata.txt", SIMAI), ("Song/track.mp3", b"audio")]);
    let ring = Chart::read(&adx, None).expect("the package reads");
    let (lines, _) = ring
        .convert(Target::Lines, &Options::default())
        .expect("the chart converts");
    assert_eq!(lines.file_paths(), ["track.mp3"]);

    let (pez, diagnostics) = lines.export(Format::Pez, None).expect("the Phira package writes");
    assert!(
        diagnostics.iter().all(|d| !d.code.starts_with("wasm.")),
        "{diagnostics:?}"
    );
    let mut names = names_in(&pez);
    names.sort();
    assert_eq!(names, ["chart.json", "info.yml", "track.mp3"]);
    assert_eq!(file_in(&pez, "track.mp3"), b"audio");
    let back = Chart::read(&pez, None).expect("the written package reads");
    assert_eq!(back.format(), Format::Pez);
    assert_eq!(back.file_paths(), ["track.mp3"]);

    let (written, diagnostics) = ring.export(Format::Adx, None).expect("the AstroDX package writes");
    assert!(
        diagnostics.iter().all(|d| !d.code.starts_with("wasm.")),
        "{diagnostics:?}"
    );
    let level = Chart::read(&written, None).expect("the written AstroDX package reads");
    assert_eq!(level.format(), Format::Adx);
    let root = level.package().expect("read from a package").root.clone();
    assert!(names_in(&written).contains(&format!("{root}track.mp3")));
    assert_eq!(level.file_paths(), ["track.mp3"]);
    assert_eq!(level.document().charts, ring.document().charts);

    let (urc, diagnostics) = lines.pack().expect("the URC archive writes");
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
    let unpacked = Chart::read(&urc, None).expect("the URC archive reads");
    assert_eq!(unpacked.document(), lines.document());
    assert_eq!(unpacked.file_paths(), ["track.mp3"]);
}

#[test]
fn loose_media_use_the_simai_folder_case_rules_without_claiming_other_paths() {
    let mut chart = Chart::read(SIMAI, None).expect("the Simai sample reads");
    for path in ["nested/Track.mp3", "Track.mp3.bak", "TRACK", "music.ogg"] {
        assert!(matches!(chart.set_file(path, vec![1]), Err(ApiError::UnusedFile(_))));
    }
    for path in ["Track.OGG", "BG.PNG", "pV.mp4"] {
        chart
            .set_file(path, path.as_bytes().to_vec())
            .expect("a Simai media file");
    }
    assert_eq!(chart.file_paths(), ["BG.PNG", "Track.OGG", "pV.mp4"]);
    assert!(matches!(
        chart.set_file("track.mp3", vec![2]),
        Err(ApiError::UnusedFile(_))
    ));
    let (package, warnings) = chart.export(Format::Adx, None).expect("ADX");
    assert!(warnings.is_empty(), "{warnings:?}");
    let imported = Chart::read(&package, None).expect("read exported ADX");
    let root = &imported.package().expect("ADX").root;
    for (path, original) in [("track.OGG", "Track.OGG"), ("bg.PNG", "BG.PNG"), ("pv.mp4", "pV.mp4")] {
        assert_eq!(file_in(&package, &format!("{root}{path}")), original.as_bytes());
    }
}

#[test]
fn shared_media_obey_path_checks_and_preserve_outstanding_handles() -> Result<(), ApiError> {
    use std::sync::Arc;

    let mut chart = Chart::read(SIMAI, None)?;
    let music: Arc<[u8]> = Arc::from(b"immutable".as_slice());
    assert!(matches!(
        chart.set_shared_file("../track.ogg", music.clone()),
        Err(ApiError::UnsafePath(_))
    ));
    assert!(matches!(
        chart.set_shared_file("other.ogg", music.clone()),
        Err(ApiError::UnusedFile(_))
    ));
    assert_eq!(Arc::strong_count(&music), 1);
    chart.set_shared_file("track.ogg", music.clone())?;
    let handle = chart.shared_file("track.ogg").expect("selected track");
    assert!(Arc::ptr_eq(&music, &handle));
    let replacement: Arc<[u8]> = Arc::from(b"replacement".as_slice());
    chart.set_shared_file("track.ogg", replacement.clone())?;
    assert!(Arc::ptr_eq(
        &chart.shared_file("track.ogg").expect("current track"),
        &replacement
    ));
    chart.set_file("track.ogg", vec![3, 4])?;
    assert_eq!(chart.file_bytes("track.ogg"), Some([3, 4].as_slice()));
    assert_eq!(&*handle, b"immutable");
    assert_eq!(&*replacement, b"replacement");
    Ok(())
}

#[test]
fn decoder_handles_share_selected_bytes_and_survive_resource_replacement() -> Result<(), ApiError> {
    let mut chart = Chart::read(SIMAI, None)?;
    chart.set_file("pv.mp4", vec![1, 2, 3])?;
    let path = chart.media_paths(None)?.video.expect("selected video");
    let original = chart.shared_file(path).expect("video bytes");
    assert_eq!(
        original.as_ptr(),
        chart.file_bytes(path).expect("borrowed bytes").as_ptr()
    );
    assert!(chart.shared_file("../pv.mp4").is_none());
    assert!(chart.shared_file("PV.mp4").is_none());
    chart.set_file("pv.mp4", vec![4])?;
    assert_eq!(chart.file_bytes("pv.mp4"), Some([4].as_slice()));
    drop(chart);
    assert_eq!(&*original, [1, 2, 3]);
    Ok(())
}

#[test]
fn preview_resolves_the_selected_difficulty_before_looking_up_loaded_bytes() {
    let mut document = Chart::read(RPE, None).expect("read").document().clone();
    let mut song = document.resource("music").expect("music").clone();
    song.id = "alternate".into();
    song.path = "mix/track.ogg".into();
    document.resources.push(song);
    let mut alternate = document.charts[0].clone();
    alternate.id = "another".into();
    alternate.music = Some("alternate".into());
    alternate.video = Some("unknown".into());
    document.charts.push(alternate);

    let mut chart = Chart::from_document(document);
    let first = chart.media_paths(None).expect("default");
    assert_eq!(first.music, Some("music.ogg"));
    assert_eq!(first.illustration, Some("illustration.png"));
    assert_eq!(chart.file_bytes("music.ogg"), None);
    assert!(matches!(
        chart.media_paths(Some("missing")),
        Err(ApiError::UnknownChart(_))
    ));
    chart.set_file("mix/track.ogg", vec![5, 7]).expect("alternate");
    let selected = chart.media_paths(Some("another")).expect("selected");
    assert_eq!(selected.music, Some("mix/track.ogg"));
    assert_eq!(selected.video, None);
    assert_eq!(
        selected.music.and_then(|path| chart.file_bytes(path)),
        Some(&[5, 7][..])
    );
    assert_eq!(chart.file_bytes("track.ogg"), None);
    assert_eq!(chart.file_bytes("../mix/track.ogg"), None);
    let (converted, _) = chart.convert(Target::Ring, &Options::default()).expect("convert");
    assert!(chart.remove_file("mix/track.ogg"));
    assert_eq!(chart.file_bytes("mix/track.ogg"), None);
    assert_eq!(converted.file_bytes("mix/track.ogg"), Some(&[5, 7][..]));
}

#[test]
fn pages_give_text_charts_their_files() {
    let mut chart = Chart::read(SIMAI, None).expect("the Simai sample reads");
    assert!(chart.document().resources.is_empty());
    let (_, diagnostics) = chart.export(Format::Adx, None).expect("a package writes without audio");
    assert!(diagnostics.iter().any(|d| d.code == "adx.export.missing_music"));

    chart
        .set_file("track.ogg", b"audio".to_vec())
        .expect("the audio is taken");
    chart.set_file("bg.png", b"cover".to_vec()).expect("the cover is taken");
    let resources: Vec<_> = chart
        .document()
        .resources
        .iter()
        .map(|resource| (resource.id.as_str(), resource.path.as_str()))
        .collect();
    assert_eq!(resources, [("music", "track.ogg"), ("illustration", "bg.png")]);
    assert!(
        chart
            .document()
            .charts
            .iter()
            .all(|c| c.music.as_deref() == Some("music"))
    );
    assert!(matches!(
        chart.set_file("track.mp3", Vec::new()),
        Err(ApiError::UnusedFile(path)) if path == "track.mp3"
    ));
    assert!(matches!(
        chart.set_file("notes.txt", Vec::new()),
        Err(ApiError::UnusedFile(_))
    ));
    assert!(matches!(
        chart.set_file("../track.ogg", Vec::new()),
        Err(ApiError::UnsafePath(_))
    ));
    chart
        .set_file("track.ogg", b"louder".to_vec())
        .expect("a used path takes new bytes");

    let (adx, diagnostics) = chart.export(Format::Adx, None).expect("the package writes");
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
    let level = Chart::read(&adx, None).expect("the package reads");
    let root = level.package().expect("read from a package").root.clone();
    assert_eq!(file_in(&adx, &format!("{root}track.ogg")), b"louder");
    assert_eq!(file_in(&adx, &format!("{root}bg.png")), b"cover");

    assert!(chart.remove_file("bg.png"));
    assert!(!chart.remove_file("bg.png"));
    let (_, diagnostics) = chart
        .export(Format::Adx, None)
        .expect("the package writes without the cover");
    assert!(diagnostics.iter().any(|d| d.code == "wasm.export.missing_resource"));
    let (_, diagnostics) = chart.pack().expect("the archive writes without the cover");
    assert!(diagnostics.iter().any(|d| d.code == "urc.pack.missing_resource"));

    let missing = chart.missing_resources();
    assert_eq!(missing.len(), 1);
    assert_eq!(missing[0].path, "bg.png");
    assert_eq!(missing[0].fallback, urg_urc::bundle::Fallback::NoImage);
    let cover = missing[0].id.clone();
    let choices = format!(r#"{{"{cover}": "reference"}}"#);
    let (urc, diagnostics, plan) = chart
        .pack_planned(Some(&choices), false)
        .expect("the planned archive writes");
    assert!(!plan.embeds(&cover));
    assert!(
        diagnostics.iter().all(|d| d.code != "urc.pack.missing_resource"),
        "{diagnostics:?}"
    );
    assert_eq!(file_in(&urc, "track.ogg"), b"louder");
    assert!(matches!(
        chart.plan_bundle(Some("[1]"), false),
        Err(ApiError::Bundle(_))
    ));
}

#[test]
fn packages_carry_the_chart_before_conversion() {
    let adx = zip_of(&[
        ("Song/maidata.txt", SIMAI),
        ("Song/bg.png", b"cover"),
        ("Song/track.mp3", b"audio"),
    ]);
    let ring = Chart::read(&adx, None).expect("the package reads");
    let (lines, _) = ring
        .convert(Target::Lines, &Options::default())
        .expect("the chart converts");
    let (pez, _) = lines
        .export_with_source(Format::Pez, None, Some(&ring))
        .expect("the Phira package writes");
    assert!(names_in(&pez).iter().any(|name| name == urg_urc::source::SOURCE_FILE));
    let back = Chart::read(&pez, None).expect("the package reads back");
    assert!(back.diagnostics().iter().any(|d| d.code == "urc.source.restored"));
    assert!(back.document().charts.iter().all(|chart| chart.ring.is_some()));
    assert_eq!(back.file_paths(), ["bg.png", "track.mp3"]);

    let (written, _) = lines
        .convert(Target::Ring, &Options::default())
        .expect("the chart converts back")
        .0
        .export_with_source(Format::Adx, None, Some(&lines))
        .expect("the AstroDX package writes");
    let level = Chart::read(&written, None).expect("the AstroDX package reads back");
    assert!(level.diagnostics().iter().any(|d| d.code == "urc.source.restored"));
    assert_eq!(level.document().charts, lines.document().charts);
    assert_eq!(level.file_paths(), ["bg.png", "track.mp3"]);

    assert!(matches!(
        lines.export_with_source(Format::Rpe, None, Some(&ring)),
        Err(ApiError::SourceOutsidePackage("rpe"))
    ));
}

#[test]
fn info_summarizes_the_chart_as_the_cli_does() {
    let chart = Chart::read(SIMAI, None).expect("the Simai sample reads");
    let info = chart.info();
    assert_eq!(info.source_format, "simai");
    assert_eq!(info.charts.len(), chart.document().charts.len());
    assert!(
        info.charts
            .iter()
            .all(|chart| chart.ring.is_some() && chart.lines.is_none())
    );
    assert!(info.package_levels.is_empty() && info.package_level.is_none());

    let adx = zip_of(&[("maidata.txt", SIMAI), ("B/maidata.txt", SIMAI)]);
    let info = Chart::read(&adx, None).expect("the package reads").info();
    assert_eq!(info.source_format, "adx");
    assert_eq!(info.package_levels, [".", "B/"]);
    assert_eq!(info.package_level.as_deref(), Some("."));
}

#[test]
fn edits_change_what_is_written_and_undo() {
    let mut chart = Chart::read(SIMAI, None).expect("the Simai sample reads");
    let master = &chart.document().charts[0];
    let (id, before) = {
        let note = &master.ring.as_ref().expect("a ring chart").notes[0];
        (note.id.0, note.beat)
    };
    let edits = parse_edits(&format!(
        r#"[{{"edit": "remove_ring_note", "chart": "{}", "id": {id}}}]"#,
        master.id
    ))
    .expect("the edits parse");
    let count = |chart: &Chart| {
        chart.document().charts[0]
            .ring
            .as_ref()
            .map_or(0, |ring| ring.notes.len())
    };
    let notes = count(&chart);
    let created = chart.edit("Remove a note", edits.clone()).expect("the edit applies");
    assert!(created.is_empty());
    assert_eq!(count(&chart), notes - 1);
    let (simai, _) = chart.export(Format::Simai, None).expect("the edited chart writes");
    let back = Chart::read(&simai, None).expect("it reads back");
    assert_eq!(count(&back), notes - 1);

    // The same note is gone, so the same step fails and changes nothing.
    assert!(matches!(chart.edit("Again", edits), Err(ApiError::Edit(_))));
    assert_eq!(
        chart.history(),
        History {
            undo: vec!["Remove a note".into()],
            redo: Vec::new()
        }
    );
    assert_eq!(chart.undo().as_deref(), Some("Remove a note"));
    assert_eq!(count(&chart), notes);
    assert_eq!(chart.document().charts[0].ring.as_ref().unwrap().notes[0].beat, before);
    assert_eq!(chart.history().redo, ["Remove a note"]);
    assert_eq!(chart.redo().as_deref(), Some("Remove a note"));
    assert_eq!(chart.undo(), Some("Remove a note".into()));
    assert!(matches!(parse_edits("[{\"edit\": \"spin\"}]"), Err(ApiError::Edits(_))));

    // The history goes with the chart when it is closed and opened again (D177).
    assert_eq!(chart.go_to(1), 1);
    assert_eq!(chart.position(), 1);
    let saved = chart.save_history();
    let json = urg_urc::package::document_to_json(chart.document()).expect("the chart writes");
    let mut reopened = Chart::read(&json, None).expect("it reads back");
    reopened.set_history_limits(Some(0), None);
    assert_eq!(reopened.position(), 0);
    reopened.restore_history(saved.clone()).expect("the history fits");
    assert_eq!(reopened.undo().as_deref(), Some("Remove a note"));
    assert!(matches!(
        reopened.restore_history(saved),
        Err(ApiError::SavedHistory(urg_editor::HistoryError::DocumentChanged))
    ));
}

#[test]
fn a_file_that_becomes_a_resource_is_an_undoable_step() {
    let mut chart = Chart::read(SIMAI, None).expect("the Simai sample reads");
    chart
        .set_file("track.ogg", b"audio".to_vec())
        .expect("the audio is taken");
    assert_eq!(chart.history().undo, ["Add track.ogg"]);
    // New bytes for a path a resource already uses change no resource, so they add no step.
    chart
        .set_file("track.ogg", b"louder".to_vec())
        .expect("new bytes are taken");
    assert_eq!(chart.history().undo.len(), 1);
    chart.undo();
    assert!(chart.document().resources.is_empty());
    assert!(chart.document().charts.iter().all(|c| c.music.is_none()));
    assert_eq!(chart.file_paths(), ["track.ogg"]);
}

#[test]
fn timing_compares_attacks_and_releases_by_rank_across_renamed_charts() -> Result<(), ApiError> {
    let before = Chart::read(b"&first=-1\n&inote_5=(120){4}1h[4:4],2,3,E\n", None)?;
    let after = Chart::read(b"&first=-1.25\n&inote_2=(120){4}1h[4:6],2,3,E\n", None)?;
    let left = before.chart(None)?.id.as_str();
    let right = after.chart(None)?.id.as_str();
    assert_ne!(left, right);
    assert_eq!(
        before.notes_for_playfield(Some(left), Target::Ring)?,
        before.notes(Some(left))?
    );
    assert!(matches!(
        before.notes_for_playfield(None, Target::Lines),
        Err(ApiError::NoLines(_))
    ));
    let comparison = before.compare_timing(&after, Target::Ring, Some(left), Some(right))?;
    assert_eq!((comparison.before.judged, comparison.after.judged), (3, 3));
    assert_eq!(comparison.before.first_start_seconds, Some(-1.0));
    assert_eq!(comparison.before.last_end_seconds, Some(1.0));
    assert_eq!(comparison.after.offset_seconds, -1.25);
    let starts = comparison.starts.expect("same number of attacks");
    assert_eq!((starts.rank, starts.delta_seconds), (1, -0.25));
    let ends = comparison.ends.expect("same number of releases");
    assert_eq!((ends.rank, ends.delta_seconds), (3, 0.75));
    assert_eq!((ends.before_seconds, ends.after_seconds), (1.0, 1.75));
    assert!(matches!(
        before.compare_timing(&after, Target::Lines, None, None),
        Err(ApiError::NoLines(_))
    ));
    assert!(matches!(
        before.compare_timing(&after, Target::Ring, None, Some(left)),
        Err(ApiError::UnknownChart(_))
    ));
    Ok(())
}

#[test]
fn timing_ignores_unparsed_text_fake_notes_and_the_other_playfield() -> Result<(), ApiError> {
    use urg_urc::ring::RingNoteKind;

    let source = Chart::read(b"&inote_5=(120){4}1/2,3,E\n", None)?;
    let (both, _) = source.convert(Target::Lines, &Options::default())?;
    let mut document = both.document().clone();
    let chart = &mut document.charts[0];
    let ring = &mut chart.ring.as_mut().expect("source retained").notes;
    let mut raw = ring[0].clone();
    raw.id = urg_urc::ObjectId(10001);
    raw.kind = RingNoteKind::Raw {
        format: "simai".into(),
        text: "unknown".into(),
    };
    ring.push(raw);
    let lines = &mut chart.lines.as_mut().expect("target field").lines[0].notes;
    let mut fake = lines[0].clone();
    fake.is_fake = true;
    fake.id = urg_urc::ObjectId(10002);
    lines.push(fake);
    lines.reverse();
    let decorated = Chart::from_document(document);
    for (field, fake, raw) in [(Target::Lines, 1, 0), (Target::Ring, 0, 1)] {
        let comparison = both.compare_timing(&decorated, field, None, None)?;
        assert_eq!(
            (comparison.after.judged, comparison.after.fake, comparison.after.raw),
            (3, fake, raw)
        );
        assert_eq!(comparison.starts.expect("attacks").delta_seconds, 0.0);
        assert_eq!(comparison.ends.expect("releases").delta_seconds, 0.0);
    }
    let mut empty = source.document().clone();
    empty.charts[0].ring.as_mut().expect("source").notes.clear();
    let empty = Chart::from_document(empty);
    for left in [&source, &empty] {
        let comparison = left.compare_timing(&empty, Target::Ring, None, None)?;
        assert_eq!((comparison.starts, comparison.ends), (None, None));
        assert_eq!(comparison.after.first_start_seconds, None);
        assert_eq!(comparison.after.last_end_seconds, None);
    }
    assert!(matches!(
        Chart::read(RPE, None)?.compare_timing(&source, Target::Ring, None, None),
        Err(ApiError::NoRing(_))
    ));
    Ok(())
}

#[test]
fn charts_give_their_timeline_and_note_times() {
    let chart = Chart::read(b"&first=1\n&inote_5=(120){4}1,2h[2:1],E\n", None).expect("the chart reads");
    let timeline = chart.timeline(None).expect("the first chart");
    assert_eq!(timeline.seconds_at_f64(2.0), 2.0);
    assert_eq!(timeline.step(1.2, parse_unit("beats", 60).expect("a unit"), 1), 1.5);
    assert_eq!(timeline.step(1.0, parse_unit("frames", 50).expect("a unit"), 1), 1.02);
    assert!(matches!(parse_unit("bars", 60), Err(ApiError::UnknownUnit(name)) if name == "bars"));
    // Measures follow the chart's time signatures (D231): bars of 3/4 at 120 BPM last 1.5 seconds.
    let waltz = Chart::read(b"&inote_5=(120){4}||s3/4\n1,2,3,4,E\n", None).expect("the chart reads");
    let waltz = waltz.timeline(None).expect("the first chart");
    assert_eq!(waltz.measure_lines(0.0, 3.5), [0.0, 1.5, 3.0]);
    let id = chart.document().charts[0].id.clone();
    assert!(chart.timeline(Some(&id)).is_ok());
    assert!(matches!(chart.notes(Some("nope")), Err(ApiError::UnknownChart(name)) if name == "nope"));
    let old = Chart::read(b"&title=Song\n&inote_5=(120){4}1,E\n", None).expect("the chart reads");
    let new = Chart::read(b"&title=Song\n&inote_5=(120){4}1,2,E\n", None).expect("the chart reads");
    let found = old.compare_import(&new);
    assert_eq!(found["case"], "same_title");
    assert_eq!(found["charts"][0]["kind"], "changed");
    assert_eq!(found["charts"][0]["incoming_id"], new.document().charts[0].id.as_str());
    assert_eq!(chart.compare_import(&chart)["case"], "same_content");
    let groups = chart.note_groups(None).expect("the first chart");
    assert_eq!(serde_json::to_value(&groups).unwrap()[0]["kind"], "tap");
    assert!(matches!(
        chart.note_groups(Some("nope")),
        Err(ApiError::UnknownChart(_))
    ));
    let analysis = chart.analyze(None).expect("the first chart");
    assert_eq!((analysis.analysis.notes, analysis.analysis.long_share), (2, 0.5));
    assert!(matches!(chart.analyze(Some("nope")), Err(ApiError::UnknownChart(name)) if name == "nope"));
    let notes = chart.notes(None).expect("the first chart");
    let spans: Vec<NoteSpanJson> = notes.overlapping(2.0, 2.0).into_iter().map(Into::into).collect();
    assert_eq!(spans.len(), 1);
    assert_eq!(
        (spans[0].line, spans[0].start, spans[0].end, spans[0].judged),
        (None, 1.5, 2.5, true)
    );
    let lines = Chart::read(RPE, None).expect("the sample reads");
    let notes = lines.notes(None).expect("the first chart");
    let first: NoteSpanJson = (&notes.spans()[0]).into();
    assert!(first.line.is_some());
    assert!(serde_json::to_string(&first).expect("JSON").contains("\"line\":"));
    let empty = Chart::from_document(urg_urc::Document::new());
    assert!(matches!(empty.timeline(None), Err(ApiError::UnknownChart(name)) if name.is_empty()));
}

#[test]
fn line_judges_play_the_kinds_asked_for() {
    assert_eq!(
        crate::auto_kinds(Some(r#"{"flick": true}"#)).expect("the kinds read"),
        urg_gameplay::falling::AutoKinds {
            flick: true,
            ..urg_gameplay::falling::AutoKinds::NONE
        }
    );
    assert!(crate::auto_kinds(None).expect("no kinds").is_none());
    assert!(matches!(crate::auto_kinds(Some("[")), Err(ApiError::AutoKinds(_))));
}

#[test]
fn line_charts_give_a_touch_judge() {
    let ring = Chart::read(b"&first=1\n&inote_5=(120){4}1,2h[2:1],E\n", None).expect("the chart reads");
    assert!(matches!(ring.touch_judge(None, 1.0, None), Err(ApiError::NoLines(_))));
    let lines = Chart::read(RPE, None).expect("the sample reads");
    assert!(matches!(lines.touch_judge(None, 0.0, None), Err(ApiError::Judge(_))));
    assert!(matches!(
        lines.touch_judge(None, 1.0, Some(f64::NAN)),
        Err(ApiError::Judge(_))
    ));
    let mut judge = lines.touch_judge(None, 1.0, Some(1.5)).expect("the judge is made");
    assert!(judge.note_count() > 0);
    judge.touch_down(1, 0.0, 0.0, 0.0).expect("the touch counts");
    judge.finish();
    assert_eq!(judge.judgments().len(), judge.note_count());
    // Auto play's touches play the sample Perfect.
    let auto = lines
        .touch_judge(None, 1.0, None)
        .expect("the judge is made")
        .auto_touches()
        .expect("complete replay");
    let mut played = lines.touch_judge(None, 1.0, None).expect("the judge is made");
    urg_gameplay::replay::play_touches(&mut played, &auto).expect("the touches play");
    played.finish();
    assert_eq!(played.judgments().len(), played.note_count());
    assert!(
        played
            .judgments()
            .iter()
            .all(|judgment| judgment.grade == urg_gameplay::falling::Grade::Perfect)
    );
}

#[test]
fn line_charts_give_a_key_judge() {
    let ring = Chart::read(b"&first=1\n&inote_5=(120){4}1,2h[2:1],E\n", None).expect("the chart reads");
    assert!(matches!(
        ring.key_judge(None, 1.0, None, None, None),
        Err(ApiError::NoLines(_))
    ));
    let lines = Chart::read(RPE, None).expect("the sample reads");
    assert!(matches!(
        lines.key_judge(None, 0.0, None, None, None),
        Err(ApiError::Judge(_))
    ));
    assert!(matches!(
        lines.key_judge(None, 1.0, Some(0), None, None),
        Err(ApiError::Judge(_))
    ));
    assert!(matches!(
        lines.key_judge(None, 1.0, None, None, Some(-1.0)),
        Err(ApiError::Judge(urg_gameplay::JudgeError::InvalidLimits))
    ));
    let mut zoned = lines.key_judge(None, 1.0, Some(4), None, None).expect("a zone judge");
    assert_eq!(zoned.zone_count(), 4);
    assert!(zoned.zones().all(|(_, zone)| zone.is_some_and(|zone| zone < 4)));
    assert!(zoned.press_zone(4, 0.0).is_err());
    zoned.press_zone(3, 0.0).expect("a press");
    let mut judge = lines.key_judge(None, 1.0, None, None, None).expect("the first chart");
    assert_eq!(judge.zone_count(), 1);
    assert!(judge.note_count() > 0);
    judge.finish();
    let score = ScoreJson::from(&judge.score());
    assert_eq!((score.miss, score.score), (judge.note_count(), 0));
    let first = JudgmentJson::from(&judge.judgments()[0]);
    assert_eq!((first.grade, first.offset), ("miss", None));
    let json = serde_json::to_string(&score).expect("JSON");
    assert!(json.contains("\"max_combo\":0"));
    for (grade, name) in [
        (urg_gameplay::falling::Grade::Perfect, "perfect"),
        (urg_gameplay::falling::Grade::Good, "good"),
        (urg_gameplay::falling::Grade::Bad, "bad"),
    ] {
        let judgment = urg_gameplay::falling::Judgment {
            grade,
            ..judge.judgments()[0]
        };
        assert_eq!(JudgmentJson::from(&judgment).grade, name);
    }
}

#[test]
fn converted_charts_are_played_with_the_keys_of_their_source() {
    // Taps of keys 1 and 3 at 1 s and 1.5 s, and a Touch in the center at 2 s.
    let ring = Chart::read(b"&first=1\n&inote_5=(120){4}1,3,C,E\n", None).expect("the chart reads");
    let (lines, report) = ring.convert(Target::Lines, &Options::default()).expect("it converts");
    let keys = lines.source_keys(&report, None).expect("the first chart");
    let mut zones: Vec<_> = keys.iter().map(|note| note.zone).collect();
    zones.sort_unstable();
    assert_eq!(zones, [None, Some(0), Some(2)]);
    assert!(matches!(
        lines.source_keys(&report, Some("none")),
        Err(ApiError::UnknownChart(_))
    ));
    let json = serde_json::to_string(&keys).expect("JSON");
    let mut judge = lines
        .key_judge(None, 1.0, None, Some(&json), None)
        .expect("a judge with the source keys");
    assert_eq!(judge.zone_count(), 3);
    // Key 3 misses the Tap of key 1, plays its own Tap and also plays the center Touch.
    judge.press_zone(2, 1.0).expect("a press");
    judge.release_zone(2, 1.1).expect("a release");
    judge.press_zone(2, 1.5).expect("a press");
    judge.release_zone(2, 1.6).expect("a release");
    judge.press_zone(2, 2.0).expect("a press");
    judge.finish();
    let grades: Vec<_> = judge.judgments().iter().map(|judgment| judgment.grade).collect();
    use urg_gameplay::falling::Grade;
    assert_eq!(grades, [Grade::Miss, Grade::Perfect, Grade::Perfect]);
    let one = format!(r#"[{{"id":{},"zone":20}}]"#, keys[0].id.0);
    assert!(matches!(
        lines.key_judge(None, 1.0, Some(4), Some(&one), None),
        Err(ApiError::Judge(_))
    ));
    assert!(matches!(
        lines.key_judge(None, 1.0, None, Some("{"), None),
        Err(ApiError::NoteZones(_))
    ));
    assert!(
        lines
            .key_judge(None, 1.0, None, Some("[]"), None)
            .is_ok_and(|judge| judge.zone_count() == 1)
    );
}

#[test]
fn ring_charts_give_a_touch_judge() {
    let lines = Chart::read(RPE, None).expect("the sample reads");
    assert!(matches!(
        lines.ring_touch_judge(None, 1.0, None, None, RingRules::default(), None),
        Err(ApiError::NoRing(_))
    ));
    let ring =
        Chart::read(b"&first=0\n&inote_5=(120){4}1,2h[4:1],3-7[4:1],B1,1w5[4:1],E\n", None).expect("the chart reads");
    // Areas take a touch screen.
    assert!(matches!(
        ring.ring_judge(None, 1.0, "areas", "auto", RingRules::default()),
        Err(ApiError::UnknownScheme { kind: "touch", .. })
    ));
    assert!(matches!(
        ring.ring_touch_judge(None, 1.0, None, Some("trace"), RingRules::default(), None),
        Err(ApiError::UnknownScheme {
            kind: "slide",
            expected: "auto, hold, keys or areas",
            ..
        })
    ));
    let mut judge = ring
        .ring_touch_judge(None, 1.0, None, None, RingRules::default(), Some(0.1))
        .expect("a judge");
    assert!((judge.finger_radius() - 0.1).abs() < 1e-12);
    let auto = judge.auto_touches().expect("complete replay");
    urg_gameplay::replay::play_touches(&mut judge, &auto).expect("the touches play");
    judge.finish();
    assert_eq!(judge.judgments().len(), judge.key_judge().part_count());
    assert!(
        judge
            .judgments()
            .iter()
            .all(|judgment| judgment.grade == urg_gameplay::ring::Grade::CriticalPerfect)
    );
    // Auto play plays the sample of every Simai feature through. Two notes lose a little: the sample holds key 5
    // while a Tap needs it, and the finger of a slide from 1 to 5 also does the next slide from 1 to 5, which takes
    // areas from its own head on, early.
    let features = Chart::read(SIMAI, None).expect("the sample reads");
    let mut judge = features
        .ring_touch_judge(None, 1.0, None, None, RingRules::default(), None)
        .expect("a judge");
    let auto = judge.auto_touches().expect("complete replay");
    urg_gameplay::replay::play_touches(&mut judge, &auto).expect("the touches play");
    judge.finish();
    assert_eq!(judge.judgments().len(), judge.key_judge().part_count());
    let lower: Vec<_> = judge
        .judgments()
        .iter()
        .filter(|judgment| judgment.grade != urg_gameplay::ring::Grade::CriticalPerfect)
        .map(|judgment| (judgment.part, judgment.grade))
        .collect();
    assert_eq!(
        lower,
        [
            (urg_gameplay::ring::Part::Note, urg_gameplay::ring::Grade::Great2),
            (urg_gameplay::ring::Part::Path(0), urg_gameplay::ring::Grade::Good)
        ]
    );
    let keys = ring
        .ring_touch_judge(None, 1.0, Some("keys"), Some("hold"), RingRules::default(), None)
        .expect("a judge");
    assert_eq!(keys.finger_radius(), urg_gameplay::ring::touch::FINGER_RADIUS);
}

#[test]
fn ring_charts_give_a_ring_judge() {
    let lines = Chart::read(RPE, None).expect("the sample reads");
    assert!(matches!(
        lines.ring_judge(None, 1.0, "auto", "auto", RingRules::default()),
        Err(ApiError::NoRing(_))
    ));
    let ring = Chart::read(b"&first=0\n&inote_5=(120){4}1,2h[4:1],3-7[4:1],B1,E\n", None).expect("the chart reads");
    assert!(matches!(
        ring.ring_judge(None, 1.0, "tap", "auto", RingRules::default()),
        Err(ApiError::UnknownScheme { kind: "touch", .. })
    ));
    assert!(matches!(
        ring.ring_judge(None, 1.0, "auto", "trace", RingRules::default()),
        Err(ApiError::UnknownScheme { kind: "slide", .. })
    ));
    assert!(matches!(
        ring.ring_judge(
            None,
            1.0,
            "auto",
            "auto",
            RingRules {
                mode: Some("arcade"),
                ..RingRules::default()
            }
        ),
        Err(ApiError::UnknownJudgeMode(_))
    ));
    assert!(matches!(
        ring.ring_judge(
            None,
            1.0,
            "auto",
            "auto",
            RingRules {
                buttons: Some("lanes"),
                ..RingRules::default()
            }
        ),
        Err(ApiError::UnknownScheme { kind: "buttons", .. })
    ));
    assert!(matches!(
        ring.ring_judge(
            None,
            1.0,
            "auto",
            "auto",
            RingRules {
                strictness: Some("strict"),
                ..RingRules::default()
            }
        ),
        Err(ApiError::UnknownStrictness(_))
    ));
    // Under GORI, a 2nd-band Perfect is a Miss.
    let mut gori = ring
        .ring_judge(
            None,
            1.0,
            "keys",
            "hold",
            RingRules {
                strictness: Some("gori"),
                ..RingRules::default()
            },
        )
        .expect("a GORI judge");
    gori.press(1, 0.02).expect("a press");
    assert_eq!(gori.judgments()[0].grade, urg_gameplay::ring::Grade::Miss);
    // In the full-screen key mode, key 5 hits the Tap of key 1.
    let mut any = ring
        .ring_judge(
            None,
            1.0,
            "auto",
            "auto",
            RingRules {
                buttons: Some("any"),
                ..RingRules::default()
            },
        )
        .expect("a full-screen judge");
    any.press(5, 0.0).expect("a press");
    assert_eq!(any.judgments()[0].grade, urg_gameplay::ring::Grade::CriticalPerfect);
    assert_eq!(
        ring.ring_judge(
            None,
            1.0,
            "auto",
            "auto",
            RingRules {
                mode: Some("classic"),
                ..RingRules::default()
            }
        )
        .expect("a classic judge")
        .part_count(),
        5
    );
    assert!(matches!(
        ring.ring_judge(None, -1.0, "keys", "hold", RingRules::default()),
        Err(ApiError::Judge(_))
    ));
    assert!(
        crate::ring_rules(RingRules::default())
            .expect("rules")
            .is_slide_skipping
    );
    let strict = RingRules {
        is_slide_skipping: Some(false),
        ..RingRules::default()
    };
    assert!(!crate::ring_rules(strict).expect("rules").is_slide_skipping);
    let narrow = RingRules {
        windows: Some(0.0),
        ..RingRules::default()
    };
    assert!(matches!(
        ring.ring_judge(None, 1.0, "keys", "hold", narrow),
        Err(ApiError::Judge(urg_gameplay::JudgeError::InvalidWindows(_)))
    ));
    let mut judge = ring
        .ring_judge(None, 1.0, "keys", "hold", RingRules::default())
        .expect("the chart has ring notes");
    assert_eq!(judge.part_count(), 5);
    judge.press(1, 0.02).expect("a press");
    judge.finish();
    let judgments: Vec<RingJudgmentJson> = judge.judgments().iter().map(Into::into).collect();
    let first = judgments[0];
    assert_eq!(
        (first.part, first.kind, first.grade, first.timing),
        ("note", "tap", "perfect_2", Some("late"))
    );
    assert!(
        judgments
            .iter()
            .any(|judgment| judgment.part == "path" && judgment.path == Some(0))
    );
    let score = RingScoreJson::from(&judge.score());
    assert_eq!((score.counts["miss"], score.counts["perfect_2"]), (3, 1));
    // Key 1 is still down while the star moves, so the path is held.
    assert_eq!(score.counts["critical_perfect"], 1);
    assert_eq!((score.rank, score.full_combo), ("c", None));
    let json = serde_json::to_string(&score).expect("JSON");
    assert!(json.contains("\"great_1\":0"));
    for grade in urg_gameplay::ring::Grade::ALL {
        assert!(!crate::ring_grade_name(grade).is_empty());
    }
}

#[test]
fn judges_replay_saved_inputs() {
    assert_eq!(held_zones(&[2, 0, 1]), [0, 0, 2]);
    assert_eq!(held_zones(&[u32::MAX]).len(), MAX_HELD_KEYS as usize);
    let ring = Chart::read(b"&first=1\n&inote_5=(120){4}1,2,E\n", None).expect("the chart reads");
    let mut judge = ring
        .ring_judge(None, 1.0, "auto", "auto", RingRules::default())
        .expect("a ring judge");
    let inputs = r#"[{"kind": "press", "key": 1, "at": 1.0}, {"kind": "release", "key": 1, "at": 1.05},
        {"kind": "resume", "at": 1.2, "held": [2]}, {"kind": "press", "key": 9, "at": 1.3}]"#;
    let error = play_inputs(&mut judge, inputs).expect_err("there is no key 9");
    assert!(matches!(&error, ApiError::Replay(replay) if replay.index == 3));
    assert!(error.to_string().starts_with("input 3 of the replay"));
    assert!(judge.is_down(2));
    assert!(matches!(
        play_inputs(&mut judge, "[{\"kind\": \"tap\"}]"),
        Err(ApiError::Inputs(_))
    ));
}

#[test]
fn judges_give_auto_play_inputs() {
    let ring = Chart::read(b"&first=1\n&inote_5=(120){4}1,2h[4:1],E\n", None).expect("the chart reads");
    let auto = ring
        .ring_judge(None, 1.0, "auto", "auto", RingRules::default())
        .expect("a ring judge");
    let inputs = auto.auto_inputs();
    let mut judge = ring
        .ring_judge(None, 1.0, "auto", "auto", RingRules::default())
        .expect("a ring judge");
    let json = serde_json::to_string(&inputs).expect("inputs serialize");
    play_inputs(&mut judge, &json).expect("auto inputs play");
    judge.finish();
    assert_eq!(judge.judgments().len(), judge.part_count());
    assert!(
        judge
            .judgments()
            .iter()
            .all(|judgment| judgment.grade == urg_gameplay::ring::Grade::CriticalPerfect)
    );
}

#[test]
fn charts_give_the_fingers_of_auto_play() {
    let chart = Chart::read(b"&first=0\n&inote_5=(120){4}1-5[4:1],E\n", None).expect("the chart reads");
    let fingers = chart.fingers(None).expect("a chart");
    let middle = crate::FingerJson::from(fingers.at(0.75)[0]);
    assert_eq!(middle.track, Some(0));
    assert!(middle.x.abs() < 1e-9 && middle.y.abs() < 1e-9);
    assert_eq!(fingers.end(), Some(1.0));
    assert!(chart.fingers(Some("nope")).is_err());
    let hands = serde_json::to_value(fingers.hands()).expect("JSON");
    assert_eq!(hands[0]["hand"], "right");
    assert_eq!(hands[1]["track"], 0);
    let crowds: Vec<crate::CrowdJson> = fingers.crowded(0).into_iter().map(Into::into).collect();
    assert_eq!(crowds.len(), 2);
    let json = serde_json::to_string(&crowds[1]).expect("JSON");
    assert!(json.starts_with(r#"{"start":0.5,"end":1.0,"fingers":1,"notes":["#));
}

#[test]
fn charts_randomize_as_one_undoable_step() {
    let mut ring = Chart::read(b"&first=1\n&inote_5=(120){4}1,2>4[8:1],C,E\n", None).expect("the chart reads");
    let before = ring.document().clone();
    let randomized = ring.randomize("random", None, 9).expect("a ring chart turns");
    assert_eq!(
        randomized.transforms,
        urg_converter::transform::random(&before.charts[0], 9)
    );
    assert_ne!(ring.document(), &before);
    assert_eq!(ring.history().undo, ["random"]);
    assert_eq!(ring.undo().as_deref(), Some("random"));
    assert_eq!(ring.document(), &before);
}

#[test]
fn charts_shuffle_as_one_undoable_step() {
    let mut ring = Chart::read(b"&first=1\n&inote_5=(120){4}1/5,2,3h[4:1],4,E\n", None).expect("the chart reads");
    let before = ring.document().clone();
    let mut expected = before.charts[0].clone();
    urg_converter::transform::shuffle(&mut expected, 4);
    assert_ne!(expected, before.charts[0], "seed 4 moves a note");
    let applied = ring.shuffle("shuffle", None, 4).expect("a ring chart shuffles");
    assert_eq!(applied.skipped, 0);
    assert_eq!(ring.document().charts[0], expected);
    assert_eq!(ring.undo().as_deref(), Some("shuffle"));
    assert_eq!(ring.document(), &before);

    let mut expected = before.charts[0].clone();
    urg_converter::transform::phrase_shuffle(&mut expected, 4, urg_converter::transform::DEFAULT_PHRASE_GAP);
    ring.phrase_shuffle("phrases", None, 4)
        .expect("a ring chart turns its phrases");
    assert_eq!(ring.document().charts[0], expected);
    assert_eq!(ring.undo().as_deref(), Some("phrases"));
    assert_eq!(ring.document(), &before);
}

#[test]
fn charts_take_random_note_types_as_one_undoable_step() {
    let mut lines = Chart::read(RPE, None).expect("the chart reads");
    let before = lines.document().clone();
    let mut expected = before.charts[0].clone();
    urg_converter::transform::random_types(&mut expected, 2);
    assert_ne!(expected, before.charts[0], "seed 2 changes a note");
    lines.random_types("types", None, 2).expect("the chart changes");
    assert_eq!(lines.document().charts[0], expected);
    assert_eq!(lines.undo().as_deref(), Some("types"));
    assert_eq!(lines.document(), &before);
}

#[test]
fn charts_sway_their_lines_as_one_undoable_step() {
    let mut lines = Chart::read(RPE, None).expect("the chart reads");
    let before = lines.document().clone();
    let mut expected = before.charts[0].clone();
    urg_converter::transform::sway_lines(&mut expected, 3);
    assert_ne!(expected, before.charts[0], "the lines sway");
    lines.line_sway("sway", None, 3).expect("the chart changes");
    assert_eq!(lines.document().charts[0], expected);
    assert_eq!(lines.undo().as_deref(), Some("sway"));
    assert_eq!(lines.document(), &before);
}

#[test]
fn charts_change_their_speed_every_bar_as_one_undoable_step() {
    for source in [RPE, b"&inote_5=(120){4}1,2,3,4,5,6,7,8,E\n".as_slice()] {
        let mut chart = Chart::read(source, None).expect("the chart reads");
        let before = chart.document().clone();
        let mut expected = before.charts[0].clone();
        urg_converter::transform::dynamic_speed(&mut expected, 4);
        assert_ne!(expected, before.charts[0], "the speed changes");
        chart.dynamic_speed("speed", None, 4).expect("the chart changes");
        assert_eq!(chart.document().charts[0], expected);
        assert_eq!(chart.undo().as_deref(), Some("speed"));
        assert_eq!(chart.document(), &before);
    }
}

#[test]
fn charts_mirror_and_rotate_as_one_undoable_step() {
    let mut ring = Chart::read(b"&first=1\n&inote_5=(120){4}1,2>4[8:1],C,?raw?,E\n", None).expect("the chart reads");
    let before = ring.document().clone();
    let applied = ring
        .transform("mirror", None, urg_converter::transform::Transform::MirrorLeftRight)
        .expect("a ring chart mirrors");
    assert_eq!(applied.raw_notes, 1);
    let notes = &ring.chart(None).expect("a chart").ring.as_ref().expect("a ring").notes;
    assert!(matches!(notes[0].kind, urg_urc::ring::RingNoteKind::Tap { key, .. } if key.number() == 8));
    assert_eq!(ring.history().undo, ["mirror"]);
    assert_eq!(ring.undo().as_deref(), Some("mirror"));
    assert_eq!(ring.document(), &before);
    ring.transform("none", None, urg_converter::transform::Transform::Rotate { steps: 8 })
        .expect("a full turn applies");
    assert!(
        ring.history().undo.is_empty(),
        "a transform that changes nothing adds no step"
    );

    let notes = &ring.chart(None).expect("a chart").ring.as_ref().expect("a ring").notes;
    let selection = urg_editor::clipboard::Selection {
        ring_notes: vec![notes[0].id, notes[3].id],
        ..Default::default()
    };
    let raw = ring
        .flip(
            "flip one",
            None,
            &selection,
            urg_converter::transform::Transform::Rotate { steps: 1 },
        )
        .expect("the selection turns");
    assert_eq!(raw, [selection.ring_notes[1]]);
    let notes = &ring.chart(None).expect("a chart").ring.as_ref().expect("a ring").notes;
    assert!(matches!(notes[0].kind, urg_urc::ring::RingNoteKind::Tap { key, .. } if key.number() == 2));
    assert!(matches!(notes[1].kind, urg_urc::ring::RingNoteKind::Slide { key, .. } if key.number() == 2));
    assert_eq!(ring.undo().as_deref(), Some("flip one"));

    let mut lines = Chart::read(RPE, None).expect("the chart reads");
    let before = lines.document().clone();
    assert!(matches!(
        lines.transform("turn", None, urg_converter::transform::Transform::Rotate { steps: 2 }),
        Err(ApiError::Transform(_))
    ));
    lines
        .transform("flip", None, urg_converter::transform::Transform::MirrorUpDown)
        .expect("a line chart mirrors");
    let mut expected = before.charts[0].clone();
    urg_converter::transform::apply(&mut expected, urg_converter::transform::Transform::MirrorUpDown)
        .expect("a line chart mirrors");
    assert_eq!(lines.chart(None).expect("a chart"), &expected);
    lines.undo();
    assert_eq!(lines.document(), &before);
}

#[test]
fn touch_to_tap_removes_touches_on_taken_keys_as_one_step() {
    let mut chart = Chart::read(b"&first=1\n&inote_5=(120){4}1/A1,B2,C,E\n", None).expect("the chart reads");
    let before = chart
        .chart(None)
        .expect("a chart")
        .ring
        .as_ref()
        .expect("a ring")
        .notes
        .clone();
    let applied = chart
        .change_notes("touch to tap", None, urg_converter::transform::NoteChange::TouchToTap)
        .expect("the notes change");
    assert_eq!(applied.removed, [before[1].id]);
    assert_eq!(applied.skipped, 1);
    let ring = chart.chart(None).expect("a chart").ring.as_ref().expect("a ring");
    assert_eq!(ring.notes.len(), 3);
    assert!(matches!(ring.notes[1].kind, urg_urc::ring::RingNoteKind::Tap { .. }));
    assert_eq!(chart.undo().as_deref(), Some("touch to tap"));
    let ring = chart.chart(None).expect("a chart").ring.as_ref().expect("a ring");
    assert_eq!(ring.notes, before);
}

#[test]
fn simplified_slides_keep_one_path_as_one_step() {
    let mut chart = Chart::read(b"&first=1\n&inote_5=(120){4}1-5[4:1]*-3[4:1],2w6[4:1],E\n", None).expect("reads");
    let applied = chart
        .change_notes("simplify", None, urg_converter::transform::NoteChange::Simplify)
        .expect("the notes change");
    assert_eq!(applied.tracks_removed, 1);
    let ring = chart.chart(None).expect("a chart").ring.as_ref().expect("a ring");
    assert!(ring.notes.iter().all(|note| match &note.kind {
        urg_urc::ring::RingNoteKind::Slide { tracks, .. } => {
            tracks.len() == 1 && tracks[0].segments[0].shape == urg_urc::ring::SlideShape::Straight
        }
        _ => true,
    }));
    assert_eq!(chart.undo().as_deref(), Some("simplify"));
}

#[test]
fn note_changes_add_the_touches_of_slide_heads_as_one_step() {
    let mut chart = Chart::read(b"&first=1\n&inote_5=(120){4}1,3-7[8:1],E\n", None).expect("the chart reads");
    let applied = chart
        .change_notes("all touch", None, urg_converter::transform::NoteChange::AllTouch)
        .expect("the notes change");
    assert_eq!(applied.added.len(), 1);
    let ring = chart.chart(None).expect("a chart").ring.as_ref().expect("a ring");
    assert!(ring.notes.iter().any(|note| note.id == applied.added[0]));
    assert_eq!(ring.notes.len(), 3);
    assert_eq!(chart.undo().as_deref(), Some("all touch"));
    assert_eq!(
        chart
            .chart(None)
            .expect("a chart")
            .ring
            .as_ref()
            .expect("a ring")
            .notes
            .len(),
        2
    );
}

#[test]
fn challenges_are_checked_against_the_judgments_so_far() {
    let ring = Chart::read(b"&first=0\n&inote_5=(120){4}1,2,3,E\n", None).expect("the chart reads");
    let mut judge = ring
        .ring_judge(None, 1.0, "auto", "auto", RingRules::default())
        .expect("a judge");
    judge.press(1, 0.0).expect("a press");
    judge.finish();
    let conditions = r#"[{"kind": "max_misses", "count": 1}, {"kind": "life", "start": 15}]"#;
    let challenge = crate::check_challenge(conditions, judge.judgments()).expect("the conditions read");
    let failure = challenge.failure.expect("two misses fail");
    assert_eq!((failure.condition, failure.judgment), (0, 2));
    assert_eq!((challenge.judged, challenge.misses, challenge.life), (3, 2, Some(0.0)));
    let json = serde_json::to_string(&challenge).expect("JSON");
    assert!(json.contains(r#""failure":{"condition":0,"judgment":2,"at":"#));
    assert!(matches!(
        crate::check_challenge(r#"[{"kind": "perfect"}]"#, judge.judgments()),
        Err(ApiError::Conditions(_))
    ));
    let mistakes = crate::find_mistakes(judge.judgments(), "miss", 0.5, 2).expect("a tier");
    assert_eq!(mistakes.latest, Some(judge.judgments()[2].at));
    assert_eq!(mistakes.stretches.len(), 1);
    assert_eq!(mistakes.stretches[0].mistakes, 2);
    assert!(crate::find_mistakes(judge.judgments(), "good", 0.4, 2).is_ok_and(|found| found.stretches.is_empty()));
    assert!(matches!(
        crate::find_mistakes(judge.judgments(), "ok", 1.0, 1),
        Err(ApiError::UnknownTier(_))
    ));
    // Every tier name reads, and a miss is below each of them.
    for tier in ["critical", "perfect", "great", "bad"] {
        let found = crate::find_mistakes(judge.judgments(), tier, 0.5, 2).expect("a tier");
        assert_eq!(found.latest, mistakes.latest, "{tier}");
    }
}

#[test]
fn every_rank_and_combo_has_a_name() {
    use urg_gameplay::ring::{Combo, Rank};
    let ranks = [
        (0.0, "d"),
        (55.0, "c"),
        (65.0, "b"),
        (72.0, "bb"),
        (77.0, "bbb"),
        (85.0, "a"),
        (92.0, "aa"),
        (95.0, "aaa"),
        (97.5, "s"),
        (98.5, "s_plus"),
        (99.2, "ss"),
        (99.7, "ss_plus"),
        (100.2, "sss"),
        (101.0, "sss_plus"),
    ];
    for (achievement, name) in ranks {
        assert_eq!(crate::rank_name(Rank::of(achievement)), name);
    }
    let combos = [
        (Combo::AllPerfectPlus, Some("all_perfect_plus")),
        (Combo::AllPerfect, Some("all_perfect")),
        (Combo::FullComboPlus, Some("full_combo_plus")),
        (Combo::FullCombo, Some("full_combo")),
        (Combo::None, None),
    ];
    for (combo, name) in combos {
        assert_eq!(crate::combo_name(combo), name);
    }
}

#[test]
fn pacers_read_their_pace_and_name_each_change() {
    let mut pacer =
        crate::pacer(r#"{"start": 0.5, "target": 1, "step": 0.5, "slowest": 0.5, "passes": 1}"#).expect("a pace");
    let before = pacer.rate();
    assert_eq!(crate::change_name(pacer.pass(), before), "faster");
    let before = pacer.rate();
    assert_eq!(crate::change_name(pacer.pass(), before), "reached");
    let before = pacer.rate();
    assert_eq!(crate::change_name(pacer.fail(), before), "slower");
    let before = pacer.rate();
    assert_eq!(crate::change_name(pacer.fail(), before), "same");
    assert!(matches!(crate::pacer("{"), Err(ApiError::PaceJson(_))));
    assert!(matches!(
        crate::pacer(r#"{"start": 2, "target": 1, "step": 0.5, "slowest": 0.5, "passes": 1}"#),
        Err(ApiError::Pace(urg_gameplay::practice::PaceError::OutOfOrder))
    ));
}

#[test]
fn veils_are_named_and_their_ends_can_move() {
    assert_eq!(
        crate::veil("hidden", None, None).expect("a veil"),
        urg_playback::Veil::HIDDEN
    );
    let moved = crate::veil("fade_in", Some(0.0), Some(0.5)).expect("a veil");
    assert_eq!(moved.opacity(0.25), 0.5);
    assert_eq!(crate::veil("sudden", None, Some(0.9)).expect("a veil").to, 0.9);
    assert_eq!(
        crate::veil("fade_out", None, None).expect("a veil"),
        urg_playback::Veil::FADE_OUT
    );
    assert!(matches!(
        crate::veil("flashlight", None, None),
        Err(ApiError::UnknownVeil(_))
    ));
}

#[test]
fn goals_are_checked_against_the_run() {
    let judgments = [(urg_gameplay::challenge::Tier::Perfect, 1.0)];
    let met = crate::check_goals(
        r#"[{"kind": "full_combo"}, {"kind": "all_critical"}, {"kind": "score", "at_least": 50}]"#,
        &judgments,
        60.0,
    )
    .expect("goals");
    assert_eq!(met, [true, false, true]);
    assert!(matches!(
        crate::check_goals("{", &judgments, 0.0),
        Err(ApiError::Goals(_))
    ));
}

#[test]
fn suggestions_turn_into_json_or_null() {
    assert_eq!(crate::suggestion_json(None), "null");
    let suggestion = urg_gameplay::calibration::from_offsets([0.02, 0.04]);
    let json: serde_json::Value = serde_json::from_str(&crate::suggestion_json(suggestion)).expect("JSON");
    assert_eq!(json["count"], 2);
    assert!((json["offset"].as_f64().expect("an offset") - 0.03).abs() < 1e-9);
    assert!((json["spread"].as_f64().expect("a spread") - 0.01).abs() < 1e-9);
}

#[test]
fn resume_phases_turn_into_json() {
    let resume = urg_playback::ResumeRules {
        rewind: 2.0,
        countdown: 1.0,
    }
    .resume(10.0, 1.0, 0.0)
    .expect("a resume");
    let phase = |elapsed| serde_json::from_str::<serde_json::Value>(&crate::phase_json(resume.phase(elapsed)));
    assert_eq!(
        phase(0.0).expect("JSON"),
        serde_json::json!({"phase": "countdown", "position": 8.0, "left": 3.0})
    );
    assert_eq!(
        phase(2.0).expect("JSON"),
        serde_json::json!({"phase": "replay", "position": 9.0, "left": 1.0})
    );
    assert_eq!(
        phase(3.0).expect("JSON"),
        serde_json::json!({"phase": "judging", "position": 10.0, "left": null})
    );
}

#[test]
fn converted_slides_are_graded_from_their_check_points() {
    let ring = Chart::read(b"&first=0\n&inote_5=(120){4}1-5[4:1],E\n", None).expect("the chart reads");
    let (lines, report) = ring.convert(Target::Lines, &Options::default()).expect("it converts");
    let paths = lines.slide_points(&report, None).expect("the first chart");
    assert_eq!(paths.len(), 1);
    assert!(matches!(
        lines.slide_points(&report, Some("none")),
        Err(ApiError::UnknownChart(_))
    ));
    let points = serde_json::to_string(&paths[0].points).expect("JSON");
    let mut judge = lines.key_judge(None, 1.0, None, None, None).expect("a judge");
    assert_eq!(
        crate::slide_grade(judge.judgments(), &points).expect("check points"),
        None
    );
    judge.finish();
    assert_eq!(
        crate::slide_grade(judge.judgments(), &points).expect("check points"),
        Some("miss")
    );
    assert!(matches!(
        crate::slide_grade(judge.judgments(), "{"),
        Err(ApiError::CheckPoints(_))
    ));
    assert_eq!(
        crate::slide_share(judge.judgments(), &points, 2).expect("check points"),
        Some(0.0)
    );
    assert!(matches!(
        crate::slide_share(judge.judgments(), "[", 1),
        Err(ApiError::CheckPoints(_))
    ));

    let plan = serde_json::to_string(&lines.score_plan(&report, None).expect("the first chart")).expect("JSON");
    let missed = crate::source_score(&ring, judge.judgments(), &plan, None).expect("a score");
    assert_eq!((missed.unplayed, missed.score.achievement), (0, 0.0));
    assert_eq!(missed.score.max_dx_score, 6);
    let mixed = crate::source_score(&ring, judge.judgments(), &plan, Some(2)).expect("a score");
    assert_eq!(mixed.score.counts["miss"] as usize, 1 + paths[0].points.len());
    assert!(matches!(
        crate::source_score(&ring, judge.judgments(), "{", None),
        Err(ApiError::ScorePlan(_))
    ));
    let other = plan.replacen(
        &format!("\"{}\"", lines.chart(None).expect("a chart").id),
        "\"none\"",
        1,
    );
    assert!(matches!(
        crate::source_score(&ring, judge.judgments(), &other, None),
        Err(ApiError::UnknownChart(_))
    ));

    // Auto play's touches on the converted chart hit every check point, so the source scores in full.
    let auto = lines
        .touch_judge(None, 1.0, None)
        .expect("a judge")
        .auto_touches()
        .expect("complete replay");
    let mut touched = lines.touch_judge(None, 1.0, None).expect("a judge");
    urg_gameplay::replay::play_touches(&mut touched, &auto).expect("the touches play");
    touched.finish();
    assert_eq!(
        crate::slide_grade(touched.judgments(), &points).expect("check points"),
        Some("critical_perfect")
    );
    let full = crate::source_score(&ring, touched.judgments(), &plan, None).expect("a score");
    assert_eq!(full.score.dx_score, full.score.max_dx_score);
}

#[test]
fn a_ring_play_is_scored_against_its_source_lines() {
    let lines = Chart::read(RPE, None).expect("the chart reads");
    let (ring, report) = lines.convert(Target::Ring, &Options::default()).expect("it converts");
    let plan = serde_json::to_string(&ring.score_plan(&report, None).expect("the first chart")).expect("JSON");
    let mut judge = ring
        .ring_judge(None, 1.0, "auto", "auto", RingRules::default())
        .expect("a judge");
    judge.finish();
    let missed = crate::line_source_score(&lines, &judge, &plan).expect("a score");
    let judged = lines
        .chart(None)
        .expect("a chart")
        .lines
        .iter()
        .flat_map(|lines| &lines.lines)
        .flat_map(|line| &line.notes)
        .filter(|note| !note.is_fake)
        .count();
    assert_eq!(missed.score.miss + missed.unplayed, judged);
    assert!(missed.score.miss > 0);
    assert_eq!(missed.score.score, 0);
    assert!(matches!(
        crate::line_source_score(&lines, &judge, "{"),
        Err(ApiError::ScorePlan(_))
    ));
    let mut other: serde_json::Value = serde_json::from_str(&plan).expect("JSON");
    other["chart"] = "none".into();
    let other = other.to_string();
    assert!(matches!(
        crate::line_source_score(&lines, &judge, &other),
        Err(ApiError::UnknownChart(_))
    ));

    // Auto play misses nothing, so every source note it made is a Perfect.
    let mut auto = ring
        .ring_judge(None, 1.0, "auto", "auto", RingRules::default())
        .expect("a judge");
    let inputs = serde_json::to_string(&auto.auto_inputs()).expect("JSON");
    crate::play_inputs(&mut auto, &inputs).expect("the inputs play");
    auto.finish();
    let played = crate::line_source_score(&lines, &auto, &plan).expect("a score");
    assert_eq!(played.score.perfect + played.unplayed, judged);
    assert_eq!(played.score.miss, 0);
}

#[test]
fn bookmarks_round_trip_through_json() {
    let marks = crate::bookmarks_from_json(r#"[{"position": 3, "label": "b"}, {"position": 1}]"#).expect("bookmarks");
    assert_eq!(
        crate::bookmarks_json(marks.list()),
        r#"[{"position":1.0,"label":""},{"position":3.0,"label":"b"}]"#
    );
    assert!(matches!(crate::bookmarks_from_json("{"), Err(ApiError::Bookmarks(_))));
    assert!(matches!(
        crate::bookmarks_from_json(r#"[{"position": 1e999}]"#),
        Err(ApiError::Bookmarks(_) | ApiError::Playback(_))
    ));
}

#[test]
fn mods_are_checked_from_json() {
    let checked = crate::check_mods(r#"[{"mod": "hidden"}, {"mod": "fade_out"}, {"mod": "auto_play"}]"#).expect("mods");
    assert_eq!(checked.conflicts.len(), 1);
    assert_eq!(checked.blockers, [2]);
    assert!(!checked.counts_for_best);
    assert!(checked.auto_kinds.is_none() && !checked.plays_slides);
    let pilot = crate::check_mods(r#"[{"mod": "auto_pilot"}]"#).expect("auto pilot");
    assert!(pilot.auto_kinds.drag && pilot.auto_kinds.flick && !pilot.auto_kinds.tap);
    assert!(pilot.plays_slides && !pilot.plays_touches);
    assert!(matches!(
        crate::check_mods(r#"[{"mod": "flashlight"}]"#),
        Err(ApiError::Mods(_))
    ));
    assert!(matches!(
        crate::check_mods(r#"[{"mod": "rate", "rate": -1}]"#),
        Err(ApiError::ModSettings(_))
    ));
}

#[test]
fn library_cards_search_and_pick() {
    let chart = Chart::read(b"&title=Song\n&lv_5=13.7\n&inote_5=(120){4}1,E\n", None).expect("the chart reads");
    let card = chart.library_card("pack", 9);
    assert_eq!(
        (card.title.as_str(), card.format.as_str(), card.added_at),
        ("Song", "simai", 9)
    );
    assert_eq!(card.levels[0].constant, Some(13.7));
    let cards = serde_json::to_string(&[card]).unwrap();
    let mut history = urg_gameplay::history::History::new();
    let unplayed = crate::search_library(&cards, r#"{"goal": "unplayed"}"#, &history).unwrap();
    assert_eq!(unplayed.len(), 1);
    history.add(urg_gameplay::history::Record {
        played_at: 1,
        chart: chart.document().charts[0].content_hash(),
        playfield: urg_gameplay::history::Playfield::Ring,
        system: urg_gameplay::history::System::Achievement,
        score: 90.0,
        full_combo: false,
        all_perfect: false,
        cleared: true,
        mods: Vec::new(),
        source: None,
    });
    assert!(
        crate::search_library(&cards, r#"{"goal": "unplayed"}"#, &history)
            .unwrap()
            .is_empty()
    );
    let hits = serde_json::to_string(&unplayed).unwrap();
    assert_eq!(crate::pick_card(&hits, 4).unwrap(), Some(unplayed[0].clone()));
    assert_eq!(crate::pick_card("[]", 4).unwrap(), None);
    let error = crate::search_library("{}", "{}", &history).unwrap_err();
    assert!(error.to_string().starts_with("invalid library data"));
    assert!(matches!(
        crate::search_library(&cards, r#"{"sort": "nope"}"#, &history),
        Err(ApiError::Library(_))
    ));
}

#[test]
fn key_bindings_come_from_presets_or_json() {
    assert_eq!(
        crate::key_bindings("ring_letters").unwrap(),
        urg_input::Bindings::ring_letters()
    );
    assert_eq!(
        crate::key_bindings("ring_numpad").unwrap(),
        urg_input::Bindings::ring_numpad()
    );
    assert_eq!(
        crate::key_bindings("full_screen").unwrap(),
        urg_input::Bindings::full_screen()
    );
    assert_eq!(crate::key_bindings(" zones:4 ").unwrap(), urg_input::Bindings::zones(4));
    let saved = serde_json::to_string(&urg_input::Bindings::zones(3)).unwrap();
    assert_eq!(crate::key_bindings(&saved).unwrap(), urg_input::Bindings::zones(3));
    for wrong in ["zones:0", "zones:10", "zones:x", "piano", "[1]"] {
        let error = crate::key_bindings(wrong).unwrap_err();
        assert!(error.to_string().starts_with("invalid key bindings"), "{wrong}");
    }
}

#[test]
fn cleanup_takes_a_policy_or_a_default() {
    let files = r#"[
        {"key": "a", "chart": "x", "kind": "video", "played_at": 1, "bytes": 5},
        {"key": "b", "chart": "x", "kind": "video", "played_at": 2, "bytes": 5},
        {"key": "c", "chart": "x", "kind": "video", "played_at": 3, "bytes": 5, "is_best": true}
    ]"#;
    assert!(crate::plan_cleanup(files, r#""replay""#, 0).unwrap().is_empty());
    assert!(crate::plan_cleanup(files, r#""video""#, 0).unwrap().is_empty());
    let policy = r#"{"keep_latest": 1, "max_age": null, "max_bytes": null, "keep_bests": true}"#;
    assert_eq!(crate::plan_cleanup(files, policy, 0).unwrap(), ["a"]);
    let error = crate::plan_cleanup(files, "{}", 0).unwrap_err();
    assert!(error.to_string().starts_with("invalid cleanup data"));
    assert!(matches!(
        crate::plan_cleanup("{}", r#""video""#, 0),
        Err(ApiError::Cleanup(_))
    ));
}

#[test]
fn backups_plan_and_restore_through_json() {
    let files = r#"[{"path": "scores.json", "category": "scores", "hash": "a", "bytes": 3}]"#;
    let full = crate::plan_backup("one", 1, files, r#"["scores"]"#, "[]").unwrap();
    assert_eq!(full.copy, ["scores.json"]);
    let chain = serde_json::to_string(&[full.manifest]).unwrap();
    let steps = crate::plan_restore(&chain, r#"["scores"]"#, "[]").unwrap();
    assert_eq!(steps[0].backup, "one");
    assert!(crate::plan_restore(&chain, r#"["settings"]"#, "[]").unwrap().is_empty());
    assert!(matches!(
        crate::plan_backup("one", 1, files, r#"["nope"]"#, "[]"),
        Err(ApiError::BackupData(_))
    ));
    let error = crate::plan_restore("[]", "[]", "[]").unwrap_err();
    assert!(matches!(error, ApiError::Backup(_)));
    assert_eq!(error.to_string(), "there are no backups to restore from");
}

#[test]
fn history_errors_are_history_errors() {
    let error = serde_json::from_str::<urg_gameplay::history::Record>("{}").map_err(ApiError::History);
    assert!(error.is_err_and(|error| error.to_string().starts_with("invalid play history")));
}

#[test]
fn stress_charts_take_only_the_settings_they_change() {
    let chart = Chart::stress(r#"{"seconds": 2, "notes_per_second": 8, "chord": 2}"#).unwrap();
    assert_eq!(chart.document().charts[0].ring.as_ref().unwrap().notes.len(), 16);
    assert!(matches!(Chart::stress(r#"{"chord": 9}"#), Err(ApiError::Stress(_))));
    assert!(matches!(
        Chart::stress(r#"{"chord": "two"}"#),
        Err(ApiError::StressData(_))
    ));
}

#[test]
fn benchmarks_compare_figure_by_figure() {
    let before = r#"{"scene": "s", "device": "d", "version": "1",
        "metrics": [{"name": "average_fps", "value": 60, "unit": "fps", "higher_is_better": true}]}"#;
    let after = r#"{"scene": "s", "device": "d", "version": "2", "settings": {"quality": "low"},
        "metrics": [{"name": "average_fps", "value": 90, "unit": "fps", "higher_is_better": true}]}"#;
    let comparison = crate::compare_benchmarks(before, after).unwrap();
    assert_eq!(comparison.changes[0].verdict, urg_playback::benchmark::Verdict::Better);
    assert_eq!(comparison.settings[0].name, "quality");
    assert!(matches!(
        crate::compare_benchmarks("{}", after),
        Err(ApiError::Benchmark(_))
    ));
}

#[test]
fn launch_records_read_back_and_name_items() {
    let mut launches = crate::launches(None).unwrap();
    launches.start(0, "1", None);
    let saved = serde_json::to_string(&launches).unwrap();
    let mut launches = crate::launches(Some(&saved)).unwrap();
    assert!(launches.start(1, "1", None).failed_to_start);
    assert_eq!(
        crate::safe_mode_item("skin", "neon").unwrap().kind,
        urg_storage::launch::ItemKind::Skin
    );
    assert!(matches!(
        crate::safe_mode_item("theme", "x"),
        Err(ApiError::Launches(_))
    ));
    assert!(matches!(crate::launches(Some("5")), Err(ApiError::Launches(_))));
}

#[test]
fn logs_are_filtered_redacted_and_cleaned_up() {
    let entries = r#"[{"at": 0, "level": "error", "module": "audio", "message": "lost"},
        {"at": 1, "level": "debug", "module": "audio", "message": "buffer"}]"#;
    assert_eq!(crate::filter_log(entries, r#"{"level": "info"}"#).unwrap(), [0]);
    assert!(matches!(
        crate::filter_log(entries, r#"{"level": "loud"}"#),
        Err(ApiError::Log(_))
    ));
    let redacted = crate::redact_log("Mira at /home/mira", r#"[{"text": "Mira", "label": "account"}]"#).unwrap();
    assert_eq!(redacted, "<account> at /home/<user>");
    let files = r#"[{"name": "a.log", "kind": "log", "created_at": 0, "bytes": 1}]"#;
    assert_eq!(
        crate::plan_log_cleanup(files, 15 * 24 * 3_600_000, None).unwrap(),
        ["a.log"]
    );
    assert!(
        crate::plan_log_cleanup(files, 15 * 24 * 3_600_000, Some(r#"{"log_age": null}"#))
            .unwrap()
            .is_empty()
    );
}

#[test]
fn plan_fallbacks_falls_back_to_webgl() {
    let device = r#"{"renderers": ["webgl2"], "audio_backends": ["web_audio"]}"#;
    let plan = crate::plan_fallbacks(device, r#"{"renderer": "webgpu"}"#).unwrap();
    assert_eq!(plan.renderer, Some(urg_platform::fallback::Renderer::WebGl2));
    assert_eq!(plan.measures.len(), 1);
    assert!(crate::plan_fallbacks("5", "{}").is_err());
}

#[test]
fn preview_report_redacts_and_removes_parts() {
    let report = r#"{"id": "r", "kind": "crash", "created_at": 0, "version": "1", "stack": "at /Users/kim/a.rs",
        "environment": {"gpu": "X", "os": "macOS"}, "description": "Kim saw it"}"#;
    let hidden = r#"[{"text": "Kim", "label": "account"}]"#;
    let preview = crate::preview_report(report, Some(hidden), Some(r#"[{"environment": "gpu"}]"#)).unwrap();
    assert_eq!(preview.stack.as_deref(), Some("at /Users/<user>/a.rs"));
    assert_eq!(preview.description, "<account> saw it");
    assert_eq!(preview.environment.keys().collect::<Vec<_>>(), ["os"]);
    assert!(crate::preview_report(report, None, None).is_ok());
    assert!(crate::preview_report(report, None, Some("[\"everything\"]")).is_err());
}

#[test]
fn background_responses_take_names_and_settings() {
    let play = crate::respond_to_leaving("play", "minimized", None).unwrap();
    assert!(play.pause);
    let menu = crate::respond_to_leaving("menu", "locked", Some(r#"{"frame_rate": null}"#)).unwrap();
    assert_eq!(menu.rendering, urg_platform::background::Rendering::Stopped);
    assert!(crate::respond_to_interruption("editor", "call").unwrap().save_project);
    assert!(crate::respond_to_leaving("lobby", "locked", None).is_err());
    assert!(crate::respond_to_interruption("play", "storm").is_err());
}

#[test]
fn cache_helpers_take_entries_as_json() {
    let entries = r#"[
        {"key": "cover", "category": "cover", "bytes": 10, "last_used": 0, "is_derived": true,
         "made_from": {"chart:a": "h0"}},
        {"key": "chart", "category": "chart", "bytes": 50, "last_used": 900000}
    ]"#;
    assert_eq!(crate::release_cache(entries, 900_000, None).unwrap(), ["cover"]);
    assert_eq!(
        crate::release_cache(entries, 900_000, Some(r#"{"bytes": 20, "idle": null}"#)).unwrap(),
        ["cover", "chart"]
    );
    assert_eq!(crate::stale_cache(entries, r#"{"chart:a": "h1"}"#).unwrap(), ["cover"]);
    assert_eq!(crate::cache_usage(entries).unwrap()["cover"].clearable_bytes, 10);
    assert_eq!(crate::clear_cache(entries, "[]").unwrap(), ["cover"]);
    assert!(crate::clear_cache("{}", "[]").is_err());
}

#[test]
fn statistics_need_a_yes_and_allowed_keys() {
    assert!(!crate::statistics_allowed(None, false).unwrap());
    let consent = crate::answer_statistics_prompt(None, Some(true), 7).unwrap();
    let saved = serde_json::to_string(&consent).unwrap();
    assert!(crate::statistics_allowed(Some(&saved), false).unwrap());
    assert!(!crate::statistics_allowed(Some(&saved), true).unwrap());
    assert!(crate::check_statistics(r#"{"os": "web", "counts": {"format.simai": 2}}"#).is_ok());
    assert!(matches!(
        crate::check_statistics(r#"{"counts": {"song.title": 1}}"#),
        Err(crate::ApiError::Statistics(_))
    ));
    assert!(crate::statistics_allowed(Some("5"), false).is_err());
}

#[test]
fn directories_lay_out_from_json() {
    let defaults = r#"{"directories": {"data": "/d", "cache": "/c", "recordings": "/r", "backups": "/b"}}"#;
    let old = crate::directory_layout(defaults, None, None).unwrap();
    assert_eq!(old.directories[&urg_storage::dirs::Kind::Cache], "/c");
    let new = crate::directory_layout(defaults, Some(r#"{"is_portable": true}"#), Some("/opt/urg")).unwrap();
    let moves = crate::directory_moves(
        &serde_json::to_string(&old).unwrap(),
        &serde_json::to_string(&new).unwrap(),
    );
    assert_eq!(moves.unwrap().len(), 3);
    assert!(matches!(
        crate::directory_layout(defaults, Some(r#"{"is_portable": true}"#), None),
        Err(crate::ApiError::Directories(_))
    ));
    assert!(matches!(
        crate::directory_layout("[]", None, None),
        Err(crate::ApiError::DirectoryData(_))
    ));
    assert!(crate::directory_moves("{}", "{}").is_err());
}

#[test]
fn audio_policy_reads_json() {
    use urg_audio::loading::Strategy;
    let song = r#"{"seconds": 120, "sample_rate": 48000, "channels": 2}"#;
    assert_eq!(crate::audio_loading("play", song, None).unwrap(), Strategy::Stream);
    assert_eq!(crate::audio_loading("practice", song, None).unwrap(), Strategy::Chunks);
    assert!(matches!(
        crate::audio_loading("radio", song, None),
        Err(crate::ApiError::Audio(_))
    ));
    assert_eq!(crate::audio_chunks(song, 10.0, 15.0, 1.0, None).unwrap(), Some([4, 8]));
    assert_eq!(crate::audio_chunks(song, 15.0, 10.0, 0.0, None).unwrap(), None);
    let processing = crate::audio_processing(r#"{"rate": 0.5, "pitch": {"mode": "follow_speed"}}"#).unwrap();
    assert!(!processing.needs_stretching);
    assert!(matches!(
        crate::audio_processing(r#"{"rate": 8}"#),
        Err(crate::ApiError::Speed(_))
    ));
    assert_eq!(crate::audio_cache_key(r#"{"rate": 1}"#).unwrap(), None);
    assert!(crate::audio_cache_key("[]").is_err());
}

#[test]
fn videos_follow_the_song_clock() {
    use urg_video::sync::{Action, Frame};
    let clip = r#"{"start": 2, "duration": 5, "loops": true}"#;
    assert_eq!(crate::video_frame_at(clip, 8.0).unwrap(), Frame::At(1.0));
    assert_eq!(crate::video_frame_at(clip, 1.0).unwrap(), Frame::Before);
    assert!(matches!(
        crate::video_frame_at("{}", 1.0),
        Err(crate::ApiError::Video(_))
    ));
    assert_eq!(crate::video_action(1.0, 1.0, 0.04, None).unwrap(), Action::Show);
    assert_eq!(
        crate::video_action(1.0, 3.0, 0.04, Some(r#"{"seek_after": 5}"#)).unwrap(),
        Action::Drop
    );
    assert!(crate::video_action(1.0, 1.0, 0.04, Some("[]")).is_err());
}

#[test]
fn library_views_draw_and_restore() {
    let viewport = r#"{"width": 800, "height": 600, "scroll": 0}"#;
    let shown = crate::library_window(1000, r#"{"view": "grid"}"#, viewport, None).unwrap();
    assert_eq!((shown.per_row, shown.end), (4, 20));
    let sizes = r#"{"row_height": 100, "cell_width": 0}"#;
    let back = crate::restore_library_place(r#"{"scroll": 50}"#, Some(20), 100, "{}", viewport, Some(sizes)).unwrap();
    assert_eq!(back.scroll, 1500.0);
    assert!(matches!(
        crate::library_window(1, "5", viewport, None),
        Err(ApiError::Browse(_))
    ));
}

#[test]
fn copied_notes_paste_as_one_step() {
    let mut chart = Chart::read(SIMAI, None).expect("the Simai sample reads");
    let notes: Vec<_> = chart.chart(None).unwrap().ring.as_ref().unwrap().notes[..2]
        .iter()
        .map(|note| note.id)
        .collect();
    let selection = urg_editor::clipboard::Selection {
        ring_notes: notes,
        ..Default::default()
    };
    let clip = chart.copy(None, &selection).unwrap();
    let before = chart.chart(None).unwrap().ring.as_ref().unwrap().notes.len();
    let ids = chart
        .paste("Paste", None, &clip, None, urg_core::Rational::from(400))
        .unwrap();
    assert_eq!(ids.len(), 2);
    assert_eq!(
        chart.chart(None).unwrap().ring.as_ref().unwrap().notes.len(),
        before + 2
    );
    assert!(matches!(
        chart.paste("Paste", None, &clip, None, urg_core::Rational::from(-100_000)),
        Err(ApiError::Clip(urg_editor::clipboard::ClipError::BeforeStart))
    ));
    assert!(matches!(
        chart.copy(Some("none"), &selection),
        Err(ApiError::UnknownChart(_))
    ));
}

#[test]
fn other_difficulties_overlay_the_chart() {
    let chart = Chart::read(SIMAI, None).expect("the Simai sample reads");
    let id = chart.chart(None).unwrap().id.clone();
    let notes = chart.chart(None).unwrap().ring.as_ref().unwrap().notes.len();
    let layers = chart
        .overlay(
            None,
            &[&id],
            urg_core::Rational::ZERO,
            urg_core::Rational::from(100_000),
        )
        .unwrap();
    assert_eq!(layers[0].notes.len(), notes);
    assert!(layers[0].same_music);
    assert!(matches!(
        chart.overlay(None, &["none"], urg_core::Rational::ZERO, urg_core::Rational::ONE),
        Err(ApiError::Overlay(urg_editor::overlay::OverlayError::UnknownChart(_)))
    ));
}

#[test]
fn leaving_a_preview_drops_what_is_gone() {
    use urg_editor::clipboard::Selection;
    use urg_editor::workbench::{Mode, Start, View};
    let chart = Chart::read(SIMAI, None).expect("the Simai sample reads");
    let first = chart.chart(None).unwrap();
    let kept = first.ring.as_ref().unwrap().notes[0].id;
    let view = View {
        chart: Some(first.id.clone()),
        selection: Selection {
            ring_notes: vec![kept, urg_urc::ObjectId(9999)],
            ..Default::default()
        },
        cursor: 1.0,
        zoom: 1.0,
    };
    let restored = chart.leave_preview(view.preview(Mode::Playback, Start::Cursor).unwrap());
    assert_eq!(restored.view.selection.ring_notes, vec![kept]);
    assert_eq!(restored.dropped.ring_notes, vec![urg_urc::ObjectId(9999)]);
}

#[test]
fn versions_compare_by_object_id() {
    use urg_editor::compare::{Change, Item};
    let mut document = urg_urc::Document::new();
    document
        .charts
        .push(urg_urc::Chart::new("master", urg_core::Rational::from(120)));
    let older = String::from_utf8(urg_urc::package::document_to_json(&document).unwrap()).unwrap();
    document.charts[0].designer = "Someone".into();
    let newer = String::from_utf8(urg_urc::package::document_to_json(&document).unwrap()).unwrap();
    let changes = crate::compare_versions(&older, &newer).unwrap();
    assert_eq!(changes.differences[0].item, Item::Chart { chart: "master".into() });
    assert_eq!(
        changes.differences[0].change,
        Change::Modified {
            fields: vec!["designer".into()]
        }
    );
    assert_eq!(changes.counts.modified, 1);
    assert!(matches!(
        crate::compare_versions("5", &newer),
        Err(crate::ApiError::Package(_))
    ));
}

#[test]
fn synced_notes_keep_adjustments() {
    use urg_editor::sync::Outcome;
    let link = r#"{"attributes": {"beat": {"synced": 8, "value": 8}, "path": {"synced": "arc", "value": "custom"}}}"#;
    let synced = crate::sync_note(link, r#"{"beat": 7, "path": "line"}"#).unwrap();
    assert_eq!(synced.outcomes["beat"], Outcome::Updated);
    assert!(matches!(synced.outcomes["path"], Outcome::Conflict { .. }));
    let link = serde_json::to_string(&synced.link).unwrap();
    let kept = crate::resolve_note(&link, "path", r#""line""#, "keep_manual").unwrap();
    assert_eq!(kept.attributes["path"].synced, "line");
    assert_eq!(
        crate::resolve_note(&link, "path", "", "restore").unwrap().manual(),
        Vec::<&str>::new()
    );
    assert!(matches!(
        crate::resolve_note(&link, "path", "1", "merge"),
        Err(crate::ApiError::Sync(_))
    ));
}

#[test]
fn the_start_page_follows_the_setting() {
    use urg_platform::start::{Page, Start};
    assert_eq!(
        crate::start_page("last", r#"{"last": "tools"}"#).unwrap(),
        Start::Page(Page::Tools)
    );
    let welcome = crate::start_page("library", r#"{"is_first_launch": true, "is_library_empty": true}"#).unwrap();
    assert!(matches!(welcome, Start::Welcome(entries) if entries.len() == 4));
    assert!(matches!(
        crate::start_page("title", "{}"),
        Err(crate::ApiError::Start(_))
    ));
}

#[test]
fn library_removal_keeps_the_original() {
    let entry = r#"{"id": "a", "mode": "managed", "path": "/urg/a", "original": "/downloads/a.zip"}"#;
    let plan = crate::plan_removal(entry, "delete").unwrap();
    assert_eq!(
        (plan.delete, plan.keep),
        (vec!["/urg/a".to_owned()], vec!["/downloads/a.zip".to_owned()])
    );
    assert!(matches!(
        crate::plan_removal(entry, "trash"),
        Err(crate::ApiError::Removal(_))
    ));
}

#[test]
fn focus_moves_between_controls() {
    let controls = r#"[{"id": "a", "rect": {"x": 0, "y": 0, "width": 10, "height": 10}},
        {"id": "b", "rect": {"x": 20, "y": 0, "width": 10, "height": 10}}]"#;
    assert_eq!(crate::focus_step(controls, "a", "right").unwrap().as_deref(), Some("b"));
    assert_eq!(crate::focus_step(controls, "a", "left").unwrap(), None);
    assert_eq!(crate::tab_order(controls).unwrap(), ["a", "b"]);
    assert!(matches!(
        crate::focus_step(controls, "a", "back"),
        Err(crate::ApiError::Focus(_))
    ));
    let problems = serde_json::to_value(crate::check_controls(controls).unwrap()).unwrap();
    assert_eq!(problems[0], serde_json::json!({"problem": "no_role", "id": "a"}));
    assert_eq!(problems.as_array().unwrap().len(), 6);
}

#[test]
fn interface_languages_follow_the_system() {
    let result = crate::choose_language(None, r#"["zh-HK", "en"]"#, r#"["zh-Hans", "zh-Hant", "en"]"#).unwrap();
    assert_eq!(result.language, "zh-Hant");
    assert_eq!(result.fallbacks, ["zh-Hans", "en"]);
    assert_eq!(
        crate::choose_language(Some("en"), "[]", r#"["zh-Hans", "en"]"#)
            .unwrap()
            .language,
        "en"
    );
    assert!(matches!(
        crate::choose_language(None, "{}", "[]"),
        Err(crate::ApiError::Languages(_))
    ));
}

#[test]
fn accessibility_settings_resolve_their_effects() {
    use urg_platform::accessibility::{Effect, Problem};
    let result = crate::accessibility(
        r#"{"comfort": {"reduce_stimulation": true, "exceptions": {"particles": true}}, "display": {"text_scale": 9}}"#,
    )
    .unwrap();
    assert!(result.effects[&Effect::Particles] && !result.effects[&Effect::Flashes]);
    assert_eq!(result.problems, [Problem::TextScale]);
    assert!(matches!(
        crate::accessibility("5"),
        Err(crate::ApiError::Accessibility(_))
    ));
}

#[test]
fn note_colors_stay_apart() {
    let ring = serde_json::to_string(&crate::note_palette("ring").unwrap()).unwrap();
    assert_eq!(crate::check_note_colors(&ring, "#000000").unwrap(), []);
    let problems = crate::check_note_colors(r##"{"tap": "#101010"}"##, "#000000").unwrap();
    assert!(matches!(
        &problems[..],
        [urg_resources::colors::Problem::LowContrast { .. }]
    ));
    assert!(matches!(
        crate::note_palette("square"),
        Err(crate::ApiError::NoteColors(_))
    ));
    assert!(crate::check_note_colors("{}", "black").is_err());
    assert!(crate::check_note_colors("[]", "#000000").is_err());
}

#[test]
fn shortcuts_are_checked_against_the_play_keys() {
    assert_eq!(crate::check_shortcuts(None, "ring_letters").unwrap(), []);
    let mine = r#"[{"scene": "play", "trigger": {"device": "keyboard", "code": "Escape"}, "command": "pause"}]"#;
    let problems = crate::check_shortcuts(Some(mine), "full_screen").unwrap();
    assert_eq!(
        problems.last(),
        Some(&urg_input::shortcuts::Problem::TakenByPlay { code: "Escape".into() })
    );
    assert!(matches!(
        crate::check_shortcuts(Some("{}"), "full_screen"),
        Err(crate::ApiError::Shortcuts(_))
    ));
}

#[test]
fn embedded_players_read_their_attributes() {
    let embed = crate::embed_options(r#"{"src": "a.urc", "rate": "2", "autoplay": "", "muted": ""}"#).unwrap();
    let options = embed.options.unwrap();
    assert_eq!(options.rate, 2.0);
    assert!(options.autoplay && options.muted && !options.controls);
    assert!(matches!(
        crate::embed_options(r#"{"start": 1}"#),
        Err(crate::ApiError::Embed(_))
    ));
}

#[test]
fn plugins_load_after_their_dependencies() {
    let installed = r#"[
        {"manifest": {"id": "extra", "name": "Extra", "version": "1.0.0", "dependencies": {"base": "^1"}},
         "is_enabled": true},
        {"manifest": {"id": "base", "name": "Base", "version": "1.2.0"}, "is_enabled": true},
        {"manifest": {"id": "net", "name": "Net", "version": "1.0.0", "permissions": ["network"]}, "is_enabled": true}
    ]"#;
    let order = crate::plugin_load_order(installed, None).unwrap();
    assert_eq!(order.load, ["base", "extra"]);
    assert!(matches!(&order.issues[..], [urg_plugin::Issue::Ungranted { plugin, .. }] if plugin == "net"));
    assert!(matches!(
        crate::plugin_load_order("{}", None),
        Err(crate::ApiError::Plugin(_))
    ));
    assert!(matches!(
        crate::plugin_load_order("[]", Some("one")),
        Err(crate::ApiError::PluginApi(_))
    ));
    let releases = r#"[{"version": "1.3.0"}, {"version": "2.0.0", "api": "^9"}]"#;
    assert_eq!(
        crate::plugin_update("base", installed, releases, None).unwrap(),
        urg_plugin::versions::Update::Available {
            version: urg_plugin::Version::new(1, 3, 0),
            is_breaking: false,
            breaks: vec![]
        }
    );
    assert!(matches!(
        crate::plugin_update("base", installed, "{}", None),
        Err(crate::ApiError::Plugin(_))
    ));
}

#[test]
fn audio_outputs_keep_their_profiles() {
    let outputs = r#"[{"id": "speakers", "is_system_default": true}, {"id": "phones"}]"#;
    let settings = r#"{"preferred": "phones", "profiles": {"phones": {"audio_offset": 0.2, "is_exclusive": true}}}"#;
    let chosen = crate::select_audio_output(Some(settings), outputs).unwrap().unwrap();
    assert_eq!(chosen.id, "phones");
    assert_eq!(chosen.profile.audio_offset, 0.2);
    assert_eq!(chosen.dropped, [urg_audio::devices::Dropped::Exclusive]);
    assert_eq!(crate::select_audio_output(None, "[]").unwrap(), None);
    assert!(matches!(
        crate::select_audio_output(None, "{}"),
        Err(crate::ApiError::Audio(_))
    ));
    assert_eq!(crate::check_audio_profile("{}").unwrap().max_voices, 64);
    assert!(matches!(
        crate::check_audio_profile(r#"{"max_voices": 0}"#),
        Err(crate::ApiError::AudioProfile(_))
    ));
}

#[test]
fn skins_resolve_from_json() {
    use urg_resources::skin::{Component, Source};
    let packs = r#"{"blue": {"provides": ["notes", "hud"]}}"#;
    let preset = r#"{"components": {"notes": "blue", "hud": "blue"}}"#;
    let choices = crate::resolve_skin(r#"["notes"]"#, Some(preset), packs, None).unwrap();
    assert_eq!(choices[&Component::Notes].source, Source::Chart);
    assert_eq!(choices[&Component::Hud].source, Source::Player);
    let choices = crate::resolve_skin(r#"["notes"]"#, Some(preset), packs, Some(r#"{"prefer": "player"}"#)).unwrap();
    assert_eq!(choices[&Component::Notes].pack.as_deref(), Some("blue"));
    assert!(matches!(
        crate::resolve_skin(r#"["capes"]"#, None, "{}", None),
        Err(crate::ApiError::Skin(_))
    ));
    let assignments = r#"{"global": "g", "charts": {"song": "s"}}"#;
    assert_eq!(
        crate::skin_preset_for(assignments, Some("song"), "ring")
            .unwrap()
            .as_deref(),
        Some("s")
    );
    assert_eq!(
        crate::skin_preset_for(assignments, None, "ring").unwrap().as_deref(),
        Some("g")
    );
    assert_eq!(crate::skin_preset_for("{}", None, "ring").unwrap(), None);
    assert!(crate::skin_preset_for("5", None, "ring").is_err());
}

#[test]
fn feedback_keeps_personal_attachments_private() {
    let mut draft = crate::new_feedback_draft("bug", 3).unwrap();
    assert!(matches!(
        crate::check_feedback(&serde_json::to_string(&draft).unwrap()),
        Err(crate::ApiError::Feedback(_))
    ));
    draft.title = "Seek".into();
    draft.visibility = urg_logging::feedback::Visibility::Public;
    draft.attachments.push(urg_logging::feedback::Attachment::new(
        "urg.log",
        urg_logging::feedback::AttachmentKind::Log,
        1,
    ));
    let saved = serde_json::to_string(&draft).unwrap();
    assert!(crate::check_feedback(&saved).is_ok());
    assert!(crate::public_feedback(&saved).unwrap().unwrap().attachments.is_empty());
    assert!(matches!(
        crate::set_feedback_attachment_visibility(&saved, 0, "public", false),
        Err(crate::ApiError::Feedback(_))
    ));
    let confirmed = crate::set_feedback_attachment_visibility(&saved, 0, "public", true).unwrap();
    let confirmed = serde_json::to_string(&confirmed).unwrap();
    assert_eq!(
        crate::public_feedback(&confirmed).unwrap().unwrap().attachments.len(),
        1
    );
    assert!(matches!(
        crate::new_feedback_draft("praise", 0),
        Err(crate::ApiError::FeedbackData(_))
    ));
    assert!(matches!(
        crate::set_feedback_attachment_visibility(&saved, 0, "friends", true),
        Err(crate::ApiError::FeedbackData(_))
    ));
}

#[test]
fn network_decisions_take_names_and_settings() {
    use urg_platform::network::Decision;
    assert_eq!(
        crate::network_decision("update_check", None).unwrap(),
        Decision::Allowed
    );
    let offline = Some(r#"{"is_offline": true}"#);
    assert_eq!(
        crate::network_decision("download", offline).unwrap(),
        Decision::AskToGoOnline
    );
    assert!(crate::network_decision("telemetry", None).is_err());
}

#[test]
fn graphics_settings_take_names_and_json() {
    use urg_platform::graphics::{Cap, PresentMode, Preset};
    let high = serde_json::to_string(&crate::quality_preset("high").unwrap()).unwrap();
    assert_eq!(crate::match_quality_preset(&high).unwrap(), Preset::High);
    let caps = r#"{"global": {"limit": 60}, "play": "unlimited"}"#;
    assert_eq!(crate::frame_cap(caps, "library").unwrap(), Cap::Limit(60.0));
    assert_eq!(crate::frame_cap(caps, "play").unwrap(), Cap::Unlimited);
    assert_eq!(crate::present_mode("fast", r#"["fifo"]"#).unwrap(), PresentMode::Fifo);
    assert!(crate::quality_preset("extreme").is_err());
    assert!(crate::present_mode("fast", r#"["triple"]"#).is_err());
}

#[test]
fn version_history_takes_json() {
    let state = r#"{"last_saved_at": 0, "first_unsaved_edit_at": 10}"#;
    assert!(crate::autosave_due(state, 120_000, None).unwrap());
    assert!(!crate::autosave_due(state, 119_999, None).unwrap());
    let versions = r#"[{"id": "a1", "saved_at": 1}, {"id": "a2", "saved_at": 2, "content_hash": "h"},
        {"id": "s", "saved_at": 0, "kind": "snapshot", "name": "first"}]"#;
    assert_eq!(
        crate::cleanup_versions(versions, Some(r#"{"keep_auto": 1}"#)).unwrap(),
        ["a1"]
    );
    assert!(crate::is_repeat_version(versions, "h").unwrap());
    assert_eq!(crate::recovery_version(versions).unwrap().as_deref(), Some("a2"));
    assert!(crate::recovery_version("{}").is_err());
}

#[test]
fn beats_snap_to_the_grid() {
    let r = |text: &str| text.parse::<urg_core::Rational>().unwrap();
    assert_eq!(crate::snap_beat("0.3", 4).unwrap(), r("1/4"));
    assert_eq!(crate::step_beat("1/3", 3, 2).unwrap(), r("1"));
    assert_eq!(
        crate::drag_beat(r#"{"origin": "2", "units_per_beat": 100, "grid": 4}"#, 60.0, false).unwrap(),
        r("5/2")
    );
    assert_eq!(crate::finest_division(&["1/2".into(), "1/3".into()]).unwrap(), Some(6));
    assert!(matches!(crate::snap_beat("x", 4), Err(ApiError::SnapBeat(_))));
    assert!(matches!(crate::snap_beat("1", 0), Err(ApiError::Snap(_))));
    assert!(matches!(crate::drag_beat("5", 1.0, false), Err(ApiError::SnapDrag(_))));
}

#[test]
fn rights_list_credits_and_concerns() {
    let chart = Chart::read(SIMAI, None).expect("the Simai sample reads");
    let credits = chart.credits();
    assert_eq!(credits[0].item, urg_urc::rights::Item::Charts);
    assert_eq!(credits[0].origin, urg_urc::rights::Origin::Unknown);
    assert!(chart.credits_text().starts_with("Charts\n  License: unknown\n"));
    let concerns = chart.check_rights(urg_urc::rights::Use::default());
    assert_eq!(concerns[0], urg_urc::rights::Concern::ChartsUnlicensed);
    assert_eq!(chart.not_distributable().len(), chart.document().resources.len());
}

#[test]
fn a_theme_resolves_its_shade_and_accent() {
    let red: Vec<u8> = [220, 30, 40, 255].repeat(16);
    let view = crate::resolve_theme("{}", Some("light"), Some(&red)).unwrap();
    assert_eq!(view.shade, urg_resources::theme::Shade::Light);
    assert!(view.accent.contrast(view.surface) >= urg_resources::colors::MIN_CONTRAST);
    let unknown = crate::resolve_theme(r#"{"ui_scale": 9}"#, None, None).unwrap();
    assert_eq!(unknown.shade, urg_resources::theme::Shade::Dark);
    assert_eq!(unknown.accent, urg_resources::theme::DEFAULT_ACCENT);
    assert_eq!(unknown.problems, [urg_resources::theme::Problem::UiScale]);
    assert!(matches!(
        crate::resolve_theme("{}", Some("dim"), None),
        Err(ApiError::Theme(_))
    ));
}

#[test]
fn a_judgment_preset_reads_with_its_problems() {
    let view = crate::read_judge_preset(r#"{"format":0,"name":"Mine","falling":{"windows":3}}"#).unwrap();
    assert_eq!(view.preset.format, urg_gameplay::presets::FORMAT);
    assert_eq!(view.problems, [urg_gameplay::presets::Problem::FallingWindows]);
    assert!(view.ring_mods.is_empty());
    assert_eq!(view.lines_mods, [urg_gameplay::mods::Mod::Windows { scale: 3.0 }]);
    assert!(matches!(
        crate::read_judge_preset(r#"{"format":9}"#),
        Err(ApiError::Preset(urg_gameplay::presets::PresetError::Newer(9)))
    ));
}

#[test]
fn share_links_are_written_from_json() {
    let link = r#"{"kind": "practice", "chart": "c 1", "from": 2, "to": 5}"#;
    assert_eq!(
        crate::share_address("example.org", link, true).unwrap(),
        "urg://example.org/s/practice/c%201?from=2&to=5"
    );
    assert!(matches!(
        crate::share_address("example.org", r#"{"kind": "room"}"#, false),
        Err(ApiError::ShareJson(_))
    ));
    assert!(matches!(
        crate::share_address("", r#"{"kind": "song", "song": "a"}"#, false),
        Err(ApiError::Share(urg_protocol::share::ShareError::BadServer(_)))
    ));
}

#[test]
fn templates_are_checked_and_filled_from_json() {
    let template = r#"{"name": "Spin", "params": [{"name": "beats", "kind": {"type": "beats", "default": 8}}],
        "content": {"end": {"$param": "beats", "scale": 0.5}}}"#;
    assert!(crate::check_template(template).unwrap().is_empty());
    assert_eq!(
        crate::instantiate_template(template, r#"{"beats": 16}"#).unwrap(),
        serde_json::json!({"end": 8.0})
    );
    assert!(matches!(
        crate::instantiate_template(template, r#"{"beats": -1}"#),
        Err(ApiError::Template(urg_editor::templates::TemplateError::BadValue(_)))
    ));
    assert!(matches!(
        crate::instantiate_template(template, "[]"),
        Err(ApiError::TemplateJson(_))
    ));
    assert!(matches!(crate::check_template("{}"), Err(ApiError::TemplateJson(_))));
}

#[test]
fn library_searches_are_written_and_checked() {
    use urg_protocol::catalog::Filter;
    let query = r#"{"text": "sky", "bpm": {"max": 180}, "sort": {"kind": "popular"}}"#;
    assert_eq!(
        crate::catalog_query_string(query).unwrap(),
        "q=sky&bpm=..180&sort=popular"
    );
    let support = crate::catalog_support(query, Some(r#"{"filters": ["text"]}"#)).unwrap();
    assert_eq!(support.unsupported, [Filter::Bpm]);
    assert!(!support.is_sort_supported);
    assert!(crate::catalog_support(query, None).unwrap().unsupported.is_empty());
    assert!(matches!(
        crate::catalog_query_string(r#"{"page": 0}"#),
        Err(ApiError::Catalog(urg_protocol::catalog::QueryError::BadPage))
    ));
    assert!(matches!(
        crate::catalog_query_string("[1]"),
        Err(ApiError::CatalogJson(_))
    ));
}

#[test]
fn skins_are_converted_from_json() {
    use urg_resources::conversion::{Fill, Part};
    let report = crate::convert_skin(
        r#"["tap", "hold", "drag"]"#,
        "ring",
        Some(r#"{"touch": {"kind": "from", "part": "tap"}}"#),
    )
    .unwrap();
    assert!(report.converted.contains(&Part::Tap));
    assert_eq!(report.filled[&Part::Touch], Fill::From(Part::Tap));
    assert!(report.unused.contains(&Part::Drag));
    assert!(matches!(
        crate::convert_skin("[]", "circle", None),
        Err(ApiError::SkinConversion(_))
    ));
}

#[test]
fn updates_are_checked_from_json() {
    let releases = r#"[{"version": "0.2.0"}, {"version": "0.3.0-beta.1"}, {"version": "0.2.1", "is_withdrawn": true}]"#;
    let check = crate::check_update("0.1.0", "stable", releases, None).unwrap();
    assert_eq!(check.latest.unwrap().to_string(), "0.2.0");
    let skipped = crate::check_update("0.1.0", "preview", releases, Some("0.3.0-beta.1")).unwrap();
    assert!(matches!(skipped.status, urg_platform::updates::Status::Skipped(_)));
    let back = crate::update_rollbacks("0.3.0", "stable", releases).unwrap();
    assert_eq!(back.len(), 1);
    assert!(back[0].is_breaking);
    assert!(matches!(
        crate::check_update("one", "stable", "[]", None),
        Err(ApiError::Update(_))
    ));
    assert!(matches!(
        crate::check_update("0.1.0", "weekly", "[]", None),
        Err(ApiError::Update(_))
    ));
}

#[test]
fn key_sounds_are_planned_from_json() {
    let hold = r#"{"time": 2.0, "end": 3.0}"#;
    let play = crate::plan_key_sound(
        Some(r#"{"length": "held"}"#),
        hold,
        r#"{"kind": "hit", "at": 2.01, "released": 2.5}"#,
    )
    .unwrap()
    .unwrap();
    assert_eq!((play.start, play.stop), (2.01, Some(2.5)));
    assert_eq!(crate::plan_key_sound(None, hold, r#"{"kind": "miss"}"#).unwrap(), None);
    assert!(matches!(
        crate::plan_key_sound(Some("[1]"), hold, r#"{"kind": "miss"}"#),
        Err(ApiError::KeySound(_))
    ));
}

#[test]
fn sync_settings_decide_when_and_what_to_copy() {
    use urg_storage::sync::{Action, Problem, Timing};
    let settings = r#"{"target": {"kind": "web_dav", "url": "http://dav.example"}, "categories": ["scores"],
        "wifi_only": true}"#;
    let view = crate::sync_timing(settings, "metered", false).unwrap();
    assert_eq!(view.timing, Timing::WaitForWifi);
    assert_eq!(view.problem, Some(Problem::NotHttps));
    assert_eq!(crate::sync_timing("{}", "wifi", true).unwrap().timing, Timing::Idle);
    assert!(matches!(
        crate::sync_timing("{}", "5g", true),
        Err(ApiError::CloudSync(_))
    ));
    assert_eq!(
        crate::reconcile_sync("scores", Some("a"), Some("b"), Some("c")).unwrap(),
        Action::Merge
    );
    assert_eq!(
        crate::reconcile_sync("library", None, None, Some("c")).unwrap(),
        Action::Download
    );
    assert!(matches!(
        crate::reconcile_sync("photos", None, None, None),
        Err(ApiError::CloudSync(_))
    ));
}

#[test]
fn chart_access_follows_the_visibility_level() {
    let unlisted = r#"{"owner": "rin", "visibility": "unlisted"}"#;
    assert!(crate::chart_access(unlisted, None, true).unwrap().can_open);
    assert!(!crate::chart_access(unlisted, None, false).unwrap().can_open);
    assert!(!crate::chart_access(unlisted, Some("rin"), false).unwrap().is_listed);
    let users = r#"{"owner": "rin", "visibility": "users", "granted": ["len"]}"#;
    assert!(crate::chart_access(users, Some("len"), true).unwrap().can_open);
    assert!(!crate::chart_access(users, Some("miku"), true).unwrap().can_open);
    assert!(matches!(
        crate::chart_access("{}", None, true),
        Err(ApiError::Access(_))
    ));
    assert!(crate::needs_review("on_public", "unlisted", "public", false).unwrap());
    assert!(!crate::needs_review("never", "private", "public", false).unwrap());
    assert!(matches!(
        crate::needs_review("sometimes", "private", "public", false),
        Err(ApiError::Access(_))
    ));
}

#[test]
fn servers_sign_in_at_start_and_scores_go_to_the_source() {
    use urg_network::accounts::Session;
    let directory = r#"{"servers": [{"host": "a.example", "accounts": [{"name": "rin", "auto_login": true}],
        "active": "rin"}, {"host": "b.example", "allows_guests": true}], "sync_targets": ["a.example"]}"#;
    let view = crate::check_servers(directory).unwrap();
    assert!(view.problems.is_empty());
    assert_eq!(view.sessions[0].session, Session::Account("rin".into()));
    assert_eq!(view.sessions[1].session, Session::Guest);
    let targets = crate::upload_targets(directory, Some("b.example")).unwrap();
    assert_eq!(targets.len(), 2);
    assert_eq!(targets[1].account.as_deref(), Some("rin"));
    assert!(crate::upload_targets(directory, None).unwrap().is_empty());
    assert!(matches!(crate::check_servers("[1]"), Err(ApiError::Servers(_))));
}

#[test]
fn a_phira_pack_reports_its_components_and_missing_images() {
    use urg_resources::skin::Component;
    let info = b"name: Demo\nhitFx: [5, 6]\nholdAtlas: [50, 50]\nholdAtlasMH: [50, 110]\ncolorGood: 0x80112233\n";
    let view = crate::read_phira_pack(info, r#"["click.png", "hit_fx.png", "click.ogg"]"#).unwrap();
    assert_eq!(view.info.name, "Demo");
    assert_eq!(
        view.provides,
        [
            Component::Notes,
            Component::JudgementAreas,
            Component::Effects,
            Component::HitSounds
        ]
    );
    assert_eq!(view.missing.len(), 7);
    assert_eq!(view.parts.len(), 3);
    assert_eq!(view.good_color.to_string(), "0x80112233");
    assert_eq!(view.perfect_color.to_string(), "0xe1ffec9f");
    assert!(matches!(
        crate::read_phira_pack(b"name: x", "[]"),
        Err(ApiError::PhiraPack(_))
    ));
    assert!(matches!(
        crate::read_phira_pack(info, "{}"),
        Err(ApiError::PackFiles(_))
    ));
}

#[test]
fn a_self_check_marks_physical_measures_as_estimates_unless_timed() {
    let view =
        crate::sync_check(r#"{"input":[0.01,0.02],"judge":[0.001],"hitsound":[0.03],"timed":["hitsound"]}"#).unwrap();
    let estimates: Vec<_> = view.summaries.iter().map(|summary| summary.is_estimate).collect();
    assert_eq!(estimates, [true, false, false]);
    assert!(view.drift.is_none());
    assert_eq!(view.metrics.len(), 6);
    assert!(matches!(
        crate::sync_check(r#"{"late":[1]}"#),
        Err(ApiError::SyncCheck(_))
    ));
}

#[test]
fn a_comparison_names_the_grades_a_simulation_changed() {
    use urg_gameplay::falling::{Grade, Judgment};
    use urg_urc::ObjectId;
    let judgment = |id, grade| Judgment {
        id: ObjectId(id),
        line: 0,
        grade,
        at: 0.0,
        offset: None,
    };
    let comparison = crate::compare_falling(
        &[judgment(1, Grade::Perfect), judgment(2, Grade::Good)],
        &[
            judgment(1, Grade::Good),
            judgment(2, Grade::Good),
            judgment(3, Grade::Miss),
        ],
    );
    assert_eq!((comparison.better, comparison.worse), (0, 1));
    let json = serde_json::to_value(&comparison.changes).unwrap();
    assert_eq!(
        json,
        serde_json::json!([
            {"id": 1, "actual": "perfect", "simulated": "good"},
            {"id": 3, "actual": null, "simulated": "miss"},
        ])
    );
}

#[test]
fn a_ring_comparison_names_the_part_of_each_note_it_changed() {
    use urg_gameplay::ring::{Grade, Judgment, Kind, Part};
    use urg_urc::ObjectId;
    let judgment = |id, part, grade| Judgment {
        id: ObjectId(id),
        part,
        kind: Kind::Slide,
        grade,
        timing: None,
        at: 0.0,
        offset: None,
    };
    let comparison = crate::compare_ring(
        &[
            judgment(1, Part::Head, Grade::Good),
            judgment(1, Part::Path(0), Grade::Great2),
            judgment(2, Part::Note, Grade::Perfect2),
        ],
        &[
            judgment(1, Part::Head, Grade::CriticalPerfect),
            judgment(1, Part::Path(0), Grade::Great2),
            judgment(2, Part::Note, Grade::Miss),
        ],
    );
    assert_eq!((comparison.better, comparison.worse), (1, 1));
    let json = serde_json::to_value(&comparison.changes).unwrap();
    assert_eq!(
        json,
        serde_json::json!([
            {"id": 1, "part": "head", "actual": "good", "simulated": "critical_perfect"},
            {"id": 2, "part": "note", "actual": "perfect_2", "simulated": "miss"},
        ])
    );
    let path = crate::compare_ring(&[judgment(3, Part::Path(1), Grade::Good)], &[]);
    let json = serde_json::to_value(&path.changes).unwrap();
    assert_eq!(
        json,
        serde_json::json!([{"id": 3, "part": "path", "path": 1, "actual": "good", "simulated": null}])
    );
}

#[test]
fn chart_identities_share_history_and_links_point_to_the_source() {
    use crate::{add_chart_link, chart_links, shared_scores};
    let shared = shared_scores(
        r#"{"content": "a"}"#,
        r#"{"content": "a", "remote": {"server": "s", "chart": "1"}}"#,
    )
    .expect("identities read");
    assert!(shared.history && !shared.online && !shared.file);
    let (links, is_added) = add_chart_link("[]", "a", "b", "converted").expect("the link adds");
    assert!(is_added);
    let json = serde_json::to_string(&links).unwrap();
    let found = chart_links(&json, "b").expect("links read");
    assert_eq!(found.sources.len(), 1);
    assert_eq!(found.related, ["a"]);
    assert!(matches!(
        add_chart_link("[]", "a", "b", "copied"),
        Err(ApiError::Library(_))
    ));
}

#[test]
fn disputes_step_through_review_and_appeal() {
    use crate::{rights_handling, step_dispute};
    assert_eq!(
        rights_handling("export").unwrap(),
        urg_protocol::disputes::Handling::Warn
    );
    assert!(matches!(rights_handling("print"), Err(ApiError::Dispute(_))));
    let view = step_dispute(None, &["song".to_owned()], r#"{"kind": "review"}"#).expect("a report is reviewed");
    assert!(view.is_listed && !view.can_appeal);
    let case = serde_json::to_string(&view.case).unwrap();
    assert!(matches!(
        step_dispute(Some(&case), &[], r#"{"kind": "appeal"}"#),
        Err(ApiError::DisputeStep(_))
    ));
}

#[test]
fn compound_notes_combine_their_stages() {
    use crate::compound_result;
    let note = r#"{"method": {"kind": "whole"}, "stages": [{}, {}]}"#;
    let outcome = compound_result(
        note,
        r#"[{"value": 1, "is_hit": true}, {"value": 0.5, "is_hit": true}]"#,
    )
    .expect("the note evaluates");
    assert_eq!(outcome.parts[0].value, 0.75);
    assert!(matches!(compound_result(note, "[]"), Err(ApiError::CompoundNote(_))));
    assert!(matches!(compound_result("{}", "[]"), Err(ApiError::Compound(_))));
}

#[test]
fn note_templates_list_their_problems_and_stages() {
    use crate::check_note_template;
    let template = r#"{"name": "Swipe", "steps": [
        {"at": 0, "kind": "flick"},
        {"at": 0, "kind": "direction", "angle": 0, "tolerance": 45}
    ], "scoring": {"method": {"kind": "whole"}, "stages": [{}]}}"#;
    let view = check_note_template(template).expect("the template reads");
    assert!(view.problems.is_empty());
    assert_eq!(view.stages, 1);
    assert_eq!(view.stage_of, vec![Some(0), Some(0)]);
    let empty = r#"{"name": "", "steps": [], "scoring": {"method": {"kind": "whole"}, "stages": []}}"#;
    assert_eq!(
        check_note_template(empty).expect("the template reads").problems.len(),
        2
    );
    assert!(matches!(check_note_template("{}"), Err(ApiError::NoteTemplate(_))));
}

#[test]
fn plugin_packages_load_what_fits_the_platform() {
    use crate::read_plugin_package;
    let description = br#"{"id": "pad", "version": "1.0.0", "entries": [
        {"kind": "wasm", "path": "pad.wasm"},
        {"kind": "native", "path": "pad.dll", "platforms": ["windows-x86_64"]}
    ]}"#;
    let bytes = zip_of(&[("plugin.json", description), ("pad.wasm", b""), ("pad.dll", b"")]);
    let web = read_plugin_package(&bytes, None).expect("the package reads");
    assert!(web.problems.is_empty());
    assert_eq!(web.load.len(), 1);
    assert_eq!(
        read_plugin_package(&bytes, Some("windows-x86_64")).unwrap().load.len(),
        2
    );
    assert!(matches!(
        read_plugin_package(b"", None),
        Err(ApiError::PluginPackage(_))
    ));
}

#[test]
fn template_packages_read_with_their_problems() {
    use crate::read_template_package;
    let description = br#"{"id": "flash", "name": "Flash", "item": {"kind": "presentation", "body": {
        "name": "Flash", "params": [{"name": "image", "kind": {"type": "texture", "default": "flash.png"}}],
        "content": {"image": {"$param": "image"}}}}}"#;
    let view = read_template_package(&zip_of(&[("template.json", description)])).expect("the package reads");
    assert_eq!(
        view.problems,
        [urg_editor::urt::Problem::MissingFile {
            path: "flash.png".to_owned()
        }]
    );
    let view = read_template_package(&zip_of(&[("template.json", description), ("flash.png", b"png")])).unwrap();
    assert!(view.problems.is_empty());
    assert!(matches!(read_template_package(b""), Err(ApiError::TemplatePackage(_))));
}

#[test]
fn resource_packs_read_and_lay_out_their_widgets() {
    use crate::{hud_layout, read_resource_pack};
    let description = br#"{"id": "neon", "name": "Neon",
        "parts": {"tap": {"image": "tap.png"}},
        "hud": {"score": {"anchor": "top_right", "offset": [-0.1, 0]}, "pause": {"is_shown": false}}}"#;
    let bytes = zip_of(&[("pack.json", description), ("tap.png", b"png")]);
    let view = read_resource_pack(&bytes).expect("the pack reads");
    assert!(view.problems.is_empty());
    assert_eq!(view.provides.len(), 2);
    let layout = hud_layout(std::str::from_utf8(description).unwrap(), 200.0, 100.0).unwrap();
    assert_eq!(layout.len(), 1);
    assert_eq!(layout[&urg_resources::urs::Widget::Score], [190.0, 0.0]);
    assert!(matches!(read_resource_pack(b""), Err(ApiError::ResourcePack(_))));
    assert!(matches!(hud_layout("{}", 1.0, 1.0), Err(ApiError::ResourcePackJson(_))));
}

#[test]
fn the_skin_editor_undoes_and_places_widgets() {
    use crate::{drop_widget, skin_editor_step};
    let description = r#"{"id": "neon", "name": "Neon"}"#;
    let edit = r#"{"kind": "edit", "edit": {"kind": "look", "part": "tap", "look": {"image": "tap.png"}}}"#;
    let view = skin_editor_step(None, Some(description), edit).expect("the edit applies");
    assert!(view.changed);
    assert_eq!((view.undo, view.redo), (1, 0));
    let session = serde_json::to_string(&view.session).unwrap();
    let view = skin_editor_step(Some(&session), None, r#"{"kind": "undo"}"#).unwrap();
    assert!(view.changed && view.session.description().parts.is_empty());
    let session = serde_json::to_string(&view.session).unwrap();
    assert!(
        !skin_editor_step(Some(&session), None, r#"{"kind": "undo"}"#)
            .unwrap()
            .changed
    );
    let redone = skin_editor_step(Some(&session), None, r#"{"kind": "redo"}"#).unwrap();
    assert!(redone.changed && !redone.session.description().parts.is_empty());
    assert_eq!((redone.undo, redone.redo), (1, 0));
    assert!(matches!(skin_editor_step(None, None, "{}"), Err(ApiError::SkinEdit(_))));
    let placed = drop_widget(r#"{"anchor": "center"}"#, 10.0, 10.0, 100.0, 100.0).unwrap();
    assert_eq!(placed.anchor, urg_resources::urs::Anchor::TopLeft);
    assert!(matches!(
        drop_widget("1", 0.0, 0.0, 1.0, 1.0),
        Err(ApiError::SkinEdit(_))
    ));
}

#[test]
fn markup_and_lyrics_read_for_display() {
    use crate::{ApiError, lyrics_at, parse_markup, read_lyrics};

    let markup = parse_markup("[b]a[/b][x]");
    assert_eq!(markup.pieces.len(), 2);
    assert_eq!(markup.problems.len(), 1);
    let read = read_lyrics("[00:01.00]abcd\n[00:03.00]efgh\nnot lyrics\n");
    assert_eq!(read.lyrics.lines.len(), 2);
    assert_eq!(read.problems, [urg_ui::lyrics::Problem::Line { number: 3 }]);
    let json = serde_json::to_string(&read.lyrics).unwrap();
    let now = lyrics_at(&json, 2.0).unwrap().unwrap();
    assert_eq!(now.line, 0);
    assert!((now.lit - 2.0).abs() < 1e-9);
    assert_eq!(lyrics_at(&json, 0.5).unwrap(), None);
    assert!(matches!(lyrics_at("1", 0.0), Err(ApiError::Lyrics(_))));
}

#[test]
fn mixes_give_voices_and_problems_from_json() {
    let mix = r#"{"tracks": [{"name": "a", "pan": -1, "clips": [{"source": "a.ogg", "at": 1, "length": 2}]}]}"#;
    let voices = crate::mix_voices(mix, 1.5).unwrap();
    assert_eq!(voices[0]["source"], "a.ogg");
    assert_eq!(voices[0]["source_time"], 0.5);
    assert_eq!(voices[0]["left"], 1.0);
    assert_eq!(crate::mix_voices(mix, 3.0).unwrap(), serde_json::json!([]));
    assert!(crate::check_mix(mix).unwrap().is_empty());
    let odd = r#"{"tracks": [{"group": "drums"}]}"#;
    assert_eq!(
        crate::check_mix(odd).unwrap(),
        vec!["track 0: there is no group called drums".to_owned()]
    );
    assert!(matches!(crate::check_mix("[1]"), Err(crate::ApiError::Mix(_))));
}

#[test]
fn judgment_updates_wake_by_mode() {
    let wake = crate::next_judge_update(r#"{"kind": "events"}"#, 1.0, Some(1.5)).unwrap();
    assert_eq!(
        wake,
        crate::WakeView {
            wake: "at",
            at: Some(1.5)
        }
    );
    assert_eq!(
        crate::next_judge_update(r#"{"kind": "events"}"#, 1.0, None)
            .unwrap()
            .wake,
        "on_input"
    );
    assert_eq!(
        crate::next_judge_update(r#"{"kind": "unlimited"}"#, 1.0, None)
            .unwrap()
            .wake,
        "now"
    );
    let fixed = crate::next_judge_update(r#"{"kind": "fixed", "rate": 100}"#, 1.004, None).unwrap();
    assert_eq!(fixed.at, Some(1.01));
    assert!(matches!(
        crate::next_judge_update("{}", 0.0, None),
        Err(crate::ApiError::UpdateMode(_))
    ));
}

#[test]
fn media_files_are_told_by_their_first_bytes() {
    let png = crate::sniff_media(b"\x89PNG\r\n\x1a\n", "a.mp3").unwrap();
    assert_eq!(png.format, urg_urc::media::Format::Png);
    let json = serde_json::to_value(png).unwrap();
    assert_eq!(
        json,
        serde_json::json!({"format": "png", "category": "image", "name": "PNG image"})
    );
    assert_eq!(crate::sniff_media(b"plain", "a.txt"), None);
}

#[test]
fn expression_values_and_errors_come_back() {
    let wave = crate::expression_value("sin(p * tau) + d", 0.25, 1.0, 4.0, None).expect("no inputs");
    assert_eq!(wave.value, Some(5.0));
    assert_eq!(wave.error, None);
    assert!(!wave.reactive);
    let broken = crate::expression_value("x", 0.0, 0.0, 1.0, None).expect("no inputs");
    assert_eq!(broken.value, None);
    assert_eq!(broken.error.as_deref(), Some("unknown name `x` at byte 0"));
    let combo = crate::expression_value("combo / 10", 0.0, 0.0, 1.0, Some(r#"{"combo": 5}"#)).expect("inputs");
    assert_eq!(combo.value, Some(0.5));
    assert!(combo.reactive);
    assert!(matches!(
        crate::expression_value("p", 0.0, 0.0, 1.0, Some(r#"{"streak": 5}"#)),
        Err(crate::ApiError::PlayState(_))
    ));
}

#[test]
fn effect_chains_run_or_say_what_is_wrong() {
    let mut chain = crate::effect_chain(r#"[{"kind": "echo", "delay": 0.5, "feedback": 0.5, "mix": 1.0}]"#, 4, 1)
        .expect("valid effects");
    let mut samples = [1.0, 0.0, 0.0, 0.0];
    chain.process(&mut samples);
    assert_eq!(samples, [0.0, 0.0, 1.0, 0.0]);
    let error =
        crate::effect_chain(r#"[{"kind": "reverb", "size": 3, "damping": 0, "mix": 1}]"#, 48_000, 2).unwrap_err();
    assert_eq!(error.to_string(), "the reverb size is out of range");
    assert!(matches!(
        crate::effect_chain("[{\"kind\": \"chorus\"}]", 48_000, 2),
        Err(crate::ApiError::Effects(_))
    ));
}

#[test]
fn sound_cues_follow_beats_and_tagged_moments() {
    let cues = r#"[{"sound": "tick", "trigger": {"kind": "beats", "every": 2, "from": 0}},
        {"sound": "clap", "trigger": {"kind": "tags", "tags": ["note"]}, "db": -6}]"#;
    let moments = r#"[{"beat": 3, "tag": "note.tap"}, {"beat": 3, "tag": "event.alpha"}]"#;
    let plays = crate::audio_cues(cues, moments, 0.0, 4.0).expect("valid cues");
    let heard: Vec<(f64, &str, f64)> = plays
        .iter()
        .map(|play| (play.beat, play.sound.as_str(), play.db))
        .collect();
    assert_eq!(heard, [(0.0, "tick", 0.0), (2.0, "tick", 0.0), (3.0, "clap", -6.0)]);
    assert!(matches!(
        crate::audio_cues("{", "[]", 0.0, 1.0),
        Err(crate::ApiError::Cues(_))
    ));
    let fast = r#"[{"sound": "x", "trigger": {"kind": "beats", "every": 0, "from": 0}}]"#;
    assert!(matches!(
        crate::audio_cues(fast, "[]", 0.0, 1.0),
        Err(crate::ApiError::Schedule(_))
    ));
}

#[test]
fn line_poses_say_where_lines_are_drawn_and_judged() {
    let chart = Chart::read(RPE, None).expect("the RPE sample reads");
    let poses = chart.line_poses(None, 0.0, None).expect("the lines pose");
    let places: Vec<(f64, f64, f64, f64)> = poses
        .iter()
        .map(|pose| (pose.x, pose.y, pose.judge_x, pose.judge_y))
        .collect();
    // The child sits 100 pixels above its parent.
    assert_eq!(places, [(0.0, -250.0, 0.0, -250.0), (0.0, -150.0, 0.0, -150.0)]);
    assert!(matches!(
        chart.line_poses(None, f64::NAN, None),
        Err(crate::ApiError::PoseBeat(_))
    ));
    assert!(matches!(
        chart.line_poses(None, 0.0, Some("[")),
        Err(crate::ApiError::PlayState(_))
    ));
    let ring = Chart::read(b"&first=0\n&inote_5=(120){4}1,E\n", None).expect("a Simai chart reads");
    assert!(ring.line_poses(None, 0.0, None).expect("no lines").is_empty());
}

#[test]
fn line_distances_follow_the_speed_events() {
    let chart = Chart::read(RPE, None).expect("the RPE sample reads");
    // Speed 10 at 160 BPM: two beats are three quarters of a second; the second line has no speed events.
    let distances = chart.line_distances(None, 2.0).expect("the distances");
    assert_eq!(distances.len(), 2);
    assert!((distances[0] - 7.5 * urg_urc::scroll::SPEED_UNIT).abs() < 1e-6);
    assert!(distances[1].abs() < 1e-9);
    let beat = chart
        .line_beat_at(None, 0, distances[0], 0.0)
        .expect("the line")
        .expect("it gets there");
    assert!((beat - 2.0).abs() < 1e-6);
    assert_eq!(chart.line_beat_at(None, 1, 10.0, 0.0).expect("the line"), None);
    assert!(matches!(
        chart.line_beat_at(None, 5, 10.0, 0.0),
        Err(crate::ApiError::UnknownLine(5))
    ));
    assert!(matches!(
        chart.line_distances(None, f64::NAN),
        Err(crate::ApiError::PoseBeat(_))
    ));
    let ring = Chart::read(b"&first=0\n&inote_5=(120){4}1,E\n", None).expect("a Simai chart reads");
    assert!(ring.line_distances(None, 0.0).expect("no lines").is_empty());
}

#[test]
fn a_pointer_becomes_a_spot_on_a_line() {
    let chart = Chart::read(RPE, None).expect("the RPE sample reads");
    // The lines sit at y -250 and -150; a point 7.5 speed units above the first, at 160 BPM and speed 10, is two
    // beats away.
    let spot = chart
        .line_spot_at(None, 40.0, -250.0 + 7.5 * urg_urc::scroll::SPEED_UNIT, 0.0, Some(0))
        .expect("the chart")
        .expect("a line");
    assert_eq!((spot.spot.line, spot.spot.position_x), (0, 40.0));
    assert!((spot.beat.expect("the line gets there") - 2.0).abs() < 1e-6);
    let nearest = chart
        .line_spot_at(None, 0.0, -140.0, 0.0, None)
        .expect("the chart")
        .expect("a line");
    assert_eq!((nearest.spot.line, nearest.beat), (1, None));
    assert!(matches!(
        chart.line_spot_at(None, 0.0, 0.0, 0.0, Some(9)),
        Err(crate::ApiError::UnknownLine(9))
    ));
    let ring = Chart::read(b"&first=0\n&inote_5=(120){4}1,E\n", None).expect("a Simai chart reads");
    assert_eq!(ring.line_spot_at(None, 0.0, 0.0, 0.0, None).expect("no lines"), None);
}

#[test]
fn keyframes_are_edited_on_a_line_animation() {
    let mut chart = Chart::read(RPE, None).expect("the RPE sample reads");
    let id = chart
        .chart(None)
        .expect("the chart")
        .lines
        .as_ref()
        .expect("lines")
        .lines[0]
        .id
        .0;
    let track = format!(r#"{{"line": {id}, "property": "speed"}}"#);
    let before = chart.keyframes(&track, None).expect("the keyframes");
    assert_eq!(before.len(), 2);
    chart
        .edit_keyframe("Split", &track, r#"{"action": "split", "beat": "1/2"}"#, None)
        .expect("the split");
    chart
        .edit_keyframe(
            "Faster",
            &track,
            r#"{"action": "set", "beat": "1/2", "value": 20}"#,
            None,
        )
        .expect("the value");
    let after = chart.keyframes(&track, None).expect("the keyframes");
    assert_eq!(after.len(), 3);
    assert_eq!(after[1].value, Some(EventValue::Number(20.0)));
    chart.undo();
    assert_eq!(
        chart.keyframes(&track, None).expect("the keyframes")[1].value,
        Some(EventValue::Number(10.0))
    );
    let colors = format!(r#"{{"line": {id}, "property": "color"}}"#);
    chart
        .edit_keyframe(
            "Red",
            &colors,
            r#"{"action": "insert", "beat": "2", "value": [255, 0, 0]}"#,
            None,
        )
        .expect("the color");
    assert_eq!(
        chart.keyframes(&colors, None).expect("the keyframes")[0].value,
        Some(EventValue::Color([255, 0, 0]))
    );
    assert!(matches!(
        chart.edit_keyframe("Wrong", &colors, r#"{"action": "set", "beat": "2", "value": 1}"#, None),
        Err(ApiError::Keyframe(_))
    ));
    chart.undo();
    chart
        .edit_keyframe(
            "Ease in",
            &track,
            r#"{"action": "ease", "beat": "0", "easing": {"curve": "quad_in"}}"#,
            None,
        )
        .expect("the easing");
    let eased = chart
        .chart(None)
        .expect("the chart")
        .lines
        .as_ref()
        .expect("lines")
        .lines[0]
        .layers[0]
        .speed[0]
        .easing
        .curve;
    assert_eq!(eased, urg_urc::line::EasingCurve::QuadIn);
    assert!(matches!(
        chart.edit_keyframe("Nothing", &track, r#"{"action": "remove", "beat": "7"}"#, None),
        Err(crate::ApiError::Keyframe(_))
    ));
    assert!(matches!(
        chart.keyframes(r#"{"line": 1, "property": "size"}"#, None),
        Err(crate::ApiError::KeyframeJson(_))
    ));
    assert!(matches!(
        chart.keyframes(&format!(r#"{{"line": {id}, "layer": 3, "property": "alpha"}}"#), None),
        Err(crate::ApiError::Keyframe(_))
    ));
}

#[test]
fn a_reparented_line_stays_in_place() {
    let mut chart = Chart::read(RPE, None).expect("the RPE sample reads");
    let ids: Vec<u64> = chart
        .chart(None)
        .expect("the chart")
        .lines
        .as_ref()
        .expect("lines")
        .lines
        .iter()
        .map(|line| line.id.0)
        .collect();
    let before = chart.line_poses(None, 1.0, None).expect("the poses");
    // The second line follows the first; let it go.
    chart.reparent_line("Free", ids[1], None, 1.0, None).expect("reparents");
    let after = chart.line_poses(None, 1.0, None).expect("the poses");
    assert!((after[1].x - before[1].x).abs() < 1e-9 && (after[1].y - before[1].y).abs() < 1e-9);
    assert_eq!(
        chart
            .chart(None)
            .expect("the chart")
            .lines
            .as_ref()
            .expect("lines")
            .lines[1]
            .parent,
        None
    );
    assert!(matches!(
        chart.reparent_line("Loop", ids[0], Some(ids[0]), 0.0, None),
        Err(crate::ApiError::Reparent(_))
    ));
    chart.undo();
    assert!(
        chart
            .chart(None)
            .expect("the chart")
            .lines
            .as_ref()
            .expect("lines")
            .lines[1]
            .parent
            .is_some()
    );
}

#[test]
fn imported_ids_survive_text_removal_undo_and_new_edits() -> Result<(), crate::ApiError> {
    let mut chart = Chart::read(b"&inote_5=(120){4}1,2,E\n", None)?;
    chart.edit_simai_text("Remove", "(120){4}1,E", None)?;
    chart.edit_simai_text("New", "(120){4}1,3,E", None)?;
    assert_eq!(chart.chart(None)?.max_object_id(), Some(urg_urc::ObjectId(3)));
    assert_eq!(chart.undo().as_deref(), Some("New"));
    chart.restore_history(chart.save_history())?;
    chart.edit_simai_text("Other", "(120){4}1,4,E", None)?;
    assert_eq!(chart.chart(None)?.max_object_id(), Some(urg_urc::ObjectId(4)));
    Ok(())
}

#[test]
fn a_simai_chart_can_be_edited_as_text() {
    let mut chart = Chart::read(b"&inote_5=(120){4}1,2,E\n", None).expect("the chart reads");
    let text = chart.simai_text(None).expect("the text");
    assert_eq!(text.text, "(120){4}1,2,E\n");
    let diagnostics = chart
        .edit_simai_text("Edit the text", "(120){4}1,2,3,\nzz,E\n", None)
        .expect("the text reads");
    assert!(!diagnostics.is_empty(), "the unknown note is reported");
    let notes = &chart
        .chart(None)
        .expect("the chart")
        .ring
        .as_ref()
        .expect("a ring")
        .notes;
    assert_eq!(
        notes.iter().map(|note| note.id.0).take(3).collect::<Vec<_>>(),
        [1, 2, 3]
    );
    chart.undo();
    assert_eq!(chart.simai_text(None).expect("the text").text, text.text);
    assert!(matches!(
        chart.simai_text(Some("nope")),
        Err(crate::ApiError::UnknownChart(_))
    ));
}

#[test]
fn charts_say_which_others_share_their_timing() {
    let chart = Chart::read(
        b"&inote_2=(120){4}1,E\n&inote_5=(120){4}2,E\n&inote_6=(90){4}3,E\n",
        None,
    )
    .expect("the chart reads");
    let ids: Vec<String> = chart.document().charts.iter().map(|chart| chart.id.clone()).collect();
    // All three share the offset and the (empty) time signatures; only the first two share the tempo.
    assert_eq!(chart.timing_shared_with(&ids[0]), ids[1..]);
    assert!(chart.timing_shared_with("nope").is_empty());
    assert_eq!(chart.beats_shared_with(&ids[0]), ids[1..2]);
    assert!(chart.beats_shared_with("nope").is_empty());
}

#[test]
fn grid_lines_restart_at_the_charts_bar_lines() {
    let chart = Chart::read(b"&inote_5=(120){4}||s7/8\n1,1,1,1,1,1,1,E\n", None).expect("the chart reads");
    let beat = |text: &str| text.parse::<urg_core::Rational>().expect("a beat");
    assert_eq!(chart.snap_beat_in_bars(None, "4.4", 1).expect("snaps"), beat("4.5"));
    assert_eq!(chart.step_beat_in_bars(None, "3", 1, 1).expect("steps"), beat("3.5"));
    assert_eq!(chart.step_beat_in_bars(None, "3.5", 1, -2).expect("steps"), beat("2"));
    assert!(matches!(
        chart.snap_beat_in_bars(Some("nope"), "1", 1),
        Err(ApiError::UnknownChart(_))
    ));
    assert!(matches!(
        chart.snap_beat_in_bars(None, "x", 1),
        Err(ApiError::SnapBeat(_))
    ));
}

#[test]
fn charts_say_where_their_bars_are() {
    let chart = Chart::read(b"&inote_5=(120){4}||s7/8\n1,1,1,1,1,1,1,E\n", None).expect("the chart reads");
    let beat = |text: &str| text.parse::<urg_core::Rational>().expect("a beat");
    let place = chart.bar_at(None, "4").expect("a place");
    assert_eq!((place.bar, place.beat, place.length), (1, beat("1/2"), beat("7/2")));
    assert_eq!(
        serde_json::to_value(place).expect("serializes"),
        serde_json::json!({"bar": 1, "beat": "1/2", "length": "7/2"})
    );
    assert_eq!(chart.bar_start(None, 2).expect("a beat"), beat("7"));
    assert_eq!(
        chart.bar_lines(None, "1", "8").expect("lines"),
        [beat("7/2"), beat("7")]
    );
    assert!(matches!(
        chart.bar_at(Some("nope"), "1"),
        Err(ApiError::UnknownChart(_))
    ));
    assert!(matches!(chart.bar_lines(None, "x", "1"), Err(ApiError::SnapBeat(_))));
    assert_eq!(chart.bar_start(None, -1).expect("a beat"), beat("-7/2"));
}

#[test]
fn strokes_become_slide_segments() {
    let stroke = "[[0.3827, 0.9239], [0, 0], [-0.3827, -0.9239]]";
    let fits = crate::fit_slide(1, stroke).expect("the stroke reads");
    assert_eq!(fits[0].segment.end.number(), 5);
    assert_eq!(fits[0].segment.shape, urg_urc::ring::SlideShape::Straight);
    assert!(matches!(crate::fit_slide(9, stroke), Err(ApiError::Key(_))));
    assert!(matches!(crate::fit_slide(1, "[1, 2]"), Err(ApiError::Stroke(_))));
}

#[test]
fn edits_that_change_nothing_add_no_step() {
    let mut chart = Chart::read(b"&first=0\n&inote_5=(120){4}1,2,E\n", None).expect("the chart reads");
    let notes = &chart.chart(None).expect("a chart").ring.as_ref().expect("a ring").notes;
    let selection = urg_editor::clipboard::Selection {
        ring_notes: notes.iter().map(|note| note.id).collect(),
        ..Default::default()
    };
    let zero = urg_core::Rational::ZERO;
    chart.move_selection("Still", None, &selection, zero).expect("no move");
    chart
        .stretch_selection("Same", None, &selection, zero, urg_core::Rational::ONE)
        .expect("no stretch");
    let unchanged = urg_editor::properties::Adjust::default();
    assert_eq!(
        chart
            .adjust_notes("Nothing", None, &selection, &unchanged)
            .expect("no change"),
        0
    );
    // Taps already have no length.
    assert_eq!(chart.set_length("Taps", None, &selection, zero).expect("no change"), 0);
    let whole_turn = urg_converter::transform::Transform::Rotate { steps: 8 };
    assert!(
        chart
            .flip("Round", None, &selection, whole_turn)
            .expect("no change")
            .is_empty()
    );
    assert_eq!(chart.history().undo, Vec::<String>::new());
    chart
        .move_selection("Later", None, &selection, urg_core::Rational::ONE)
        .expect("the move");
    assert_eq!(chart.history().undo, ["Later"]);
    assert!(chart.history_size() > 0);
}

#[test]
fn reparenting_a_line_to_the_parent_it_has_adds_no_step() {
    let mut chart = Chart::read(RPE, None).expect("the RPE sample reads");
    let lines = &chart
        .chart(None)
        .expect("the chart")
        .lines
        .as_ref()
        .expect("lines")
        .lines;
    let (line, parent) = (lines[1].id.0, lines[1].parent.map(|parent| parent.0));
    chart.reparent_line("Same", line, parent, 1.0, None).expect("reparents");
    assert_eq!(chart.history().undo, Vec::<String>::new());
}

#[test]
fn a_selection_moves_and_snaps_as_one_step() {
    let mut chart = Chart::read(b"&first=0\n&inote_5=(120){4}1,{5}2,E\n", None).expect("the chart reads");
    let notes = &chart.chart(None).expect("a chart").ring.as_ref().expect("a ring").notes;
    let selection = urg_editor::clipboard::Selection {
        ring_notes: notes.iter().map(|note| note.id).collect(),
        ..Default::default()
    };
    let beats = |chart: &Chart| -> Vec<urg_core::Rational> {
        let ring = chart.chart(None).expect("a chart").ring.as_ref().expect("a ring");
        ring.notes.iter().map(|note| note.beat).collect()
    };
    assert_eq!(
        beats(&chart),
        ["0".parse().expect("a beat"), "1".parse().expect("a beat")]
    );
    chart
        .move_selection("Later", None, &selection, "1/5".parse().expect("a beat"))
        .expect("the move");
    assert_eq!(
        beats(&chart),
        ["1/5".parse().expect("a beat"), "6/5".parse().expect("a beat")]
    );
    assert_eq!(
        chart.quantize_selection("Snap", None, &selection, 2).expect("the snap"),
        2
    );
    assert_eq!(
        beats(&chart),
        ["0".parse().expect("a beat"), "1".parse().expect("a beat")]
    );
    assert_eq!(
        chart
            .quantize_selection("Again", None, &selection, 2)
            .expect("nothing moves"),
        0
    );
    assert_eq!(chart.history().undo, ["Later", "Snap"]);
    assert!(matches!(
        chart.move_selection("Early", None, &selection, "-1".parse().expect("a beat")),
        Err(ApiError::Nudge(urg_editor::nudge::NudgeError::BeforeStart))
    ));
    assert!(matches!(
        chart.quantize_selection("Bad", None, &selection, 0),
        Err(ApiError::Snap(_))
    ));
}

#[test]
fn a_selection_is_deleted_as_one_step() {
    let mut chart = Chart::read(RPE, None).expect("the RPE sample reads");
    let lines = &chart
        .chart(None)
        .expect("the chart")
        .lines
        .as_ref()
        .expect("lines")
        .lines;
    let ids: Vec<_> = lines.iter().map(|line| line.id).collect();
    let followed = lines.iter().find_map(|line| line.parent);
    let selection = urg_editor::clipboard::Selection {
        lines: vec![ids[0]],
        ..Default::default()
    };
    assert_eq!(followed, Some(ids[0]), "the second line follows the first");
    assert!(matches!(
        chart.delete_selection("Refused", None, &selection, urg_editor::delete::Followers::Refuse),
        Err(ApiError::Delete(urg_editor::delete::DeleteError::Followed { .. }))
    ));
    chart
        .delete_selection("Delete", None, &selection, urg_editor::delete::Followers::Remove)
        .expect("the delete");
    let left = &chart
        .chart(None)
        .expect("the chart")
        .lines
        .as_ref()
        .expect("lines")
        .lines;
    assert!(left.iter().all(|line| line.id != ids[0]));
    assert_eq!(chart.undo().as_deref(), Some("Delete"));
    let empty = urg_editor::clipboard::Selection::default();
    chart
        .delete_selection("Nothing", None, &empty, urg_editor::delete::Followers::Refuse)
        .expect("nothing to delete");
    assert!(chart.history().undo.is_empty());
}

#[test]
fn the_notes_in_an_area_are_selected_and_combined() {
    let chart = Chart::read(b"&first=0\n&inote_5=(120){4}1,2h[2:1],3,E\n", None).expect("the chart reads");
    let ids: Vec<_> = chart
        .chart(None)
        .expect("the chart")
        .ring
        .as_ref()
        .expect("a ring")
        .notes
        .iter()
        .map(|note| note.id)
        .collect();
    let starts = urg_editor::area::Area::new(urg_core::Rational::ONE, urg_core::Rational::from(2));
    assert_eq!(chart.select_area(None, &starts).expect("the area").ring_notes, [ids[1]]);
    let overlaps = urg_editor::area::Area {
        reach: urg_editor::area::Reach::Overlaps,
        ..urg_editor::area::Area::new(
            urg_core::Rational::new(3, 2).expect("a beat"),
            urg_core::Rational::from(3),
        )
    };
    assert_eq!(
        chart.select_area(None, &overlaps).expect("the area").ring_notes,
        [ids[1], ids[2]]
    );
    let backwards = urg_editor::area::Area::new(urg_core::Rational::from(2), urg_core::Rational::ONE);
    assert!(matches!(chart.select_area(None, &backwards), Err(ApiError::Area(_))));

    let holds = urg_editor::filter::Filter {
        ring_kinds: Some(vec![urg_editor::filter::RingKind::Hold]),
        ..Default::default()
    };
    assert_eq!(
        chart
            .select_matching(None, &holds, None)
            .expect("the filter")
            .ring_notes,
        [ids[1]]
    );
    let within = urg_editor::clipboard::Selection {
        ring_notes: vec![ids[0]],
        ..Default::default()
    };
    assert!(
        chart
            .select_matching(None, &holds, Some(&within))
            .expect("the filter")
            .is_empty()
    );
    assert!(matches!(
        chart.select_matching(Some("missing"), &holds, None),
        Err(ApiError::UnknownChart(_))
    ));
}

#[test]
fn properties_change_on_the_selected_notes_as_one_step() {
    let mut chart = Chart::read(b"&first=0\n&inote_5=(120){4}1,2,E\n", None).expect("the chart reads");
    let ids: Vec<_> = chart
        .chart(None)
        .expect("the chart")
        .ring
        .as_ref()
        .expect("a ring")
        .notes
        .iter()
        .map(|note| note.id)
        .collect();
    let selection = urg_editor::clipboard::Selection {
        ring_notes: ids.clone(),
        ..Default::default()
    };
    let what: urg_editor::properties::Change =
        serde_json::from_str(r#"{"ring": {"is_break": true}}"#).expect("a change");
    assert_eq!(
        chart
            .change_properties("Breaks", None, &selection, &what)
            .expect("the change"),
        2
    );
    assert!(
        chart
            .chart(None)
            .expect("the chart")
            .ring
            .as_ref()
            .expect("a ring")
            .notes
            .iter()
            .all(|note| note.modifiers.is_break)
    );
    assert_eq!(
        chart
            .change_properties("Again", None, &selection, &what)
            .expect("no change"),
        0
    );
    assert_eq!(chart.undo().as_deref(), Some("Breaks"));
    let missing = urg_editor::clipboard::Selection {
        line_notes: vec![urg_urc::ObjectId(99)],
        ..Default::default()
    };
    assert!(matches!(
        chart.change_properties("Bad", None, &missing, &what),
        Err(ApiError::Properties(_))
    ));
}

#[test]
fn a_selection_stretches_as_one_step() {
    let mut chart = Chart::read(b"&first=0\n&inote_5=(120){4}1,2h[2:1],3,E\n", None).expect("the chart reads");
    let notes = |chart: &Chart| {
        chart
            .chart(None)
            .expect("the chart")
            .ring
            .as_ref()
            .expect("a ring")
            .notes
            .clone()
    };
    let selection = urg_editor::clipboard::Selection {
        ring_notes: notes(&chart).iter().map(|note| note.id).collect(),
        ..Default::default()
    };
    let half = urg_core::Rational::new(1, 2).expect("a factor");
    chart
        .stretch_selection("Denser", None, &selection, urg_core::Rational::ZERO, half)
        .expect("the stretch");
    let beats: Vec<_> = notes(&chart).iter().map(|note| note.beat).collect();
    assert_eq!(beats, [urg_core::Rational::ZERO, half, urg_core::Rational::ONE]);
    assert_eq!(chart.undo().as_deref(), Some("Denser"));
    assert!(matches!(
        chart.stretch_selection(
            "Bad",
            None,
            &selection,
            urg_core::Rational::ZERO,
            urg_core::Rational::ZERO
        ),
        Err(ApiError::Nudge(urg_editor::nudge::NudgeError::Factor(_)))
    ));
}

#[test]
fn selected_notes_take_one_length_as_one_step() {
    let mut chart = Chart::read(b"&first=0\n&inote_5=(120){4}1,2,E\n", None).expect("the chart reads");
    let selection = urg_editor::clipboard::Selection {
        ring_notes: chart
            .chart(None)
            .expect("the chart")
            .ring
            .as_ref()
            .expect("a ring")
            .notes
            .iter()
            .map(|note| note.id)
            .collect(),
        ..Default::default()
    };
    assert_eq!(
        chart
            .set_length("Holds", None, &selection, urg_core::Rational::ONE)
            .expect("the length"),
        2
    );
    assert_eq!(chart.undo().as_deref(), Some("Holds"));
    assert!(matches!(
        chart.set_length("Bad", None, &selection, urg_core::Rational::from(-1)),
        Err(ApiError::Properties(
            urg_editor::properties::PropertyError::NegativeLength(_)
        ))
    ));
}

#[test]
fn selected_line_notes_are_adjusted_as_one_step() {
    let mut chart = Chart::read(RPE, None).expect("the RPE sample reads");
    let notes = |chart: &Chart| -> Vec<urg_urc::line::LineNote> {
        let lines = chart.chart(None).expect("the chart").lines.as_ref().expect("lines");
        lines.lines.iter().flat_map(|line| line.notes.clone()).collect()
    };
    let before = notes(&chart);
    let selection = urg_editor::clipboard::Selection {
        line_notes: before.iter().map(|note| note.id).collect(),
        ..Default::default()
    };
    let how: urg_editor::properties::Adjust =
        serde_json::from_str(r#"{"add": {"position_x": 10}}"#).expect("an adjustment");
    assert_eq!(
        chart
            .adjust_notes("Right", None, &selection, &how)
            .expect("the adjustment"),
        before.len()
    );
    for (old, new) in before.iter().zip(notes(&chart)) {
        assert!((new.position_x - old.position_x - 10.0).abs() < 1e-9);
    }
    assert_eq!(chart.undo().as_deref(), Some("Right"));
    let bad: urg_editor::properties::Adjust =
        serde_json::from_str(r#"{"multiply": {"size": -1}}"#).expect("an adjustment");
    assert!(matches!(
        chart.adjust_notes("Bad", None, &selection, &bad),
        Err(ApiError::Properties(_))
    ));
}

#[test]
fn line_looks_give_each_line_its_look() {
    let chart = Chart::read(RPE, None).expect("the RPE sample reads");
    let looks = chart.line_looks(None, 0.0, None).expect("the looks");
    let lines = chart.chart(None).expect("the chart").lines.as_ref().expect("lines");
    assert_eq!(
        looks.iter().map(|look| look.id).collect::<Vec<_>>(),
        lines.lines.iter().map(|line| line.id.0).collect::<Vec<_>>()
    );
    let json = serde_json::to_value(&looks[0]).expect("JSON");
    assert!(json.get("alpha").is_some() && json.get("id").is_some());
    assert!(matches!(
        chart.line_looks(None, f64::NAN, None),
        Err(ApiError::PoseBeat(_))
    ));
    let ring = Chart::read(b"&first=0\n&inote_5=(120){4}1,E\n", None).expect("the chart reads");
    assert!(ring.line_looks(None, 0.0, None).expect("no lines").is_empty());
}

#[test]
fn charts_are_copied_and_imported_with_their_files() {
    let mut target = Chart::read(SIMAI, None).expect("the Simai sample reads");
    target
        .set_file("track.ogg", b"ours".to_vec())
        .expect("the audio is taken");
    let mut source = Chart::read(SIMAI, None).expect("the Simai sample reads");
    source
        .set_file("track.ogg", b"theirs".to_vec())
        .expect("the audio is taken");
    let first = source.document().charts[0].id.clone();
    let charts = target.document().charts.len();

    let copy = target
        .import_chart("Copy", None, &first, Some("copy"))
        .expect("a copy plans");
    assert_eq!(copy.chart, "copy");
    assert!(copy.files.is_empty());
    assert_eq!(
        target.document().chart("copy").and_then(|chart| chart.music.as_deref()),
        Some("music")
    );

    let plan = target
        .import_chart("Import", Some(&source), &first, None)
        .expect("an import plans");
    assert_eq!(plan.chart, format!("{first}-2"));
    let music = target
        .document()
        .chart(&plan.chart)
        .and_then(|chart| chart.music.clone());
    assert_eq!(music.as_deref(), Some("music-2"));
    let path = format!("imported/{first}-2/track.ogg");
    assert_eq!(plan.files[0].to, path);
    assert!(target.file_paths().contains(&path));
    assert!(target.missing_resources().is_empty());
    assert_eq!(target.document().charts.len(), charts + 2);

    assert!(matches!(
        target.import_chart("Import", Some(&source), "missing", None),
        Err(ApiError::ChartImport(_))
    ));
    assert_eq!(target.document().charts.len(), charts + 2);

    let single = target.extract_chart(&plan.chart).expect("the chart extracts");
    assert_eq!(single.document().charts.len(), 1);
    assert_eq!(single.file_paths(), [path]);
    assert!(single.missing_resources().is_empty());
}

#[test]
fn a_copied_chart_shares_its_lines_until_one_changes() {
    let mut chart = Chart::read(RPE, None).expect("the RPE sample reads");
    let original = chart.document().charts[0].id.clone();
    chart
        .import_chart("Copy", None, &original, Some("copy"))
        .expect("the chart copies");
    let lines = &chart.document().charts[0].lines.as_ref().expect("lines").lines;
    let first = lines[0].id.0;
    let copied: Vec<u64> = chart
        .document()
        .chart("copy")
        .expect("the copy")
        .lines
        .as_ref()
        .expect("lines")
        .lines
        .iter()
        .map(|line| line.id.0)
        .collect();
    assert_eq!(
        chart.line_shared_with(&original, first),
        [("copy".to_owned(), copied[0])]
    );
    assert!(chart.line_shared_with("nope", first).is_empty());

    let mut line = lines[0].clone();
    line.z_order += 5;
    chart
        .edit(
            "Raise",
            vec![urg_editor::Edit::UpdateSharedLine {
                chart: original.clone(),
                line,
            }],
        )
        .expect("the edit applies");
    let copy = &chart
        .document()
        .chart("copy")
        .expect("the copy")
        .lines
        .as_ref()
        .expect("lines")
        .lines[0];
    assert_eq!(
        copy.z_order,
        chart.document().charts[0].lines.as_ref().expect("lines").lines[0].z_order
    );
}

#[test]
fn line_frames_say_what_is_drawn_as_the_notes_are_played() {
    let chart = Chart::read(RPE, None).expect("the RPE sample reads");
    let scene = chart.line_scene(None, None).expect("the sample has lines");
    let auto = crate::line_frame(&scene, 0.0, None).expect("a frame");
    let places: Vec<(u64, f64, f64)> = auto.lines.iter().map(|line| (line.id, line.x, line.y)).collect();
    assert_eq!(
        places,
        [(1, 0.0, -250.0), (2, 0.0, -150.0)],
        "lines are where linePoses puts them"
    );
    assert_eq!((auto.lines[0].opacity, auto.lines[1].opacity), (1.0, 0.0));
    let note = |frame: &crate::LineFrameView, id: u64| frame.notes.iter().find(|note| note.id == id).cloned();
    let tap = note(&auto, 3).expect("the first Tap is coming");
    assert_eq!((tap.line, tap.x, tap.is_mirrored, tap.opacity), (1, -375.0, false, 1.0));
    assert!(
        auto.notes.iter().all(|note| !note.is_each),
        "no two notes of the sample share a time"
    );
    assert!(
        tap.y > -250.0 && tap.hold.is_none(),
        "it comes down from above its line"
    );
    let hold = note(&auto, 5).and_then(|note| note.hold).expect("the Hold is coming");
    assert!(hold.has_head);

    assert_eq!(
        crate::line_frame(&scene, 0.0, Some("{}")).expect("a frame"),
        auto,
        "before any note's time, auto play and nothing played look the same"
    );
    let played = crate::line_frame(&scene, 0.0, Some(r#"{"3": "hit", "5": "missed"}"#)).expect("a frame");
    assert!(note(&played, 3).is_none(), "a Tap that was hit is not drawn");
    assert_eq!(
        note(&played, 5).map(|note| note.opacity),
        Some(0.5),
        "a missed Hold is drawn faded"
    );
    assert_eq!(
        crate::line_frame(&scene, 0.5, None)
            .expect("a frame")
            .notes
            .iter()
            .find(|note| note.id == 3),
        None,
        "auto play has hit the first Tap by then"
    );

    assert!(matches!(
        crate::line_frame(&scene, f64::NAN, None),
        Err(crate::ApiError::FrameTime(_))
    ));
    for played in ["[", r#"{"3": "played"}"#] {
        assert!(matches!(
            crate::line_frame(&scene, 0.0, Some(played)),
            Err(crate::ApiError::NotesPlayed(_))
        ));
    }
    let ring = Chart::read(b"&first=0\n&inote_5=(120){4}1,E\n", None).expect("a Simai chart reads");
    assert!(matches!(ring.line_scene(None, None), Err(crate::ApiError::NoLines(_))));
    assert!(!scene.has_alpha_codes());
    // A PEC line at -2 covers what is below it rather than hiding its notes.
    let pec = Chart::read(
        b"0\nbp 0 120\ncv 0 0 7\nca 0 0 -2\nn1 0 4 1024 1 0\n",
        Some(crate::Format::Pec),
    )
    .expect("a PEC chart reads");
    let coded = pec.line_scene(None, None).expect("the chart has lines");
    assert!(coded.has_alpha_codes());
    assert_eq!(
        crate::line_frame(&coded, 1.0, Some("{}")).expect("a frame").notes.len(),
        1
    );
}

#[test]
fn ring_frames_say_what_is_drawn_as_the_notes_are_played() {
    let chart = Chart::read(b"&first=0\n&inote_5=(120){4},1,B1,1-5[4:1],E\n", None).expect("a Simai chart reads");
    let scene = chart.ring_scene(None, None, None).expect("the chart has ring notes");
    let frame = crate::ring_frame(&scene, 0.45, None, None).expect("a frame");
    let tap = frame.notes.first().expect("the Tap is coming");
    let json = serde_json::to_value(tap).expect("a frame is JSON");
    assert_eq!(
        (&json["part"], &json["key"], &json["style"], &json["is_head"]),
        (&"tap".into(), &1.into(), &"ring".into(), &false.into()),
        "{json}"
    );
    let distance = |frame: &crate::RingFrameView| frame.notes[0].x.hypot(frame.notes[0].y);
    assert!(distance(&frame) < 1.0 && distance(&frame) > 0.8);
    let faster = chart
        .ring_scene(None, Some(r#"{"tap_speed": 9.5}"#), None)
        .expect("settings read");
    assert!(
        distance(&crate::ring_frame(&faster, 0.45, None, None).expect("a frame")) < distance(&frame),
        "faster notes are further from the ring at the same time before it"
    );
    let id = tap.id.to_string();
    let hit = crate::ring_frame(&scene, 0.45, Some(&format!(r#"{{"{id}": "hit"}}"#)), None).expect("a frame");
    assert!(
        hit.notes.iter().all(|note| note.id != tap.id),
        "a Tap that was hit is not drawn"
    );

    let touch = crate::ring_frame(&scene, 0.95, None, None).expect("a frame");
    let touch = serde_json::to_value(&touch.notes).expect("a frame is JSON");
    let touch = touch
        .as_array()
        .and_then(|notes| notes.iter().find(|note| note["part"] == "touch"))
        .expect("the Touch is closing in");
    assert_eq!(touch["area"], "B1", "{touch}");

    let sliding = crate::ring_frame(&scene, 2.25, None, None).expect("a frame");
    let parts: Vec<String> = sliding
        .notes
        .iter()
        .map(|note| {
            serde_json::to_value(note).expect("JSON")["part"]
                .as_str()
                .unwrap_or("")
                .to_owned()
        })
        .collect();
    assert_eq!(parts, ["slide_path", "slide_star"]);
    let star = serde_json::to_value(&sliding.notes[1]).expect("JSON");
    assert_eq!(star["fan"], serde_json::Value::Null, "{star}");
    let path = serde_json::to_value(&sliding.notes[0]).expect("JSON");
    assert_eq!(
        path["passed"], path["progress"],
        "auto play hides arrows as far as the star: {path}"
    );
    let slide = sliding.notes[0].id;
    let played = format!(r#"{{"{slide}": "hit"}}"#);
    let passed = format!(r#"[{{"id": {slide}, "track": 0, "passed": 0.125}}]"#);
    let judged = crate::ring_frame(&scene, 2.25, Some(&played), Some(&passed)).expect("a frame");
    let path = serde_json::to_value(&judged.notes[0]).expect("JSON");
    assert_eq!(path["passed"], 0.125, "{path}");
    assert!(matches!(
        crate::ring_frame(&scene, 2.25, Some(&played), Some(r#"[{"id": 1}]"#)),
        Err(crate::ApiError::PathsPassed(_))
    ));

    for settings in [r#"{"speed": 1}"#, r#"{"tap_speed": "fast"}"#, "["] {
        assert!(matches!(
            chart.ring_scene(None, Some(settings), None),
            Err(crate::ApiError::RingSettings(_))
        ));
    }
    for settings in [
        r#"{"touch_speed": 0}"#,
        r#"{"appear_rate": -1}"#,
        r#"{"appear_rate": 0}"#,
    ] {
        assert!(matches!(
            chart.ring_scene(None, Some(settings), None),
            Err(crate::ApiError::RingSettingsRange)
        ));
    }
    assert!(matches!(
        crate::ring_frame(&scene, f64::INFINITY, None, None),
        Err(crate::ApiError::FrameTime(_))
    ));
    let lines = Chart::read(RPE, None).expect("the RPE sample reads");
    assert!(matches!(
        lines.ring_scene(None, None, None),
        Err(crate::ApiError::NoRing(_))
    ));
}

#[test]
fn scenes_draw_with_the_runs_visual_mods() {
    let chart = Chart::read(b"&first=0\n&inote_5=(120){4},1,B1,1-5[4:1],E\n", None).expect("a Simai chart reads");
    let paths = |frame: &crate::RingFrameView| {
        frame
            .notes
            .iter()
            .filter(|note| matches!(note.part, crate::RingPartView::SlidePath { .. }))
            .count()
    };
    let plain = chart.ring_scene(None, None, None).expect("the chart has ring notes");
    let frame = crate::ring_frame(&plain, 1.4, None, None).expect("a frame");
    assert_eq!(paths(&frame), 1);
    let mods = r#"[{"mod": "hide_slide_tracks"}, {"mod": "note_size", "scale": 2}, {"mod": "hidden"}]"#;
    let modded = chart.ring_scene(None, None, Some(mods)).expect("the mods read");
    let veiled = crate::ring_frame(&modded, 1.4, None, None).expect("a frame");
    assert_eq!(paths(&veiled), 0);
    let star = |frame: &crate::RingFrameView| {
        frame
            .notes
            .iter()
            .find(|note| matches!(note.part, crate::RingPartView::SlideStar { .. }))
            .map(|note| note.scale)
    };
    // The star still moves along the hidden path, twice as large.
    let moving = |scene| crate::ring_frame(scene, 2.2, None, None).expect("a frame");
    let (before, after) = (star(&moving(&plain)), star(&moving(&modded)));
    let (Some(before), Some(after)) = (before, after) else {
        panic!("the star moves at 2.2 s: {before:?} {after:?}")
    };
    assert!((after - 2.0 * before).abs() < 1e-9, "{before} {after}");
    // Hidden covers the Tap just before the ring.
    assert!(
        !crate::ring_frame(&plain, 0.45, None, None)
            .expect("a frame")
            .notes
            .is_empty()
    );
    assert!(
        crate::ring_frame(&modded, 0.45, None, None)
            .expect("a frame")
            .notes
            .iter()
            .all(|note| !matches!(note.part, crate::RingPartView::Tap { is_head: false, .. }))
    );
    assert!(matches!(
        chart.ring_scene(None, None, Some("{")),
        Err(crate::ApiError::Mods(_))
    ));
    assert!(matches!(
        chart.ring_scene(None, None, Some(r#"[{"mod": "note_size", "scale": 0}]"#)),
        Err(crate::ApiError::ModSettings(_))
    ));
    let lines = Chart::read(RPE, None).expect("the RPE sample reads");
    let hidden = lines
        .line_scene(None, Some(r#"[{"mod": "hide_lines"}]"#))
        .expect("the mods read");
    let frame = crate::line_frame(&hidden, 1.0, None).expect("a frame");
    assert!(frame.lines.iter().all(|line| line.opacity == 0.0));
}

#[test]
fn line_effects_show_where_hits_were_made() {
    let chart = Chart::read(RPE, None).expect("the RPE sample reads");
    let scene = chart.line_scene(None, None).expect("the sample has lines");
    let frame = crate::line_frame(&scene, 0.0, None).expect("a frame");
    let tap = frame
        .notes
        .iter()
        .find(|note| note.id == 3)
        .expect("the first Tap")
        .clone();
    let hits = r#"[{"id": 3, "is_perfect": true, "from": 1.0}]"#;
    let effects = crate::line_effects(&scene, 1.1, 1.0, Some(hits)).expect("effects");
    assert_eq!(effects.len(), 1);
    let effect = effects[0];
    assert_eq!((effect.id, effect.line, effect.is_perfect), (3, tap.line, true));
    assert!((effect.progress - 0.2).abs() < 1e-9, "{effect:?}");
    assert!(
        crate::line_effects(&scene, 1.6, 1.0, Some(hits))
            .expect("effects")
            .is_empty()
    );
    assert!(matches!(
        crate::line_effects(&scene, 1.0, 0.0, None),
        Err(crate::ApiError::EffectRate(_))
    ));
    assert!(matches!(
        crate::line_effects(&scene, f64::NAN, 1.0, None),
        Err(crate::ApiError::FrameTime(_))
    ));
    assert!(matches!(
        crate::line_effects(&scene, 1.0, 1.0, Some(r#"[{"id": 3}]"#)),
        Err(crate::ApiError::Hits(_))
    ));
    // Auto play hits each note at its time.
    let shown = (0..200).any(|step| {
        !crate::line_effects(&scene, f64::from(step) * 0.05, 1.0, None)
            .expect("effects")
            .is_empty()
    });
    assert!(shown, "auto play leaves effects");
}

#[test]
fn every_name_the_page_can_pass_reads() {
    use urg_gameplay::ring::{ButtonScheme, SlideScheme, Strictness, TouchScheme};
    assert!(matches!(parse_target("ring"), Ok(Target::Ring)));
    assert!(matches!(parse_target("lines"), Ok(Target::Lines)));
    assert!(matches!(parse_target("both"), Err(ApiError::UnknownTarget(name)) if name == "both"));
    assert_eq!(parse_unit("seconds", 60).expect("a unit"), urg_playback::Unit::Seconds);
    assert_eq!(
        parse_unit("measures", 60).expect("a unit"),
        urg_playback::Unit::Measures
    );
    let schemes = crate::parse_schemes(Some("any"), "any", "keys", false).expect("schemes");
    assert_eq!(
        (schemes.buttons, schemes.touch, schemes.slide),
        (ButtonScheme::AnyKey, TouchScheme::AnyKey, SlideScheme::Keys)
    );
    let touch = crate::parse_schemes(None, "areas", "areas", true).expect("schemes");
    assert_eq!((touch.touch, touch.slide), (TouchScheme::Areas, SlideScheme::Areas));
    for (touch, slide, kind, expected) in [
        ("areas", "auto", "touch", "auto, any or keys"),
        ("auto", "areas", "slide", "auto, hold or keys"),
    ] {
        let error = crate::parse_schemes(None, touch, slide, false).expect_err("areas need a touch screen");
        assert!(
            matches!(&error, ApiError::UnknownScheme { kind: k, name, expected: e }
                if *k == kind && name == "areas" && *e == expected),
            "{error:?}"
        );
    }
    for (name, strictness) in [
        ("maji", Strictness::Maji),
        ("gachi", Strictness::Gachi),
        ("gori", Strictness::Gori),
    ] {
        let rules = RingRules {
            strictness: Some(name),
            ..RingRules::default()
        };
        assert_eq!(crate::ring_rules(rules).expect("rules").strictness, strictness);
    }
    assert!(crate::note_palette("falling").is_ok());
}

#[test]
fn ring_frames_draw_holds_and_fan_stars() {
    let chart = Chart::read(b"&first=0\n&inote_5=(120){4},1h[4:1],1w5[4:1],E\n", None).expect("a Simai chart reads");
    let scene = chart.ring_scene(None, None, None).expect("the chart has ring notes");
    let parts = |at: f64| -> Vec<serde_json::Value> {
        let frame = crate::ring_frame(&scene, at, None, None).expect("a frame");
        frame
            .notes
            .iter()
            .map(|note| serde_json::to_value(note).expect("JSON"))
            .collect()
    };
    let coming = parts(0.45);
    let hold = coming
        .iter()
        .find(|note| note["part"] == "hold")
        .expect("the Hold is coming");
    assert_eq!(hold["key"], 1, "{hold}");
    assert!(hold["tail_x"].is_number() && hold["has_tail"].is_boolean(), "{hold}");
    let fans: Vec<String> = parts(1.75)
        .iter()
        .filter(|note| note["part"] == "slide_star")
        .filter_map(|note| note["fan"].as_str().map(str::to_owned))
        .collect();
    assert!(fans.contains(&"clockwise".to_owned()), "{fans:?}");
    assert!(fans.contains(&"counterclockwise".to_owned()), "{fans:?}");
}

#[test]
fn a_chart_lists_its_cue_moments_textures_and_history_limits() {
    let mut chart = Chart::read(b"&first=0\n&inote_5=(120){4}1,2h[4:1],E\n", None).expect("a Simai chart reads");
    let tags: Vec<String> = chart
        .moments(None)
        .expect("the moments")
        .into_iter()
        .map(|moment| moment.tag)
        .collect();
    assert_eq!(tags, ["note.tap", "note.hold"]);
    assert!(chart.line_textures(None).expect("no lines").is_empty());
    assert!(chart.moments(Some("missing")).is_err());
    let notes = &chart.chart(None).expect("a chart").ring.as_ref().expect("a ring").notes;
    let selection = urg_editor::clipboard::Selection {
        ring_notes: notes.iter().map(|note| note.id).collect(),
        ..Default::default()
    };
    chart.set_history_limits(Some(1), None);
    for label in ["First", "Second"] {
        chart
            .move_selection(label, None, &selection, urg_core::Rational::ONE)
            .expect("the move");
    }
    assert_eq!(chart.history().undo, ["Second"], "one step is kept");
    assert!(chart.history_size() > 0);
}
