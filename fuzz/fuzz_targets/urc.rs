#![no_main]

use libfuzzer_sys::fuzz_target;
use urg_urc::package::{document_to_json, parse_document, parse_document_with_diagnostics};

fuzz_target!(|data: &[u8]| {
    if let Ok(parsed) = parse_document_with_diagnostics(data) {
        // Reattaching unknown fields must not introduce a known field of the wrong type or keep growing the file.
        let bytes = document_to_json(&parsed.document).expect("a parsed URC writes");
        let saved = parse_document(&bytes).expect("a written URC reads");
        assert!(document_to_json(&saved).expect("the saved URC writes again") == bytes);
        urg_fuzz::exercise_document(&parsed.document);
    }
});
