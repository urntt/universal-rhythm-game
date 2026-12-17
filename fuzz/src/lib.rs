//! The pipeline every fuzz target runs: read, validate, summarize, write back and convert both ways. Errors are
//! expected; a panic, a hang or running out of memory is a bug, and so is a file that URG writes from a valid
//! document but cannot read again, or a text format whose output keeps changing when it is read and written again.

use urg_converter::{Strategy, Target, convert};
use urg_format_ma2::Ma2;
use urg_format_pbc::Pbc;
use urg_format_pec::Pec;
use urg_format_pgr::Pgr;
use urg_format_rpe::Rpe;
use urg_format_simai::Simai;
use urg_urc::{ChartFormat, Document, ExportOptions};

/// Every format a converted document is written to.
const WRITERS: [&dyn ChartFormat; 6] = [&Simai, &Ma2, &Rpe, &Pec, &Pgr, &Pbc];

/// Reads `input` with `format` and runs the rest of the pipeline on whatever it reads.
pub fn exercise_format(format: &dyn ChartFormat, input: &[u8]) {
    let _ = format.detect(input);
    if let Ok(output) = format.import(input) {
        write_and_read(format, &output.document, "the document it read");
        exercise_document(&output.document);
    }
}

/// Validates, summarizes and serializes a document, and converts it with every strategy to both playfields. Each
/// conversion is compared with the document and written to every format; when the document is valid, every file
/// written must read back.
pub fn exercise_document(document: &Document) {
    let is_valid = !urg_core::diagnostics::has_errors(&urg_urc::validate(document));
    let _ = urg_urc::package::document_to_json(document);
    let _ = urg_urc::summary::render(&urg_urc::summary::document_info(document, "fuzz"));
    for target in [Target::Ring, Target::Lines] {
        for strategy in [Strategy::BestEffort, Strategy::Strict, Strategy::Gameplay, Strategy::Presentation] {
            if let Ok((converted, _)) = convert(document, target, strategy) {
                let _ = urg_converter::diff::diff(document, &converted);
                for writer in WRITERS {
                    if is_valid {
                        write_and_read(writer, &converted, &format!("{target:?} with {strategy:?}"));
                    } else {
                        let _ = writer.export(&converted, &ExportOptions::default());
                    }
                }
            }
        }
    }
}

/// Writes `document` with `format` and reads the file back, which must work whenever writing does.
///
/// The text formats must also settle: the first write may round or normalize what it is given, but writing what was
/// read back, reading that and writing it again gives the same file. The official Phigros chart and PBC store
/// floating-point numbers, which may still move in their last digits, so they are only read back.
fn write_and_read(format: &dyn ChartFormat, document: &Document, what: &str) {
    let options = ExportOptions::default();
    let Ok(written) = format.export(document, &options) else {
        return;
    };
    let read = match format.import(&written.bytes) {
        Ok(read) => read,
        Err(error) => panic!("{} cannot read what it wrote for {what}: {error}", format.name()),
    };
    if ![Simai.name(), Ma2.name(), Rpe.name(), Pec.name()].contains(&format.name()) {
        return;
    }
    let Ok(second) = format.export(&read.document, &options) else {
        panic!("{} cannot write again what it read back for {what}", format.name());
    };
    let read = format
        .import(&second.bytes)
        .unwrap_or_else(|error| panic!("{} cannot read its second file for {what}: {error}", format.name()));
    let third = format
        .export(&read.document, &options)
        .unwrap_or_else(|error| panic!("{} cannot write a third time for {what}: {error}", format.name()));
    assert!(
        second.bytes == third.bytes,
        "{} does not settle for {what}:\n{}\n---\n{}",
        format.name(),
        String::from_utf8_lossy(&second.bytes),
        String::from_utf8_lossy(&third.bytes),
    );
}
