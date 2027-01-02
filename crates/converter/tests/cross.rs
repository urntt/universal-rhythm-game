//! Cross-gameplay conversions through real format adapters.

use urg_converter::{
    BreakLayout, ChangeKind, ConversionError, DragMapping, FlickMapping, LANE_SPACING, Options, Strategy, Target,
    convert, convert_in_place, convert_selected_in_place, convert_with,
};
use urg_core::{Location, TextPosition};
use urg_format_rpe::Rpe;
use urg_format_simai::Simai;
use urg_urc::ring::RingNoteKind;
use urg_urc::{ChartFormat, ExportOptions};

const SIMAI: &str = "&title=Cross\n&inote_5=(120){4}1,2h[4:1],\n3-7[4:1],B2,8b,E\n";

const RPE: &str = r#"{"BPMList":[{"bpm":120.0,"startTime":[0,0,1]}],
"META":{"RPEVersion":150,"name":"Cross","offset":0},
"judgeLineList":[{"Name":"moving","eventLayers":[{"moveXEvents":[
  {"start":0.0,"end":200.0,"startTime":[0,0,1],"endTime":[4,0,1],"easingType":1}]}],
 "notes":[{"type":1,"startTime":[0,0,1],"endTime":[0,0,1],"positionX":-525.0},
          {"type":2,"startTime":[1,0,1],"endTime":[2,0,1],"positionX":525.0},
          {"type":3,"startTime":[2,0,1],"endTime":[2,0,1],"positionX":10.0},
          {"type":1,"startTime":[3,0,1],"endTime":[3,0,1],"positionX":0.0,"isFake":1}]}]}"#;

#[test]
fn converting_in_place_keeps_the_source_allocations_and_matches_both_reports() {
    let mut ring = Simai.import(SIMAI.as_bytes()).unwrap().document;
    let mut lines = Rpe.import(RPE.as_bytes()).unwrap().document;
    let options = Options::from(Strategy::Presentation);

    let ring_storage = ring.charts[0].ring.as_ref().unwrap().notes.as_ptr();
    let line_storage = lines.charts[0].lines.as_ref().unwrap().lines.as_ptr();
    for (source, target) in [(&mut ring, Target::Lines), (&mut lines, Target::Ring)] {
        let (expected, report) = convert_with(source, target, &options).unwrap();
        assert_eq!(convert_in_place(source, target, &options).unwrap(), report);
        assert_eq!(*source, expected);
        assert_eq!(convert_in_place(source, target, &options).unwrap(), Default::default());
        assert_eq!(*source, expected);
    }
    assert_eq!(ring.charts[0].ring.as_ref().unwrap().notes.as_ptr(), ring_storage);
    assert_eq!(lines.charts[0].lines.as_ref().unwrap().lines.as_ptr(), line_storage);
}

#[test]
fn converting_one_difficulty_leaves_the_others_and_reports_only_that_chart() {
    let mut doc = Simai
        .import(b"&inote_2=(120){4}1b,E\n&inote_6=(120){4}8b,E\n")
        .unwrap()
        .document;
    assert_eq!(doc.charts.len(), 2);
    let report = convert_selected_in_place(
        &mut doc,
        Target::Lines,
        &Strategy::BestEffort.into(),
        Some(&["remaster".to_owned()]),
    )
    .unwrap();
    assert!(doc.charts[0].lines.is_none(), "basic stays on the ring");
    assert!(doc.charts[1].lines.is_some(), "remaster gains judgment lines");
    assert!(
        report.entries.iter().all(|entry| match &entry.diagnostic.location {
            Some(Location::Object { chart, .. }) => chart == "remaster",
            Some(Location::Text { section, .. }) => section.as_deref() == Some("inote_6"),
            _ => true,
        }),
        "{report:?}"
    );
    assert_eq!(report.summary.source_objects, 1, "{:?}", report.summary);
    let unknown = convert_selected_in_place(
        &mut doc,
        Target::Lines,
        &Strategy::BestEffort.into(),
        Some(&["missing".to_owned()]),
    );
    assert!(matches!(unknown, Err(ConversionError::UnknownChart { chart }) if chart == "missing"));
}

#[test]
fn a_late_strict_failure_leaves_every_difficulty_unchanged() {
    let mut doc = Simai
        .import(b"&inote_1=(120){4}1,2,E\n&inote_2=(120){4}C,E\n")
        .unwrap()
        .document;
    assert_eq!(doc.charts.len(), 2);
    let before = doc.clone();
    let result = convert_in_place(&mut doc, Target::Lines, &Strategy::Strict.into());
    assert!(matches!(result, Err(ConversionError::NotExact(_))));
    assert_eq!(doc, before);
}

#[test]
fn an_exhausted_later_line_chart_leaves_earlier_charts_unchanged() {
    let mut doc = Rpe.import(RPE.as_bytes()).unwrap().document;
    let mut second = doc.charts[0].clone();
    second.id = "later".to_owned();
    second.lines.as_mut().unwrap().lines[0].id.0 = u64::MAX;
    doc.charts.push(second);
    let before = doc.clone();
    let result = convert_in_place(&mut doc, Target::Ring, &Strategy::BestEffort.into());
    assert!(matches!(result, Err(ConversionError::IdsExhausted(_))));
    assert_eq!(doc, before);
}

#[test]
fn helper_line_ids_can_end_at_the_limit_but_cannot_wrap() {
    let mut source = Simai.import(b"&inote_4=(120){4}B2,E").expect("simai").document;
    let convert_touch = |document: &urg_urc::Document| convert(document, Target::Lines, Strategy::Presentation);
    // One main line, four notes and four helper lines.
    for left in 0..9 {
        source.charts[0].ring.as_mut().expect("ring").notes[0].id.0 = u64::MAX - left;
        assert!(matches!(convert_touch(&source), Err(ConversionError::IdsExhausted(_))));
    }
    source.charts[0].ring.as_mut().expect("ring").notes[0].id.0 = u64::MAX - 9;
    let (output, _) = convert_touch(&source).expect("exact fit");
    let lines = &output.charts[0].lines.as_ref().expect("lines").lines;
    let mut ids: Vec<_> = lines
        .iter()
        .flat_map(|line| std::iter::once(line.id.0).chain(line.notes.iter().map(|note| note.id.0)))
        .collect();
    ids.sort_unstable();
    assert_eq!(ids, (u64::MAX - 8..=u64::MAX).collect::<Vec<_>>());
}

#[test]
fn exhausted_ids_stop_both_conversion_directions() {
    let mut ring = Simai.import(SIMAI.as_bytes()).expect("simai").document;
    ring.charts[0].ring.as_mut().expect("ring").notes[0].id.0 = u64::MAX;
    assert!(convert(&ring, Target::Lines, Strategy::BestEffort).is_err());
    let mut lines = Rpe.import(RPE.as_bytes()).expect("rpe").document;
    lines.charts[0].lines.as_mut().expect("lines").lines[0].id.0 = u64::MAX - 1;
    assert!(convert(&lines, Target::Ring, Strategy::BestEffort).is_err());
}

#[test]
fn simai_to_rpe_locates_the_slide_in_the_source() {
    let imported = Simai.import(SIMAI.as_bytes()).unwrap();
    let (converted, mut report) = convert(&imported.document, Target::Lines, Strategy::BestEffort).unwrap();
    report.locate(&imported.source_map);

    let slide = report
        .entries
        .iter()
        .find(|entry| entry.diagnostic.code == "convert.slide_to_drags")
        .unwrap();
    assert_eq!(
        slide.diagnostic.location,
        Some(Location::Text {
            section: Some("inote_5".into()),
            position: TextPosition { line: 3, column: 1 }
        })
    );
    // A head tap, then thirteen drags through A3, B3, C, B7 and A7: at least one every eighth of a beat and every
    // three quarters of a lane.
    assert_eq!(slide.produced.len(), 1 + 13);
    assert!(
        report
            .entries
            .iter()
            .any(|entry| entry.diagnostic.code == "convert.touch_to_line_note")
    );
    assert!(
        report
            .entries
            .iter()
            .any(|entry| entry.diagnostic.code == "convert.break_lost")
    );
    assert_eq!(report.summary.source_objects, 5);
    assert_eq!(report.summary.exact, 2);

    let exported = Rpe.export(&converted, &ExportOptions::default()).unwrap();
    let back = Rpe.import(&exported.bytes).unwrap();
    assert!(back.diagnostics.is_empty(), "{:?}", back.diagnostics);
    let lines = back.document.charts[0].lines.as_ref().unwrap();
    assert_eq!(lines.lines[0].notes.len(), report.summary.target_objects);
}

