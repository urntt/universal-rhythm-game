//! Property tests for the RPE, PEC, official Phigros and PBC writers: whatever linear motion and notes a judgment
//! line chart has, writing it and reading it back keeps every note and the value of every property at every moment.
//! Once read back, the file written again stays the same. Converting such a chart to the ring gives a chart that
//! validates and that Simai and MA2 write and read back.

use proptest::prelude::*;
use urg_converter::{Strategy as Conversion, Target, convert};
use urg_core::{Rational, Severity, TempoChange, TempoMap};
use urg_format_ma2::Ma2;
use urg_format_pbc::Pbc;
use urg_format_pec::Pec;
use urg_format_pgr::Pgr;
use urg_format_rpe::Rpe;
use urg_format_simai::Simai;
use urg_urc::animation::number_at;
use urg_urc::line::{
    Easing, Event, EventLayer, EventValue, JudgeLine, LineNote, LineNoteKind, LinePlayfield, LineSide,
};
use urg_urc::{Chart, ChartFormat, Document, ExportOptions, Extensions, ObjectId, validate};

/// Values may differ by this much after the unit conversions and rounding of the written numbers.
const TOLERANCE: f64 = 1e-5;

/// PBC keeps single-precision numbers, and speeds come back from differences of heights.
const PBC_TOLERANCE: f64 = 1e-3;

/// The last beat events and notes reach, in quarters.
const QUARTERS: i128 = 64;

fn quarters(value: i128) -> Rational {
    Rational::new(value, 4).expect("a beat")
}

/// A linear event over whole quarter beats.
fn event_strategy(values: std::ops::Range<i32>, scale: f64, constant: bool) -> impl Strategy<Value = Event> {
    (0..QUARTERS, 0..16i128, values.clone(), values).prop_map(move |(start, length, from, to)| {
        let to = if constant { from } else { to };
        Event {
            start: quarters(start),
            end: quarters(start + length),
            from: EventValue::Number(f64::from(from) * scale),
            to: EventValue::Number(f64::from(to) * scale),
            easing: Easing::LINEAR,
            extensions: Extensions::new(),
        }
    })
}

fn events(values: std::ops::Range<i32>, scale: f64, constant: bool) -> impl Strategy<Value = Vec<Event>> {
    proptest::collection::vec(event_strategy(values, scale, constant), 0..5)
}

fn layer_strategy() -> impl Strategy<Value = EventLayer> {
    (
        events(-20..20, 33.75, false),
        events(-20..20, 22.5, false),
        events(-36..36, 5.0, false),
        events(0..18, 15.0, false),
        events(0..12, 1.5, true),
    )
        .prop_map(|(move_x, move_y, rotate, alpha, speed)| EventLayer {
            move_x,
            move_y,
            rotate,
            alpha,
            speed,
        })
}

#[derive(Debug, Clone)]
struct NoteSpec {
    kind: LineNoteKind,
    beat: i128,
    length: i128,
    x: i32,
    above: bool,
    fake: bool,
    speed: u8,
    big: bool,
}

fn note_strategy() -> impl Strategy<Value = NoteSpec> {
    (
        prop_oneof![
            Just(LineNoteKind::Tap),
            Just(LineNoteKind::Hold),
            Just(LineNoteKind::Flick),
            Just(LineNoteKind::Drag)
        ],
        0..QUARTERS * 2,
        1..16i128,
        -16..16,
        any::<bool>(),
        any::<bool>(),
        1..5u8,
        any::<bool>(),
    )
        .prop_map(|(kind, beat, length, x, above, fake, speed, big)| NoteSpec {
            kind,
            beat,
            length,
            x,
            above,
            fake,
            speed,
            big,
        })
}

fn note(spec: &NoteSpec, id: u64, full: bool) -> LineNote {
    let beat = Rational::new(spec.beat, 8).expect("a beat");
    let end_beat = if spec.kind == LineNoteKind::Hold {
        Rational::new(spec.beat + spec.length, 8).expect("a beat")
    } else {
        beat
    };
    LineNote {
        tint: None,
        hit_effect_tint: None,
        id: ObjectId(id),
        kind: spec.kind,
        beat,
        end_beat,
        position_x: f64::from(spec.x) * 37.5,
        side: if spec.above { LineSide::Above } else { LineSide::Below },
        // Official charts have neither fake notes nor sizes, and keep holds at speed 1.
        is_fake: full && spec.fake,
        speed: if full || spec.kind != LineNoteKind::Hold {
            f64::from(spec.speed) / 2.0
        } else {
            1.0
        },
        size: if full && spec.big { 1.5 } else { 1.0 },
        judge_area: 1.0,
        y_offset: 0.0,
        visible_time: 999_999.0,
        alpha: 255.0,
        hitsound: None,
        extensions: Extensions::new(),
    }
}

