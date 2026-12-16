#![no_main]

use libfuzzer_sys::fuzz_target;
use urg_format_rpe::Rpe;

fuzz_target!(|data: &[u8]| urg_fuzz::exercise_format(&Rpe, data));