#[test]
fn rpe_to_simai_reports_lost_line_events() {
    let imported = Rpe.import(RPE.as_bytes()).unwrap();
    let (converted, mut report) = convert(&imported.document, Target::Ring, Strategy::BestEffort).unwrap();
    report.locate(&imported.source_map);

    let lost = report
        .entries
        .iter()
        .find(|entry| entry.diagnostic.code == "convert.line_animation_lost")
        .unwrap();
    assert_eq!(lost.kind, ChangeKind::Lost);
    assert_eq!(
        lost.diagnostic.location,
        Some(Location::Path("judgeLineList[0]".into()))
    );
    for code in [
        "convert.fake_dropped",
        "convert.flick_to_tap",
        "convert.position_to_key",
    ] {
        assert!(
            report.entries.iter().any(|entry| entry.diagnostic.code == code),
            "{code}"
        );
    }

    let ring = converted.charts[0].ring.as_ref().unwrap();
    let keys: Vec<_> = ring
        .notes
        .iter()
        .map(|note| match &note.kind {
            RingNoteKind::Tap { key, .. } | RingNoteKind::Hold { key, .. } => key.number(),
            other => panic!("unexpected {other:?}"),
        })
        .collect();
    // Each note is placed where it is on screen when judged: the line has moved right by then.
    assert_eq!(keys, [1, 8, 5]);

    let exported = Simai.export(&converted, &ExportOptions::default()).unwrap();
    let text = String::from_utf8(exported.bytes).unwrap();
    // The flick became a break EX tap.
    assert!(text.contains("(120){4}1,8h[4:1],5bx,"), "{text}");
}

#[test]
fn every_converted_note_knows_its_source_note() {
    let imported = Simai.import(SIMAI.as_bytes()).unwrap();
    let (lines, report) = convert(&imported.document, Target::Lines, Strategy::BestEffort).unwrap();
    let chart = &lines.charts[0];
    let made: Vec<_> = chart
        .lines
        .as_ref()
        .unwrap()
        .lines
        .iter()
        .flat_map(|line| &line.notes)
        .map(|note| note.id)
        .collect();
    let mut named: Vec<_> = report.origins.iter().map(|origin| origin.note).collect();
    let (mut sorted, ring_ids) = (
        made.clone(),
        chart
            .ring
            .as_ref()
            .unwrap()
            .notes
            .iter()
            .map(|note| note.id)
            .collect::<Vec<_>>(),
    );
    sorted.sort_unstable();
    named.sort_unstable();
    assert_eq!(named, sorted, "each note of the lines has one origin");
    assert!(
        report
            .origins
            .iter()
            .all(|origin| ring_ids.contains(&origin.source) && origin.chart == chart.id)
    );
    // The origins stay out of the JSON report.
    assert!(!serde_json::to_string(&report).unwrap().contains("origins"));

    let (ring, back) = convert(&imported_lines(), Target::Ring, Strategy::BestEffort).unwrap();
    let ring_chart = &ring.charts[0];
    let notes = ring_chart.ring.as_ref().unwrap().notes.len();
    assert_eq!(back.origins.len(), notes);
    let line_ids: Vec<_> = ring_chart
        .lines
        .as_ref()
        .unwrap()
        .lines
        .iter()
        .flat_map(|line| &line.notes)
        .map(|note| note.id)
        .collect();
    assert!(back.origins.iter().all(|origin| line_ids.contains(&origin.source)));
    // With the merged notes, every judged source note is named, so each can be scored from what it became.
    let mut sources: Vec<_> = back
        .origins
        .iter()
        .chain(&back.merged)
        .map(|origin| origin.source)
        .collect();
    sources.sort_unstable();
    sources.dedup();
    let mut judged: Vec<_> = ring_chart
        .lines
        .as_ref()
        .unwrap()
        .lines
        .iter()
        .flat_map(|line| &line.notes)
        .filter(|note| !note.is_fake)
        .map(|note| note.id)
        .collect();
    judged.sort_unstable();
    assert_eq!(sources, judged);
}

fn imported_lines() -> urg_urc::Document {
    Rpe.import(RPE.as_bytes()).expect("the RPE sample reads").document
}

#[test]
fn ring_round_trip_through_lines_keeps_taps_and_holds() {
    let text = "&title=T\n&inote_1=(120){4}1,2h[4:1],3,8,E\n";
    let imported = Simai.import(text.as_bytes()).unwrap();
    let (mut lines, first) = convert(&imported.document, Target::Lines, Strategy::Strict).unwrap();
    // Conversion keeps the source playfield; drop it so that the second conversion starts from the lines alone.
    lines.charts[0].ring = None;
    let (ring, second) = convert(&lines, Target::Ring, Strategy::Strict).unwrap();
    assert_eq!(first.summary.exact, 4);
    assert_eq!(second.summary.exact, 4);
    let original = imported.document.charts[0].ring.as_ref().unwrap();
    let converted = ring.charts[0].ring.as_ref().unwrap();
    let tempo = &ring.charts[0].timing.tempo;
    for (a, b) in original.notes.iter().zip(&converted.notes) {
        assert_eq!(a.beat, b.beat);
        match (&a.kind, &b.kind) {
            (RingNoteKind::Hold { key: k1, duration: d1 }, RingNoteKind::Hold { key: k2, duration: d2 }) => {
                assert_eq!(k1, k2);
                assert_eq!(
                    d1.seconds_from(a.beat, tempo).unwrap(),
                    d2.seconds_from(b.beat, tempo).unwrap()
                );
            }
            (RingNoteKind::Tap { key: k1, .. }, RingNoteKind::Tap { key: k2, .. }) => assert_eq!(k1, k2),
            other => panic!("kinds differ: {other:?}"),
        }
    }
    assert_eq!(original.notes.len(), converted.notes.len());
}

#[test]
fn strict_conversion_stops_at_the_first_approximation() {
    let imported = Simai.import(SIMAI.as_bytes()).unwrap();
    let Err(ConversionError::NotExact(entry)) = convert(&imported.document, Target::Lines, Strategy::Strict) else {
        panic!("strict conversion should fail");
    };
    assert_eq!(entry.diagnostic.code, "convert.slide_to_drags");
}

#[test]
fn a_very_long_slide_gets_a_bounded_number_of_drags() {
    let text = "&inote_1=(120){4}1-5[1:9999999999],E\n";
    let imported = Simai.import(text.as_bytes()).unwrap();
    let (converted, _) = convert(&imported.document, Target::Lines, Strategy::BestEffort).unwrap();
    let lines = converted.charts[0].lines.as_ref().unwrap();
    let notes = lines.lines[0].notes.len();
    assert!(notes <= 1 + 256, "one tap and at most 256 drags, got {notes}");
}

#[test]
fn drag_budget_counts_the_start_and_bounds_tracks_with_more_corners_than_slots() {
    for shape in ["-5-1".repeat(40) + "-5", "-5".to_owned(), "w5".to_owned()] {
        let text = format!("&inote_1=(120){{4}}1{shape}[1:64],E\n");
        let imported = Simai.import(text.as_bytes()).unwrap();
        assert!(imported.diagnostics.is_empty(), "{:?}", imported.diagnostics);
        let (converted, mut report) = convert(&imported.document, Target::Lines, Strategy::BestEffort).unwrap();
        let track = &report.slide_points[0];
        assert!(
            (250..=256).contains(&track.points.len()),
            "{shape} gave {} drags",
            track.points.len()
        );

        let exported = Rpe.export(&converted, &ExportOptions::default()).unwrap();
        let back = Rpe.import(&exported.bytes).unwrap();
        assert!(back.diagnostics.is_empty(), "{:?}", back.diagnostics);
        let notes = &back.document.charts[0].lines.as_ref().unwrap().lines[0].notes;
        assert_eq!(notes.len(), track.points.len() + 1);
        assert!(notes.windows(2).all(|pair| pair[0].beat <= pair[1].beat));
        assert_eq!(notes[1].beat.to_f64(), 1.0);
        assert_eq!(notes[1].position_x, -3.5 * LANE_SPACING);
        assert_eq!(notes.last().unwrap().beat.to_f64(), 257.0);
        let end_lanes: Vec<_> = notes
            .iter()
            .filter(|note| note.beat.to_f64() == 257.0)
            .map(|note| note.position_x / LANE_SPACING)
            .collect();
        if shape == "w5" {
            assert_eq!(end_lanes, [-0.5, 0.5, 1.5]);
        } else {
            assert_eq!(end_lanes, [0.5]);
        }
        report.locate(&imported.source_map);
        let warning = report
            .entries
            .iter()
            .find(|entry| entry.diagnostic.code == "convert.slide_thinned")
            .expect("the report explains the wider gaps");
        assert!(matches!(warning.diagnostic.location, Some(Location::Text { .. })));
    }
}

