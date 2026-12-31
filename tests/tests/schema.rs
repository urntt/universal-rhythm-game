//! The JSON Schema of URC in `schemas/urc/` must match the Rust model, and every document the adapters write must
//! pass it.
//!
//! After changing the model, run `URG_UPDATE_SCHEMA=1 cargo test -p urg-tests --test schema` to rewrite the file,
//! then review the diff.

#[path = "../support/schema_file.rs"]
mod schema_file;

use std::path::PathBuf;
use urg_tests::{root as repository, sample};

use serde_json::Value;
use urg_converter::{Strategy, Target, convert};
use urg_format_ma2::Ma2;
use urg_format_pbc::Pbc;
use urg_format_pec::Pec;
use urg_format_pgr::Pgr;
use urg_format_rpe::Rpe;
use urg_format_simai::Simai;
use urg_urc::{ChartFormat, Document};

fn schema_path() -> PathBuf {
    repository().join("schemas/urc/urc-0.1.schema.json")
}

fn generated() -> Value {
    let mut schema = schemars::schema_for!(Document);
    schema.insert(
        "$id".into(),
        "https://github.com/urntt/universal-rhythm-game/schemas/urc/urc-0.1.schema.json".into(),
    );
    schema.insert("title".into(), "Universal Rhythm Chart (URC) 0.1 document".into());
    schema.to_value()
}

fn committed() -> Value {
    let text = std::fs::read_to_string(schema_path()).expect("schemas/urc/urc-0.1.schema.json exists");
    serde_json::from_str(&text).expect("the committed schema is JSON")
}

#[test]
fn committed_schema_matches_the_model() {
    let generated = generated();
    if schema_file::is_update() {
        schema_file::write(&schema_path(), &generated);
        return;
    }
    assert!(
        committed() == generated,
        "schemas/urc/urc-0.1.schema.json is out of date; rerun with URG_UPDATE_SCHEMA=1 and review the diff"
    );
}

fn assert_valid(validator: &jsonschema::Validator, document: &Document, what: &str) {
    let json: Value = serde_json::to_value(document).expect("documents serialize");
    let errors: Vec<String> = validator
        .iter_errors(&json)
        .map(|error| format!("{} at {}", error, error.instance_path()))
        .collect();
    assert!(
        errors.is_empty(),
        "{what} does not match the schema:\n{}",
        errors.join("\n")
    );
}

#[test]
fn imported_and_converted_documents_match_the_schema() {
    let validator = jsonschema::validator_for(&committed()).expect("the schema is valid");
    let readers: [(&str, &dyn ChartFormat, &str); 6] = [
        ("Simai", &Simai, "simai/features/maidata.txt"),
        ("RPE", &Rpe, "rpe/features/chart.json"),
        ("PEC", &Pec, "pec/features/chart.pec"),
        ("Phigros", &Pgr, "pgr/features/chart.json"),
        ("PBC", &Pbc, "pbc/features/chart.pbc"),
        ("MA2", &Ma2, "ma2/features/chart.ma2"),
    ];
    for (name, reader, path) in readers {
        let document = reader.import(&sample(path)).expect("the sample reads").document;
        assert_valid(&validator, &document, &format!("the {name} sample"));
        // The strategies differ in what they add: presentation-first adds helper lines and fake notes.
        for strategy in [Strategy::BestEffort, Strategy::Gameplay, Strategy::Presentation] {
            for target in [Target::Ring, Target::Lines] {
                let (converted, _) = convert(&document, target, strategy).expect("conversion succeeds");
                assert_valid(
                    &validator,
                    &converted,
                    &format!("the {name} sample converted to {target:?} with {strategy:?}"),
                );
            }
        }
    }
}

/// Breaks one field of a valid document.
type Mutation = &'static dyn Fn(&mut Value);

#[test]
fn the_schema_rejects_what_the_reader_rejects() {
    let validator = jsonschema::validator_for(&committed()).expect("the schema is valid");
    let simai = Simai
        .import(&sample("simai/features/maidata.txt"))
        .expect("the sample reads")
        .document;
    let good: Value = serde_json::to_value(&simai).expect("documents serialize");
    let mutations: [(&str, Mutation); 4] = [
        ("wrong format tag", &|doc| doc["format"] = "urs".into()),
        ("key 9", &|doc| doc["charts"][0]["ring"]["notes"][0]["key"] = 9.into()),
        ("float beat", &|doc| {
            doc["charts"][0]["ring"]["notes"][0]["beat"] = 1.5.into()
        }),
        ("unknown note type", &|doc| {
            doc["charts"][0]["ring"]["notes"][0]["type"] = "spin".into()
        }),
    ];
    for (what, mutate) in mutations {
        let mut bad = good.clone();
        mutate(&mut bad);
        assert!(!validator.is_valid(&bad), "the schema accepts a document with a {what}");
        assert!(
            serde_json::from_value::<Document>(bad).is_err(),
            "the reader accepts a document with a {what}"
        );
    }
}