fn chart(layers: Vec<Vec<EventLayer>>, notes: &[Vec<NoteSpec>], full: bool, tempo: TempoMap) -> Document {
    let mut ids = 1..;
    let lines = layers
        .into_iter()
        .zip(notes)
        .map(|(layers, notes)| JudgeLine {
            id: ObjectId(ids.next().expect("ids")),
            name: String::new(),
            texture: None,
            parent: None,
            rotate_with_parent: false,
            offset_axes: Default::default(),
            attach_ui: None,
            z_order: 0,
            is_cover: true,
            bpm_factor: 1.0,
            layers,
            judge_layers: None,
            extended: Default::default(),
            controls: Default::default(),
            notes: notes
                .iter()
                .map(|spec| note(spec, ids.next().expect("ids"), full))
                .collect(),
            extensions: Extensions::new(),
        })
        .collect();
    let mut chart = Chart::new("chart", Rational::from_integer(120));
    chart.timing.tempo = tempo;
    chart.lines = Some(LinePlayfield {
        lines,
        ..LinePlayfield::default()
    });
    let mut document = Document::new();
    document.charts.push(chart);
    document
}

type Property = fn(&EventLayer) -> &Vec<Event>;

const PROPERTIES: [(&str, Property); 5] = [
    ("x", |layer| &layer.move_x),
    ("y", |layer| &layer.move_y),
    ("rotate", |layer| &layer.rotate),
    ("alpha", |layer| &layer.alpha),
    ("speed", |layer| &layer.speed),
];

fn summed(line: &JudgeLine, beat: Rational, get: Property) -> f64 {
    line.layers.iter().filter_map(|layer| number_at(get(layer), beat)).sum()
}

/// What identifies a note after a round trip, with the position in hundredths.
fn note_key(note: &LineNote) -> (Rational, Rational, u8, bool, bool, i64, i64, i64) {
    let kind = match note.kind {
        LineNoteKind::Tap => 0,
        LineNoteKind::Hold => 1,
        LineNoteKind::Flick => 2,
        LineNoteKind::Drag => 3,
    };
    #[expect(clippy::cast_possible_truncation, reason = "the values are small")]
    let hundredths = |value: f64| (value * 100.0).round() as i64;
    (
        note.beat,
        note.end_beat,
        kind,
        note.side == LineSide::Above,
        note.is_fake,
        hundredths(note.position_x),
        hundredths(note.speed),
        hundredths(note.size),
    )
}

fn compare(written: &Document, read: &Document) -> Result<(), TestCaseError> {
    compare_within(written, read, TOLERANCE, None)
}

/// Compares like [`compare`], allowing `tolerance`, and the speed only before `speed_until` when it is set: PBC
/// stops the notes a second after the last event or note.
fn compare_within(
    written: &Document,
    read: &Document,
    tolerance: f64,
    speed_until: Option<Rational>,
) -> Result<(), TestCaseError> {
    let (a, b) = (&written.charts[0], &read.charts[0]);
    prop_assert_eq!(&a.timing.tempo, &b.timing.tempo);
    let (a, b) = (
        &a.lines.as_ref().expect("lines").lines,
        &b.lines.as_ref().expect("lines").lines,
    );
    prop_assert_eq!(a.len(), b.len());
    for (index, (a, b)) in a.iter().zip(b).enumerate() {
        let keys = |line: &JudgeLine| {
            let mut keys: Vec<_> = line.notes.iter().map(note_key).collect();
            keys.sort();
            keys
        };
        prop_assert_eq!(keys(a), keys(b), "line {}", index);
        // Every eighth of a beat and halfway between, past the last event.
        for sixteenth in 0..=(QUARTERS + 20) * 4 {
            let beat = Rational::new(sixteenth, 16).expect("a beat");
            for (name, get) in PROPERTIES {
                if name == "speed" && speed_until.is_some_and(|until| beat >= until) {
                    continue;
                }
                let (x, y) = (summed(a, beat, get), summed(b, beat, get));
                prop_assert!(
                    (x - y).abs() < tolerance * x.abs().max(1.0),
                    "line {} {} at beat {}: wrote {}, read {}",
                    index,
                    name,
                    beat,
                    x,
                    y
                );
            }
        }
    }
    Ok(())
}

