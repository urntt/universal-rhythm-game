//! Documents this crate writes must read back without `urc.unknown_field` warnings, and fields it does not know must
//! be reported where they are and survive edits to other parts of the chart.

use urg_tests::sample;

use serde_json::{Value, json};
use urg_converter::{Strategy, Target, convert};
use urg_editor::{Edit, Project};
use urg_format_ma2::Ma2;
use urg_format_pbc::Pbc;
use urg_format_pec::Pec;
use urg_format_pgr::Pgr;
use urg_format_rpe::Rpe;
use urg_format_simai::Simai;
use urg_urc::package::{document_to_json, parse_document_with_diagnostics};
use urg_urc::{ChartFormat, Document};

fn imported() -> Vec<(&'static str, Document)> {
    let simai = Simai
        .import(&sample("simai/features/maidata.txt"))
        .expect("the sample imports")
        .document;
    let majsimai = Simai
        .import(&sample("majsimai/features/maidata.txt"))
        .expect("the sample imports")
        .document;
    let rpe = Rpe
        .import(&sample("rpe/features/chart.json"))
        .expect("the sample imports")
        .document;
    let pec = Pec
        .import(&sample("pec/features/chart.pec"))
        .expect("the sample imports")
        .document;
    let pgr = Pgr
        .import(&sample("pgr/features/chart.json"))
        .expect("the sample imports")
        .document;
    let pbc = Pbc
        .import(&sample("pbc/features/chart.pbc"))
        .expect("the sample imports")
        .document;
    let ma2 = Ma2
        .import(&sample("ma2/features/chart.ma2"))
        .expect("the sample imports")
        .document;
    let mut documents = vec![
        ("simai", simai.clone()),
        ("majsimai", majsimai),
        ("rpe", rpe.clone()),
        ("pec", pec),
        ("pgr", pgr),
        ("pbc", pbc),
        ("ma2", ma2),
    ];
    for (name, document, target) in [
        ("simai as lines", simai, Target::Lines),
        ("rpe as ring", rpe, Target::Ring),
    ] {
        let (converted, _) = convert(&document, target, Strategy::BestEffort).expect("the sample converts");
        documents.push((name, converted));
    }
    documents
}

#[test]
fn written_documents_read_back_without_warnings() {
    for (name, document) in imported() {
        let bytes = document_to_json(&document).expect("the document serializes");
        let parsed = parse_document_with_diagnostics(&bytes).expect("the document reads back");
        assert!(parsed.diagnostics.is_empty(), "{name}: {:?}", parsed.diagnostics);
        assert_eq!(parsed.document, document, "{name}");
    }
}

#[test]
fn unknown_fields_inside_notes_and_events_are_located() {
    for (name, document) in imported() {
        let mut value = serde_json::to_value(&document).expect("the document serializes");
        let chart = &mut value["charts"][0];
        let (note, path) = if chart.get("ring").is_some() {
            (&mut chart["ring"]["notes"][0], "charts[0].ring.notes[0].lenght")
        } else {
            (
                &mut chart["lines"]["lines"][0]["notes"][0],
                "charts[0].lines.lines[0].notes[0].lenght",
            )
        };
        note["lenght"] = serde_json::json!("1");
        value["version"] = serde_json::json!("0.9");
        let bytes = serde_json::to_vec(&value).expect("the value serializes");
        let parsed = parse_document_with_diagnostics(&bytes).expect("the document reads");
        let found: Vec<_> = parsed
            .diagnostics
            .iter()
            .map(|diagnostic| {
                (
                    diagnostic.code.as_str(),
                    diagnostic.location.as_ref().map(ToString::to_string),
                )
            })
            .collect();
        assert_eq!(
            found,
            [
                ("urc.newer_version", None),
                ("urc.unknown_field", Some(path.to_owned()))
            ],
            "{name}"
        );
        let saved = serde_json::to_value(&parsed.document).expect("the document writes");
        assert_eq!(saved, value, "{name} dropped an unknown field");
    }
}

