//! Noise areas that stand for converted mines (D830), and the writers that keep or leave them out.

use serde_json::Value;
use urg_converter::{MineLayout, Options, Target, convert_with};
use urg_format_pez::{ChartEncoding, export_with_encoding, noise_file_name};
use urg_format_simai::Simai;
use urg_urc::{ChartFormat, Document, ExportOptions};

/// A tap, a Tap mine, a tap, a C Touch mine, a mine Hold one beat long and an A Touch mine, a beat apart at 120 BPM,
/// with the audio starting half a second before beat 0.
const CHART: &str = "&title=Mines\n&first=0.5\n&inote_1=(120){4}1,2m,3,Cm,{4}4h[4:1]m,A5m,E\n";

fn converted(mines: MineLayout) -> Document {
    let imported = Simai.import(CHART.as_bytes()).expect("reads").document;
    let options = Options {
        mines,
        ..Options::default()
    };
    convert_with(&imported, Target::Lines, &options).expect("converts").0
}

fn close(value: &Value, expected: f64) {
    let actual = value.as_f64().expect("a number");
    assert!((actual - expected).abs() < 1e-9, "{actual} != {expected}");
}

#[test]
fn mines_become_noise_areas_where_they_are_judged_and_their_notes_go() {
    let document = converted(MineLayout::Block);
    let chart = &document.charts[0];
    let notes: Vec<_> = chart
        .lines
        .iter()
        .flat_map(|f| &f.lines)
        .flat_map(|l| &l.notes)
        .collect();
    assert_eq!(notes.len(), 2, "only the two plain taps stay: {notes:?}");
    let areas = urg_urc::noise::areas(chart);
    assert_eq!(areas.len(), 4);
    // The Tap mine on key 2 at beat 1, one second into the audio, covers lane 2 on the line.
    let tap = areas[0];
    assert!(
        (tap.x - (-337.5)).abs() < 1e-9 && (tap.y - (-300.0)).abs() < 1e-9,
        "{tap:?}"
    );
    assert!((tap.enable - (1.0 - 3.0 / 60.0)).abs() < 1e-9 && (tap.disable - (1.0 + 3.0 / 60.0)).abs() < 1e-9);
    assert!((tap.appear - (tap.enable - 1.0)).abs() < 1e-9 && tap.disappear == tap.disable);
    // The C Touch mine, two seconds in, hovers where its drag would, and covers its own time.
    let touch = areas[1];
    assert!(touch.x.abs() < 1e-9 && touch.y > -300.0, "{touch:?}");
    assert!(touch.enable < 2.0 && touch.disable > 2.0, "{touch:?}");
    // The mine Hold, from 2.5 to 3 seconds, covers its spot until just after it ends.
    let hold = areas[2];
    assert!((hold.disable - (3.0 + 3.0 / 60.0)).abs() < 1e-9, "{hold:?}");

    // The default drops them without areas, and a preview shows gray fakes without areas.
    for layout in [MineLayout::Drop, MineLayout::Fake] {
        assert!(urg_urc::noise::areas(&converted(layout).charts[0]).is_empty());
    }
}

#[test]
fn an_official_chart_holds_the_areas_on_its_own_clock() {
    let document = converted(MineLayout::Block);
    let written = urg_format_pgr::Pgr
        .export(&document, &ExportOptions::default())
        .expect("writes");
    let chart: Value = serde_json::from_slice(&written.bytes).expect("json");
    let list = chart["blockAreaList"].as_array().expect("a list");
    assert_eq!(list.len(), 4);
    // Beat 0 is half a second into the audio, so the Tap mine is half a second into the chart.
    close(&list[0]["enableTime"], 0.5 - 3.0 / 60.0);
    close(&list[0]["bottomLeftPercentage"]["x"], 0.2);
    close(&list[0]["topRightPercentage"]["x"], 0.3);
    assert!(!written.diagnostics.iter().any(|d| d.code.ends_with("noise_areas")));
}