fn lines_strategy() -> impl Strategy<Value = (Vec<Vec<EventLayer>>, Vec<Vec<NoteSpec>>)> {
    (1..4usize).prop_flat_map(|count| {
        (
            proptest::collection::vec(proptest::collection::vec(layer_strategy(), 1..3), count),
            proptest::collection::vec(proptest::collection::vec(note_strategy(), 0..6), count),
        )
    })
}

fn tempo(second: Option<(i128, i64)>) -> TempoMap {
    let mut changes = vec![TempoChange {
        beat: Rational::ZERO,
        bpm: Rational::from_integer(120),
    }];
    if let Some((beat, bpm)) = second {
        changes.push(TempoChange {
            beat: quarters(beat),
            bpm: Rational::from_integer(bpm),
        });
    }
    TempoMap::new(changes).expect("a tempo map")
}

/// Checks that a file written from a chart the format read writes the same file again once read. The first file
/// may still differ from the one before it, since reading leaves out what the format cannot tell apart, such as
/// empty layers or overlapping events.
fn settles(format: &dyn ChartFormat, written: &[u8]) -> Result<(), TestCaseError> {
    let read = format.import(written).expect("the format reads back what it wrote");
    let again = format
        .export(&read.document, &ExportOptions::default())
        .expect("the format writes again");
    prop_assert!(
        again.bytes == written,
        "{} writes another file the second time",
        format.name()
    );
    Ok(())
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    #[test]
    fn rpe_keeps_notes_and_motion(
        (layers, notes) in lines_strategy(),
        second in proptest::option::of((1..QUARTERS, 60..240i64)),
    ) {
        let document = chart(layers, &notes, true, tempo(second));
        let written = Rpe.export(&document, &ExportOptions::default()).expect("RPE writes");
        let read = Rpe.import(&written.bytes).expect("RPE reads back");
        prop_assert!(read.diagnostics.is_empty(), "{:?}", read.diagnostics);
        compare(&document, &read.document)?;
        let again = Rpe.export(&read.document, &ExportOptions::default()).expect("RPE writes again");
        settles(&Rpe, &again.bytes)?;
    }

    #[test]
    fn pec_keeps_notes_and_motion(
        (layers, notes) in lines_strategy(),
        second in proptest::option::of((1..QUARTERS, 60..240i64)),
    ) {
        let document = chart(layers, &notes, true, tempo(second));
        let written = Pec.export(&document, &ExportOptions::default()).expect("PEC writes");
        let read = Pec.import(&written.bytes).expect("PEC reads back");
        compare(&document, &read.document)?;
        let again = Pec.export(&read.document, &ExportOptions::default()).expect("PEC writes again");
        settles(&Pec, &again.bytes)?;
    }

    #[test]
    fn official_charts_keep_notes_and_motion((layers, notes) in lines_strategy()) {
        let document = chart(layers, &notes, false, tempo(None));
        let written = Pgr.export(&document, &ExportOptions::default()).expect("the official chart writes");
        let read = Pgr.import(&written.bytes).expect("the official chart reads back");
        compare(&document, &read.document)?;
        let again = Pgr.export(&read.document, &ExportOptions::default()).expect("the official chart writes again");
        settles(&Pgr, &again.bytes)?;
    }

    #[test]
    fn pbc_keeps_notes_and_motion((layers, notes) in lines_strategy()) {
        // At 60 BPM every quarter and eighth of a beat is a whole number of milliseconds.
        let document = chart(layers, &notes, true, TempoMap::constant(Rational::from_integer(60)).expect("a tempo"));
        let written = Pbc.export(&document, &ExportOptions::default()).expect("PBC writes");
        let read = Pbc.import(&written.bytes).expect("PBC reads back");
        compare_within(&document, &read.document, PBC_TOLERANCE, Some(speed_end(&document)))?;
        let again = Pbc.export(&read.document, &ExportOptions::default()).expect("PBC writes again");
        settles(&Pbc, &again.bytes)?;
    }

    /// Converting is lossy by design, so this checks only that the result validates without errors and that each
    /// ring format writes it and reads it back without errors.
    #[test]
    fn converting_to_a_ring_gives_charts_every_ring_format_reads(
        (layers, notes) in lines_strategy(),
        second in proptest::option::of((1..QUARTERS, 60..240i64)),
    ) {
        let document = chart(layers, &notes, true, tempo(second));
        let (ring, _) = convert(&document, Target::Ring, Conversion::BestEffort)
            .map_err(|error| TestCaseError::fail(format!("does not convert to a ring: {error}")))?;
        let problems = validate(&ring);
        prop_assert!(problems.iter().all(|problem| problem.severity != Severity::Error), "{:?}", problems);
        let formats: [&dyn ChartFormat; 2] = [&Simai, &Ma2];
        for format in formats {
            let written = format
                .export(&ring, &ExportOptions::default())
                .map_err(|error| TestCaseError::fail(format!("{} does not write: {error}", format.name())))?;
            let read = format
                .import(&written.bytes)
                .map_err(|error| TestCaseError::fail(format!("{} does not read: {error}", format.name())))?;
            prop_assert!(
                read.diagnostics.iter().all(|problem| problem.severity != Severity::Error),
                "{}: {:?}",
                format.name(),
                read.diagnostics
            );
            let again = format.export(&read.document, &ExportOptions::default()).expect("writes again");
            settles(format, &again.bytes)?;
        }
    }
}

