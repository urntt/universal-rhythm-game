//! Property tests for the ring formats: whatever taps, holds, slides and touches a Simai chart has, with tempo and
//! division changes between them, writing it as Simai or MA2 and reading it back keeps every note, and converting it
//! to judgment lines and back gives charts that validate and that every format writes and reads.

use proptest::prelude::*;
use urg_converter::{Strategy as Conversion, Target, convert};
use urg_core::{Rational, Severity, TempoMap};
use urg_format_ma2::Ma2;
use urg_format_pbc::Pbc;
use urg_format_pec::Pec;
use urg_format_pgr::Pgr;
use urg_format_rpe::Rpe;
use urg_format_simai::Simai;
use urg_urc::ring::{RingNote, RingNoteKind};
use urg_urc::{Chart, ChartFormat, Document, ExportOptions, validate};

/// A key `steps` positions clockwise from `key`, both counted from 1.
fn turn(key: u8, steps: u8) -> u8 {
    (key - 1 + steps) % 8 + 1
}

/// One slide segment from `key`: a shape and an end key that Simai accepts for that shape, and that end key.
fn segment(key: u8) -> BoxedStrategy<(String, u8)> {
    let around = 1..8u8;
    let to = move |shape: &str, steps: u8| (format!("{shape}{}", turn(key, steps)), turn(key, steps));
    prop_oneof![
        (3..6u8).prop_map(move |steps| to("-", steps)),
        (
            prop_oneof![Just(">"), Just("<"), Just("p"), Just("q"), Just("pp"), Just("qq")],
            around.clone()
        )
            .prop_map(move |(shape, steps)| to(shape, steps)),
        (prop_oneof![Just("^"), Just("v")], prop_oneof![1..4u8, 5..8u8])
            .prop_map(move |(shape, steps)| to(shape, steps)),
        prop_oneof![Just("s"), Just("z"), Just("w")].prop_map(move |shape| to(shape, 4)),
        prop_oneof![Just(2u8), Just(6u8)]
            .prop_map(move |via| (format!("V{}{}", turn(key, via), turn(key, 4)), turn(key, 4))),
    ]
    .boxed()
}

/// A slide path from `key` with its lengths: one segment, or two with one length for both or one each.
fn slide(key: u8) -> BoxedStrategy<String> {
    prop_oneof![
        (segment(key), length()).prop_map(|((path, _), length)| format!("{path}{length}")),
        segment(key).prop_flat_map(|(first, end)| {
            (segment(end), length(), proptest::option::of(length())).prop_map(move |((second, _), last, each)| {
                match each {
                    Some(each) => format!("{first}{each}{second}{last}"),
                    None => format!("{first}{second}{last}"),
                }
            })
        }),
    ]
    .boxed()
}

/// A length such as `[8:3]`.
fn length() -> impl Strategy<Value = String> {
    (prop_oneof![Just(4u8), Just(8), Just(16)], 1..4u8).prop_map(|(division, count)| format!("[{division}:{count}]"))
}

/// One note on or near `key`, as Simai writes it.
fn note(key: u8) -> BoxedStrategy<String> {
    {
        prop_oneof![
            prop_oneof![Just(""), Just("b"), Just("x"), Just("bx"), Just("$")]
                .prop_map(move |marks| format!("{key}{marks}")),
            length().prop_map(move |length| format!("{key}h{length}")),
            (slide(key), any::<bool>()).prop_map(move |(path, star)| {
                let head = if star { "" } else { "@" };
                format!("{key}{head}{path}")
            }),
            (prop_oneof![Just("A"), Just("B"), Just("D"), Just("E")], any::<bool>())
                .prop_map(move |(group, firework)| format!("{group}{key}{}", if firework { "f" } else { "" })),
            Just("C".to_owned()),
            length().prop_map(|length| format!("Ch{length}")),
        ]
        .boxed()
    }
}

/// Up to two notes on different keys. Two notes on one key at one time are not told apart in MA2, which pairs a
/// slide with the tap on its key.
fn notes_at_once() -> impl Strategy<Value = Vec<String>> {
    proptest::sample::subsequence((1..9u8).collect::<Vec<_>>(), 0..3)
        .prop_flat_map(|keys| keys.into_iter().map(note).collect::<Vec<_>>())
}

