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

/// VISION's scoring by the source chart: the Drags a slide path became are its check points, and the path is
/// graded from which of them were caught, as Falling Mode does.
#[test]
fn a_slide_converted_to_drags_is_graded_from_its_check_points() {
    // A slide from key 1 to key 5: its head at 0 s, moving from 0.5 s to 1 s.
    let text = "&first=0\n&inote_5=(120){4}1-5[4:1],E\n";
    let source = Simai.import(text.as_bytes()).unwrap().document;
    let (lines, report) = convert(&source, Target::Lines, Strategy::BestEffort).unwrap();
    let chart = &lines.charts[0];
    assert_eq!(report.slide_points.len(), 1);
    let path = &report.slide_points[0];
    assert_eq!((path.chart.as_str(), path.track), (chart.id.as_str(), 0));
    assert_eq!(path.source, source.charts[0].ring.as_ref().unwrap().notes[0].id);
    assert!(path.points.len() >= 4, "{} check points", path.points.len());
    let grade = |release: f64| {
        let mut judge = KeyJudge::new(chart, 1.0).unwrap();
        judge.press(0.0).unwrap();
        assert_eq!(judge.slide_grade(&path.points), None, "nothing is judged yet");
        judge.release(release).unwrap();
        judge.finish();
        judge.slide_grade(&path.points).unwrap()
    };
    use urg_gameplay::ring::Grade as RingGrade;
    assert_eq!(grade(1.2), RingGrade::CriticalPerfect);
    assert_eq!(grade(0.05), RingGrade::Miss);
    let partway = grade(0.75);
    assert!(
        partway > RingGrade::CriticalPerfect && partway < RingGrade::Miss,
        "{partway:?}"
    );
    let judge = KeyJudge::new(chart, 1.0).unwrap();
    assert_eq!(judge.slide_grade(&[urg_urc::ObjectId(u64::MAX)]), None);
    assert_eq!(judge.slide_check_points(&[urg_urc::ObjectId(u64::MAX)], 2), None);

    // Mixed scoring: the Drags each count in the combo and share the slide's score.
    use urg_gameplay::ring::{Kind, Score};
    let mixed = |release: f64| {
        let mut judge = KeyJudge::new(chart, 1.0).unwrap();
        judge.press(0.0).unwrap();
        assert_eq!(judge.slide_check_points(&path.points, 2), None, "nothing is judged yet");
        judge.release(release).unwrap();
        judge.finish();
        let points = judge.slide_check_points(&path.points, 2).unwrap();
        let mut score = Score::new(&[Kind::Slide]);
        score.add_check_points(Kind::Slide, &points);
        score
    };
    let full = mixed(1.2);
    assert_eq!(full.achievement(), 100.0);
    assert_eq!(full.combo(), path.points.len() as u64);
    assert_eq!(mixed(0.05).achievement(), 0.0);
    let partway = mixed(0.75).achievement();
    assert!(partway > 0.0 && partway < 100.0, "{partway}");

    // The whole play against the source chart: the head and the path, by note or with the Drags sharing the path.
    use urg_gameplay::cross::{Path, Scoring, source_score};
    let origins: Vec<_> = report
        .origins
        .iter()
        .map(|origin| (origin.note, origin.source))
        .collect();
    let paths = [Path {
        source: path.source,
        track: path.track,
        points: &path.points,
    }];
    let played = |release: f64, scoring: Scoring| {
        let mut judge = KeyJudge::new(chart, 1.0).unwrap();
        judge.press(0.0).unwrap();
        judge.release(release).unwrap();
        judge.finish();
        source_score(&source.charts[0], &origins, &paths, judge.judgments(), scoring)
    };
    let by_note = played(1.2, Scoring::Source);
    assert_eq!(by_note.unplayed, 0);
    assert_eq!((by_note.score.max_combo(), by_note.score.max_dx_score()), (2, 6));
    assert_eq!(by_note.score.achievement(), 100.0);
    let mixed = played(1.2, Scoring::Mixed { end_weight: 2 });
    assert_eq!(mixed.score.max_combo() as usize, 1 + path.points.len());
    assert_eq!(mixed.score.achievement(), 100.0);
    let early = played(0.75, Scoring::Mixed { end_weight: 2 }).score.achievement();
    assert!(early > 20.0 && early < 100.0, "{early}");
}