/// Where PBC stops the speed: a second after the last motion or note, here at 60 BPM where a beat is a second.
fn speed_end(document: &Document) -> Rational {
    let lines = &document.charts[0].lines.as_ref().expect("lines").lines;
    let last = lines
        .iter()
        .flat_map(|line| {
            let notes = line.notes.iter().map(|note| note.end_beat);
            let events = line
                .layers
                .iter()
                .flat_map(|layer| {
                    layer
                        .alpha
                        .iter()
                        .chain(&layer.move_x)
                        .chain(&layer.move_y)
                        .chain(&layer.rotate)
                })
                .map(|event| event.end);
            notes.chain(events).collect::<Vec<_>>()
        })
        .max()
        .unwrap_or(Rational::ZERO);
    last.checked_add(Rational::ONE).expect("a beat")
}

/// Each writer turns an expression easing into steps that the format reads back, and says it did.
#[test]
fn writers_bake_expressions_into_steps() {
    let swing = Event {
        start: Rational::ZERO,
        end: Rational::from_integer(4),
        from: EventValue::Number(0.0),
        to: EventValue::Number(100.0),
        easing: Easing {
            expression: Some(urg_urc::expression::Expression::parse("sin(p * tau) / 2 + p")),
            ..Easing::LINEAR
        },
        extensions: Extensions::new(),
    };
    let layer = EventLayer {
        move_x: vec![swing],
        ..EventLayer::default()
    };
    let tempo = TempoMap::constant(Rational::from_integer(60)).expect("a tempo");
    let document = chart(vec![vec![layer]], &[Vec::new()], true, tempo);
    let mut baked = document.clone();
    let (chart, count) = urg_urc::animation::bake_expressions(&document.charts[0], 16);
    assert_eq!(count, 1);
    baked.charts[0] = chart.into_owned();
    let writers: [(&str, &dyn ChartFormat, f64); 4] = [
        ("rpe", &Rpe, TOLERANCE),
        ("pec", &Pec, TOLERANCE),
        ("pgr", &Pgr, TOLERANCE),
        // PBC keeps whole milliseconds, so steps that meet at 62.5 ms move by half a millisecond.
        ("pbc", &Pbc, 0.02),
    ];
    for (prefix, format, tolerance) in writers {
        let written = format
            .export(&document, &ExportOptions::default())
            .expect("the chart writes");
        let code = format!("{prefix}.export.expression");
        assert!(
            written.diagnostics.iter().any(|diagnostic| diagnostic.code == code),
            "{prefix}: {:?}",
            written.diagnostics
        );
        let read = format.import(&written.bytes).expect("the chart reads back");
        compare_within(&baked, &read.document, tolerance, None).unwrap_or_else(|error| panic!("{prefix}: {error}"));
    }
}

/// An easing that follows play is written as it looks with nothing hit, and each writer says so.
#[test]
fn writers_say_when_animation_followed_play() {
    let flash = Event {
        start: Rational::ZERO,
        end: Rational::from_integer(2),
        from: EventValue::Number(0.0),
        to: EventValue::Number(50.0),
        easing: Easing {
            expression: Some(urg_urc::expression::Expression::parse("p + exp(-hit * 8)")),
            ..Easing::LINEAR
        },
        extensions: Extensions::new(),
    };
    let layer = EventLayer {
        move_x: vec![flash],
        ..EventLayer::default()
    };
    let tempo = TempoMap::constant(Rational::from_integer(60)).expect("a tempo");
    let document = chart(vec![vec![layer]], &[Vec::new()], true, tempo);
    assert_eq!(urg_urc::animation::reactive_events(&document.charts[0]), 1);
    let writers: [(&str, &dyn ChartFormat); 4] = [("rpe", &Rpe), ("pec", &Pec), ("pgr", &Pgr), ("pbc", &Pbc)];
    for (prefix, format) in writers {
        let written = format
            .export(&document, &ExportOptions::default())
            .expect("the chart writes");
        let code = format!("{prefix}.export.reactive");
        assert!(
            written.diagnostics.iter().any(|diagnostic| diagnostic.code == code),
            "{prefix}: {:?}",
            written.diagnostics
        );
    }
}

