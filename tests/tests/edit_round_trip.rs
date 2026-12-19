//! M1 acceptance: a chart edited through the Rust API and exported reads back with the edit applied and everything
//! else intact. The `urg-editor` tests also undo and redo the edit before exporting, as the M2 editing core plans.

use std::path::Path;

use urg_core::Rational;
use urg_editor::{Edit, Project};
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

#[test]
fn moving_a_simai_tap_by_id_survives_undo_redo_and_export() {
    let document = Simai
        .import(&sample("simai/features/maidata.txt"))
        .expect("the sample reads")
        .document;
    let chart = document.charts[0].id.clone();
    let original = document.clone();
    let mut project = Project::new(document);

    // The tap on key 5 at beat 10 moves half a beat later. Nothing lies between it and the slides at beat 11, so the
    // notes keep their order and the reread chart gets the same IDs.
    let mut tap = project.document().charts[0]
        .ring
        .as_ref()
        .expect("a ring chart")
        .notes
        .iter()
        .find(|note| {
            note.beat == Rational::from(10) && matches!(note.kind, RingNoteKind::Tap { key, .. } if key.number() == 5)
        })
        .expect("the tap on key 5 at beat 10")
        .clone();
    let id = tap.id;
    let later = Rational::new(21, 2).expect("a beat");
    tap.beat = later;
    project
        .apply(
            "Move tap",
            [Edit::UpdateRingNote {
                chart: chart.clone(),
                note: tap,
            }],
        )
        .expect("the edit applies");
    let edited = project.document().clone();

    assert_eq!(project.undo().as_deref(), Some("Move tap"));
    assert_eq!(project.document(), &original, "undo restores the chart exactly");
    assert_eq!(
        project.ring_note(&chart, id).map(|note| note.beat),
        Some(Rational::from(10))
    );
    project.redo();
    assert_eq!(project.document(), &edited);

    let reread = reread(&Simai, project.document());
    assert_eq!(
        &reread,
        project.document(),
        "the edit reads back and nothing else changes"
    );
    let moved = reread.charts[0]
        .ring
        .as_ref()
        .expect("a ring chart")
        .notes
        .iter()
        .find(|note| note.id == id)
        .expect("the moved tap");
    assert_eq!(moved.beat, later);
}

#[test]
fn undoing_a_replacement_recovers_an_unknown_rpe_type_and_its_siblings() {
    let mut input: serde_json::Value = serde_json::from_slice(&sample("rpe/features/chart.json")).unwrap();
    input["BPMList"][0]["meterHint"] = serde_json::json!([7, 8]);
    let line = &mut input["judgeLineList"][0];
    line["eventLayers"][0]["animationName"] = "intro".into();
    line["notes"][0]["type"] = 91.into();
    line["notes"][0]["customData"] = "unchanged".into();
    let source = serde_json::to_vec(&input).unwrap();
    let original = Rpe.import(&source).unwrap().document;
    let mut project = Project::new(original);
    let chart = &project.document().charts[0];
    let mut note = chart.lines.as_ref().unwrap().lines[0].notes[0].clone();
    note.kind = urg_urc::line::LineNoteKind::Flick;
    let edit = Edit::UpdateLineNote {
        chart: chart.id.clone(),
        note,
    };
    project.apply("Replace unknown note", [edit]).unwrap();

    let verify = |project: &Project, type_id: i32| {
        let bytes = urg_urc::package::document_to_json(project.document()).unwrap();
        let document = urg_urc::package::parse_document(&bytes).unwrap();
        let file = Rpe.export(&document, &ExportOptions::default()).unwrap();
        let output: serde_json::Value = serde_json::from_slice(&file.bytes).unwrap();
        assert_eq!(output["BPMList"][0]["meterHint"], serde_json::json!([7, 8]));
        let line = &output["judgeLineList"][0];
        assert_eq!(line["eventLayers"][0]["animationName"], "intro");
        assert_eq!(line["notes"][0]["type"], type_id);
        assert_eq!(line["notes"][0]["customData"], "unchanged");
    };
    verify(&project, 3);
    project.undo();
    verify(&project, 91);
    project.redo();
    verify(&project, 3);
}