/// One slot: nothing, one note or a pair, sometimes after a tempo or division change.
fn slot() -> impl Strategy<Value = String> {
    (
        proptest::option::weighted(0.1, 60..240u16),
        proptest::option::weighted(0.1, prop_oneof![Just(4u8), Just(8), Just(12), Just(16)]),
        notes_at_once(),
    )
        .prop_map(|(bpm, division, notes)| {
            let mut text = String::new();
            if let Some(bpm) = bpm {
                text.push_str(&format!("({bpm})"));
            }
            if let Some(division) = division {
                text.push_str(&format!("{{{division}}}"));
            }
            text.push_str(&notes.join("/"));
            text
        })
}

fn chart() -> impl Strategy<Value = String> {
    proptest::collection::vec(slot(), 1..40)
        .prop_map(|slots| format!("&title=Generated\n&inote_5=(120){{4}}{},E\n", slots.join(",")))
}

/// What a note is and when, with every time in seconds, so that the same note written with another kind of length
/// compares equal.
fn timed(note: &RingNote, tempo: &TempoMap) -> String {
    let at = |beat: Rational| {
        tempo
            .seconds_at(beat)
            .map_or_else(|_| "overflow".to_owned(), |s| s.to_string())
    };
    let start = at(note.beat);
    let what = match &note.kind {
        RingNoteKind::Hold { key, duration } => {
            format!(
                "hold {key:?} until {}",
                duration.end_beat(note.beat, tempo).map_or_else(|_| "?".into(), at)
            )
        }
        RingNoteKind::TouchHold {
            area,
            duration,
            firework,
        } => format!(
            "touch hold {area} {firework} until {}",
            duration.end_beat(note.beat, tempo).map_or_else(|_| "?".into(), at)
        ),
        RingNoteKind::Slide { key, head, tracks } => {
            let tracks: Vec<String> = tracks
                .iter()
                .map(|track| {
                    let timing = track
                        .seconds(note.beat, tempo)
                        .map_or_else(|_| "?".into(), |(wait, length)| format!("wait {wait} for {length}"));
                    format!("{:?} {:?} {timing}", track.segments, track.modifiers)
                })
                .collect();
            format!("slide {key:?} {head:?} {tracks:?}")
        }
        other => format!("{other:?}"),
    };
    format!("{start} {what} {:?}", note.modifiers)
}

/// Every note of a ring chart by [`timed`], in order.
fn notes(chart: &Chart) -> Vec<String> {
    let mut notes: Vec<String> = chart
        .ring
        .iter()
        .flat_map(|ring| &ring.notes)
        .map(|note| timed(note, &chart.timing.tempo))
        .collect();
    notes.sort();
    notes
}

fn read(format: &dyn ChartFormat, bytes: &[u8]) -> Result<Document, TestCaseError> {
    let output = format
        .import(bytes)
        .map_err(|error| TestCaseError::fail(format!("{} does not read: {error}", format.name())))?;
    prop_assert!(output.diagnostics.is_empty(), "{:?}", output.diagnostics);
    Ok(output.document)
}

fn errors(diagnostics: &[urg_core::Diagnostic]) -> Vec<&urg_core::Diagnostic> {
    diagnostics
        .iter()
        .filter(|diagnostic| diagnostic.severity == Severity::Error)
        .collect()
}