#[test]
fn writers_say_when_a_child_kept_screen_axes() {
    let tempo = TempoMap::constant(Rational::from_integer(60)).expect("a tempo");
    let mut document = chart(vec![Vec::new(), Vec::new()], &[Vec::new(), Vec::new()], true, tempo);
    let lines = &mut document.charts[0].lines.as_mut().expect("lines").lines;
    let parent = lines[0].id;
    lines[1].parent = Some(parent);
    lines[1].offset_axes = urg_urc::line::OffsetAxes::Screen;
    let writers: [(&str, &dyn ChartFormat); 2] = [("rpe", &Rpe), ("pbc", &Pbc)];
    for (prefix, format) in writers {
        let written = format
            .export(&document, &ExportOptions::default())
            .expect("the chart writes");
        let code = format!("{prefix}.export.offset_axes");
        assert!(
            written.diagnostics.iter().any(|diagnostic| diagnostic.code == code),
            "{prefix}: {:?}",
            written.diagnostics
        );
    }
}

#[test]
fn writers_say_when_judgment_moved_apart_from_the_line() {
    let tempo = TempoMap::constant(Rational::from_integer(60)).expect("a tempo");
    let mut document = chart(vec![Vec::new()], &[Vec::new()], true, tempo);
    let line = &mut document.charts[0].lines.as_mut().expect("lines").lines[0];
    line.judge_layers = Some(vec![EventLayer::default()]);
    let writers: [(&str, &dyn ChartFormat); 4] = [("rpe", &Rpe), ("pec", &Pec), ("pgr", &Pgr), ("pbc", &Pbc)];
    for (prefix, format) in writers {
        let written = format
            .export(&document, &ExportOptions::default())
            .expect("the chart writes");
        let code = format!("{prefix}.export.judge_motion");
        assert!(
            written.diagnostics.iter().any(|diagnostic| diagnostic.code == code),
            "{prefix}: {:?}",
            written.diagnostics
        );
    }
}

#[test]
fn writers_say_when_time_signatures_are_left_out() {
    let tempo = TempoMap::constant(Rational::from_integer(60)).expect("a tempo");
    let mut document = chart(vec![Vec::new()], &[Vec::new()], true, tempo);
    let writers: [(&str, &dyn ChartFormat); 4] = [("rpe", &Rpe), ("pec", &Pec), ("pgr", &Pgr), ("pbc", &Pbc)];
    let codes = |document: &urg_urc::Document, format: &dyn ChartFormat| -> Vec<String> {
        let written = format
            .export(document, &ExportOptions::default())
            .expect("the chart writes");
        written
            .diagnostics
            .into_iter()
            .map(|diagnostic| diagnostic.code)
            .collect()
    };
    // 4/4 from the start is what every chart is in anyway.
    document.charts[0].timing.meters.push(urg_urc::meter::Meter::COMMON);
    for (prefix, format) in writers {
        assert!(!codes(&document, format).contains(&format!("{prefix}.export.meters")));
    }
    document.charts[0].timing.meters.push(urg_urc::meter::Meter {
        beat: Rational::from_integer(8),
        numerator: 3,
        denominator: 4,
    });
    for (prefix, format) in writers {
        assert!(
            codes(&document, format).contains(&format!("{prefix}.export.meters")),
            "{prefix}"
        );
    }
}

fn opening_star() -> Document {
    // One beat of rest at 120 BPM puts the star at 1.5 s in the music. Its approach starts
    // before beat zero at 1 s. Requiring a note on beat zero would miss this intro.
    let simai = b"&first=1\n&inote_5=(120){4},1$,E\n";
    let read = Simai.import(simai).expect("the star reads");
    convert(&read.document, Target::Lines, Conversion::Presentation)
        .expect("the star converts")
        .0
}

fn check_opening_star(document: &Document, format: &str) {
    let chart = &document.charts[0];
    let time = &chart.timing;
    let lines = &chart.lines.as_ref().unwrap().lines;
    let star = lines.iter().find(|line| !line.notes.is_empty()).expect("star");
    let hit = time.audio_seconds_at(star.notes[0].beat).unwrap();
    assert!((hit.to_f64() - 1.5).abs() < 1e-6, "{format} at {hit}");
    let sample = Rational::new(9, 10).unwrap();
    let beat = time.tempo.beat_at(sample.checked_sub(time.offset).unwrap()).unwrap();
    let y = number_at(&star.layers[0].move_y, beat).unwrap();
    let expected = urg_converter::LINE_Y + 6.0 * urg_urc::scroll::SPEED_UNIT;
    // PBC's ms grid can move a 10x falling note by up to 0.6012 canvas units.
    assert!((y - expected).abs() < 0.61, "{format}: {y} instead of {expected}");
}

