//! Property tests for the ring formats: whatever taps, holds, slides and touches a Simai chart has, with tempo and
//! division changes between them, writing it as Simai or MA2 and reading it back keeps every note, and converting it
//! to judgment lines and back gives charts that validate, survive URC JSON, and that every format writes and reads
//! and, once read, writes the same file again.

use proptest::prelude::*;
use urg_converter::{Strategy as Conversion, Target, convert};
use urg_core::{Rational, Severity, TempoMap};
use urg_format_ma2::Ma2;
use urg_format_pbc::Pbc;
use urg_format_pec::Pec;
use urg_format_pgr::Pgr;
use urg_format_rpe::Rpe;
use urg_format_simai::Simai;
use urg_urc::ring::{RingNote, RingNoteKind, SlideHead, TapStyle};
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

/// A slide path from `key` with its timing: one segment, or two with one bracket for both or one each, and
/// sometimes a second path from the same head (`*`).
fn slide(key: u8) -> BoxedStrategy<String> {
    let path = move |key| {
        prop_oneof![
            (segment(key), slide_length()).prop_map(|((path, _), length)| format!("{path}{length}")),
            segment(key).prop_flat_map(|(first, end)| {
                (segment(end), slide_length()).prop_map(move |((second, _), whole)| format!("{first}{second}{whole}"))
            }),
            segment(key).prop_flat_map(|(first, end)| {
                // A later bracket gives only that segment's length.
                (segment(end), slide_length(), length())
                    .prop_map(move |((second, _), each, last)| format!("{first}{each}{second}{last}"))
            }),
        ]
    };
    (path(key), proptest::option::weighted(0.2, path(key)))
        .prop_map(|(first, second)| match second {
            Some(second) => format!("{first}*{second}"),
            None => first,
        })
        .boxed()
}

/// A length such as `[8:3]`.
fn length() -> impl Strategy<Value = String> {
    (prop_oneof![Just(4u8), Just(8), Just(16)], 1..4u8).prop_map(|(division, count)| format!("[{division}:{count}]"))
}

/// A time in seconds as Simai writes it.
fn seconds() -> impl Strategy<Value = &'static str> {
    prop_oneof![Just("0.25"), Just("0.5"), Just("1"), Just("1.25"), Just("2")]
}

/// A hold length: in beats, in seconds or none.
fn hold_length() -> impl Strategy<Value = String> {
    prop_oneof![
        3 => length().boxed(),
        1 => seconds().prop_map(|seconds| format!("[#{seconds}]")).boxed(),
        1 => Just(String::new()).boxed(),
    ]
}

/// The timing of a slide in each form Simai has: with the default wait of one beat at the current or another BPM,
/// or with the wait in seconds.
fn slide_length() -> impl Strategy<Value = String> {
    let bpm = 60..240u16;
    let parts = (prop_oneof![Just(4u8), Just(8), Just(16)], 1..4u8);
    prop_oneof![
        4 => length().boxed(),
        1 => (bpm.clone(), parts.clone()).prop_map(|(bpm, (d, n))| format!("[{bpm}#{d}:{n}]")).boxed(),
        1 => (bpm.clone(), seconds()).prop_map(|(bpm, seconds)| format!("[{bpm}#{seconds}]")).boxed(),
        1 => (seconds(), seconds()).prop_map(|(wait, seconds)| format!("[{wait}##{seconds}]")).boxed(),
        1 => (seconds(), parts.clone()).prop_map(|(wait, (d, n))| format!("[{wait}##{d}:{n}]")).boxed(),
        1 => (seconds(), bpm, parts).prop_map(|(wait, bpm, (d, n))| format!("[{wait}##{bpm}#{d}:{n}]")).boxed(),
    ]
}

/// One note on or near `key`, as Simai writes it.
fn note(key: u8) -> BoxedStrategy<String> {
    prop_oneof![
        prop_oneof![
            Just(""),
            Just("b"),
            Just("x"),
            Just("bx"),
            Just("$"),
            Just("$$"),
            Just("m")
        ]
        .prop_map(move |marks| format!("{key}{marks}")),
        hold_length().prop_map(move |length| format!("{key}h{length}")),
        (slide(key), prop_oneof![Just(""), Just("@"), Just("?"), Just("!")])
            .prop_map(move |(path, head)| format!("{key}{head}{path}")),
        (prop_oneof![Just("A"), Just("B"), Just("D"), Just("E")], any::<bool>())
            .prop_map(move |(group, firework)| format!("{group}{key}{}", if firework { "f" } else { "" })),
        Just("C".to_owned()),
        hold_length().prop_map(|length| format!("Ch{length}")),
    ]
    .boxed()
}

