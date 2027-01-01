//! The gameplay and presentation strategies of ring to judgment line conversion.

use urg_converter::{
    FireworkLayout, LINE_Y, Options, Report, StarLayout, Strategy, Target, TouchLayout, convert, convert_with,
};
use urg_core::Rational;
use urg_format_rpe::Rpe;
use urg_format_simai::Simai;
use urg_urc::line::{EventValue, JudgeLine, LineNoteKind, LinePlayfield};
use urg_urc::{ChartFormat, ExportOptions};

/// At 120 BPM, one note every half second: a star tap, a slide with a star head, a touch with fireworks, a touch, a
/// touch hold with fireworks and a tap.
const SIMAI: &str = "&title=Effects\n&inote_5=(120){4},1$,1-5[8:1],Cf,B3,Chf[4:1],2,E\n";
/// How far a note travels per second at line speed 1 in Phira.
const PHIRA_SPEED_UNIT: f64 = 450.0 * (10.0 / 45.0 / 0.831_75);

fn lines(strategy: Strategy) -> (LinePlayfield, Report) {
    let imported = Simai.import(SIMAI.as_bytes()).expect("the chart reads");
    let (converted, report) = convert(&imported.document, Target::Lines, strategy).expect("converts");
    (converted.charts[0].lines.clone().expect("judgment lines"), report)
}

fn codes(report: &Report) -> Vec<&str> {
    report
        .entries
        .iter()
        .map(|entry| entry.diagnostic.code.as_str())
        .collect()
}

fn named<'a>(playfield: &'a LinePlayfield, prefix: &str) -> Vec<&'a JudgeLine> {
    playfield
        .lines
        .iter()
        .filter(|line| line.name.starts_with(prefix))
        .collect()
}

fn judged_notes(playfield: &LinePlayfield) -> usize {
    playfield
        .lines
        .iter()
        .flat_map(|line| &line.notes)
        .filter(|note| !note.is_fake)
        .count()
}

fn number(value: &EventValue) -> f64 {
    match value {
        EventValue::Number(number) => *number,
        other => panic!("not a number: {other:?}"),
    }
}

fn seconds(beat: Rational) -> f64 {
    beat.to_f64() / 2.0
}

#[test]
fn presentation_adds_helper_lines_without_adding_judgments() {
    let (plain, _) = lines(Strategy::BestEffort);
    let (shown, report) = lines(Strategy::Presentation);
    assert_eq!(plain.lines.len(), 1);
    // The main line, two spinning star lines, three sets of four touch lines (the touches are too close together to
    // share), and one set of six fireworks lines that both fireworks share.
    assert_eq!(named(&shown, "star spin").len(), 2);
    assert_eq!(named(&shown, "touch").len(), 12);
    assert_eq!(named(&shown, "firework").len(), 6);
    assert_eq!(shown.lines.len(), 21);
    assert_eq!(judged_notes(&shown), judged_notes(&plain));
    let codes = codes(&report);
    assert_eq!(codes.iter().filter(|code| **code == "convert.star_spin").count(), 2);
    assert_eq!(
        codes.iter().filter(|code| **code == "convert.touch_converge").count(),
        3
    );
    assert_eq!(
        codes.iter().filter(|code| **code == "convert.firework_lines").count(),
        2
    );
    assert!(!codes.contains(&"convert.firework_lost"));
    assert_eq!(
        report.summary.target_objects,
        shown.lines.iter().map(|line| line.notes.len()).sum::<usize>()
    );
}

