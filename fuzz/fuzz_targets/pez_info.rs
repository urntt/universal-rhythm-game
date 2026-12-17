#![no_main]

use libfuzzer_sys::fuzz_target;

/// The chart every fuzzed package holds, so the information file is what varies.
const CHART: &[u8] = br#"{"BPMList": [{"bpm": 120.0, "startTime": [0, 0, 1]}],
    "META": {"RPEVersion": 150, "offset": 0}, "judgeLineList": [{"notes": []}]}"#;

fuzz_target!(|data: &[u8]| {
    let Some((&selector, info)) = data.split_first() else {
        return;
    };
    let file = urg_format_pez::INFO_FILES[usize::from(selector) % urg_format_pez::INFO_FILES.len()];
    let names = vec![file.to_owned(), "chart.json".to_owned(), "song.ogg".to_owned()];
    let read = &mut |name: &str| match name {
        "chart.json" => Some(CHART.to_vec()),
        "song.ogg" => Some(Vec::new()),
        _ => Some(info.to_vec()),
    };
    if let Ok(imported) = urg_format_pez::import(&names, read) {
        if let Ok(exported) = urg_format_pez::export(&imported.output.document, &Default::default()) {
            // What the crate writes must read back.
            let names = vec!["info.yml".to_owned(), "chart.json".to_owned()];
            let read = &mut |name: &str| match name {
                "chart.json" => Some(exported.chart.clone()),
                _ => Some(exported.info.clone()),
            };
            assert!(
                urg_format_pez::import(&names, read).is_ok(),
                "an exported package does not read back"
            );
        }
        urg_fuzz::exercise_document(&imported.output.document);
    }
});
