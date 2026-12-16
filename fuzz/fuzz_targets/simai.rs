#![no_main]

use libfuzzer_sys::fuzz_target;
use urg_format_simai::Simai;

fuzz_target!(|data: &[u8]| urg_fuzz::exercise_format(&Simai, data));