#[test]
fn a_spinning_star_falls_with_the_notes_and_lies_level_before_its_judgment() {
    let (shown, _) = lines(Strategy::Presentation);
    for line in named(&shown, "star spin") {
        assert!(!line.is_cover);
        let layer = &line.layers[0];
        assert!(
            layer
                .speed
                .iter()
                .all(|event| number(&event.from) == 0.0 && number(&event.to) == 0.0)
        );
        for note in &line.notes {
            assert_eq!(note.kind, LineNoteKind::Tap);
            assert_eq!(note.position_x, 0.0);
            let fall = layer.move_y.iter().find(|event| event.end == note.beat).unwrap();
            assert_eq!(number(&fall.to), LINE_Y);
            // It falls at the main line's speed, 10, from where the main line's notes are at that time.
            let run_up = seconds(fall.end) - seconds(fall.start);
            let expected = LINE_Y + run_up * 10.0 * PHIRA_SPEED_UNIT;
            assert!((number(&fall.from) - expected).abs() < 1e-6);
            assert!((note.visible_time - run_up).abs() < 1e-3);
            let spin = layer
                .rotate
                .iter()
                .find(|event| event.start == fall.start && event.end > event.start)
                .unwrap();
            assert!(number(&spin.from) < 0.0, "it turns clockwise");
            assert_eq!(number(&spin.to), 0.0);
            assert!(seconds(note.beat) - seconds(spin.end) >= 0.25 - 1e-9);
        }
    }
}

#[test]
fn converging_touch_pieces_start_a_fifth_of_their_width_out() {
    let (shown, _) = lines(Strategy::Presentation);
    let touch_lines = named(&shown, "touch");
    let pieces: Vec<_> = touch_lines.iter().flat_map(|line| &line.notes).collect();
    assert_eq!(pieces.len(), 12);
    assert_eq!(pieces.iter().filter(|note| !note.is_fake).count(), 3);
    for line in &touch_lines {
        let speed = &line.layers[0].speed;
        for note in &line.notes {
            // The distance from the piece to its line when it appears: the area under the speed curve.
            let start = seconds(note.beat) - note.visible_time;
            let distance: f64 = speed
                .iter()
                .filter(|event| seconds(event.start) >= start - 0.01 && event.end <= note.beat)
                .map(|event| {
                    (number(&event.from) + number(&event.to)) / 2.0
                        * (seconds(event.end) - seconds(event.start))
                        * PHIRA_SPEED_UNIT
                })
                .sum();
            let piece = 0.6 * 135.0;
            assert!((distance - 0.2 * piece).abs() < 1e-6, "{distance}");
            assert!(
                (note.visible_time - 0.8).abs() < 0.003,
                "the run-up starts on a 1/192 beat grid"
            );
        }
    }
    let rotations: Vec<f64> = touch_lines
        .iter()
        .map(|line| number(&line.layers[0].rotate[0].from))
        .collect();
    assert_eq!(rotations.iter().filter(|angle| **angle == -90.0).count(), 6);
}

#[test]
fn touches_far_apart_share_their_helper_lines() {
    let simai = "&inote_5=(120){1},C,B1,C,E\n";
    let imported = Simai.import(simai.as_bytes()).unwrap();
    let (converted, _) = convert(&imported.document, Target::Lines, Strategy::Presentation).unwrap();
    let playfield = converted.charts[0].lines.as_ref().unwrap();
    assert_eq!(named(playfield, "touch").len(), 4);
    let top = named(playfield, "touch 0 top")[0];
    assert!(top.is_cover, "a missed Touch must expire before this line is reused");
    assert_eq!(top.notes.len(), 3);
    // The line jumps to each touch in turn.
    let heights: Vec<f64> = top.layers[0].move_y.iter().map(|event| number(&event.from)).collect();
    assert!(heights.windows(2).any(|pair| pair[0] != pair[1]));
}