#[test]
fn an_opening_star_survives_standalone_writers_with_unsigned_clocks() {
    let document = opening_star();
    let before = document.clone();
    let writers: [&dyn ChartFormat; 4] = [&Pbc, &Pgr, &Pec, &Rpe];
    for format in writers {
        let written = format.export(&document, &ExportOptions::default()).unwrap();
        assert!(!written.diagnostics.iter().any(|d| d.code == "pbc.export.time_range"));
        let read = format.import(&written.bytes).unwrap();
        check_opening_star(&read.document, format.id());
        let shifted = matches!(format.id(), "pbc" | "pgr");
        assert_eq!(
            read.document.charts[0].timing.offset.is_zero(),
            shifted,
            "{}",
            format.id()
        );
        assert_eq!(
            written.diagnostics.iter().any(|d| d.code.ends_with(".lead_in")),
            shifted
        );
        assert_eq!(document, before);
    }
}

#[test]
fn an_opening_star_in_a_package_can_move_during_a_rest() {
    use urg_format_pez::{ChartEncoding, INFO_FILE, export_with_encoding, import};
    let document = opening_star();
    let before = document.clone();
    for encoding in ChartEncoding::ALL {
        let written = export_with_encoding(&document, &ExportOptions::default(), encoding).unwrap();
        let files = [INFO_FILE.to_owned(), encoding.chart_file().to_owned()];
        let read = import(&files, &mut |name| {
            if name == INFO_FILE {
                Some(written.info.clone())
            } else if name == encoding.chart_file() {
                Some(written.chart.clone())
            } else {
                None
            }
        })
        .unwrap();
        check_opening_star(&read.output.document, encoding.id());
        assert_eq!(read.output.document.charts[0].timing.offset, Rational::ZERO);
        assert_eq!(
            written
                .diagnostics
                .iter()
                .filter(|d| d.code.ends_with(".lead_in"))
                .count(),
            1
        );
        assert!(written.diagnostics.iter().any(|d| d.code == "pez.export.lead_in"));
        assert_eq!(document, before);
    }
}

#[test]
fn line_intro_is_checked_for_each_writer_and_never_mutates_unsafe_inputs() {
    use std::borrow::Cow;
    use urg_urc::animation::{IntroPolicy, line_intro};

    let mut document = opening_star();
    let chart = &mut document.charts[0];
    let no_effects = Chart::new("empty", Rational::from(120));
    let (copy, notice) = line_intro(&no_effects, "pbc", IntroPolicy::NonnegativeEvents).unwrap();
    assert!(matches!(copy, Cow::Borrowed(_)) && notice.is_none());

    let source = chart.clone();
    chart.ring = None;
    let (copy, notice) = line_intro(chart, "pbc", IntroPolicy::NonnegativeEvents).unwrap();
    assert!(matches!(copy, Cow::Borrowed(_)) && notice.is_none());

    *chart = source.clone();
    chart.lines.as_mut().unwrap().lines[0].bpm_factor = 2.0;
    for target in ["pgr", "pbc"] {
        let (copy, warning) = line_intro(chart, target, IntroPolicy::NonnegativeEvents).unwrap();
        assert!(matches!(copy, Cow::Borrowed(_)));
        assert_eq!(warning.unwrap().code, format!("{target}.export.early_start"));
    }

    *chart = source;
    chart.timing.offset = i128::MAX.to_string().parse().unwrap();
    let before = chart.clone();
    let error = line_intro(chart, "pbc", IntroPolicy::NonnegativeEvents).unwrap_err();
    assert!(matches!(error, urg_urc::FormatError::Overflow(_)));
    assert_eq!(*chart, before);
}

#[test]
fn standalone_writers_do_not_retime_a_plain_beat_zero_note() {
    let read = Simai.import(b"&first=1\n&inote_5=(120){4}1,E\n").unwrap();
    let (document, _) = convert(&read.document, Target::Lines, Conversion::Presentation).unwrap();
    let writers: [&dyn ChartFormat; 2] = [&Pbc, &Pgr];
    for format in writers {
        let written = format.export(&document, &ExportOptions::default()).unwrap();
        assert!(!written.diagnostics.iter().any(|d| d.code.ends_with(".lead_in")));
        let restored = format.import(&written.bytes).unwrap();
        assert_eq!(restored.document.charts[0].timing.offset, Rational::ONE);
    }
}

