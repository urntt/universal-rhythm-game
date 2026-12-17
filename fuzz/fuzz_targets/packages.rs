#![no_main]

use std::io::Cursor;

use libfuzzer_sys::fuzz_target;
use urg_urc::package::{ArchiveFiles, UnpackLimits};

/// Tighter than the default limits, so a small input cannot expand past the fuzzer's memory limit.
const LIMITS: UnpackLimits = UnpackLimits {
    max_entries: 256,
    max_entry_size: 1 << 20,
    max_total_size: 8 << 20,
};

fuzz_target!(|data: &[u8]| {
    // A URC archive reads its document file.
    if let Ok(parsed) = urg_urc::package::read_archive_with_diagnostics(Cursor::new(data), LIMITS) {
        urg_fuzz::exercise_document(&parsed.document);
    }
    // Phira and AstroDX packages read through the same checked archive, one file at a time.
    let Ok(mut files) = ArchiveFiles::open(Cursor::new(data), LIMITS) else {
        return;
    };
    let names = files.names();
    let read = &mut |name: &str| files.read(name).ok();
    if urg_format_pez::is_package(&names) {
        if let Ok(imported) = urg_format_pez::import(&names, read) {
            urg_fuzz::exercise_document(&imported.output.document);
        }
    }
    if urg_format_adx::is_package(&names) {
        for level in urg_format_adx::levels(&names) {
            if let Ok(imported) = urg_format_adx::import(&names, read, Some(&level)) {
                urg_fuzz::exercise_document(&imported.output.document);
            }
        }
    }
});