#[test]
fn a_held_touch_protects_its_lines_until_release_then_regains_priority() {
    let simai = "&inote_5=(120){4},Ch[4:6]/D1h[4:1],,,,B2,,,,,C,E\n";
    let imported = Simai.import(simai.as_bytes()).unwrap();
    assert!(imported.diagnostics.is_empty(), "{:?}", imported.diagnostics);
    let (converted, _) = convert(&imported.document, Target::Lines, Strategy::Presentation).unwrap();
    let playfield = converted.charts[0].lines.as_ref().unwrap();
    assert_eq!(named(playfield, "touch").len(), 8);
    assert_eq!(judged_notes(playfield), 4);
    // At beat 5 only the second set is free. At beat 10 both are free; choose the first again.
    for (index, last) in [(0, 10), (1, 5)] {
        let lines = named(playfield, &format!("touch {index} "));
        assert_eq!(lines.len(), 4);
        for line in lines {
            assert_eq!(line.notes.len(), 2);
            assert_eq!(line.notes[0].beat, Rational::ONE);
            assert_eq!(line.notes[1].beat, Rational::from_integer(last));
        }
    }
}

#[test]
fn fireworks_lines_flash_in_rainbow_colors() {
    let (shown, _) = lines(Strategy::Presentation);
    let bursts = named(&shown, "firework");
    let colors: Vec<_> = bursts.iter().map(|line| line.extended.color[0].from.clone()).collect();
    for (index, color) in colors.iter().enumerate() {
        assert!(matches!(color, EventValue::Color(_)));
        assert!(!colors[..index].contains(color));
    }
    for line in bursts {
        assert!(line.notes.is_empty());
        let alpha = &line.layers[0].alpha;
        let peak = alpha.iter().map(|event| number(&event.to)).fold(0.0, f64::max);
        assert_eq!(peak, 128.0);
        assert_eq!(number(&alpha[0].from), 0.0);
    }
}

#[test]
fn gameplay_puts_touches_on_the_line() {
    let (playfield, report) = lines(Strategy::Gameplay);
    assert_eq!(playfield.lines.len(), 1);
    let notes = &playfield.lines[0].notes;
    assert!(notes.iter().all(|note| note.y_offset == 0.0 || note.is_fake));
    let touch_kinds: Vec<_> = notes
        .iter()
        .filter(|note| note.beat == Rational::from(4) || note.beat == Rational::from(5))
        .map(|note| note.kind)
        .collect();
    assert_eq!(touch_kinds, [LineNoteKind::Tap, LineNoteKind::Hold]);
    assert!(codes(&report).contains(&"convert.firework_lost"));
}

#[test]
fn presentation_output_survives_an_rpe_round_trip() {
    let imported = Simai.import(SIMAI.as_bytes()).unwrap();
    let (converted, _) = convert(&imported.document, Target::Lines, Strategy::Presentation).unwrap();
    let exported = Rpe.export(&converted, &ExportOptions::default()).unwrap();
    assert!(exported.diagnostics.is_empty(), "{:?}", exported.diagnostics);
    let back = Rpe.import(&exported.bytes).unwrap();
    assert!(back.diagnostics.is_empty(), "{:?}", back.diagnostics);
    let original = converted.charts[0].lines.as_ref().unwrap();
    let read = back.document.charts[0].lines.as_ref().unwrap();
    assert_eq!(read.lines.len(), original.lines.len());
    assert_eq!(judged_notes(read), judged_notes(original));
}

