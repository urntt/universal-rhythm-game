#![no_main]

use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    if let Ok(document) = urg_urc::package::parse_document(data) {
        urg_fuzz::exercise_document(&document);
    }
});