#[test]
fn slide_thinning_and_flicks_apply_to_each_track_separately() {
    use urg_converter::SlideFlickLayout;
    use urg_urc::line::LineNoteKind;

    let chart = Simai.import(b"&inote_1=(120){4}1-5[4:1]*-7[1:64],E\n").unwrap();
    let options = Options {
        slide_flicks: SlideFlickLayout::End,
        ..Options::default()
    };
    let (converted, report) = convert_with(&chart.document, Target::Lines, &options).unwrap();
    let notes = &converted.charts[0].lines.as_ref().unwrap().lines[0].notes;
    assert_eq!(report.slide_points.len(), 2);
    let first = &report.slide_points[0].points;
    let second = &report.slide_points[1].points;
    let short = Simai.import(b"&inote_1=(120){4}1-5[4:1],E\n").unwrap();
    let (_, short_report) = convert_with(&short.document, Target::Lines, &options).unwrap();
    assert_eq!(first, &short_report.slide_points[0].points);
    assert_eq!(second.len(), 256);
    for track in [first, second] {
        let end = track.last().unwrap();
        assert!(
            notes
                .iter()
                .any(|note| &note.id == end && note.kind == LineNoteKind::Flick)
        );
    }
    let warnings: Vec<_> = report
        .entries
        .iter()
        .filter(|entry| entry.diagnostic.code == "convert.slide_thinned")
        .collect();
    assert_eq!(warnings.len(), 1);
    assert_eq!(&warnings[0].produced, second);
}

#[test]
fn drag_spacing_is_bounded_on_both_sides_of_a_tempo_change() {
    for (initial, next) in [(120, 480), (480, 120)] {
        let text = format!("&inote_1=({initial}){{4}}1-5[0.05##2],,({next}),E\n");
        let chart = Simai.import(text.as_bytes()).unwrap();
        let (converted, report) = convert(&chart.document, Target::Lines, Strategy::BestEffort).unwrap();
        assert!(
            !report
                .entries
                .iter()
                .any(|entry| entry.diagnostic.code == "convert.slide_thinned")
        );
        let notes = &converted.charts[0].lines.as_ref().unwrap().lines[0].notes[1..];
        let widest = notes
            .windows(2)
            .map(|pair| pair[1].beat.to_f64() - pair[0].beat.to_f64())
            .fold(0.0, f64::max);
        assert!(
            widest <= 0.125 + 1.0 / 1920.0,
            "{initial} to {next} BPM, widest gap {widest}"
        );
        assert!(
            notes
                .windows(2)
                .all(|pair| { (pair[1].position_x - pair[0].position_x).abs() <= 0.75 * LANE_SPACING + 1e-7 })
        );
    }
}

#[test]
fn tempo_sample_keeps_real_endpoints_separate_from_effects_and_only_thins_the_long_fan() {
    use std::collections::BTreeMap;
    use urg_core::Rational;

    let imported = Simai
        .import(include_bytes!("../../../tests/samples/simai/tempo/maidata.txt"))
        .unwrap();
    assert!(imported.diagnostics.is_empty(), "{:?}", imported.diagnostics);
    let chart = &imported.document.charts[0];
    for strategy in [Strategy::Gameplay, Strategy::BestEffort, Strategy::Presentation] {
        let (converted, report) = convert(&imported.document, Target::Lines, strategy).unwrap();
        let notes: BTreeMap<_, _> = converted.charts[0]
            .lines
            .as_ref()
            .unwrap()
            .lines
            .iter()
            .flat_map(|line| &line.notes)
            .map(|note| (note.id, note))
            .collect();
        let warnings: Vec<_> = report
            .entries
            .iter()
            .filter(|entry| entry.diagnostic.code == "convert.slide_thinned")
            .collect();
        assert_eq!(report.slide_points.len(), 3);
        assert_eq!(warnings.len(), 1);
        assert_eq!(warnings[0].produced, report.slide_points[2].points);
        for (i, (start, end)) in [(1, 41), (51, 91), (101, 221)].into_iter().enumerate() {
            let points: Vec<_> = report.slide_points[i].points.iter().map(|id| notes[id]).collect();
            assert!(points.len() <= 256);
            assert!(points.iter().all(|note| !note.is_fake));
            let seconds = |beat| chart.timing.tempo.seconds_at(beat).unwrap();
            assert_eq!(seconds(points[0].beat), Rational::new(start, 20).unwrap());
            let last = points.last().unwrap().beat;
            assert_eq!(seconds(last), Rational::new(end, 20).unwrap());
            if i == 0 {
                for pair in points.windows(2) {
                    let gap = pair[1].beat.checked_sub(pair[0].beat).unwrap();
                    assert!(gap >= Rational::ZERO && gap <= Rational::new(241, 1920).unwrap());
                }
            } else {
                let lanes: Vec<_> = points
                    .iter()
                    .filter(|p| p.beat == last)
                    .map(|p| p.position_x / LANE_SPACING)
                    .collect();
                assert_eq!(lanes, [-0.5, 0.5, 1.5]);
            }
        }
    }
}

#[test]
fn dense_tempo_changes_are_control_points_not_reserved_drags() {
    use urg_core::{Rational, TempoChange, TempoMap};

    let tempo = TempoMap::new(
        (0..=768)
            .map(|i| TempoChange {
                beat: Rational::new(i, 256).unwrap(),
                bpm: Rational::from_integer(if i % 2 == 0 { 120 } else { 240 }),
            })
            .collect(),
    )
    .unwrap();
    for (shape, duration, thinned) in [("-5", 2, false), ("w5", 2, false), ("w5", 64, true)] {
        let text = format!("&inote_1=(120){{4}}1{shape}[0.05##{duration}],E\n");
        let mut chart = Simai.import(text.as_bytes()).unwrap().document;
        chart.charts[0].timing.tempo = tempo.clone();
        let (converted, report) = convert(&chart, Target::Lines, Strategy::BestEffort).unwrap();
        assert_eq!(
            thinned,
            report
                .entries
                .iter()
                .any(|entry| entry.diagnostic.code == "convert.slide_thinned")
        );
        let track = &report.slide_points[0].points;
        assert!(track.len() <= 256);
        let exported = Rpe.export(&converted, &ExportOptions::default()).unwrap();
        let back = Rpe.import(&exported.bytes).unwrap();
        let notes = &back.document.charts[0].lines.as_ref().unwrap().lines[0].notes[1..];
        assert_eq!(notes.len(), track.len());
        let end = tempo.beat_at(Rational::new(duration * 20 + 1, 20).unwrap()).unwrap();
        let lanes: Vec<_> = notes
            .iter()
            .filter(|n| n.beat == end)
            .map(|n| n.position_x / LANE_SPACING)
            .collect();
        if shape == "w5" {
            assert_eq!(lanes, [-0.5, 0.5, 1.5]);
        } else {
            assert_eq!(lanes, [0.5]);
            assert!(
                notes
                    .windows(2)
                    .all(|pair| { pair[1].beat.to_f64() - pair[0].beat.to_f64() <= 0.125 + 1.0 / 1920.0 + 1e-12 })
            );
        }
    }
}

