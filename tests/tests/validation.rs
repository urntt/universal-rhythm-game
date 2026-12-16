//! Each check of `urg_urc::validate`, triggered one at a time on a copy of a sample, must report its code at the
//! broken object.

use std::path::Path;

use urg_core::{Location, Rational};
use urg_format_rpe::Rpe;
use urg_format_simai::Simai;
use urg_urc::line::LineNoteKind;
use urg_urc::ring::{PathStep, RingNoteKind, SlideDuration, SlideShape, TouchArea, TouchGroup};
use urg_urc::{ChartFormat, Document, FormatVersion, validate};

fn sample(format: &dyn ChartFormat, path: &str) -> Document {
    let bytes = std::fs::read(Path::new(env!("CARGO_MANIFEST_DIR")).join("samples").join(path)).expect("sample");
    let document = format.import(&bytes).expect("the sample reads").document;
    assert!(validate(&document).is_empty(), "the untouched sample {path} is valid");
    document
}

fn ring() -> Document {
    sample(&Simai, "simai/features/maidata.txt")
}

fn lines() -> Document {
    sample(&Rpe, "rpe/features/chart.json")
}

/// Asserts that `code` is reported, at object `object` of the first chart when one is given.
fn reports(document: &Document, code: &str, object: Option<u64>) {
    let found = validate(document);
    let chart = document.charts[0].id.clone();
    assert!(
        found.iter().any(|diagnostic| diagnostic.code == code
            && object.is_none_or(|object| diagnostic.location
                == Some(Location::Object {
                    chart: chart.clone(),
                    object
                }))),
        "{code} at {object:?} not in {found:#?}"
    );
}

fn first_slide(document: &mut Document) -> (u64, &mut Vec<urg_urc::ring::SlideTrack>) {
    let notes = &mut document.charts[0].ring.as_mut().expect("ring").notes;
    notes
        .iter_mut()
        .find_map(|note| match &mut note.kind {
            RingNoteKind::Slide { tracks, .. } => Some((note.id.0, tracks)),
            _ => None,
        })
        .expect("the sample has a slide")
}

#[test]
fn a_newer_major_version_is_refused() {
    let mut document = ring();
    document.version = FormatVersion { major: 9, minor: 0 };
    reports(&document, "urc.unsupported_version", None);
}

#[test]
fn a_chart_without_a_playfield_is_noted() {
    let mut document = ring();
    document.charts[0].ring = None;
    reports(&document, "urc.empty_chart", None);
}

#[test]
fn ring_note_order_and_ids_are_checked() {
    let mut document = ring();
    let notes = &mut document.charts[0].ring.as_mut().expect("ring").notes;
    let first = notes[0].id;
    notes[0].beat = Rational::from(-1);
    notes[3].beat = Rational::from(-1);
    notes[2].id = first;
    let unsorted = notes[3].id.0;
    reports(&document, "urc.negative_beat", Some(first.0));
    reports(&document, "urc.unsorted_notes", Some(unsorted));
    reports(&document, "urc.duplicate_object", Some(first.0));
}

#[test]
fn broken_slides_are_reported() {
    let mut document = ring();
    let (id, tracks) = first_slide(&mut document);
    tracks.clear();
    reports(&document, "urc.empty_slide", Some(id));

    let mut document = ring();
    let (id, tracks) = first_slide(&mut document);
    tracks[0].segments.clear();
    reports(&document, "urc.empty_slide", Some(id));

    let mut document = ring();
    let (id, tracks) = first_slide(&mut document);
    tracks[0].segments[0].shape = SlideShape::ViaKey;
    tracks[0].segments[0].via = None;
    reports(&document, "urc.missing_via_key", Some(id));

    let mut document = ring();
    let (id, tracks) = first_slide(&mut document);
    let wait = tracks[0].wait;
    tracks[0].duration = SlideDuration::PerSegment(vec![wait; tracks[0].segments.len() + 1]);
    reports(&document, "urc.slide_duration_count", Some(id));

    let mut document = ring();
    let (id, tracks) = first_slide(&mut document);
    let area = TouchArea::new(TouchGroup::D, 1).expect("D1 exists");
    tracks[0].segments[0].shape = SlideShape::Code {
        steps: vec![PathStep::Node { area }],
    };
    reports(&document, "urc.invalid_path_step", Some(id));

    let mut document = ring();
    let (id, tracks) = first_slide(&mut document);
    tracks[0].segments[0].shape = SlideShape::Code {
        steps: vec![
            PathStep::Turn {
                circle: 0,
                clockwise: true,
            },
            PathStep::Turn {
                circle: 9,
                clockwise: true,
            },
        ],
    };
    reports(&document, "urc.impossible_path", Some(id));
}

#[test]
fn reversed_line_events_and_notes_are_reported() {
    let mut document = lines();
    let line = &mut document.charts[0].lines.as_mut().expect("lines").lines[0];
    let line_id = line.id.0;
    let event = line.layers[0].move_x.first_mut().expect("the sample has a move event");
    event.end = event.start.checked_sub(Rational::from(1)).expect("fits");
    reports(&document, "urc.reversed_event", Some(line_id));

    let mut document = lines();
    let notes = &mut document.charts[0].lines.as_mut().expect("lines").lines[0].notes;
    let note = &mut notes[0];
    note.end_beat = note.beat.checked_sub(Rational::from(1)).expect("fits");
    let reversed = note.id.0;
    reports(&document, "urc.reversed_note", Some(reversed));
}

#[test]
fn a_length_on_a_tap_is_reported() {
    let mut document = lines();
    let notes = &mut document.charts[0].lines.as_mut().expect("lines").lines[0].notes;
    let note = notes
        .iter_mut()
        .find(|note| note.kind == LineNoteKind::Tap)
        .expect("the sample has a tap");
    note.end_beat = note.beat.checked_add(Rational::from(1)).expect("fits");
    let id = note.id.0;
    reports(&document, "urc.length_on_short_note", Some(id));
}

#[test]
fn ids_are_unique_across_lines_and_their_notes() {
    let mut document = lines();
    let lines = &mut document.charts[0].lines.as_mut().expect("lines").lines;
    let line_id = lines[0].id;
    lines[0].notes[0].id = line_id;
    reports(&document, "urc.duplicate_object", Some(line_id.0));
}