#[test]
fn an_official_chart_read_back_keeps_its_areas() {
    let document = converted(MineLayout::Block);
    let written = urg_format_pgr::Pgr
        .export(&document, &ExportOptions::default())
        .expect("writes");
    let read = urg_format_pgr::Pgr.import(&written.bytes).expect("reads");
    assert!(
        read.diagnostics.iter().all(|d| !d.code.contains("noise")),
        "{:?}",
        read.diagnostics
    );
    let before = urg_urc::noise::areas(&document.charts[0]);
    let after = urg_urc::noise::areas(&read.document.charts[0]);
    assert_eq!(before.len(), after.len());
    for (before, after) in before.iter().zip(&after) {
        let pairs = [
            (before.x, after.x),
            (before.y, after.y),
            (before.width, after.width),
            (before.height, after.height),
            (before.appear, after.appear),
            (before.enable, after.enable),
            (before.disable, after.disable),
            (before.disappear, after.disappear),
        ];
        assert!(pairs.iter().all(|(a, b)| (a - b).abs() < 1e-6), "{before:?} {after:?}");
    }
    let again = urg_format_pgr::Pgr
        .export(&read.document, &ExportOptions::default())
        .expect("writes again");
    let list = |bytes: &[u8]| serde_json::from_slice::<Value>(bytes).expect("json")["blockAreaList"].clone();
    assert_eq!(list(&again.bytes), list(&written.bytes));
}

#[test]
fn a_phira_package_with_an_rpe_chart_puts_the_areas_in_the_file_phira_pro_reads() {
    let document = converted(MineLayout::Block);
    let exported = export_with_encoding(&document, &ExportOptions::default(), ChartEncoding::Rpe).expect("writes");
    assert_eq!(noise_file_name(ChartEncoding::Rpe), "chart.blockAreaList.json");
    let (name, bytes) = exported.files.first().expect("a noise file");
    assert_eq!(name, "chart.blockAreaList.json");
    let file: Value = serde_json::from_slice(bytes).expect("json");
    let list = file["blockAreaList"].as_array().expect("a list");
    assert_eq!(list.len(), 4);
    assert!(
        !exported.diagnostics.iter().any(|d| d.code.ends_with("noise_areas")),
        "{:?}",
        exported.diagnostics
    );
    // The package moves beat 0 to the start of the audio for Phira's clock; the areas move with the notes.
    let chart: Value = serde_json::from_slice(&exported.chart).expect("json");
    let taps: Vec<f64> = chart["judgeLineList"][0]["notes"]
        .as_array()
        .expect("notes")
        .iter()
        .map(|note| {
            let time = &note["startTime"];
            let beat = time[0].as_f64().unwrap() + time[1].as_f64().unwrap() / time[2].as_f64().unwrap();
            beat * 0.5 - chart["META"]["offset"].as_f64().unwrap() / 1000.0
        })
        .collect();
    // The first tap is a beat before the Tap mine and the second a beat after it.
    let enable = list[0]["enableTime"].as_f64().unwrap();
    assert!(
        (taps[0] + 0.5 - (enable + 3.0 / 60.0)).abs() < 1e-9,
        "{taps:?} {enable}"
    );
    assert!(
        (taps[1] - 0.5 - (enable + 3.0 / 60.0)).abs() < 1e-9,
        "{taps:?} {enable}"
    );
}

#[test]
fn writers_without_a_place_for_noise_areas_say_they_left_them_out() {
    let document = converted(MineLayout::Block);
    let options = ExportOptions::default();
    let codes =
        |diagnostics: &[urg_core::Diagnostic]| -> Vec<String> { diagnostics.iter().map(|d| d.code.clone()).collect() };
    let rpe = urg_format_rpe::Rpe.export(&document, &options).expect("writes");
    assert!(codes(&rpe.diagnostics).contains(&"rpe.export.noise_areas".to_owned()));
    let pec = urg_format_pec::Pec.export(&document, &options).expect("writes");
    assert!(codes(&pec.diagnostics).contains(&"pec.export.noise_areas".to_owned()));
    let pbc = urg_format_pbc::Pbc.export(&document, &options).expect("writes");
    assert!(codes(&pbc.diagnostics).contains(&"pbc.export.noise_areas".to_owned()));
    let package = export_with_encoding(&document, &options, ChartEncoding::Pec).expect("writes");
    assert!(package.files.is_empty());
    assert!(codes(&package.diagnostics).contains(&"pec.export.noise_areas".to_owned()));
}