proptest::proptest! {
    #![proptest_config(proptest::test_runner::Config::with_cases(64))]

    #[test]
    fn unthinned_drags_stay_in_range_across_alternating_tempos(
        rates in proptest::collection::vec(0_u8..5, 1..=20),
        spacing in 1_i128..8,
        shape in proptest::sample::select(vec!["-5", ">7", "p3", "V35", "-7-3"]),
    ) {
        use urg_core::{Rational, TempoChange, TempoMap};
        let source = format!("&inote_1=(120){{4}}1{shape}[0.05##2],E\n");
        let mut chart = Simai.import(source.as_bytes()).unwrap().document;
        let tempo = TempoMap::new(
            rates.iter().enumerate().map(|(i, power)| TempoChange {
                beat: Rational::new(i as i128 * spacing, 8).unwrap(),
                bpm: Rational::from_integer(30 << power),
            }).collect(),
        ).unwrap();
        let first = tempo.beat_at(Rational::new(1, 20).unwrap()).unwrap();
        let last = tempo.beat_at(Rational::new(41, 20).unwrap()).unwrap();
        chart.charts[0].timing.tempo = tempo;
        let (converted, report) = convert(&chart, Target::Lines, Strategy::BestEffort).unwrap();
        let notes = &converted.charts[0].lines.as_ref().unwrap().lines[0].notes[1..];
        proptest::prop_assert!(notes.len() <= 256);
        proptest::prop_assert_eq!(notes[0].beat, first);
        proptest::prop_assert_eq!(notes[notes.len() - 1].beat, last);
        let thinned = report.entries.iter().any(|entry| entry.diagnostic.code == "convert.slide_thinned");
        for pair in notes.windows(2) {
            let gap = pair[1].beat.to_f64() - pair[0].beat.to_f64();
            let distance = (pair[1].position_x - pair[0].position_x).abs() / LANE_SPACING;
            proptest::prop_assert!(gap >= 0.0 && distance.is_finite());
            if !thinned {
                proptest::prop_assert!(gap <= 0.125 + 1.0 / 1920.0 + 1e-12, "beat gap {}", gap);
                proptest::prop_assert!(distance <= 0.75 + 1e-7, "lane gap {}", distance);
            }
        }
    }
}

#[test]
fn drag_rounding_cannot_move_points_outside_the_written_time_range() {
    use urg_core::Rational;

    for (span, start, end) in [("0.00001##0.00005", 1, 6), ("0.00018##0.00002", 18, 20)] {
        let text = format!("&inote_1=(120){{4}}1-5[{span}],E\n");
        let chart = Simai.import(text.as_bytes()).unwrap();
        let (converted, _) = convert(&chart.document, Target::Lines, Strategy::BestEffort).unwrap();
        let notes = &converted.charts[0].lines.as_ref().unwrap().lines[0].notes;
        let range = Rational::new(start, 50_000).unwrap()..=Rational::new(end, 50_000).unwrap();
        assert!(notes.len() > 2);
        for drag in &notes[1..] {
            assert!(
                range.contains(&drag.beat),
                "{span} produced a Drag at {} beats",
                drag.beat
            );
        }
    }
}

#[test]
fn drag_order_preserves_the_end_flick_when_the_whole_track_shares_a_grid_point() {
    use urg_converter::SlideFlickLayout;
    use urg_urc::line::LineNoteKind;

    let chart = Simai.import(b"&inote_1=(120){4}5-1[0.5##0],E\n").unwrap();
    let options = Options {
        slide_flicks: SlideFlickLayout::End,
        ..Options::default()
    };
    let (converted, report) = convert_with(&chart.document, Target::Lines, &options).unwrap();
    let notes = &converted.charts[0].lines.as_ref().unwrap().lines[0].notes;
    let end = notes.iter().find(|note| note.kind == LineNoteKind::Flick).unwrap();
    assert_eq!(end.position_x, -3.5 * LANE_SPACING);
    assert_eq!(end.beat, urg_core::Rational::ONE);
    assert_eq!(Some(&end.id), report.slide_points[0].points.last());
    assert_eq!(notes[1].position_x, 0.5 * LANE_SPACING);
}

#[test]
fn simultaneous_fan_arms_remain_in_lane_order_after_quantization() {
    let chart = Simai.import(b"&inote_1=(102){4}1w5[8:1],E\n").unwrap();
    let (converted, _) = convert(&chart.document, Target::Lines, Strategy::BestEffort).unwrap();
    let notes = &converted.charts[0].lines.as_ref().unwrap().lines[0].notes;
    let mut simultaneous = 0;
    for pair in notes.windows(2).filter(|pair| pair[0].beat == pair[1].beat) {
        assert!(pair[0].position_x < pair[1].position_x, "fan at {}", pair[0].beat);
        simultaneous += 1;
    }
    assert!(simultaneous >= 3);
}

#[test]
fn connected_slides_reach_the_turning_lane_at_the_written_beat() {
    let source = Simai.import(b"&inote_1=(120){4}1-5[4:1]-1[2:1],E\n").unwrap();
    let (converted, _) = convert(&source.document, Target::Lines, Strategy::BestEffort).unwrap();
    let line = &converted.charts[0].lines.as_ref().unwrap().lines[0];
    // The first C crossing is halfway through the one-beat outbound leg after one beat of waiting.
    let center = line
        .notes
        .iter()
        .find(|note| note.position_x == 0.0)
        .expect("a Drag at C");
    assert_eq!(center.beat, urg_core::Rational::new(3, 2).unwrap());
    assert!(
        line.notes
            .iter()
            .any(|note| note.position_x == 0.5 * LANE_SPACING && note.beat.to_f64() == 2.0)
    );
    assert_eq!(line.notes.last().unwrap().beat, urg_core::Rational::from_integer(4));
}

#[test]
fn slide_code_becomes_drags_along_its_path() {
    let text = "&inote_1=(120){4}1Q05K5[1:1],E\n";
    let imported = Simai.import(text.as_bytes()).unwrap();
    assert!(imported.diagnostics.iter().all(|d| d.code != "simai.unreadable_note"));
    let (converted, report) = convert(&imported.document, Target::Lines, Strategy::BestEffort).unwrap();
    let lines = converted.charts[0].lines.as_ref().unwrap();
    assert!(lines.lines[0].notes.len() > 3, "a tap and several drags");
    let entry = report
        .entries
        .iter()
        .find(|entry| entry.diagnostic.code == "convert.slide_to_drags")
        .expect("the slide is reported");
    let message = &entry.diagnostic.message;
    // Since D303 Slide Code paths follow MajdataPlay's geometry, so nothing is simplified.
    assert!(!message.contains("simplified"), "{message}");
}

#[test]
fn conversion_keeps_the_source_animation_in_urc() {
    let imported = Rpe.import(RPE.as_bytes()).unwrap();
    let (converted, report) = convert(&imported.document, Target::Ring, Strategy::BestEffort).unwrap();
    assert!(
        report
            .entries
            .iter()
            .any(|entry| entry.diagnostic.code == "convert.line_animation_lost")
    );
    let chart = &converted.charts[0];
    assert!(chart.ring.is_some());
    assert_eq!(
        chart.lines, imported.document.charts[0].lines,
        "the original lines and their events stay"
    );
    assert!(
        urg_urc::validate(&converted).is_empty(),
        "{:?}",
        urg_urc::validate(&converted)
    );

    // Exporting either format still works from the same document.
    assert!(Simai.export(&converted, &ExportOptions::default()).is_ok());
    let rpe = Rpe.export(&converted, &ExportOptions::default()).unwrap();
    let back = Rpe.import(&rpe.bytes).unwrap().document;
    assert_eq!(back.charts[0].lines.as_ref().unwrap().lines.len(), 1);
}

