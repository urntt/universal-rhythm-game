//! The JSON Schema of editing steps in `schemas/editor/` must match `urg_editor::Edit`, accept every kind of edit
//! built from real charts, and reject what the editor's reader rejects.
//!
//! After changing `Edit` or the URC model, run `URG_UPDATE_SCHEMA=1 cargo test -p urg-tests --test edit_schema` to
//! rewrite the file, then review the diff.

use std::path::{Path, PathBuf};

use serde_json::Value;
use urg_editor::{ChartInfo, Edit};
use urg_format_rpe::Rpe;
use urg_format_simai::Simai;
use urg_urc::{ChartFormat, Document};

fn repository() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("..")
}

fn schema_path() -> PathBuf {
    repository().join("schemas/editor/edits.schema.json")
}

fn generated() -> Value {
    let mut schema = schemars::schema_for!(Vec<Edit>);
    schema.insert(
        "$id".into(),
        "https://github.com/urntt/universal-rhythm-game/schemas/editor/edits.schema.json".into(),
    );
    schema.insert("title".into(), "Universal Rhythm Game editing step".into());
    schema.to_value()
}

fn committed() -> Value {
    let text = std::fs::read_to_string(schema_path()).expect("schemas/editor/edits.schema.json exists");
    serde_json::from_str(&text).expect("the committed schema is JSON")
}

#[test]
fn committed_schema_matches_the_editor() {
    let generated = generated();
    if std::env::var_os("URG_UPDATE_SCHEMA").is_some() {
        // Four-space indentation, as the EditorConfig asks for JSON files.
        let mut bytes = Vec::new();
        let formatter = serde_json::ser::PrettyFormatter::with_indent(b"    ");
        let mut serializer = serde_json::Serializer::with_formatter(&mut bytes, formatter);
        serde::Serialize::serialize(&generated, &mut serializer).expect("the schema serializes");
        bytes.push(b'\n');
        std::fs::create_dir_all(schema_path().parent().expect("the path has a folder")).expect("the folder exists");
        std::fs::write(schema_path(), bytes).expect("the schema file is writable");
        return;
    }
    assert!(
        committed() == generated,
        "schemas/editor/edits.schema.json is out of date; rerun with URG_UPDATE_SCHEMA=1 and review the diff"
    );
}

fn sample(reader: &dyn ChartFormat, path: &str) -> Document {
    let bytes = std::fs::read(repository().join("tests/samples").join(path)).expect("the sample exists");
    reader.import(&bytes).expect("the sample reads").document
}