#[test]
fn each_effect_can_be_chosen_on_its_own() {
    let imported = Simai.import(SIMAI.as_bytes()).unwrap();
    let options = Options {
        stars: StarLayout::Spin,
        ..Options::default()
    };
    let (converted, _) = convert_with(&imported.document, Target::Lines, &options).unwrap();
    let playfield = converted.charts[0].lines.as_ref().unwrap();
    assert_eq!(playfield.lines.len(), 3);

    let options: Options = serde_json::from_str(r#"{"strategy": "presentation", "stars": "plain"}"#).unwrap();
    assert_eq!(options.touches, TouchLayout::Converge);
    assert_eq!(options.stars, StarLayout::Plain);
    assert_eq!(options.fireworks, FireworkLayout::Lines);
    let options: Options = serde_json::from_str("{}").unwrap();
    assert_eq!(options, Options::default());
}

#[test]
fn strict_conversion_still_stops_with_effects() {
    let imported = Simai.import(b"&inote_5=(120){4},1$,2,E\n").unwrap();
    let options = Options {
        strategy: Strategy::Strict,
        stars: StarLayout::Spin,
        ..Options::default()
    };
    // A spinning star only changes how it looks, so strict conversion goes through.
    let (converted, report) = convert_with(&imported.document, Target::Lines, &options).unwrap();
    assert_eq!(converted.charts[0].lines.as_ref().unwrap().lines.len(), 2);
    assert_eq!(codes(&report), ["convert.star_spin"]);
}

/// Fireworks begin at 1 s, the tempo changes at 1.5 s and a star and a second touch land at 1.9 s.
fn changing_tempo() -> urg_urc::Chart {
    let simai = "&inote_5=(120){4},,Cf,(150),1$/C,E\n";
    let imported = Simai.import(simai.as_bytes()).expect("tempo changes read");
    let (mut converted, _) =
        convert(&imported.document, Target::Lines, Strategy::Presentation).expect("presentation effects convert");
    converted.charts.remove(0)
}

#[test]
fn a_spinning_star_keeps_its_speed_across_a_tempo_change() {
    let chart = changing_tempo();
    let field = chart.lines.as_ref().unwrap();
    let star = named(field, "star spin")[0];
    let layer = &star.layers[0];
    let tempo = &chart.timing.tempo;
    let stop = tempo.seconds_at(layer.rotate.last().unwrap().end).unwrap().to_f64();
    for millis in (1300..=1900).step_by(5) {
        let seconds = Rational::new(millis, 1000).unwrap();
        let beat = tempo.beat_at(seconds).unwrap();
        let y = urg_urc::animation::number_at(&layer.move_y, beat).unwrap();
        let angle = urg_urc::animation::number_at(&layer.rotate, beat).unwrap();
        let expected = LINE_Y + (1.9 - seconds.to_f64()) * 10.0 * PHIRA_SPEED_UNIT;
        assert!(
            (y - expected).abs() < 1e-6,
            "at {millis} ms, y={y}, expected {expected}"
        );
        assert!((angle + (stop - seconds.to_f64()).max(0.0) * 360.0).abs() < 1e-6);
    }
}

#[test]
fn a_touch_travels_the_same_distance_across_a_tempo_change() {
    let chart = changing_tempo();
    let field = chart.lines.as_ref().unwrap();
    for line in named(field, "touch 1 ") {
        let scroll = urg_urc::scroll::Scroll::new(&line.layers, &chart.timing.tempo);
        let distance = scroll.distance(Rational::from(4));
        assert!((distance - 0.2 * 0.6 * 135.0).abs() < 1e-6, "distance = {distance}");
    }
    assert_eq!(named(field, "touch 1 ").len(), 4);
}

#[test]
fn fireworks_keep_the_same_easing_across_a_tempo_change() {
    let chart = changing_tempo();
    let field = chart.lines.as_ref().unwrap();
    let firework = named(field, "firework")[0];
    let layer = &firework.layers[0];
    let seconds = |beat| chart.timing.tempo.seconds_at(beat).unwrap().to_f64();
    let start = seconds(layer.alpha.iter().find(|e| number(&e.to) == 128.0).unwrap().end);
    let end = seconds(layer.alpha.last().unwrap().end);
    for millis in (1100..=1650).step_by(5) {
        let time = Rational::new(millis, 1000).unwrap();
        let beat = chart.timing.tempo.beat_at(time).unwrap();
        let progress = (time.to_f64() - start) / (end - start);
        let angle = urg_urc::animation::number_at(&layer.rotate, beat).unwrap();
        let alpha = urg_urc::animation::number_at(&layer.alpha, beat).unwrap();
        let turn = 90.0 * (progress * std::f64::consts::FRAC_PI_2).sin();
        assert!(
            (angle + turn).abs() < 1e-6,
            "at {millis} ms, rotated {angle}, expected {}",
            -turn
        );
        assert!((alpha - 128.0 * (1.0 - progress)).abs() < 1e-6);
    }
}

fn opening_effects(offset: &str, rest: &str) -> urg_urc::Chart {
    let simai = format!("&first={offset}\n&inote_5=(120){{4}}{rest}1$/C,E\n");
    let imported = Simai.import(simai.as_bytes()).expect("star and touch read");
    let (mut converted, _) =
        convert(&imported.document, Target::Lines, Strategy::Presentation).expect("opening effects convert");
    converted.charts.remove(0)
}

#[test]
fn a_star_and_touch_on_beat_zero_approach_during_the_song_intro() {
    let chart = opening_effects("1", "");
    let field = chart.lines.as_ref().expect("lines");
    let time = &chart.timing;
    let star = named(field, "star spin")[0];
    assert_eq!(star.notes[0].beat, Rational::ZERO);
    assert_eq!(time.offset, Rational::from(1));
    assert_eq!(judged_notes(field), 2);
    let y = &star.layers[0].move_y;
    let angle = &star.layers[0].rotate;
    assert!(star.notes[0].visible_time > 0.65);
    assert_eq!(y.len(), 1);
    assert!(y[0].start.is_negative());
    assert_eq!(y[0].end, Rational::ZERO);
    assert_eq!(angle[0].start, y[0].start);
    assert!(angle[0].end.is_negative());
    assert_eq!(
        time.audio_seconds_at(angle[0].end).unwrap(),
        Rational::new(3, 4).unwrap()
    );
    let halfway = Rational::from(-1);
    let position = urg_urc::animation::number_at(y, halfway).unwrap();
    assert!((position - LINE_Y - 5.0 * PHIRA_SPEED_UNIT).abs() < 1e-6);
    assert!((urg_urc::animation::number_at(angle, halfway).unwrap() + 90.0).abs() < 1e-6);

    let pieces = named(field, "touch ");
    assert_eq!(pieces.len(), 4);
    for line in pieces {
        let note = &line.notes[0];
        assert_eq!(note.beat, Rational::ZERO);
        assert!((note.visible_time - 0.8).abs() < 0.003);
        let speed = &line.layers[0].speed;
        let start = speed[0].start;
        assert!(time.audio_seconds_at(start).unwrap().is_positive());
        assert_eq!(
            speed
                .iter()
                .filter(|key| key.start < key.end && key.end <= note.beat)
                .count(),
            8
        );
        let scroll = urg_urc::scroll::Scroll::new(&line.layers, &time.tempo);
        assert!((scroll.distance(start) + 0.2 * 0.6 * 135.0).abs() < 1e-6);
        assert!(scroll.distance(start) < scroll.distance(halfway));
        assert!(scroll.distance(halfway) < 0.0);
    }
}

#[test]
fn an_opening_effect_uses_only_available_music_and_does_not_split_at_beat_zero() {
    for (offset, rest) in [("0.103", ""), ("0.5", ","), ("0", ","), ("-0.5", ",")] {
        let chart = opening_effects(offset, rest);
        let field = chart.lines.as_ref().expect("lines");
        let time = &chart.timing;
        let star = named(field, "star spin")[0];
        let touch = named(field, "touch ")[0];
        let fall = &star.layers[0].move_y;
        assert_eq!(fall.len(), 1);
        assert_eq!(
            touch.layers[0]
                .speed
                .iter()
                .filter(|key| key.start < key.end && key.end <= touch.notes[0].beat)
                .count(),
            8
        );
        for start in [fall[0].start, touch.layers[0].speed[0].start] {
            if time.offset.is_positive() {
                let first = time.audio_seconds_at(start).unwrap();
                assert!(start.is_negative(), "offset {offset}");
                assert!(!first.is_negative());
                if rest.is_empty() {
                    assert!(first.to_f64() < 1.0 / 384.0);
                }
            } else {
                assert_eq!(start, Rational::ZERO);
            }
        }
        if rest.is_empty() {
            assert_eq!(star.layers[0].rotate[0].start, star.layers[0].rotate[0].end);
        }
    }
}