#[test]
fn breaks_can_become_flicks_without_a_marker() {
    use urg_urc::line::LineNoteKind;
    let simai = "&inote_5=(120){4}1b,3b-7[4:1],5bx,6,E\n";
    let imported = Simai.import(simai.as_bytes()).unwrap();
    for stars in [urg_converter::StarLayout::Plain, urg_converter::StarLayout::Spin] {
        let options = Options {
            breaks: BreakLayout::Flick,
            stars,
            ..Options::from(Strategy::BestEffort)
        };
        let (converted, report) = convert_with(&imported.document, Target::Lines, &options).unwrap();
        let lines = &converted.charts[0].lines.as_ref().unwrap().lines;
        let notes: Vec<_> = lines.iter().flat_map(|line| &line.notes).collect();
        let has_marker = notes
            .iter()
            .any(|note| note.is_fake && note.kind == LineNoteKind::Drag && note.y_offset > 0.0);
        assert!(!has_marker, "a flick needs no break marker");
        let flicks = notes.iter().filter(|note| note.kind == LineNoteKind::Flick).count();
        assert_eq!(
            flicks, 3,
            "the break tap, the break slide head and the break EX tap, with {stars:?}"
        );
        let codes: Vec<&str> = report
            .entries
            .iter()
            .map(|entry| entry.diagnostic.code.as_str())
            .collect();
        assert_eq!(
            codes.iter().filter(|code| **code == "convert.break_to_flick").count(),
            3
        );
        // Only the EX flag of the break EX tap is lost.
        assert_eq!(codes.iter().filter(|code| **code == "convert.break_lost").count(), 1);
    }
    let defaults: Options = serde_json::from_str(r#"{"breaks": "flick"}"#).unwrap();
    assert_eq!(defaults.breaks, BreakLayout::Flick);
    assert_eq!(Options::default().breaks, BreakLayout::Marker);
}

#[test]
fn preview_fan_arms_share_one_target_but_parallel_tracks_only_share_their_head() {
    use urg_converter::{SlideTarget, preview_lines, ring_to_lines};
    let source = Simai
        .import(b"&inote_5=(120){4}1bw5[8:1]b,8-5[8:1]*-3[8:1],E\n")
        .unwrap();
    let chart = &source.document.charts[0];
    let ring = chart.ring.as_ref().unwrap();
    let options = Options::default();
    let layout = preview_lines(chart, ring, &options, SlideTarget::Track).unwrap();
    let notes = &layout.field.lines[0].notes;
    assert_eq!(notes.iter().filter(|note| !note.is_fake).count(), 5);
    assert_eq!(layout.tracks.len(), 3);
    let fan = &layout.tracks[0];
    assert_eq!(fan.start.to_f64(), 1.0);
    assert_eq!(fan.end.to_f64(), 1.5);
    assert!(fan.modifiers.is_break);
    let ends: Vec<_> = fan
        .arms
        .iter()
        .map(|arm| arm.last().unwrap().x / LANE_SPACING)
        .collect();
    assert_eq!(ends, [-0.5, 0.5, 1.5]);
    let target = notes.iter().find(|note| note.id == fan.target).unwrap();
    assert_eq!(target.position_x, 0.5 * LANE_SPACING);
    assert_eq!(target.beat, fan.end);
    let (first, second) = (&layout.tracks[1], &layout.tracks[2]);
    assert_eq!(first.source, second.source);
    assert_eq!(first.track, 0);
    assert_eq!(second.track, 1);
    assert!(first.head.is_some());
    assert_eq!(first.head, second.head);
    assert_ne!(first.target, second.target);
    assert!(layout.report.slide_points.is_empty());
    let (exported, report, _) = ring_to_lines(chart, ring, &options).unwrap();
    assert_eq!(report.slide_points.len(), 3);
    assert!(exported.lines[0].notes.len() > notes.len());
}

#[test]
fn whole_track_flicks_do_not_replace_heads_or_invent_hidden_ones() {
    use urg_converter::{SlideFlickLayout, SlideTarget, preview_lines};
    use urg_urc::line::LineNoteKind;
    let source = Simai.import(b"&inote_5=(120){4}1w5[8:1],3?-7[4:1]-4[2:1],E\n").unwrap();
    let chart = &source.document.charts[0];
    let options = Options {
        slide_flicks: SlideFlickLayout::Head,
        ..Options::default()
    };
    for (mode, beat, key) in [(SlideTarget::StartFlick, 1.0, 1.0), (SlideTarget::EndFlick, 1.5, 5.0)] {
        let layout = preview_lines(chart, chart.ring.as_ref().unwrap(), &options, mode).unwrap();
        let notes = &layout.field.lines[0].notes;
        assert_eq!(notes.len(), 3);
        assert_eq!(notes[0].kind, LineNoteKind::Tap);
        let fan = &layout.tracks[0];
        assert_eq!(fan.head, Some(notes[0].id));
        assert!(fan.arms.is_empty());
        let flick = notes.iter().find(|note| note.id == fan.target).unwrap();
        assert_eq!(flick.kind, LineNoteKind::Flick);
        assert_eq!(flick.position_x, (key - 4.5) * LANE_SPACING);
        assert_eq!(flick.beat.to_f64(), beat);
        let hidden = &layout.tracks[1];
        assert_eq!(hidden.head, None);
        assert_eq!(hidden.start.to_f64(), 2.0);
        assert_eq!(hidden.end.to_f64(), 5.0);
        assert_eq!(notes[2].kind, LineNoteKind::Flick);
        assert_eq!(
            notes[2].beat,
            if mode == SlideTarget::StartFlick {
                hidden.start
            } else {
                hidden.end
            }
        );
    }
}

#[test]
fn slide_heads_or_ends_can_become_flicks() {
    use urg_converter::SlideFlickLayout;
    use urg_urc::line::LineNoteKind;
    // A slide with a star head, a slide with two tracks, a slide with no head, a break slide and a tap.
    let simai = "&inote_5=(120){4}1-5[4:1],2-6[4:1]*-8[4:1],3?-7[4:1],4b-8[4:1],6,E\n";
    let imported = Simai.import(simai.as_bytes()).unwrap();
    let count = |options: &Options| {
        let (converted, report) = convert_with(&imported.document, Target::Lines, options).unwrap();
        let notes: Vec<_> = converted.charts[0]
            .lines
            .as_ref()
            .unwrap()
            .lines
            .iter()
            .flat_map(|line| line.notes.clone())
            .collect();
        let kinds = |kind| notes.iter().filter(|note| !note.is_fake && note.kind == kind).count();
        let entries = report
            .entries
            .iter()
            .filter(|entry| entry.diagnostic.code == "convert.slide_flick")
            .count();
        (
            kinds(LineNoteKind::Tap),
            kinds(LineNoteKind::Drag),
            kinds(LineNoteKind::Flick),
            entries,
        )
    };
    for stars in [urg_converter::StarLayout::Plain, urg_converter::StarLayout::Spin] {
        let base = Options {
            stars,
            ..Options::from(Strategy::BestEffort)
        };
        let (taps, drags, flicks, entries) = count(&base);
        assert_eq!((flicks, entries), (0, 0));
        let heads = count(&Options {
            slide_flicks: SlideFlickLayout::Head,
            ..base
        });
        // Three visible heads, the break one included; the hidden head has no tap.
        assert_eq!(heads, (taps - 3, drags, 3, 3), "{stars:?}");
        let ends = count(&Options {
            slide_flicks: SlideFlickLayout::End,
            ..base
        });
        // Five tracks in four slides end in a flick.
        assert_eq!(ends, (taps, drags - 5, 5, 4), "{stars:?}");
        // A break head that is already a flick stays one flick.
        let both = count(&Options {
            slide_flicks: SlideFlickLayout::Head,
            breaks: BreakLayout::Flick,
            ..base
        });
        assert_eq!((both.2, both.3), (3, 2));
    }
    let options: Options = serde_json::from_str(r#"{"slide_flicks": "end"}"#).unwrap();
    assert_eq!(options.slide_flicks, SlideFlickLayout::End);
    assert_eq!(Options::default().slide_flicks, SlideFlickLayout::None);
}

#[test]
fn ring_notes_are_laid_out_like_the_tested_falling_mode() {
    let imported = Simai.import(SIMAI.as_bytes()).unwrap();
    let (converted, _) = convert(&imported.document, Target::Lines, Strategy::BestEffort).unwrap();
    let notes = &converted.charts[0].lines.as_ref().unwrap().lines[0].notes;

    // Notes are narrower than their lanes, so neighbours never overlap.
    let tap = &notes[0];
    assert!((tap.position_x + 3.5 * LANE_SPACING).abs() < 1e-9);
    assert!(tap.size < 1.0);

    // The B2 touch floats above lane 2, higher than an A touch would and lower than C.
    let touch = notes.iter().find(|note| note.y_offset > 100.0).unwrap();
    assert!((touch.position_x + 2.5 * LANE_SPACING).abs() < 1e-9);
    assert!(!touch.is_fake);

    // The break keeps a real tap and gains a fake marker that cannot change combo or score.
    let marker = notes.iter().find(|note| note.is_fake).unwrap();
    assert!(
        notes
            .iter()
            .any(|note| !note.is_fake && note.beat == marker.beat && note.position_x == marker.position_x)
    );

    // Slide drags reach wider than taps, so following the path is forgiving.
    let drag_reach = notes
        .iter()
        .filter(|note| !note.is_fake)
        .map(|note| note.judge_area)
        .fold(0.0, f64::max);
    assert!(drag_reach > tap.judge_area * 2.0);
}

fn rpe_to_ring(json: &str) -> (Vec<urg_urc::ring::RingNote>, Vec<String>) {
    let imported = Rpe.import(json.as_bytes()).expect("the chart reads");
    let (converted, report) = convert(&imported.document, Target::Ring, Strategy::BestEffort).expect("converts");
    let notes = converted.charts[0].ring.as_ref().expect("a ring").notes.clone();
    let codes = report.entries.into_iter().map(|entry| entry.diagnostic.code).collect();
    (notes, codes)
}

fn rpe_line(notes: &str, events: &str) -> String {
    format!(
        r#"{{"BPMList":[{{"bpm":120.0,"startTime":[0,0,1]}}],"META":{{"RPEVersion":150,"offset":0}},
"judgeLineList":[{{"eventLayers":[{{{events}}}],"notes":[{notes}]}}]}}"#
    )
}