/// One edit of every kind, with real notes, lines and resources from the samples.
fn every_edit() -> Vec<Edit> {
    let simai = sample(&Simai, "simai/features/maidata.txt");
    let rpe = sample(&Rpe, "rpe/features/chart.json");
    let ring_chart = &simai.charts[0];
    let ring = ring_chart.ring.as_ref().expect("the Simai sample has ring notes");
    let line_chart = &rpe.charts[0];
    let line = &line_chart.lines.as_ref().expect("the RPE sample has lines").lines[0];
    let line_note = line_chart
        .lines
        .iter()
        .flat_map(|playfield| &playfield.lines)
        .flat_map(|line| &line.notes)
        .next()
        .expect("the RPE sample has line notes")
        .clone();
    let resource = rpe.resources[0].clone();
    let chart = ring_chart.id.clone();
    vec![
        Edit::SetMetadata(simai.metadata.clone()),
        Edit::SetTiming {
            chart: chart.clone(),
            timing: ring_chart.timing.clone(),
            shared: true,
        },
        Edit::Retime {
            chart: chart.clone(),
            timing: ring_chart.timing.clone(),
            rule: urg_editor::retime::Retime {
                keep: urg_editor::retime::Keep::Seconds,
                snap: Some(urg_editor::snap::Grid::new(16).expect("a grid")),
            },
            shared: true,
        },
        Edit::ShiftBeats {
            chart: chart.clone(),
            at: urg_core::Rational::from(4),
            beats: urg_core::Rational::from(-4),
            shared: true,
        },
        Edit::AddChart(Box::new(line_chart.clone())),
        Edit::RemoveChart { chart: chart.clone() },
        Edit::ReplaceChart(Box::new(line_chart.clone())),
        Edit::SetChartInfo {
            chart: chart.clone(),
            info: ChartInfo::of(line_chart),
        },
        Edit::SetResource(resource.clone()),
        Edit::RemoveResource { id: resource.id },
        Edit::AddRingNote {
            chart: chart.clone(),
            note: ring.notes[0].clone(),
        },
        Edit::UpdateRingNote {
            chart: chart.clone(),
            note: ring.notes.last().expect("the sample has notes").clone(),
        },
        Edit::RemoveRingNote {
            chart: chart.clone(),
            id: ring.notes[0].id,
        },
        Edit::SetSpeedChanges {
            chart: chart.clone(),
            speed_changes: ring.speed_changes.clone(),
        },
        Edit::AddLine {
            chart: line_chart.id.clone(),
            line: line.clone(),
        },
        Edit::UpdateLine {
            chart: line_chart.id.clone(),
            line: line.clone(),
        },
        Edit::RemoveLine {
            chart: line_chart.id.clone(),
            id: line.id,
        },
        Edit::AddLineNote {
            chart: line_chart.id.clone(),
            line: line.id,
            note: line_note.clone(),
        },
        Edit::UpdateLineNote {
            chart: line_chart.id.clone(),
            note: line_note.clone(),
        },
        Edit::RemoveLineNote {
            chart: line_chart.id.clone(),
            id: line_note.id,
        },
        Edit::MoveChart {
            chart: line_chart.id.clone(),
            index: 0,
        },
        Edit::UpdateSharedLine {
            chart: line_chart.id.clone(),
            line: line.clone(),
        },
    ]
}

#[test]
fn every_kind_of_edit_matches_the_schema() {
    let validator = jsonschema::validator_for(&committed()).expect("the schema is valid");
    let edits = every_edit();
    let json = serde_json::to_value(&edits).expect("edits serialize");
    let errors: Vec<String> = validator
        .iter_errors(&json)
        .map(|error| format!("{} at {}", error, error.instance_path()))
        .collect();
    assert!(
        errors.is_empty(),
        "the edits do not match the schema:\n{}",
        errors.join("\n")
    );
    // Every variant is covered, so a new one has to be added here too.
    let kinds: std::collections::BTreeSet<&str> = json
        .as_array()
        .expect("a list")
        .iter()
        .map(|edit| edit["edit"].as_str().expect("tagged"))
        .collect();
    let schema = committed();
    let variants = schema["items"]["$ref"]
        .as_str()
        .and_then(|reference| reference.strip_prefix("#/$defs/"))
        .map(|name| {
            schema["$defs"][name]["oneOf"]
                .as_array()
                .expect("Edit is a tagged union")
                .len()
        })
        .expect("the items refer to Edit");
    assert_eq!(kinds.len(), variants, "every kind of edit is tested");
}

/// Breaks one field of a valid list of edits.
type Mutation = &'static dyn Fn(&mut Value);

#[test]
fn the_schema_rejects_what_the_editor_rejects() {
    let validator = jsonschema::validator_for(&committed()).expect("the schema is valid");
    let good = serde_json::to_value(every_edit()).expect("edits serialize");
    let mutations: [(&str, Mutation); 5] = [
        ("an unknown kind of edit", &|edits| edits[0]["edit"] = "rename".into()),
        ("a missing chart ID", &|edits| {
            edits[1].as_object_mut().expect("an object").remove("chart");
        }),
        ("a negative object ID", &|edits| edits[12]["id"] = (-1).into()),
        ("a ring note on key 9", &|edits| edits[10]["note"]["key"] = 9.into()),
        ("an edit that is not an object", &|edits| {
            edits[0] = "remove_chart".into()
        }),
    ];
    for (what, mutate) in mutations {
        let mut bad = good.clone();
        mutate(&mut bad);
        assert!(!validator.is_valid(&bad), "the schema accepts {what}");
        assert!(
            serde_json::from_value::<Vec<Edit>>(bad).is_err(),
            "the editor accepts {what}"
        );
    }
}
