#![no_main]

use libfuzzer_sys::fuzz_target;
use urg_format_pec::Pec;

fuzz_target!(|data: &[u8]| urg_fuzz::exercise_format(&Pec, data));
