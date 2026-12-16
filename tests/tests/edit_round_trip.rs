//! M1 acceptance: a chart edited through the Rust API and exported reads back with the edit applied and everything
//! else intact.

use std::path::Path;

use urg_core::Rational;
use urg_format_rpe::Rpe;
use urg_format_simai::Simai;
use urg_urc::line::EventValue;
use urg_urc::ring::{Key, RingNoteKind};
use urg_urc::{ChartFormat, Document, ExportOptions};

fn sample(path: &str) -> Vec<u8> {
    std::fs::read(Path::new(env!("CARGO_MANIFEST_DIR")).join("samples").join(path)).expect("the sample exists")
}

fn reread(format: &dyn ChartFormat, document: &Document) -> Document {
    let exported = format
        .export(document, &ExportOptions::default())
        .expect("the edited chart exports");
    assert!(exported.diagnostics.is_empty(), "{:?}", exported.diagnostics);
    let reread = format.import(&exported.bytes).expect("the exported chart reads back");
    assert!(reread.diagnostics.is_empty(), "{:?}", reread.diagnostics);
    reread.document
}

#[test]
fn editing_a_simai_tap_leaves_the_next_slide_alone() {
    let mut document = Simai
        .import(&sample("simai/features/maidata.txt"))
        .expect("the sample reads")
        .document;
    let notes = &mut document.charts[0].ring.as_mut().expect("a ring chart").notes;

    // The tap on key 5 at beat 10 (`1/5`) sits just before the slides `1-5[4:1]*-7[4:1]` at beat 11.
    let tap = notes
        .iter()
        .position(|note| {
            note.beat == Rational::from(10) && matches!(note.kind, RingNoteKind::Tap { key, .. } if key.number() == 5)
        })
        .expect("the tap on key 5 at beat 10");
    let slide = notes
        .iter()
        .position(|note| note.beat == Rational::from(11) && matches!(note.kind, RingNoteKind::Slide { .. }))
        .expect("the slide at beat 11");
    let slide_before = notes[slide].kind.clone();
    if let RingNoteKind::Tap { key, .. } = &mut notes[tap].kind {
        *key = Key::new(3).expect("3 is a key");
    }
    notes[tap].modifiers.is_break = true;

    let reread = reread(&Simai, &document);
    assert_eq!(reread, document, "the edit reads back and nothing else changes");

    let notes = &reread.charts[0].ring.as_ref().expect("a ring chart").notes;
    let edited = notes
        .iter()
        .find(|note| note.beat == Rational::from(10) && note.modifiers.is_break)
        .expect("the edited tap");
    assert!(matches!(edited.kind, RingNoteKind::Tap { key, .. } if key.number() == 3));
    let slide = notes
        .iter()
        .find(|note| note.beat == Rational::from(11) && matches!(note.kind, RingNoteKind::Slide { .. }))
        .expect("the slide");
    // Same wait, same movement time and same path for both tracks.
    assert_eq!(slide.kind, slide_before);
}

#[test]
fn editing_an_rpe_note_and_event_keeps_the_lines_and_unknown_fields() {
    let mut document = Rpe
        .import(&sample("rpe/features/chart.json"))
        .expect("the sample reads")
        .document;
    let lines = &mut document.charts[0].lines.as_mut().expect("a line chart").lines;
    lines[0].notes[0].position_x = -300.0;
    lines[0].layers[0].rotate[1].to = EventValue::Number(45.0);

    let reread = reread(&Rpe, &document);
    assert_eq!(reread, document, "the edit reads back and nothing else changes");
    let lines = &reread.charts[0].lines.as_ref().expect("a line chart").lines;
    assert_eq!(lines[0].notes[0].position_x, -300.0);
    assert_eq!(lines[1].parent, Some(lines[0].id), "the child line keeps its parent");
    assert!(
        lines[1]
            .extensions
            .object("rpe")
            .is_some_and(|data| data.contains_key("futureField"))
    );
}