#[test]
fn drags_that_trail_one_another_become_a_slide_from_the_tap_they_start_at() {
    // A tap on lane 1, then drags sweeping right to lane 8 and back to lane 6.
    let notes = [
        r#"{"type":1,"startTime":[0,0,1],"endTime":[0,0,1],"positionX":-472.5}"#.to_string(),
        r#"{"type":4,"startTime":[0,1,4],"endTime":[0,1,4],"positionX":-337.5}"#.to_string(),
        r#"{"type":4,"startTime":[0,2,4],"endTime":[0,2,4],"positionX":-202.5}"#.to_string(),
        r#"{"type":4,"startTime":[0,3,4],"endTime":[0,3,4],"positionX":-67.5}"#.to_string(),
        r#"{"type":4,"startTime":[1,0,1],"endTime":[1,0,1],"positionX":67.5}"#.to_string(),
        r#"{"type":4,"startTime":[1,1,4],"endTime":[1,1,4],"positionX":202.5}"#.to_string(),
        r#"{"type":4,"startTime":[1,2,4],"endTime":[1,2,4],"positionX":337.5}"#.to_string(),
        r#"{"type":4,"startTime":[1,3,4],"endTime":[1,3,4],"positionX":472.5}"#.to_string(),
        r#"{"type":4,"startTime":[2,0,1],"endTime":[2,0,1],"positionX":337.5}"#.to_string(),
        r#"{"type":4,"startTime":[2,1,4],"endTime":[2,1,4],"positionX":202.5}"#.to_string(),
    ];
    let (ring, codes) = rpe_to_ring(&rpe_line(&notes.join(","), ""));
    assert!(codes.iter().any(|code| code == "convert.drags_to_slide"), "{codes:?}");
    let slides: Vec<_> = ring
        .iter()
        .map(|note| match &note.kind {
            RingNoteKind::Slide { key, head, tracks } => (key.number(), *head, tracks[0].segments[0].end.number()),
            other => panic!("unexpected {other:?}"),
        })
        .collect();
    // It turns round at lane 8, so it is two slides; only the first has a star, the tap it started at.
    assert_eq!(slides.len(), 2);
    assert_eq!((slides[0].0, slides[0].2), (1, 8));
    assert_eq!(slides[0].1, urg_urc::ring::SlideHead::Star);
    assert_eq!((slides[1].0, slides[1].2), (8, 6));
    assert!(matches!(slides[1].1, urg_urc::ring::SlideHead::Hidden { .. }));
    assert_eq!(ring[0].beat, urg_core::Rational::ZERO);

    let imported = Rpe.import(rpe_line(&notes.join(","), "").as_bytes()).unwrap();
    let (converted, report) = convert(&imported.document, Target::Ring, Strategy::BestEffort).unwrap();
    // Both slides name the tap they start at as their source, and the nine Drags as merged into them.
    assert_eq!(report.origins.len(), 2);
    assert_eq!(report.merged.len(), 2 * 9);
    let exported = Simai.export(&converted, &ExportOptions::default()).unwrap();
    let text = String::from_utf8(exported.bytes.clone()).unwrap();
    // A clockwise slide over seven keys with no wait, then a starless one back to key 6.
    assert!(text.contains("1>8[0##16:7]"), "{text}");
    assert!(text.contains("8?<6[8:1]"), "{text}");
    let back = Simai.import(&exported.bytes).unwrap();
    assert!(back.diagnostics.is_empty(), "{:?}", back.diagnostics);
}

#[test]
fn lone_drags_become_ex_taps_unless_their_key_is_already_held() {
    let notes = [
        r#"{"type":2,"startTime":[0,0,1],"endTime":[2,0,1],"positionX":-472.5}"#,
        r#"{"type":4,"startTime":[1,0,1],"endTime":[1,0,1],"positionX":-472.5}"#,
        r#"{"type":4,"startTime":[4,0,1],"endTime":[4,0,1],"positionX":472.5}"#,
    ];
    let (ring, codes) = rpe_to_ring(&rpe_line(&notes.join(","), ""));
    assert!(codes.iter().any(|code| code == "convert.drag_covered"), "{codes:?}");
    assert!(codes.iter().any(|code| code == "convert.drag_to_ex_tap"), "{codes:?}");
    assert_eq!(ring.len(), 2);
    assert!(ring[1].modifiers.is_ex);
    assert!(matches!(ring[1].kind, RingNoteKind::Tap { key, .. } if key.number() == 8));
}

