#![no_main]

use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    // Reading with diagnostics also runs the unknown-field check, which walks the input and the written document.
    if let Ok(parsed) = urg_urc::package::parse_document_with_diagnostics(data) {
        urg_fuzz::exercise_document(&parsed.document);
    }
});
