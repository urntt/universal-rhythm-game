//! The pipeline every fuzz target runs: read, validate, write back and convert both ways. Errors are expected; only
//! a panic, a hang or running out of memory is a bug.

use urg_converter::{Strategy, Target, convert};
use urg_format_pbc::Pbc;
use urg_format_pec::Pec;
use urg_format_pgr::Pgr;
use urg_format_rpe::Rpe;
use urg_format_simai::Simai;
use urg_urc::{ChartFormat, Document, ExportOptions};

/// Reads `input` with `format` and runs the rest of the pipeline on whatever it reads.
pub fn exercise_format(format: &dyn ChartFormat, input: &[u8]) {
    let _ = format.detect(input);
    if let Ok(output) = format.import(input) {
        let _ = format.export(&output.document, &ExportOptions::default());
        exercise_document(&output.document);
    }
}

/// Validates, serializes and converts a document, and exports each conversion to Simai, RPE, PEC, official Phigros
/// JSON and PBC.
pub fn exercise_document(document: &Document) {
    let _ = urg_urc::validate(document);
    let _ = urg_urc::package::document_to_json(document);
    for target in [Target::Ring, Target::Lines] {
        for strategy in [Strategy::BestEffort, Strategy::Strict] {
            if let Ok((converted, _)) = convert(document, target, strategy) {
                let _ = Simai.export(&converted, &ExportOptions::default());
                let _ = Rpe.export(&converted, &ExportOptions::default());
                let _ = Pec.export(&converted, &ExportOptions::default());
                let _ = Pgr.export(&converted, &ExportOptions::default());
                let _ = Pbc.export(&converted, &ExportOptions::default());
            }
        }
    }
}