fn drag(beat: &str, x: f64) -> String {
    format!(r#"{{"type":4,"startTime":[{beat}],"endTime":[{beat}],"positionX":{x}}}"#)
}

#[test]
fn drags_that_stay_in_one_lane_become_holds_or_taps() {
    // A long run of drags in lane 1, then a short one in lane 8.
    let notes = [
        drag("0,0,1", -472.5),
        drag("0,1,2", -472.5),
        drag("1,0,1", -472.5),
        drag("4,0,1", 472.5),
        drag("4,1,8", 472.5),
    ];
    let (ring, codes) = rpe_to_ring(&rpe_line(&notes.join(","), ""));
    assert!(codes.iter().any(|code| code == "convert.drags_to_hold"), "{codes:?}");
    assert_eq!(ring.len(), 2);
    assert!(matches!(
        ring[0].kind,
        RingNoteKind::Hold { key, duration: urg_core::Span::Beats(length) }
            if key.number() == 1 && length == urg_core::Rational::ONE
    ));
    assert!(matches!(ring[1].kind, RingNoteKind::Tap { key, .. } if key.number() == 8));
    assert!(ring.iter().all(|note| note.modifiers.is_ex));
}

#[test]
fn a_ninth_note_at_once_has_no_key_left() {
    let notes: Vec<String> = (0..9)
        .map(|index| {
            let x = -540.0 + f64::from(index) * 135.0;
            format!(r#"{{"type":1,"startTime":[0,0,1],"endTime":[0,0,1],"positionX":{x}}}"#)
        })
        .collect();
    let (ring, codes) = rpe_to_ring(&rpe_line(&notes.join(","), ""));
    assert_eq!(ring.len(), 8);
    assert!(codes.iter().any(|code| code == "convert.no_free_key"), "{codes:?}");
    assert!(codes.iter().any(|code| code == "convert.key_taken"), "{codes:?}");
}

#[test]
fn flick_and_drag_choices_are_named_in_the_report() {
    let notes = [
        r#"{"type":3,"startTime":[0,0,1],"endTime":[0,0,1],"positionX":0.0}"#.to_owned(),
        drag("2,0,1", 0.0),
    ];
    let imported = Rpe.import(rpe_line(&notes.join(","), "").as_bytes()).unwrap();
    for (flicks, words) in [
        (FlickMapping::Break, "became break taps"),
        (FlickMapping::Ex, "became EX taps"),
        (FlickMapping::Tap, "became taps"),
    ] {
        let options = Options {
            flicks,
            drags: DragMapping::Tap,
            ..Options::default()
        };
        let (_, report) = convert_with(&imported.document, Target::Ring, &options).unwrap();
        let messages: Vec<_> = report
            .entries
            .iter()
            .map(|entry| entry.diagnostic.message.clone())
            .collect();
        assert!(messages.iter().any(|message| message.contains(words)), "{messages:?}");
        assert!(
            messages.iter().any(|message| message.contains("1 drag(s) on line")),
            "{messages:?}"
        );
    }
}

#[test]
fn notes_are_placed_where_a_turned_line_shows_them() {
    // The line is turned half way round, so a note at the right end of the line is on the left of the screen.
    let notes = r#"{"type":1,"startTime":[1,0,1],"endTime":[1,0,1],"positionX":472.5},
        {"type":1,"startTime":[1,0,1],"endTime":[1,0,1],"positionX":-472.5}"#;
    let events = r#""rotateEvents":[{"start":180.0,"end":180.0,"startTime":[0,0,1],"endTime":[1,0,1]}]"#;
    let (ring, codes) = rpe_to_ring(&rpe_line(notes, events));
    let mut keys: Vec<_> = ring
        .iter()
        .map(|note| match &note.kind {
            RingNoteKind::Tap { key, .. } => key.number(),
            other => panic!("unexpected {other:?}"),
        })
        .collect();
    keys.sort_unstable();
    assert_eq!(keys, [1, 8]);
    assert!(!codes.iter().any(|code| code == "convert.position_to_key"), "{codes:?}");
}

#[test]
fn a_wide_chart_is_fitted_into_eight_lanes() {
    // Notes at the canvas edges land in the middle of lanes 1 and 8.
    let notes = r#"{"type":1,"startTime":[0,0,1],"endTime":[0,0,1],"positionX":-675.0},
        {"type":1,"startTime":[1,0,1],"endTime":[1,0,1],"positionX":675.0},
        {"type":1,"startTime":[2,0,1],"endTime":[2,0,1],"positionX":100.0}"#;
    let (ring, _) = rpe_to_ring(&rpe_line(notes, ""));
    let keys: Vec<_> = ring
        .iter()
        .map(|note| match &note.kind {
            RingNoteKind::Tap { key, .. } => key.number(),
            other => panic!("unexpected {other:?}"),
        })
        .collect();
    assert_eq!(keys, [1, 8, 5]);
}

#[test]
fn lanes_can_follow_the_line_instead_of_the_screen() {
    let notes = r#"{"type":1,"startTime":[1,0,1],"endTime":[1,0,1],"positionX":472.5}"#;
    let events = r#""rotateEvents":[{"start":180.0,"end":180.0,"startTime":[0,0,1],"endTime":[1,0,1]}]"#;
    let imported = Rpe.import(rpe_line(notes, events).as_bytes()).unwrap();
    let key = |options: &urg_converter::Options| {
        let (converted, _) = urg_converter::convert_with(&imported.document, Target::Ring, options).unwrap();
        match &converted.charts[0].ring.as_ref().unwrap().notes[0].kind {
            RingNoteKind::Tap { key, .. } => key.number(),
            other => panic!("unexpected {other:?}"),
        }
    };
    assert_eq!(key(&urg_converter::Options::default()), 1);
    let along = urg_converter::Options {
        lanes: urg_converter::LaneSource::Line,
        ..urg_converter::Options::default()
    };
    assert_eq!(key(&along), 8);
}

#[test]
fn control_curves_are_reported_only_when_they_change_something() {
    let tap = r#"{"type":1,"startTime":[0,0,1],"endTime":[0,0,1],"positionX":0.0}"#;
    let with = |controls: &str| {
        let json = rpe_line(tap, "").replace(r#""notes":"#, &format!(r#"{controls}"notes":"#));
        rpe_to_ring(&json).1
    };
    let default = r#""alphaControl":[{"alpha":1.0,"easing":1,"x":0.0},{"alpha":1.0,"easing":1,"x":9999999.0}],"#;
    assert!(!with(default).contains(&"convert.line_controls_lost".to_owned()));
    let fading = r#""alphaControl":[{"alpha":0.0,"easing":1,"x":0.0},{"alpha":1.0,"easing":1,"x":300.0}],"#;
    assert!(with(fading).contains(&"convert.line_controls_lost".to_owned()));
}

#[test]
fn each_report_entry_lists_a_produced_note_once() {
    // Several drags turn back into one slide; the entry on lost looks used to list that slide once per drag.
    let sample = include_str!("../../../tests/samples/simai/features/maidata.txt");
    let imported = Simai.import(sample.as_bytes()).unwrap();
    let (mut lines, _) = convert(&imported.document, Target::Lines, Strategy::BestEffort).unwrap();
    lines.charts[0].ring = None;
    let (_, report) = convert(&lines, Target::Ring, Strategy::BestEffort).unwrap();
    let looks = report
        .entries
        .iter()
        .find(|entry| entry.diagnostic.code == "convert.note_looks_lost")
        .expect("the drags of the slide have non-default looks");
    for entry in &report.entries {
        let unique: std::collections::BTreeSet<_> = entry.produced.iter().collect();
        assert_eq!(unique.len(), entry.produced.len(), "{}", entry.diagnostic);
    }
    assert!(!looks.produced.is_empty());
}

#[test]
fn fans_spread_their_drags_and_touch_holds_float() {
    let text = "&inote_1=(120){4}1w5[4:1],Ch[4:1],E2h[2:1],E\n";
    let imported = Simai.import(text.as_bytes()).unwrap();
    let (converted, report) = convert(&imported.document, Target::Lines, Strategy::BestEffort).unwrap();
    let notes = &converted.charts[0].lines.as_ref().unwrap().lines[0].notes;

    // A fan ends on keys 4, 5 and 6, so its last drags cover three lanes around key 5.
    let fan = report
        .entries
        .iter()
        .find(|entry| entry.diagnostic.code == "convert.slide_to_drags")
        .expect("the fan is reported");
    let drags: Vec<_> = fan
        .produced
        .iter()
        .filter_map(|id| notes.iter().find(|note| note.id == *id))
        .collect();
    let last = drags.iter().map(|note| note.beat).max().expect("drags");
    let mut ends: Vec<f64> = drags
        .iter()
        .filter(|note| note.beat == last)
        .map(|note| note.position_x)
        .collect();
    ends.sort_by(f64::total_cmp);
    ends.dedup_by(|a, b| (*a - *b).abs() < 1e-9);
    assert_eq!(ends.len(), 3, "{drags:?}");

    // Touch holds become holds above the line; the C touch hold reaches wider than the E one.
    let holds: Vec<_> = notes
        .iter()
        .filter(|note| note.kind == urg_urc::line::LineNoteKind::Hold)
        .collect();
    assert_eq!(holds.len(), 2, "{notes:?}");
    assert!(
        holds
            .iter()
            .all(|note| note.y_offset > 0.0 && note.end_beat > note.beat)
    );
    assert!(holds[0].judge_area > holds[1].judge_area);
}

#[test]
fn a_slide_whose_star_gives_way_to_its_own_end_key_becomes_a_lone_star() {
    // Key 1 is held while a tap there starts drags into the next lane, so the star moves to key 2, where the path
    // already ends.
    let notes = [
        r#"{"type":2,"startTime":[0,0,1],"endTime":[2,0,1],"positionX":-472.5}"#.to_string(),
        r#"{"type":1,"startTime":[0,1,4],"endTime":[0,1,4],"positionX":-472.5}"#.to_string(),
        drag("0,2,4", -337.5),
        drag("0,3,4", -337.5),
    ];
    let (ring, codes) = rpe_to_ring(&rpe_line(&notes.join(","), ""));
    assert!(codes.iter().any(|code| code == "convert.key_taken"), "{codes:?}");
    assert_eq!(ring.len(), 2, "{ring:?}");
    assert!(matches!(ring[0].kind, RingNoteKind::Hold { key, .. } if key.number() == 1));
    assert!(matches!(
        ring[1].kind,
        RingNoteKind::Tap { key, style: urg_urc::ring::TapStyle::Star } if key.number() == 2
    ));
}

#[test]
fn ring_round_trip_through_lines_keeps_note_speed_changes() {
    let text = "&title=T\n&inote_1=(120){4}1,<HS*2>2,3,<HS*0.5>4,E\n";
    let imported = Simai.import(text.as_bytes()).unwrap();
    let (mut lines, _) = convert(&imported.document, Target::Lines, Strategy::Strict).unwrap();
    lines.charts[0].ring = None;
    let (ring, report) = convert(&lines, Target::Ring, Strategy::Strict).unwrap();
    let original = &imported.document.charts[0].ring.as_ref().unwrap().speed_changes;
    assert_eq!(original.len(), 2);
    assert_eq!(&ring.charts[0].ring.as_ref().unwrap().speed_changes, original);
    let entry = report
        .entries
        .iter()
        .find(|entry| entry.diagnostic.code == "convert.line_speed_mapped")
        .expect("the speed changes are reported");
    assert_eq!(entry.kind, ChangeKind::Cosmetic);
}

#[test]
fn line_speeds_become_steps_relative_to_the_first_note() {
    let taps = (0..4)
        .map(|beat| format!(r#"{{"type":1,"startTime":[{beat},0,1],"endTime":[{beat},0,1],"positionX":0.0}}"#))
        .collect::<Vec<_>>()
        .join(",");
    let speed = |events: &str| {
        let imported = Rpe
            .import(rpe_line(&taps, &format!(r#""speedEvents":[{events}]"#)).as_bytes())
            .unwrap();
        let (converted, report) = convert(&imported.document, Target::Ring, Strategy::BestEffort).unwrap();
        let changes: Vec<(String, String)> = converted.charts[0]
            .ring
            .as_ref()
            .unwrap()
            .speed_changes
            .iter()
            .map(|change| (change.beat.to_string(), change.multiplier.to_string()))
            .collect();
        let entry = report
            .entries
            .into_iter()
            .find(|entry| entry.diagnostic.code == "convert.line_speed_mapped");
        (changes, entry.map(|entry| entry.kind))
    };
    // A constant speed is the player's own speed: nothing to change.
    assert_eq!(
        speed(r#"{"start":7.0,"end":7.0,"startTime":[0,0,1],"endTime":[8,0,1]}"#),
        (vec![], None)
    );
    // Steps from 8 to 16 and back to 4 are twice and half the first note's speed.
    let steps = r#"{"start":8.0,"end":8.0,"startTime":[0,0,1],"endTime":[1,0,1]},
        {"start":16.0,"end":16.0,"startTime":[1,0,1],"endTime":[2,0,1]},
        {"start":4.0,"end":4.0,"startTime":[2,0,1],"endTime":[8,0,1]}"#;
    assert_eq!(
        speed(steps),
        (
            vec![("1".to_owned(), "2".to_owned()), ("2".to_owned(), "1/2".to_owned())],
            Some(ChangeKind::Cosmetic)
        )
    );
    // A speed that grows during an event takes its middle value, and a reversed speed is left out.
    let eased = r#"{"start":10.0,"end":10.0,"startTime":[0,0,1],"endTime":[1,0,1]},
        {"start":10.0,"end":30.0,"startTime":[1,0,1],"endTime":[3,0,1]},
        {"start":-5.0,"end":-5.0,"startTime":[3,0,1],"endTime":[8,0,1]}"#;
    assert_eq!(
        speed(eased),
        (vec![("1".to_owned(), "2".to_owned())], Some(ChangeKind::Approximated))
    );
}

#[test]
fn retained_ring_gestures_do_not_claim_keys_merge_or_disappear_under_a_hold() {
    use urg_converter::{GesturePlacement, RingGestures, lines_to_ring, preview_ring};
    use urg_urc::line::LineNoteKind;

    let notes = [
        r#"{"type":2,"startTime":[0,0,1],"endTime":[2,0,1],"positionX":-472.5}"#,
        r#"{"type":4,"startTime":[1,0,1],"endTime":[1,0,1],"positionX":-472.5}"#,
        r#"{"type":3,"startTime":[1,0,1],"endTime":[1,0,1],"positionX":472.5}"#,
        r#"{"type":1,"startTime":[1,0,1],"endTime":[1,0,1],"positionX":472.5}"#,
        r#"{"type":3,"startTime":[2,0,1],"endTime":[2,0,1],"positionX":0,"isFake":1}"#,
    ];
    let doc = Rpe.import(rpe_line(&notes.join(","), "").as_bytes()).unwrap().document;
    let chart = &doc.charts[0];
    let lines = chart.lines.as_ref().unwrap();
    let opts = Options::default();
    let (original, report) = lines_to_ring(chart, lines, &opts).unwrap();
    assert!(
        report
            .entries
            .iter()
            .any(|e| e.diagnostic.code == "convert.drag_covered")
    );
    for placement in [GesturePlacement::Key, GesturePlacement::Line] {
        let keep = RingGestures {
            flicks: placement,
            drags: placement,
        };
        let result = preview_ring(chart, lines, &opts, keep).unwrap();
        assert_eq!(result.gestures.len(), 2);
        assert_eq!(result.report.summary.source_objects, 5);
        assert_eq!(result.report.summary.target_objects, 4);
        for action in &result.gestures {
            let expected = if action.kind == LineNoteKind::Drag { 1 } else { 8 };
            assert_eq!(
                action.key.map(|key| key.number()),
                (placement == GesturePlacement::Key).then_some(expected)
            );
            assert_eq!(action.target == action.source, placement == GesturePlacement::Line);
            assert!(
                result
                    .report
                    .origins
                    .iter()
                    .any(|o| o.source == action.source && o.note == action.target)
            );
        }
        let keys = result
            .field
            .notes
            .iter()
            .filter(|note| !result.gestures.iter().any(|a| a.target == note.id))
            .collect::<Vec<_>>();
        assert_eq!(keys.len(), 2);
        assert!(matches!(keys[1].kind, RingNoteKind::Tap { key, .. } if key.number() == 8));
        assert!(!result.report.entries.iter().any(|e| matches!(
            e.diagnostic.code.as_str(),
            "convert.drag_covered" | "convert.flick_to_tap" | "convert.key_taken"
        )));
    }
    assert_eq!(lines_to_ring(chart, lines, &opts).unwrap().0, original);
}

#[test]
fn a_touch_yields_only_to_a_real_press_in_the_same_lane_and_beat_of_the_preview() {
    use urg_converter::{SlideTarget, TouchLayout, preview_lines};
    let document = Simai
        .import(b"&inote_5=(120){4}B1f/1,2h[8:1]/E2,D3/3-7[4:1],,,,A4/4?-8[4:1],,,,5/C/4,B6/D6,B6,E\n")
        .unwrap()
        .document;
    let chart = &document.charts[0];
    let ring = chart.ring.as_ref().unwrap();
    let options = Options {
        touches: TouchLayout::Line,
        ..Default::default()
    };
    let losses = |report: &urg_converter::Report| {
        report
            .entries
            .iter()
            .filter(|entry| entry.diagnostic.code == "convert.touch_lane_occupied" && entry.kind == ChangeKind::Lost)
            .count()
    };
    for mode in [
        None,
        Some(SlideTarget::Track),
        Some(SlideTarget::StartFlick),
        Some(SlideTarget::EndFlick),
    ] {
        let preview = preview_lines(chart, ring, &options, mode).unwrap();
        assert_eq!(losses(&preview.report), 4);
        assert_eq!(preview.fireworks.len(), 1);
        assert_eq!(preview.report.summary.source_objects, ring.notes.len());
        assert_eq!(
            preview
                .report
                .origins
                .iter()
                .map(|o| o.source)
                .collect::<std::collections::HashSet<_>>()
                .len(),
            ring.notes.len() - 4
        );
    }
    for touches in [TouchLayout::Converge, TouchLayout::Hover] {
        let preview = preview_lines(chart, ring, &Options { touches, ..options }, None).unwrap();
        assert_eq!(losses(&preview.report), 0);
    }
    let (_, report) = convert_with(&document, Target::Lines, &options).unwrap();
    assert_eq!(losses(&report), 0);
    assert_eq!(
        report
            .origins
            .iter()
            .map(|o| o.source)
            .collect::<std::collections::HashSet<_>>()
            .len(),
        ring.notes.len()
    );
}

#[test]
fn break_touches_become_flicks_only_in_the_on_line_preview_and_keep_their_fireworks() {
    use urg_converter::{TouchLayout, preview_lines};
    use urg_urc::line::LineNoteKind;

    let document = Simai
        .import(b"&inote_5=(120){4}Cbf,B2bh[4:1],,3b-7[4:1],,,,E\n")
        .unwrap()
        .document;
    let chart = &document.charts[0];
    let options = Options {
        breaks: BreakLayout::Flick,
        touches: TouchLayout::Line,
        slide_flicks: urg_converter::SlideFlickLayout::Head,
        ..Default::default()
    };
    let kinds = |field: &urg_urc::line::LinePlayfield| {
        field
            .lines
            .iter()
            .flat_map(|line| &line.notes)
            .filter(|note| !note.is_fake)
            .map(|note| note.kind)
            .collect::<Vec<_>>()
    };
    let preview = preview_lines(chart, chart.ring.as_ref().unwrap(), &options, None).unwrap();
    let played = kinds(&preview.field);
    assert_eq!(played.iter().filter(|&&kind| kind == LineNoteKind::Flick).count(), 2);
    assert_eq!(played.iter().filter(|&&kind| kind == LineNoteKind::Hold).count(), 1);
    assert_eq!(preview.fireworks.len(), 1);
    let (converted, _) = convert_with(&document, Target::Lines, &options).unwrap();
    let exported = kinds(converted.charts[0].lines.as_ref().unwrap());
    assert_eq!(played.len(), exported.len());
    assert_eq!(exported.iter().filter(|&&kind| kind == LineNoteKind::Flick).count(), 1);
    assert_eq!(exported.iter().filter(|&&kind| kind == LineNoteKind::Tap).count(), 1);
}
