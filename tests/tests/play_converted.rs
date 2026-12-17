//! Playing a converted chart with the keys of the chart it came from.

use urg_converter::{Strategy, Target, convert};
use urg_format_simai::Simai;
use urg_gameplay::falling::{Grade, KeyJudge, Limits};
use urg_urc::ChartFormat;

/// VISION's example of the key mode that keeps the chart's keys: a Simai chart drawn as judgment lines is still
/// played with the keys of its ring, through the origins of the conversion and custom zones.
#[test]
fn a_simai_chart_converted_to_lines_is_played_with_its_own_keys() {
    // Taps of key 1 at 0 s, key 3 at 0.5 s, keys 1 and 5 together at 1 s, and a Touch in the center at 1.5 s.
    let text = "&first=0\n&inote_5=(120){4}1,3,1/5,C,E\n";
    let source = Simai.import(text.as_bytes()).unwrap().document;
    let (lines, report) = convert(&source, Target::Lines, Strategy::BestEffort).unwrap();
    let chart = &lines.charts[0];
    let keys = report.source_keys(chart);
    assert_eq!(keys.len(), 5);
    let mut judge = KeyJudge::with_custom_zones(chart, 1.0, Limits::PHIRA, 8, |_, note| keys[&note.id]).unwrap();
    assert_eq!(judge.note_count(), 5);
    // Key 3 does not hit the Tap of key 1, wherever the two are drawn.
    judge.press_zone(2, 0.0).unwrap();
    judge.press_zone(0, 0.0).unwrap();
    judge.release_zone(2, 0.1).unwrap();
    judge.release_zone(0, 0.1).unwrap();
    judge.press_zone(2, 0.5).unwrap();
    judge.press_zone(0, 1.0).unwrap();
    judge.press_zone(4, 1.0).unwrap();
    // Any key plays the center Touch.
    judge.release_zone(0, 1.1).unwrap();
    judge.release_zone(4, 1.1).unwrap();
    judge.press_zone(7, 1.5).unwrap();
    judge.finish();
    assert!(
        judge
            .judgments()
            .iter()
            .all(|judgment| judgment.grade == Grade::Perfect)
    );
    assert_eq!(judge.judgments().len(), 5);
}
