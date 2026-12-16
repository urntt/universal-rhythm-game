//! Documents this crate writes must read back without `urc.unknown_field` warnings, and fields it does not know must
//! be reported where they are, however deep.

use std::path::Path;

use urg_converter::{Strategy, Target, convert};
use urg_format_ma2::Ma2;
use urg_format_pbc::Pbc;
use urg_format_pec::Pec;
use urg_format_pgr::Pgr;
use urg_format_rpe::Rpe;
use urg_format_simai::Simai;
use urg_urc::package::{document_to_json, parse_document_with_diagnostics};
use urg_urc::{ChartFormat, Document};

fn sample(path: &str) -> Vec<u8> {
    std::fs::read(Path::new(env!("CARGO_MANIFEST_DIR")).join("samples").join(path)).expect("the sample exists")
}

fn imported() -> Vec<(&'static str, Document)> {
    let simai = Simai
        .import(&sample("simai/features/maidata.txt"))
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
    }
}