#[test]
fn editing_an_rpe_line_and_note_by_id_survives_undo_redo_and_export() {
    let document = Rpe
        .import(&sample("rpe/features/chart.json"))
        .expect("the sample reads")
        .document;
    let chart = document.charts[0].id.clone();
    let lines = &document.charts[0].lines.as_ref().expect("a line chart").lines;
    let mut note = lines[0].notes[0].clone();
    let mut line = lines[0].clone();
    let original = document.clone();
    let mut project = Project::new(document);

    note.position_x = -300.0;
    line.name = "edited".into();
    line.layers[0].rotate[1].to = EventValue::Number(45.0);
    project
        .apply(
            "Edit line",
            [
                Edit::UpdateLineNote {
                    chart: chart.clone(),
                    note: note.clone(),
                },
                Edit::UpdateLine {
                    chart: chart.clone(),
                    line: line.clone(),
                },
            ],
        )
        .expect("the edits apply");
    project.undo();
    assert_eq!(project.document(), &original);
    project.redo();

    let reread = reread(&Rpe, project.document());
    assert_eq!(
        &reread,
        project.document(),
        "the edits read back and nothing else changes"
    );
    let (_, stored) = Project::new(reread.clone())
        .line_note(&chart, note.id)
        .map(|(line, note)| (line, note.clone()))
        .expect("the note");
    assert_eq!(stored.position_x, -300.0);
    assert_eq!(
        Project::new(reread)
            .line(&chart, line.id)
            .map(|line| line.name.clone())
            .as_deref(),
        Some("edited")
    );
}

/// Inserts a bar at `at` through the editor, exports and reads the chart back, then deletes the same bar again and
/// checks that the original chart comes back (D239).
fn insert_and_delete_a_bar(format: &dyn ChartFormat, document: Document, at: Rational) {
    let chart = document.charts[0].id.clone();
    let original = document.clone();
    let mut project = Project::new(document);
    let bar = Rational::from(4);
    project
        .apply(
            "Insert a bar",
            [Edit::ShiftBeats {
                chart: chart.clone(),
                at,
                beats: bar,
                shared: false,
            }],
        )
        .expect("the bar goes in");
    let inserted = reread(format, project.document());
    assert_eq!(&inserted, project.document(), "the inserted bar reads back");
    let mut project = Project::new(inserted);
    project
        .apply(
            "Delete the bar",
            [Edit::ShiftBeats {
                chart,
                at,
                beats: -bar,
                shared: false,
            }],
        )
        .expect("the bar comes out");
    assert_eq!(
        project.document(),
        &original,
        "deleting the inserted bar gives the chart back"
    );
    assert_eq!(reread(format, project.document()), original);
}

#[test]
fn simai_trailing_comments_survive_urc_storage_and_bar_edits() {
    let input = "&inote_5=(120){4}1,2,|| phrase\n3,4,E|| ending\n||s7/8\n|| 尾声\n";
    let doc = Simai.import(input.as_bytes()).expect("simai").document;
    let bytes = urg_urc::package::document_to_json(&doc).expect("URC");
    let read = urg_urc::package::parse_document_with_diagnostics(&bytes).expect("read URC");
    assert_eq!(read.document, doc);
    assert!(read.diagnostics.is_empty());
    insert_and_delete_a_bar(&Simai, read.document, Rational::from(2));
}

#[test]
fn a_simai_bar_inserted_and_deleted_survives_export() {
    let document = Simai
        .import(&sample("simai/features/maidata.txt"))
        .expect("the sample reads")
        .document;
    insert_and_delete_a_bar(&Simai, document, Rational::from(10));
}

#[test]
fn an_rpe_bar_inserted_and_deleted_survives_export() {
    let document = Rpe
        .import(&sample("rpe/features/chart.json"))
        .expect("the sample reads")
        .document;
    insert_and_delete_a_bar(&Rpe, document, Rational::from(2));
}