/// Up to two notes on different keys. Two notes on one key at one time are not told apart in MA2, which pairs a
/// slide with the tap on its key.
fn notes_at_once() -> impl Strategy<Value = Vec<String>> {
    proptest::sample::subsequence((1..9u8).collect::<Vec<_>>(), 0..3)
        .prop_flat_map(|keys| keys.into_iter().map(note).collect::<Vec<_>>())
}

/// One slot: nothing, one note or a pair (sometimes a pseudo pair with `` ` ``), sometimes after a tempo, division
/// or speed change.
fn slot() -> impl Strategy<Value = String> {
    let division = prop_oneof![
        Just("{4}"),
        Just("{8}"),
        Just("{12}"),
        Just("{16}"),
        Just("{#0.25}"),
        Just("{#0.5}")
    ];
    let speed = prop_oneof![Just("<HS*2>"), Just("<HS*0.5>"), Just("<SV*1.5>")];
    (
        proptest::option::weighted(0.1, 60..240u16),
        proptest::option::weighted(0.1, division),
        proptest::option::weighted(0.05, speed),
        notes_at_once(),
        proptest::bool::weighted(0.1),
    )
        .prop_map(|(bpm, division, speed, notes, pseudo)| {
            let mut text = String::new();
            if let Some(bpm) = bpm {
                text.push_str(&format!("({bpm})"));
            }
            if let Some(division) = division {
                text.push_str(division);
            }
            if let Some(speed) = speed
                && !notes.is_empty()
            {
                text.push_str(speed);
            }
            text.push_str(&notes.join(if pseudo { "`" } else { "/" }));
            text
        })
}

fn chart() -> impl Strategy<Value = String> {
    proptest::collection::vec(slot(), 1..40)
        .prop_map(|slots| format!("&title=Generated\n&inote_5=(120){{4}}{},E\n", slots.join(",")))
}

/// What a note is, and its times in seconds: the start, the end of a hold, and the wait and movement of each slide
/// track. The same note written with another kind of length gives the same times.
fn timed(note: &RingNote, tempo: &TempoMap) -> (String, Vec<Rational>) {
    let at = |beat: Rational| tempo.seconds_at(beat).expect("the time fits");
    let mut times = vec![at(note.beat)];
    let what = match &note.kind {
        RingNoteKind::Hold { key, duration } => {
            times.push(at(duration.end_beat(note.beat, tempo).expect("the end fits")));
            format!("hold {key:?}")
        }
        RingNoteKind::TouchHold {
            area,
            duration,
            firework,
        } => {
            times.push(at(duration.end_beat(note.beat, tempo).expect("the end fits")));
            format!("touch hold {area} {firework}")
        }
        RingNoteKind::Slide { key, head, tracks } => {
            let tracks: Vec<String> = tracks
                .iter()
                .map(|track| {
                    let (wait, length) = track.seconds(note.beat, tempo).expect("the slide fits");
                    times.extend([wait, length]);
                    format!("{:?} {:?}", track.segments, track.modifiers)
                })
                .collect();
            format!("slide {key:?} {head:?} {tracks:?}")
        }
        other => format!("{other:?}"),
    };
    (format!("{what} {:?}", note.modifiers), times)
}

/// Every note of a ring chart by [`timed`], in order.
fn notes(chart: &Chart) -> Vec<(String, Vec<Rational>)> {
    let mut notes: Vec<_> = chart
        .ring
        .iter()
        .flat_map(|ring| &ring.notes)
        .map(|note| timed(note, &chart.timing.tempo))
        .collect();
    notes.sort_by(|a, b| {
        a.1[0]
            .cmp(&b.1[0])
            .then_with(|| a.0.cmp(&b.0))
            .then_with(|| a.1.cmp(&b.1))
    });
    notes
}

/// Checks that two charts have the same notes, with each time within `tolerance` seconds.
fn same_notes(a: &Chart, b: &Chart, tolerance: Rational) -> Result<(), TestCaseError> {
    let (a, b) = (notes(a), notes(b));
    prop_assert_eq!(a.len(), b.len());
    for (a, b) in a.iter().zip(&b) {
        prop_assert_eq!(&a.0, &b.0);
        prop_assert_eq!(a.1.len(), b.1.len());
        for (x, y) in a.1.iter().zip(&b.1) {
            let error = x.checked_sub(*y).expect("the difference fits").abs();
            prop_assert!(
                error <= tolerance,
                "{} and {} are {} apart: {:?} {:?}",
                x,
                y,
                error,
                a,
                b
            );
        }
    }
    Ok(())
}

