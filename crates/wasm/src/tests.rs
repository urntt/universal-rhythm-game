use std::io::Cursor;
use std::path::Path;

use urg_converter::{ConversionError, FlickMapping, Options, Strategy, Target};
use urg_core::Location;
use urg_urc::package;

use crate::{ApiError, Chart, Format, detect, parse_options, parse_target};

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
fn strict_conversion_stops() {
    let chart = Chart::read(SIMAI, None).expect("the Simai sample reads");
    let strict = Options::from(Strategy::Strict);
    assert!(matches!(
        chart.convert(Target::Lines, &strict),
        Err(ApiError::Conversion(ConversionError::NotExact(_)))
    ));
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
fn packages_read_without_their_resources() {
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

    // Packages are read only, and a zip that is neither still reads as URC.
    assert!(matches!(
        first.export(Format::Adx, None),
        Err(ApiError::ReadOnly("adx"))
    ));
    assert!(matches!(
        chart.export(Format::Pez, None),
        Err(ApiError::ReadOnly("pez"))
    ));
    let (rpe, _) = chart.export(Format::Rpe, None).expect("the chart writes as RPE");
    assert_eq!(detect(&rpe), Some(Format::Rpe));
    let other = zip_of(&[("notes.txt", b"hello")]);
    assert_eq!(detect(&other), Some(Format::Urc));
    assert!(matches!(Chart::read(&other, None), Err(ApiError::Package(_))));
}
