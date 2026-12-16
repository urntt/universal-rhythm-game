//! Warnings and refusals for unusual input that the samples do not reach on their own.

use std::path::Path;

use serde_json::Value;
use urg_converter::{Strategy, Target, convert};
use urg_core::{Location, Rational, Span, TempoError};
use urg_format_rpe::Rpe;
use urg_format_simai::Simai;
use urg_urc::line::LineNoteKind;
use urg_urc::ring::RingNoteKind;
use urg_urc::{ChartFormat, Document, ExportOptions, FormatError};

fn bytes(path: &str) -> Vec<u8> {
    std::fs::read(Path::new(env!("CARGO_MANIFEST_DIR")).join("samples").join(path)).expect("the sample exists")
}

fn ring() -> Document {
    Simai
        .import(&bytes("simai/features/maidata.txt"))
        .expect("reads")
        .document
}

fn lines() -> Document {
    Rpe.import(&bytes("rpe/features/chart.json")).expect("reads").document
}

fn has(codes: impl IntoIterator<Item = String>, code: &str) -> bool {
    codes.into_iter().any(|found| found == code)
}

fn export_codes(format: &dyn ChartFormat, document: &Document) -> Vec<String> {
    let output = format.export(document, &ExportOptions::default()).expect("exports");
    output
        .diagnostics
        .into_iter()
        .map(|diagnostic| diagnostic.code)
        .collect()
}

#[test]
fn simai_export_skips_what_it_cannot_write_and_says_so() {
    let mut document = ring();
    let notes = &mut document.charts[0].ring.as_mut().expect("ring").notes;
    notes[0].beat = Rational::from(-1);
    notes[1].kind = RingNoteKind::Raw {
        format: "another-format".into(),
        text: "??".into(),
    };
    let hold = notes
        .iter_mut()
        .find_map(|note| match &mut note.kind {
            RingNoteKind::Hold { duration, .. } => Some(duration),
            _ => None,
        })
        .expect("the sample has a hold");
    *hold = Span::Seconds(Rational::new(1, 3).expect("a fraction"));

    let codes = export_codes(&Simai, &document);
    for code in [
        "simai.export.negative_beat",
        "simai.export.foreign_raw",
        "simai.export.inexact_number",
    ] {
        assert!(has(codes.clone(), code), "{code} not in {codes:?}");
    }
}

#[test]
fn rpe_import_replaces_broken_lines_and_ignores_missing_fathers() {
    let mut chart: Value = serde_json::from_slice(&bytes("rpe/features/chart.json")).expect("JSON");
    let list = chart["judgeLineList"].as_array_mut().expect("lines");
    list[1]["father"] = Value::from(99);
    list.push(Value::from("not a line"));
    let output = Rpe
        .import(&serde_json::to_vec(&chart).expect("JSON"))
        .expect("still reads");
    let codes: Vec<String> = output.diagnostics.into_iter().map(|d| d.code).collect();
    assert!(has(codes.clone(), "rpe.invalid_line"), "{codes:?}");
    assert!(has(codes.clone(), "rpe.invalid_father"), "{codes:?}");
    let read = &output.document.charts[0].lines.as_ref().expect("lines").lines;
    assert_eq!(
        read.len(),
        3,
        "the broken line is kept as an empty line so later indices stay right"
    );
    assert_eq!(read[1].parent, None);
    assert!(read[2].notes.is_empty());
}

#[test]
fn rpe_export_warns_about_a_custom_canvas_and_refuses_a_ring_chart() {
    let mut document = lines();
    document.charts[0].lines.as_mut().expect("lines").canvas_width = 1920.0;
    assert!(has(export_codes(&Rpe, &document), "rpe.export.canvas_size"));

    let error = Rpe
        .export(&ring(), &ExportOptions::default())
        .expect_err("a ring chart has no lines");
    assert!(matches!(error, FormatError::NothingToExport(_)), "{error}");
}

#[test]
fn lines_to_ring_reports_bpm_factors_and_overlapping_notes() {
    let mut document = lines();
    let line = &mut document.charts[0].lines.as_mut().expect("lines").lines[0];
    line.bpm_factor = 2.0;
    let mut twin = line
        .notes
        .iter()
        .find(|note| note.kind == LineNoteKind::Tap && !note.is_fake)
        .expect("a real tap")
        .clone();
    twin.id = urg_urc::ObjectId(9_000);
    line.notes.push(twin);

    let (_, report) = convert(&document, Target::Ring, Strategy::BestEffort).expect("converts");
    let codes: Vec<String> = report.entries.into_iter().map(|entry| entry.diagnostic.code).collect();
    assert!(has(codes.clone(), "convert.bpm_factor_ignored"), "{codes:?}");
    assert!(has(codes.clone(), "convert.overlap_dropped"), "{codes:?}");
}

#[test]
fn a_zero_bpm_is_refused() {
    let error = urg_core::tempo::beats_to_seconds(Rational::from(1), Rational::ZERO).expect_err("no tempo");
    assert!(matches!(error, TempoError::NonPositiveBpm { .. }), "{error}");
}

#[test]
fn simai_import_replaces_invalid_utf8_and_locates_a_zero_bpm() {
    let mut input = bytes("simai/features/maidata.txt");
    input.splice(7..7, [0xff, 0xfe]);
    let output = Simai.import(&input).expect("still reads");
    assert!(has(
        output.diagnostics.into_iter().map(|d| d.code),
        "simai.invalid_utf8"
    ));

    let output = Simai
        .import(b"&title=x\n&inote_1=(0){4}1,2,\nE\n")
        .expect("reads with the default tempo");
    let bad = output
        .diagnostics
        .iter()
        .find(|diagnostic| diagnostic.code == "simai.invalid_bpm")
        .expect("the zero BPM is reported");
    assert!(
        matches!(bad.location, Some(Location::Text { position, .. }) if position.line == 2 && position.column == 10),
        "{bad:?}"
    );
}

#[test]
fn simai_export_names_an_unknown_chart_and_an_inexact_offset() {
    let mut document = ring();
    let options = ExportOptions {
        chart: Some("nope".into()),
    };
    assert!(matches!(Simai.export(&document, &options), Err(FormatError::UnknownChart(id)) if id == "nope"));

    document.charts[0].timing.offset = Rational::new(1, 3).expect("a fraction");
    assert!(has(export_codes(&Simai, &document), "simai.export.inexact_number"));
}

#[test]
fn ring_to_lines_reports_mines_and_slide_speeds() {
    let mut document = ring();
    let ring = document.charts[0].ring.as_mut().expect("ring");
    ring.notes[0].modifiers.is_mine = true;
    ring.speed_changes.push(urg_urc::ring::SpeedChange {
        beat: Rational::from(2),
        target: urg_urc::ring::SpeedTarget::Slides,
        multiplier: Rational::from(2),
    });
    let (_, report) = convert(&document, Target::Lines, Strategy::BestEffort).expect("converts");
    let codes: Vec<String> = report.entries.into_iter().map(|entry| entry.diagnostic.code).collect();
    assert!(has(codes.clone(), "convert.mine_dropped"), "{codes:?}");
    assert!(has(codes.clone(), "convert.slide_speed_lost"), "{codes:?}");

    let error = convert(&document, Target::Lines, Strategy::Strict).expect_err("a lost mine stops strict conversion");
    assert!(error.to_string().contains("mine"), "{error}");
}