fn read(format: &dyn ChartFormat, bytes: &[u8]) -> Result<Document, TestCaseError> {
    let output = format
        .import(bytes)
        .map_err(|error| TestCaseError::fail(format!("{} does not read: {error}", format.name())))?;
    prop_assert!(output.diagnostics.is_empty(), "{:?}", output.diagnostics);
    Ok(output.document)
}

/// MA2 warnings that leave every note's kind and times as they were, apart from rounding to ticks.
const KEEPS_NOTES: [&str; 3] = [
    "ma2.export.rounded",
    "ma2.export.split_duration",
    "ma2.export.speed_changes",
];

/// MA2 warnings for notes it has no way to write, which [`as_ma2_writes`] changes the same way.
const CHANGES_NOTES: [&str; 3] = ["ma2.export.mine", "ma2.export.rotating_star", "ma2.export.hidden_head"];

/// The warning for a chained slide that a reader may join to another slide, after which the slides differ.
const AMBIGUOUS: &str = "ma2.export.ambiguous_connection";

/// `document` with what MA2 cannot write changed the way the writer warns it does: mines become ordinary notes,
/// rotating stars become stars, and slides without a head fade in.
fn as_ma2_writes(document: &Document) -> Document {
    let mut document = document.clone();
    for note in document
        .charts
        .iter_mut()
        .flat_map(|chart| &mut chart.ring)
        .flat_map(|ring| &mut ring.notes)
    {
        note.modifiers.is_mine = false;
        match &mut note.kind {
            RingNoteKind::Tap { style, .. } if *style == TapStyle::RotatingStar => *style = TapStyle::Star,
            RingNoteKind::Slide { head, tracks, .. } => {
                if matches!(head, SlideHead::Hidden { .. }) {
                    *head = SlideHead::Hidden { fade_in: true };
                }
                for track in tracks {
                    track.modifiers.is_mine = false;
                }
            }
            _ => {}
        }
    }
    document
}

fn errors(diagnostics: &[urg_core::Diagnostic]) -> Vec<&urg_core::Diagnostic> {
    diagnostics
        .iter()
        .filter(|diagnostic| diagnostic.severity == Severity::Error)
        .collect()
}

/// Checks that `document` validates without errors and comes back the same from URC JSON, with nothing unknown.
fn valid(document: &Document) -> Result<(), TestCaseError> {
    let diagnostics = validate(document);
    prop_assert!(errors(&diagnostics).is_empty(), "{:?}", diagnostics);
    let json = urg_urc::package::document_to_json(document).expect("URC JSON writes");
    let parsed = urg_urc::package::parse_document_with_diagnostics(&json).expect("URC JSON reads");
    prop_assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
    prop_assert_eq!(&parsed.document, document);
    Ok(())
}