#[test]
fn new_fields_follow_their_objects_after_edits_and_reordering() {
    let input = json!({
        "format": "urc", "version": "0.2", "next": {"on": false, "value": null},
        "metadata": {"title": "Song", "ruby": ["a", "b"], "empty": {}},
        "resources": [
            {"id": "a", "kind": "music", "path": "a.ogg", "gain": 0.75},
            {"id": "b", "kind": "music", "path": "b.ogg", "gain": 1.5}
        ],
        "charts": [
            {"id": "easy", "tag": "first", "timing": {"tempo": [{"beat":"0", "bpm":"120", "swing": "2/3"}]},
             "ring": {"notes":[
                {"id": 1, "beat": "0", "type": "tap", "key": 1, "future": "one"},
                {"id": 2, "beat": "1", "type": "tap", "key": 3, "future": "two", "modifiers": {"blink": true}},
                {"id": 3, "beat": "2", "type": "tap", "key": 5}
             ]}},
            {"id": "hard", "timing": {"tempo": [{"beat":"0", "bpm":"160"}]},
             "ring": {"notes": [{"id": 2, "beat": "0", "type": "tap", "key": 8, "future": "other"}]}}
        ]
    });
    let bytes = serde_json::to_vec(&input).expect("the JSON writes");
    let mut doc = parse_document_with_diagnostics(&bytes)
        .expect("the document reads")
        .document;
    doc.metadata.title = "Edit".into();
    doc.resources.reverse();
    doc.charts.reverse();
    let notes = &mut doc.charts[1].ring.as_mut().expect("a ring chart").notes;
    notes.remove(0);
    notes[0].beat = urg_core::Rational::from(4);
    notes[0].modifiers.is_ex = true;
    notes.reverse();
    let saved = document_to_json(&doc).expect("the document writes");
    let written: Value = serde_json::from_slice(&saved).expect("the JSON reads");
    assert_eq!(written["next"], input["next"]);
    assert_eq!(written["metadata"]["title"], "Edit");
    assert_eq!(written["metadata"]["ruby"], json!(["a", "b"]));
    assert_eq!(written["metadata"]["empty"], json!({}));
    assert_eq!(written["resources"][0]["gain"], 1.5);
    assert_eq!(written["resources"][1]["gain"], 0.75);
    assert_eq!(written["charts"][0]["ring"]["notes"][0]["future"], "other");
    let chart = &written["charts"][1];
    assert_eq!(chart["tag"], "first");
    assert_eq!(chart["timing"]["tempo"][0]["swing"], "2/3");
    let notes = chart["ring"]["notes"].as_array().expect("the notes");
    assert_eq!(notes.len(), 2);
    assert!(notes[0].get("future").is_none());
    assert_eq!(notes[1]["beat"], "4");
    assert_eq!(notes[1]["future"], "two");
    assert_eq!(notes[1]["modifiers"], json!({"is_ex": true, "blink": true}));
    let back = urg_urc::package::parse_document(&saved).expect("the saved document reads");
    assert_eq!(document_to_json(&back).expect("it saves again"), saved);
}

#[test]
fn moving_a_note_to_another_line_keeps_its_fields_and_the_animation() {
    let sample = Rpe
        .import(&sample("rpe/features/chart.json"))
        .expect("the RPE sample reads");
    let mut input = serde_json::to_value(sample.document).expect("the document serializes");
    let lines = &mut input["charts"][0]["lines"]["lines"];
    lines[0]["notes"][0]["trail"] = json!({"mask": [0, 1], "fade": false});
    lines[0]["layers"][0]["rotate"][1]["easing"]["future"] = json!(0.75);
    lines[0]["controls"]["outline"] = json!([1, 2]);
    let doc: Document = serde_json::from_value(input.clone()).expect("the JSON reads");
    let mut chart = doc.charts[0].clone();
    let lines = &mut chart.lines.as_mut().expect("a line chart").lines;
    let note = lines[0].notes.remove(0);
    let id = note.id.0;
    lines[1].notes.push(note);
    lines[0].layers[0].rotate.remove(0);
    lines.reverse();
    let mut project = Project::new(doc);
    project
        .apply("Move", [Edit::ReplaceChart(Box::new(chart))])
        .expect("the edit applies");
    project.undo();
    assert_eq!(serde_json::to_value(project.document()).expect("undo writes"), input);
    project.redo();
    let mut zip = std::io::Cursor::new(Vec::new());
    urg_urc::package::pack_with(project.document(), |_| Ok(b"asset"), &mut zip).expect("the archive writes");
    let back = urg_urc::package::read_archive(zip, Default::default()).expect("the archive reads");
    let saved = serde_json::to_value(&back).expect("the saved document writes");
    let lines = &saved["charts"][0]["lines"]["lines"];
    let moved = lines[0]["notes"]
        .as_array()
        .expect("notes")
        .iter()
        .find(|n| n["id"] == id)
        .expect("moved");
    assert_eq!(moved["trail"], json!({"mask": [0, 1], "fade": false}));
    assert_eq!(lines[1]["layers"][0]["rotate"][0]["easing"]["future"], 0.75);
    assert_eq!(lines[1]["controls"]["outline"], json!([1, 2]));
}