fn pooled_touches() -> Document {
    let read = Simai.import(b"&inote_5=(120){1},C,B1,C,E\n").expect("the touches read");
    let (document, _) = convert(&read.document, Target::Lines, Conversion::Presentation).unwrap();
    let lines = &document.charts[0].lines.as_ref().unwrap().lines;
    assert_eq!(lines.iter().filter(|line| line.notes.len() == 3).count(), 4);
    document
}

fn check_touch_windows(format: &dyn ChartFormat, pieces: usize) {
    use urg_renderer::lines::{LineScene, Played};

    let document = pooled_touches();
    let before = document.clone();
    let output = format.export(&document, &ExportOptions::default()).unwrap();
    let read = format.import(&output.bytes).unwrap();
    let chart = &read.document.charts[0];
    let field = chart.lines.as_ref().unwrap();
    let scene = LineScene::new(chart)
        .unwrap()
        .with_alpha_codes(urg_format_pbc::has_alpha_codes(chart));
    let source = LineScene::new(&document.charts[0]).unwrap();
    let hits = field
        .lines
        .iter()
        .flat_map(|line| &line.notes)
        .filter(|note| !note.is_fake)
        .count();
    assert_eq!(hits, 3);
    assert_eq!(
        field.lines.iter().map(|line| line.notes.len()).sum::<usize>(),
        3 * pieces
    );
    for hit in [2.0, 4.0, 6.0] {
        for dt in [-1.3, -0.81, -0.79, -0.65, -0.4, -0.01, 0.25] {
            let at = hit + dt;
            let now = scene.frame(at, |_| Played::Waiting);
            let expected = if (-0.8..0.0).contains(&dt) { pieces } else { 0 };
            assert_eq!(now.notes.len(), expected, "{} at {at}s", format.id());
            let reference = source.frame(at, |_| Played::Waiting);
            for piece in &now.notes {
                assert!(
                    reference
                        .notes
                        .iter()
                        .any(|original| { (original.x - piece.x).abs() < 0.25 && (original.y - piece.y).abs() < 0.25 }),
                    "{} at {at}s: wrong position ({}, {})",
                    format.id(),
                    piece.x,
                    piece.y
                );
            }
        }
    }
    assert_eq!(document, before);
}

#[test]
fn pec_does_not_show_future_touches_on_a_reused_line() {
    check_touch_windows(&Pec, 4);
}

#[test]
fn official_json_does_not_show_future_touches_on_a_reused_line() {
    check_touch_windows(&Pgr, 1);
}

#[test]
fn visibility_projection_respects_capacity_and_copies_only_the_current_motion() {
    use urg_urc::animation::appearance_lines;
    let original = pooled_touches();
    let chart = &original.charts[0];
    let field = chart.lines.as_ref().unwrap();
    let (plain, notice) = appearance_lines(chart, "pec", field.lines.len(), true);
    assert!(notice.is_none());
    assert!(plain.iter().all(|line| !line.has_appearance()));
    let (one, notice) = appearance_lines(chart, "pec", field.lines.len() + 2, true);
    assert_eq!(one.len(), field.lines.len() + 2);
    assert_eq!(one.iter().filter(|line| line.has_appearance()).count(), 3);
    assert_eq!(notice.unwrap().code, "pec.export.appearance");

    for (format, keep, preserved) in [("pgr", false, 3), ("pec", true, 12)] {
        let (lines, notice) = appearance_lines(chart, format, 100, keep);
        assert_eq!(notice.unwrap().code, format!("{format}.export.appearance"));
        assert_eq!(lines.iter().filter(|line| line.has_appearance()).count(), preserved);
        for line in lines.iter().filter(|line| line.has_appearance()) {
            assert_eq!(line.notes.len(), 1);
            assert!(line.layers[0].speed.len() < line.source.layers[0].speed.len());
            let note = &line.notes[0];
            let hit = chart.timing.tempo.seconds_at(note.beat).unwrap();
            let show = chart.timing.tempo.seconds_at(line.layers[0].alpha[1].start).unwrap();
            assert!((hit.checked_sub(show).unwrap().to_f64() - note.visible_time).abs() < 1e-9);
        }
    }
}