/// Checks that once a chart has been read from a format, writing it, reading that and writing again gives the same
/// file, as the judgment-line writers' tests check.
fn settles(format: &dyn ChartFormat, document: &Document) -> Result<(), TestCaseError> {
    let written = format
        .export(document, &ExportOptions::default())
        .expect("writes again");
    let read = format.import(&written.bytes).expect("reads again");
    let again = format
        .export(&read.document, &ExportOptions::default())
        .expect("writes a third time");
    prop_assert!(
        again.bytes == written.bytes,
        "{} writes another file the third time",
        format.name()
    );
    Ok(())
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(128))]

    #[test]
    fn simai_trailing_comments_settle(
        text in chart(),
        comments in proptest::collection::vec("[a-zA-Z0-9|,➜\\p{Han} &/:=()\\[\\]{}]{0,32}", 1..6),
    ) {
        let tail: String = comments.iter().map(|line| format!("||{line}\n")).collect();
        let with_comments = format!("{} {tail}", text.trim_end());
        let doc = read(&Simai, with_comments.as_bytes())?;
        valid(&doc)?;
        let first = Simai.export(&doc, &ExportOptions::default()).expect("Simai writes");
        prop_assert!(first.diagnostics.is_empty());
        prop_assert_eq!(&read(&Simai, &first.bytes)?, &doc);
        settles(&Simai, &doc)?;
    }

    #[test]
    fn simai_keeps_every_note(text in chart()) {
        let first = read(&Simai, text.as_bytes())?;
        let written = Simai.export(&first, &ExportOptions::default()).expect("Simai writes");
        prop_assert!(written.diagnostics.is_empty(), "{:?}", written.diagnostics);
        let second = read(&Simai, &written.bytes)?;
        prop_assert_eq!(first, second, "{}", String::from_utf8_lossy(&written.bytes));
    }

    /// Reading a chart's own Simai text back into it (D243) changes nothing, IDs included, and taking every other
    /// note out of the text keeps the IDs of the notes that are left, unless writing them needed rounding.
    #[test]
    fn simai_text_round_trips_with_its_ids(text in chart()) {
        let document = read(&Simai, text.as_bytes())?;
        let chart = &document.charts[0];
        let own = urg_format_simai::text::chart_text(chart).expect("the text").text;
        let back = urg_format_simai::text::apply_chart_text(chart, &own).expect("reads");
        prop_assert!(back.diagnostics.is_empty(), "{:?}", back.diagnostics);
        prop_assert_eq!(&back.chart, chart);
        let notes = &chart.ring.as_ref().expect("a ring").notes;
        let mut fewer = chart.clone();
        let ring = fewer.ring.as_mut().expect("a ring");
        ring.notes = notes.iter().step_by(2).cloned().collect();
        let ring = ring.clone();
        let fewer_text = urg_format_simai::text::chart_text(&fewer).expect("the text");
        // A note written alone where it was a pseudo-each part may need rounding, which moves it to a new note.
        prop_assume!(fewer_text.diagnostics.is_empty());
        let fewer_text = fewer_text.text;
        let kept = urg_format_simai::text::apply_chart_text(chart, &fewer_text).expect("reads").chart;
        // Each note left keeps the ID of an old note of the same kind at the same beat, and no ID twice; of two
        // such notes either will do. A pseudo-each part written alone loses its mark but is still the same note.
        let kept_notes = &kept.ring.as_ref().expect("a ring").notes;
        prop_assert_eq!(kept_notes.len(), ring.notes.len());
        let place = |note: &RingNote| (note.beat, std::mem::discriminant(&note.kind));
        let mut seen = std::collections::BTreeSet::new();
        for note in kept_notes {
            let old = notes.iter().find(|old| old.id == note.id).map(place);
            prop_assert_eq!(old, Some(place(note)), "{}", fewer_text);
            prop_assert!(seen.insert(note.id), "{}", fewer_text);
        }
    }

    /// MA2 counts time in ticks, so a time between ticks is rounded with a warning. A chart that needs no rounding
    /// comes back the same; one that does comes back on the tick grid, and writing that again changes nothing. MA2
    /// also times each part of a chained slide, so one length for the whole path is split, which keeps its total.
    /// Notes that MA2 cannot write as they are must come with a warning that names them.
    #[test]
    fn ma2_keeps_every_note(text in chart()) {
        let first = read(&Simai, text.as_bytes())?;
        let written = Ma2.export(&first, &ExportOptions::default()).expect("MA2 writes");
        let warned = |code: &str| written.diagnostics.iter().any(|diagnostic| diagnostic.code == code);
        prop_assert!(
            written
                .diagnostics
                .iter()
                .all(|diagnostic| [&KEEPS_NOTES[..], &CHANGES_NOTES, &[AMBIGUOUS]]
                    .concat()
                    .contains(&diagnostic.code.as_str())),
            "{:?}",
            written.diagnostics
        );
        if warned(AMBIGUOUS) {
            return Ok(());
        }
        let second = read(&Ma2, &written.bytes)?;
        let expected = as_ma2_writes(&first);
        let (a, b) = (&expected.charts[0], &second.charts[0]);
        if warned("ma2.export.rounded") {
            // A time is off by at most half a tick, 1/192 beat, and so is each tempo change before it, which moves
            // what follows. A length has two rounded ends. At 60 BPM, the slowest here, 1/96 beat is 1/96 s.
            let changes = i128::try_from(a.timing.tempo.changes().len()).expect("a count");
            let tolerance = Rational::new(changes + 2, 96).expect("a tolerance");
            same_notes(a, b, tolerance)?;
            let again = Ma2.export(&second, &ExportOptions::default()).expect("MA2 writes");
            prop_assert!(again.diagnostics.is_empty(), "{:?}", again.diagnostics);
            let third = read(&Ma2, &again.bytes)?;
            prop_assert_eq!(&b.timing, &third.charts[0].timing);
            same_notes(b, &third.charts[0], Rational::ZERO)?;
        } else {
            prop_assert_eq!(&a.timing, &b.timing);
            same_notes(a, b, Rational::ZERO)?;
            // A write with any warning may have changed how the chart plays, such as dropping a speed change or
            // sharing one length among the parts of a chained slide; one without keeps the content hash.
            if written.diagnostics.is_empty() {
                prop_assert_eq!(a.content_hash(), b.content_hash(), "MA2 keeps the content hash");
            }
        }
    }

    /// Converting is lossy by design, so this checks only that each step gives a chart that validates without errors
    /// and that each format can write it and read it back.
    #[test]
    fn conversions_give_charts_every_format_reads(text in chart()) {
        let first = read(&Simai, text.as_bytes())?;
        valid(&first)?;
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
            settles(format, &read.document)?;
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
            settles(format, &read.document)?;
        }
    }
}
