#![no_main]

use libfuzzer_sys::fuzz_target;
use urg_format_ma2::Ma2;

fuzz_target!(|data: &[u8]| urg_fuzz::exercise_format(&Ma2, data));