fn valid(document: &Document) -> Result<(), TestCaseError> {
    let diagnostics = validate(document);
    prop_assert!(errors(&diagnostics).is_empty(), "{:?}", diagnostics);
    Ok(())
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(128))]

    #[test]
    fn simai_keeps_every_note(text in chart()) {
        let first = read(&Simai, text.as_bytes())?;
        let written = Simai.export(&first, &ExportOptions::default()).expect("Simai writes");
        prop_assert!(written.diagnostics.is_empty(), "{:?}", written.diagnostics);
        let second = read(&Simai, &written.bytes)?;
        prop_assert_eq!(first, second, "{}", String::from_utf8_lossy(&written.bytes));
    }

    /// MA2 counts time in ticks, so a time between ticks is rounded with a warning. A chart that needs no rounding
    /// comes back the same; one that does comes back on the tick grid, and writing that again changes nothing. MA2
    /// also times each part of a chained slide, so one length for the whole path is split, which keeps its total. A
    /// chained slide whose next part starts where another slide ends cannot be told apart, which the writer reports.
    #[test]
    fn ma2_keeps_every_note(text in chart()) {
        let first = read(&Simai, text.as_bytes())?;
        let written = Ma2.export(&first, &ExportOptions::default()).expect("MA2 writes");
        let warned = |code: &str| written.diagnostics.iter().any(|diagnostic| diagnostic.code == code);
        prop_assert!(
            written.diagnostics.iter().all(|diagnostic| {
                ["ma2.export.rounded", "ma2.export.split_duration", "ma2.export.ambiguous_connection"]
                    .contains(&diagnostic.code.as_str())
            }),
            "{:?}",
            written.diagnostics
        );
        let second = read(&Ma2, &written.bytes)?;
        let (a, b) = (&first.charts[0], &second.charts[0]);
        prop_assert_eq!(&a.timing, &b.timing);
        if warned("ma2.export.ambiguous_connection") {
            // The warning names the slide whose parts the reader may join to another slide.
            return Ok(());
        }
        if warned("ma2.export.rounded") {
            let again = Ma2.export(&second, &ExportOptions::default()).expect("MA2 writes");
            prop_assert!(again.diagnostics.is_empty(), "{:?}", again.diagnostics);
            let third = read(&Ma2, &again.bytes)?;
            prop_assert_eq!(notes(b), notes(&third.charts[0]), "{}", String::from_utf8_lossy(&again.bytes));
        } else {
            prop_assert_eq!(notes(a), notes(b), "{}", String::from_utf8_lossy(&written.bytes));
        }
    }

    /// Converting is lossy by design, so this checks only that each step gives a chart that validates without errors
    /// and that each format can write it and read it back.
    #[test]
    fn conversions_give_charts_every_format_reads(text in chart()) {
        let first = read(&Simai, text.as_bytes())?;
        let (lines, _) = convert(&first, Target::Lines, Conversion::BestEffort)
            .map_err(|error| TestCaseError::fail(format!("does not convert to lines: {error}")))?;
        valid(&lines)?;
        let line_formats: [&dyn ChartFormat; 4] = [&Rpe, &Pec, &Pgr, &Pbc];
        for format in line_formats {
            let written = format
                .export(&lines, &ExportOptions::default())
                .map_err(|error| TestCaseError::fail(format!("{} does not write: {error}", format.name())))?;
            let read = format
                .import(&written.bytes)
                .map_err(|error| TestCaseError::fail(format!("{} does not read: {error}", format.name())))?;
            prop_assert!(errors(&read.diagnostics).is_empty(), "{}: {:?}", format.name(), read.diagnostics);
        }

        // Read the lines back from RPE, so the ring kept from the source (D21) is not simply restored.
        let rpe = Rpe.export(&lines, &ExportOptions::default()).expect("RPE writes");
        let lines = Rpe.import(&rpe.bytes).expect("RPE reads").document;
        let (ring, _) = convert(&lines, Target::Ring, Conversion::BestEffort)
            .map_err(|error| TestCaseError::fail(format!("does not convert to a ring: {error}")))?;
        valid(&ring)?;
        let ring_formats: [&dyn ChartFormat; 2] = [&Simai, &Ma2];
        for format in ring_formats {
            let written = format
                .export(&ring, &ExportOptions::default())
                .map_err(|error| TestCaseError::fail(format!("{} does not write: {error}", format.name())))?;
            let read = format
                .import(&written.bytes)
                .map_err(|error| TestCaseError::fail(format!("{} does not read: {error}", format.name())))?;
            prop_assert!(errors(&read.diagnostics).is_empty(), "{}: {:?}", format.name(), read.diagnostics);
        }
    }
}