#[test]
fn existing_opacity_overlapping_approaches_and_custom_motion_are_not_replaced() {
    use urg_urc::animation::appearance_lines;
    for case in [
        "opacity",
        "overlap",
        "layers",
        "order",
        "judge",
        "infinite",
        "untimed",
        "invalid",
        "prelude",
        "text",
        "extension",
        "mixed",
    ] {
        let mut original = pooled_touches();
        let chart = &mut original.charts[0];
        let field = chart.lines.as_mut().unwrap();
        field.lines.retain(|line| line.name == "touch 0 top");
        let line = &mut field.lines[0];
        match case {
            "opacity" => line.layers[0].alpha[0].to = EventValue::Number(128.0),
            "overlap" => line.notes[1].visible_time = 2.0,
            "layers" => line.layers.push(EventLayer::default()),
            "order" => line.layers[0].speed.reverse(),
            "judge" => line.judge_layers = Some(line.layers.clone()),
            "infinite" => line.notes[0].visible_time = f64::INFINITY,
            "untimed" => line.notes[0].visible_time = 999_999.0,
            "prelude" => line.notes[0].beat = Rational::from_integer(-1),
            "text" => line.layers[0].speed[0].to = EventValue::Text("text".to_owned()),
            "extension" => line.layers[0].speed[0]
                .extensions
                .insert("other", 1, serde_json::Value::Null),
            "mixed" => line.notes[1].is_fake = true,
            _ => line.notes[0].end_beat = Rational::ZERO,
        }
        let (lines, notice) = appearance_lines(chart, "pgr", 100, false);
        assert!(notice.is_none(), "{case}");
        assert_eq!(lines.len(), 1);
        assert_eq!(lines[0].notes.len(), 3);
        assert!(!lines[0].has_appearance());
    }
}

#[test]
fn hidden_approaches_survive_another_export_to_rpe() {
    use urg_renderer::lines::{LineScene, Played};
    let document = pooled_touches();
    let options = &ExportOptions::default();
    let writers: [&dyn ChartFormat; 2] = [&Pec, &Pgr];
    for format in writers {
        let written = format.export(&document, options).unwrap();
        let once = format.import(&written.bytes).unwrap();
        assert!(!urg_format_pbc::has_alpha_codes(&once.document.charts[0]));
        let rpe = Rpe.export(&once.document, options).unwrap();
        let back = Rpe.import(&rpe.bytes).unwrap();
        let scene = LineScene::new(&back.document.charts[0]).unwrap();
        let count = if format.id() == "pec" { 4 } else { 1 };
        for (at, expected) in [(0.5, 0), (1.5, count), (2.5, 0), (3.5, count), (4.5, 0), (5.5, count)] {
            assert_eq!(
                scene.frame(at, |_| Played::Waiting).notes.len(),
                expected,
                "{} {at}s",
                format.id()
            );
        }
    }
}

#[test]
fn star_and_touch_hold_windows_follow_the_music_across_tempo_changes() {
    use urg_renderer::lines::LineScene;

    let read = Simai
        .import(b"&inote_5=(120){4},,(150),1$/Ch[4:1],,,,,(90),2$/B1,E\n")
        .unwrap();
    let (mut document, _) = convert(&read.document, Target::Lines, Conversion::Presentation).unwrap();
    let writers: [&dyn ChartFormat; 2] = [&Pec, &Pgr];
    for offset in [Rational::new(1, 2).unwrap(), Rational::new(-1, 4).unwrap()] {
        document.charts[0].timing.offset = offset;
        let chart = &document.charts[0];
        let original = LineScene::new(chart).unwrap();
        let field = chart.lines.as_ref().unwrap();
        for format in writers {
            let output = format.export(&document, &ExportOptions::default()).unwrap();
            let read = format.import(&output.bytes).unwrap();
            let target = &read.document.charts[0];
            let scene = LineScene::new(target)
                .unwrap()
                .with_alpha_codes(urg_format_pbc::has_alpha_codes(target));
            for ms in (0..5500).step_by(37) {
                let at = f64::from(ms) / 1000.0;
                let mut reference = original.auto_frame(at);
                if format.id() == "pgr" {
                    reference.notes.retain(|drawn| {
                        field.lines[drawn.line]
                            .notes
                            .iter()
                            .any(|note| note.id == drawn.id && !note.is_fake)
                    });
                }
                let result = scene.auto_frame(at);
                assert_eq!(result.notes.len(), reference.notes.len(), "{} at {at}s", format.id());
                for piece in result.notes {
                    assert!(
                        reference.notes.iter().any(|source| {
                            source.kind == piece.kind
                                && (source.x - piece.x).abs() < 0.25
                                && (source.y - piece.y).abs() < 0.25
                        }),
                        "{} at {at}s: {:?} at ({}, {})",
                        format.id(),
                        piece.kind,
                        piece.x,
                        piece.y
                    );
                }
            }
        }
    }
}
