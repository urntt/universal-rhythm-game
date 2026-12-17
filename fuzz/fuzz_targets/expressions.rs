#![no_main]

use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| urg_fuzz::exercise_expressions(data));
