use urg_core::{Rational, Severity, Span, TempoChange, TempoMap};
use urg_format_simai::Simai;
use urg_urc::geometry::{SlideTiming, slide_sections};
use urg_urc::ring::{
    Key, RingNote, RingNoteKind, SlideDuration, SlideHead, SlideSegment, SlideShape, TapStyle, TouchArea, TouchGroup,
};
use urg_urc::{ChartFormat, Document, ExportOptions, FormatError};

use super::Ma2;

/// A chart written exactly the way the writer writes it, so it must come back byte for byte.
const CANONICAL: &str = "VERSION\t0.00.00\t1.04.00
FES_MODE\t0
BPM_DEF\t150.000\t150.000\t180.000\t150.000
MET_DEF\t4\t4
RESOLUTION\t384
CLK_DEF\t384
COMPATIBLE_CODE\tMA2

BPM\t0\t0\t150.000
BPM\t4\t0\t180.000
MET\t0\t0\t4\t4

NMTAP\t1\t0\t0
BRTAP\t1\t96\t1
EXTAP\t1\t192\t2
BXSTR\t1\t288\t3
NMHLD\t2\t0\t4\t192
NMTTP\t2\t192\t0\tC\t1\tM1
NMTHO\t2\t288\t3\t96\tB\t0\tM1
NMSTR\t3\t0\t0
NMSI_\t3\t0\t0\t96\t96\t4
CNSCR\t3\t192\t4\t0\t96\t6
NMTAP\t5\t0\t6
BRSV_\t5\t0\t6\t96\t192\t2
";

fn key(number: u8) -> Key {
    Key::new(number).unwrap()
}

fn beats(text: &str) -> Rational {
    text.parse().unwrap()
}

fn import(text: &str) -> (Document, Vec<String>) {
    let output = Ma2.import(text.as_bytes()).unwrap();
    let codes = output.diagnostics.iter().map(|d| d.code.clone()).collect();
    (output.document, codes)
}

fn notes(document: &Document) -> &[RingNote] {
    &document.charts[0].ring.as_ref().unwrap().notes
}

fn export(document: &Document) -> (String, Vec<String>) {
    let output = Ma2.export(document, &ExportOptions::default()).unwrap();
    let codes = output.diagnostics.iter().map(|d| d.code.clone()).collect();
    (String::from_utf8(output.bytes).unwrap(), codes)
}

/// A minimal file around some note lines.
fn file(notes: &str) -> String {
    format!("VERSION\t0.00.00\t1.04.00\nRESOLUTION\t384\n\nBPM\t0\t0\t120.000\n\n{notes}")
}

#[test]
fn describes_itself() {
    assert_eq!(
        (Ma2.id(), Ma2.name(), Ma2.file_extensions()),
        ("ma2", "maimai MA2 chart", &["ma2"][..])
    );
}

#[test]
fn detects_by_version_line() {
    assert!(Ma2.detect(CANONICAL.as_bytes()));
    assert!(Ma2.detect(b"\xef\xbb\xbf\n\nVERSION\t0.00.00\t1.03.00\n"));
    assert!(!Ma2.detect(b"&title=x\n&inote_1=1,E\n"));
    assert!(!Ma2.detect(b"RESOLUTION\t384\nVERSION\t1\n"));
}

#[test]
fn reads_tempo_notes_and_modifiers() {
    let (document, codes) = import(CANONICAL);
    assert!(codes.is_empty(), "{codes:?}");
    let chart = &document.charts[0];
    let changes = chart.timing.tempo.changes();
    assert_eq!(changes.len(), 2);
    assert_eq!((changes[1].beat, changes[1].bpm), (beats("16"), beats("180")));
    assert!(chart.extensions.object("ma2").unwrap().get("version").is_some());

    let notes = notes(&document);
    assert_eq!(notes.len(), 9);
    assert_eq!(notes[0].beat, beats("4"));
    assert!(matches!(
        notes[0].kind,
        RingNoteKind::Tap {
            style: TapStyle::Ring,
            ..
        }
    ));
    assert!(notes[1].modifiers.is_break && !notes[1].modifiers.is_ex);
    assert!(notes[2].modifiers.is_ex && !notes[2].modifiers.is_break);
    assert!(notes[3].modifiers.is_ex && notes[3].modifiers.is_break);
    assert!(matches!(
        notes[3].kind,
        RingNoteKind::Tap {
            style: TapStyle::Star,
            ..
        }
    ));
    assert_eq!(
        notes[4].kind,
        RingNoteKind::Hold {
            key: key(5),
            duration: Span::Beats(beats("2")),
        }
    );
    assert_eq!(
        notes[5].kind,
        RingNoteKind::Touch {
            area: TouchArea::CENTER,
            firework: true,
        }
    );
    assert_eq!(
        notes[6].kind,
        RingNoteKind::TouchHold {
            area: TouchArea::new(TouchGroup::B, 4).unwrap(),
            duration: Span::Beats(beats("1")),
            firework: false,
        }
    );

    let RingNoteKind::Slide {
        key: start,
        head,
        tracks,
    } = &notes[7].kind
    else {
        panic!("expected a slide: {:?}", notes[7]);
    };
    assert_eq!((*start, *head), (key(1), SlideHead::Star));
    assert_eq!(tracks.len(), 1);
    assert_eq!(tracks[0].wait, Span::Beats(beats("1")));
    assert_eq!(
        tracks[0].segments,
        vec![
            SlideSegment {
                shape: SlideShape::Straight,
                end: key(5),
                via: None,
            },
            SlideSegment {
                shape: SlideShape::Arc { clockwise: true },
                end: key(7),
                via: None,
            },
        ]
    );
    assert_eq!(
        tracks[0].duration,
        SlideDuration::PerSegment(vec![Span::Beats(beats("1")), Span::Beats(beats("1"))])
    );

    let RingNoteKind::Slide { head, tracks, .. } = &notes[8].kind else {
        panic!("expected a slide: {:?}", notes[8]);
    };
    assert_eq!(*head, SlideHead::Tap);
    assert!(tracks[0].modifiers.is_break);
    assert!(notes[8].modifiers.is_empty());
    assert_eq!(tracks[0].duration, SlideDuration::Total(Span::Beats(beats("2"))));
}

#[test]
fn canonical_file_round_trips_byte_for_byte() {
    let (document, _) = import(CANONICAL);
    let (text, codes) = export(&document);
    assert!(codes.is_empty(), "{codes:?}");
    assert_eq!(text, CANONICAL);
}

#[test]
fn reads_legacy_record_names() {
    let text = "VERSION\t0.00.00\t1.03.00\nRESOLUTION\t384\nBPM\t0\t0\t120.000\n\
        TAP\t0\t0\t0\nBRK\t0\t0\t1\nXTP\t0\t0\t2\nBST\t0\t0\t3\nXST\t0\t0\t4\nXHO\t0\t0\t5\t96\n\
        STR\t1\t0\t6\nSI_\t1\t0\t6\t96\t96\t2\n";
    let (document, codes) = import(text);
    assert!(codes.is_empty(), "{codes:?}");
    let notes = notes(&document);
    assert_eq!(notes.len(), 7);
    assert!(notes[1].modifiers.is_break);
    assert!(notes[2].modifiers.is_ex);
    assert!(
        notes[3].modifiers.is_break
            && matches!(
                notes[3].kind,
                RingNoteKind::Tap {
                    style: TapStyle::Star,
                    ..
                }
            )
    );
    assert!(notes[4].modifiers.is_ex);
    assert!(notes[5].modifiers.is_ex && matches!(notes[5].kind, RingNoteKind::Hold { .. }));
    assert!(matches!(
        notes[6].kind,
        RingNoteKind::Slide {
            head: SlideHead::Star,
            ..
        }
    ));

    // The writer always uses the prefixed names of 1.04, but keeps the first version number.
    let (text, _) = export(&document);
    assert!(text.starts_with("VERSION\t0.00.00\t1.04.00\n"));
    assert!(text.contains("BRSTR\t0\t0\t3\n") && text.contains("EXHLD\t0\t0\t5\t96\n"));
}

/// Every MA2 slide code reads as the same path as the Simai slide that MaiConverter writes for it.
#[test]
fn slide_codes_match_simai() {
    let cases = [
        ("SI_", 4, "1-5"),
        ("SCL", 4, "1<5"),
        ("SCR", 4, "1>5"),
        ("SUL", 4, "1p5"),
        ("SUR", 4, "1q5"),
        ("SSL", 4, "1s5"),
        ("SSR", 4, "1z5"),
        ("SV_", 2, "1v3"),
        ("SXL", 4, "1pp5"),
        ("SXR", 4, "1qq5"),
        ("SLL", 4, "1V75"),
        ("SLR", 4, "1V35"),
        ("SF_", 4, "1w5"),
    ];
    for (code, end, simai) in cases {
        let (document, codes) = import(&file(&format!("NMSTR\t1\t0\t0\nNM{code}\t1\t0\t0\t96\t96\t{end}\n")));
        assert!(codes.is_empty(), "{code}: {codes:?}");
        let RingNoteKind::Slide { tracks, .. } = &notes(&document)[0].kind else {
            panic!("{code}: not a slide");
        };

        let maidata = format!("&inote_5=(120){{1}}{simai}[4:1],E\n");
        let simai_document = Simai.import(maidata.as_bytes()).unwrap().document;
        let RingNoteKind::Slide { tracks: expected, .. } =
            &simai_document.charts[0].ring.as_ref().unwrap().notes[0].kind
        else {
            panic!("{simai}: not a slide");
        };
        assert_eq!(tracks[0].segments, expected[0].segments, "{code} against {simai}");

        let (text, codes) = export(&document);
        assert!(codes.is_empty(), "{code}: {codes:?}");
        assert!(
            text.contains(&format!("NM{code}\t1\t0\t0\t96\t96\t{end}\n")),
            "{code}: {text}"
        );
    }
}

#[test]
fn slides_from_one_star_share_a_head() {
    let (document, codes) = import(&file(
        "NMSTR\t1\t0\t0\nNMSI_\t1\t0\t0\t96\t96\t4\nNMSCL\t1\t0\t0\t96\t192\t2\n",
    ));
    assert!(codes.is_empty(), "{codes:?}");
    let notes = notes(&document);
    assert_eq!(notes.len(), 1);
    let RingNoteKind::Slide { tracks, .. } = &notes[0].kind else {
        panic!("not a slide");
    };
    assert_eq!(tracks.len(), 2);
}

#[test]
fn slide_without_a_head_fades_in() {
    let (document, codes) = import(&file("NMSI_\t1\t0\t0\t96\t96\t4\n"));
    assert!(codes.is_empty(), "{codes:?}");
    assert!(matches!(
        notes(&document)[0].kind,
        RingNoteKind::Slide {
            head: SlideHead::Hidden { fade_in: true },
            ..
        }
    ));
    let (text, codes) = export(&document);
    assert!(codes.is_empty(), "{codes:?}");
    assert!(!text.contains("STR"));
}

#[test]
fn connections_continue_the_slides_that_end_there_in_file_order() {
    // Two slides end on the same key at the same time; each connection there continues the next one in the file,
    // and a connection can continue one that continued nothing.
    let (document, codes) = import(&file(
        "NMSI_\t1\t0\t0\t96\t96\t4\nNMSI_\t1\t0\t2\t96\t96\t4\nCNSI_\t1\t192\t4\t0\t96\t6\n\
         CNSI_\t1\t192\t4\t0\t96\t0\nCNSI_\t2\t0\t7\t0\t96\t3\nCNSI_\t2\t96\t3\t0\t96\t5\n",
    ));
    assert_eq!(codes, ["ma2.unattached_connection"]);
    let ends: Vec<Vec<Key>> = notes(&document)
        .iter()
        .flat_map(|note| match &note.kind {
            RingNoteKind::Slide { tracks, .. } => tracks.clone(),
            _ => panic!("not a slide"),
        })
        .map(|track| track.segments.iter().map(|segment| segment.end).collect())
        .collect();
    assert_eq!(ends, [vec![key(5), key(7)], vec![key(5), key(1)], vec![key(4), key(6)]]);
}

#[test]
fn connection_that_continues_nothing_is_a_separate_slide() {
    let (document, codes) = import(&file(
        "NMSTR\t1\t0\t0\nNMSI_\t1\t0\t0\t96\t96\t4\nCNSI_\t1\t100\t4\t0\t96\t0\n",
    ));
    assert_eq!(codes, ["ma2.unattached_connection"]);
    assert_eq!(notes(&document).len(), 2);
}

#[test]
fn keeps_unknown_records_and_skips_bad_ones() {
    let text = file(
        "NMTAP\t1\t0\t9\nNMHLD\t1\t0\t0\nNMTTP\t1\t0\t0\tF\t0\tM1\nCNTAP\t1\t0\t0\nNMXYZ\t1\t0\t0\n\
        T_REC_TAP\t1\nTTM_EACHPAIRS\t0\nNMTAP\t2\t0\t0\n",
    );
    let (document, codes) = import(&text);
    assert_eq!(
        codes,
        [
            "ma2.invalid_record",
            "ma2.invalid_record",
            "ma2.invalid_record",
            "ma2.invalid_record",
            "ma2.unknown_record",
        ]
    );
    assert_eq!(notes(&document).len(), 1);
    let (text, _) = export(&document);
    assert!(text.ends_with("NMTAP\t2\t0\t0\n\nNMXYZ\t1\t0\t0\n"), "{text}");
    assert!(!text.contains("T_REC_TAP"));
}

#[test]
fn damaged_headers_fall_back() {
    assert!(Ma2.import(b"NMTAP\t0\t0\t0\n").is_err());
    let (document, codes) = import("VERSION\t0.00.00\t1.04.00\nRESOLUTION\t0\nNMTAP\t1\t0\t0\n");
    assert_eq!(codes, ["ma2.invalid_resolution", "ma2.missing_bpm"]);
    assert_eq!(document.charts[0].timing.tempo.changes()[0].bpm, beats("120"));
    assert_eq!(notes(&document)[0].beat, beats("4"));

    let (document, codes) = import("VERSION\t0\t1.04.00\nBPM\t1\t0\t90.5\nNMTAP\t1\t0\t0\n");
    assert_eq!(codes, ["ma2.missing_resolution", "ma2.late_bpm"]);
    assert_eq!(document.charts[0].timing.tempo.changes()[0].bpm, beats("90.5"));

    let bytes = b"VERSION\t0\t1.04.00\nRESOLUTION\t384\nBPM\t0\t0\t120\n\xff\nNMTAP\t1\t0\t0\n";
    let output = Ma2.import(bytes).unwrap();
    assert_eq!(output.diagnostics[0].code, "ma2.invalid_utf8");
    assert_eq!(output.diagnostics[0].severity, Severity::Warning);
}

#[test]
fn other_resolutions_read_and_write_back() {
    let text = "VERSION\t0.00.00\t1.04.00\nRESOLUTION\t1920\nBPM\t0\t0\t120.000\nNMTAP\t0\t480\t0\nNMTAP\t0\t1920\t1\n";
    let (document, codes) = import(text);
    assert!(codes.is_empty(), "{codes:?}");
    // A tick equal to the resolution is the start of the next bar.
    assert_eq!(notes(&document)[0].beat, beats("1"));
    assert_eq!(notes(&document)[1].beat, beats("4"));
    let (text, _) = export(&document);
    assert!(text.contains("RESOLUTION\t1920\nCLK_DEF\t1920\n"));
    assert!(text.contains("NMTAP\t0\t480\t0\nNMTAP\t1\t0\t1\n"));
}

fn assert_overflow(document: &Document, field: &str) {
    let error = Ma2.export(document, &ExportOptions::default()).unwrap_err();
    assert!(
        matches!(&error, FormatError::Overflow(message) if message.contains(field)),
        "{error}"
    );
}

#[test]
fn checks_each_written_length_instead_of_the_complete_slide_or_end_time() {
    for (body, field) in [
        ("1h[384:4294967296]", "hold length"),
        ("Ch[384:4294967296]", "hold length"),
        ("1-3[22369622##0.5]", "slide wait"),
        ("1-3[384:4294967296]", "slide length"),
        ("1-3[4:1]-5[384:4294967296]", "slide length"),
        ("1-3-5[384:8589934591]", "slide length"),
    ] {
        let source = format!("&inote_5=(120){{4}}{body},E\n");
        let document = Simai.import(source.as_bytes()).unwrap().document;
        assert_overflow(&document, field);
    }

    // The total movement needs more than 32 bits, but each part fits after the split.
    let document = Simai
        .import(b"&inote_5=(120){4}1-3-5[384:8589934590],E\n")
        .unwrap()
        .document;
    let (text, _) = export(&document);
    assert_eq!(text.matches("\t4294967295\t").count(), 2, "{text}");
    let (again, codes) = import(&text);
    assert!(codes.is_empty(), "{codes:?}");
    assert_eq!(export(&again).0, text);
}

#[test]
fn the_last_readable_bar_can_carry_ticks_into_later_bars() {
    let (document, codes) = import(&file(
        "BPM\t4294967295\t4294967295\t90.000\nMET\t4294967295\t4294967295\t3\t4\n\
         NMTAP\t4294967295\t384\t0\nNMHLD\t4294967295\t4294967295\t1\t4294967295\n\
         NMTHO\t4294967295\t4294967295\t0\t4294967295\tC\t0\tM1\n\
         NMSI_\t4294967295\t4294967293\t2\t1\t1\t4\nCNSI_\t4294967295\t4294967295\t4\t0\t4294967295\t6\n\
         NMSI_\t4294967295\t4294967295\t5\t4294967295\t4294967295\t7\n",
    ));
    assert!(codes.is_empty(), "{codes:?}");
    let (text, codes) = export(&document);
    assert!(codes.is_empty(), "{codes:?}");
    let (again, codes) = import(&text);
    assert!(codes.is_empty(), "{codes:?}\n{text}");
    assert_eq!(notes(&again), notes(&document));
    assert_eq!(again.charts[0].timing.tempo, document.charts[0].timing.tempo);
    assert_eq!(
        again.charts[0].timing.meters.last(),
        document.charts[0].timing.meters.last()
    );
    assert_eq!(export(&again).0, text);
}

#[test]
fn rejects_unreadable_note_connection_tempo_and_meter_positions_after_rounding() {
    let last = i128::from(u32::MAX) * (super::DEFAULT_RESOLUTION + 1);
    let mut document = import(&file("NMTAP\t0\t0\t0\n")).0;
    // A quarter tick beyond the final position still rounds back to it. A half tick carries past it.
    document.charts[0].ring.as_mut().unwrap().notes[0].beat = Rational::new(4 * last + 1, 384).unwrap();
    let (text, codes) = export(&document);
    assert_eq!(codes, ["ma2.export.rounded"]);
    assert!(text.contains("NMTAP\t4294967295\t4294967295\t0\n"), "{text}");
    let outside = Rational::new(2 * last + 1, 192).unwrap();
    document.charts[0].ring.as_mut().unwrap().notes[0].beat = outside;
    assert_overflow(&document, "position");

    // A final tail can go past the position limit, but a connection needs its own start record.
    let mut connection = Simai.import(b"&inote_5=(120){4}1-3[4:1]-5[4:1],E\n").unwrap().document;
    connection.charts[0].ring.as_mut().unwrap().notes[0].beat = Rational::new(last - 191, 96).unwrap();
    assert_overflow(&connection, "position");

    let mut meter = import(&file("MET\t0\t0\t3\t4\n")).0;
    meter.charts[0].timing.meters[0].beat = outside;
    assert_overflow(&meter, "position");
    let mut tempo = import(&file("")).0;
    let first = tempo.charts[0].timing.tempo.changes()[0];
    tempo.charts[0].timing.tempo = TempoMap::new(vec![
        first,
        TempoChange {
            beat: outside,
            bpm: beats("150"),
        },
    ])
    .unwrap();
    assert_overflow(&tempo, "position");
}

#[test]
fn three_decimal_bpm_must_remain_positive_and_readable() {
    let mut document = import(&file("")).0;
    for bpm in [beats("0.0001"), Rational::new(i128::MAX / 1000 + 1, 1).unwrap()] {
        document.charts[0].timing.tempo = TempoMap::constant(bpm).unwrap();
        assert_overflow(&document, "BPM");
    }
    for (bpm, stored) in [
        (beats("0.0005"), beats("0.001")),
        (Rational::new(i128::MAX, i128::MAX - 1).unwrap(), Rational::ONE),
        (
            Rational::new(i128::MAX, 1000).unwrap(),
            Rational::new(i128::MAX, 1000).unwrap(),
        ),
    ] {
        document.charts[0].timing.tempo = TempoMap::constant(bpm).unwrap();
        let (text, _) = export(&document);
        let (again, codes) = import(&text);
        assert!(codes.is_empty(), "{codes:?}\n{text}");
        assert_eq!(again.charts[0].timing.tempo.changes()[0].bpm, stored);
    }
}

#[test]
fn a_large_denominator_does_not_change_the_side_of_a_half_tick() {
    let mut document = import(&file("NMTAP\t0\t0\t0\n")).0;
    let unit = i128::MAX / 192;
    // The two positions straddle tick 48.5 even though neither the scaled numerator nor a float
    // can express the difference. The MA2 output must still land on adjacent ticks.
    for (denominator, tick) in [(192 * unit + 1, 48), (192 * unit - 1, 49)] {
        document.charts[0].ring.as_mut().unwrap().notes[0].beat = Rational::new(97 * unit, denominator).unwrap();
        let (text, codes) = export(&document);
        assert_eq!(codes, ["ma2.export.rounded"]);
        assert!(text.contains(&format!("NMTAP\t0\t{tick}\t0\n")), "{text}");
    }
}

#[test]
fn position_limit_uses_the_chart_resolution() {
    for resolution in [1, 7, 1_000_000] {
        let text = format!(
            "VERSION\t0\t1.04.00\nRESOLUTION\t{resolution}\nBPM\t0\t0\t120\nNMTAP\t4294967295\t4294967295\t1\n"
        );
        let (mut document, codes) = import(&text);
        assert!(codes.is_empty(), "{codes:?}");
        let (text, _) = export(&document);
        assert!(text.contains("NMTAP\t4294967295\t4294967295\t1\n"), "{text}");
        let note = &mut document.charts[0].ring.as_mut().unwrap().notes[0];
        note.beat = note.beat.checked_add(Rational::new(4, resolution).unwrap()).unwrap();
        assert_overflow(&document, "position");
    }
}

#[test]
fn writes_simai_charts_with_warnings() {
    let maidata = "&inote_5=(120){4}1x-3-5[2:1],2$$,3m,4,<HS*2>5,{5}6,7,E\n";
    let document = Simai.import(maidata.as_bytes()).unwrap().document;
    let (text, codes) = export(&document);
    for code in [
        "ma2.export.split_duration",
        "ma2.export.rotating_star",
        "ma2.export.mine",
        "ma2.export.speed_changes",
        "ma2.export.rounded",
    ] {
        assert!(codes.iter().any(|c| c == code), "{code} missing from {codes:?}\n{text}");
    }
    // The two parts of the chained slide add up to its whole time: two beats are 192 ticks.
    let slide = text.lines().find(|line| line.starts_with("NMSI_")).unwrap();
    let connection = text.lines().find(|line| line.starts_with("CNSI_")).unwrap();
    let length = |line: &str| line.split('\t').nth(5).unwrap().parse::<i128>().unwrap();
    assert_eq!(length(slide) + length(connection), 192);
    assert!(text.contains("EXSTR\t0\t0\t0\n"), "{text}");

    let again = Ma2.import(text.as_bytes()).unwrap();
    assert!(again.diagnostics.is_empty(), "{:?}", again.diagnostics);
}

#[test]
fn meter_lines_become_time_signatures_and_carry_over_to_simai() {
    let (document, codes) = import(&format!(
        "{}MET\t0\t0\t4\t4\nMET\t2\t0\t3\t4\n\nNMTAP\t3\t0\t0\n",
        file("")
    ));
    assert!(codes.is_empty(), "{codes:?}");
    let chart = &document.charts[0];
    let meters: Vec<(Rational, u32, u32)> = chart
        .timing
        .meters
        .iter()
        .map(|meter| (meter.beat, meter.numerator, meter.denominator))
        .collect();
    assert_eq!(meters, [(beats("0"), 4, 4), (beats("8"), 3, 4)]);
    assert!(
        chart
            .extensions
            .object("ma2")
            .is_none_or(|data| !data.contains_key("meters"))
    );
    let (text, _) = export(&document);
    assert!(text.contains("MET\t0\t0\t4\t4\nMET\t2\t0\t3\t4\n"), "{text}");
    let simai = Simai.export(&document, &ExportOptions::default()).unwrap().bytes;
    let simai = String::from_utf8(simai).unwrap();
    assert!(simai.contains("||s3/4"), "{simai}");

    let maidata = Simai
        .import(b"&inote_5=(120){4}1,2,3,4,||s3/4\n5,E\n")
        .unwrap()
        .document;
    let (text, _) = export(&maidata);
    assert!(text.contains("MET\t0\t0\t4\t4\nMET\t1\t0\t3\t4\n"), "{text}");

    // A lone 4/4 at the start is the same as no signature at all.
    let (plain, _) = import(&format!("{}MET\t0\t0\t4\t4\n\nNMTAP\t1\t0\t0\n", file("")));
    assert!(plain.charts[0].timing.meters.is_empty());
}

#[test]
fn meters_kept_in_the_extension_by_older_files_are_still_written() {
    let (mut document, _) = import(&file("NMTAP\t1\t0\t0\n"));
    let data = serde_json::json!({ "meters": [{ "beat": "4", "numerator": 7, "denominator": 8 }] });
    document.charts[0]
        .extensions
        .insert_object("ma2", 1, data.as_object().unwrap().clone());
    let (text, _) = export(&document);
    assert!(text.contains("MET\t1\t0\t7\t8\n"), "{text}");

    for part in ["numerator", "denominator"] {
        let mut legacy = data.clone();
        legacy["meters"][0][part] = serde_json::Value::from(u64::from(u32::MAX) + 1);
        document.charts[0]
            .extensions
            .insert_object("ma2", 1, legacy.as_object().unwrap().clone());
        assert_overflow(&document, part);
    }
}

#[test]
fn warns_when_a_connection_starts_where_another_slide_ends() {
    // Both slides reach key 5 one beat after they start moving, and the first goes on from there.
    let maidata = "&inote_5=(120){4}1-5[4:1]-1[4:1]/8-5[4:1],E\n";
    let document = Simai.import(maidata.as_bytes()).unwrap().document;
    let (text, codes) = export(&document);
    assert!(
        codes.iter().any(|code| code == "ma2.export.ambiguous_connection"),
        "{codes:?}\n{text}"
    );

    let apart = "&inote_5=(120){4}1-5[4:1]-1[4:1]/8-5[8:1],E\n";
    let document = Simai.import(apart.as_bytes()).unwrap().document;
    let (text, codes) = export(&document);
    assert!(codes.is_empty(), "{codes:?}\n{text}");
}

#[test]
fn writes_slide_code_as_straight_segments() {
    let maidata = "&inote_5=(120){4}1A357K1[2:1],2CK2[2:1],E\n";
    let document = Simai.import(maidata.as_bytes()).unwrap().document;
    let (text, codes) = export(&document);
    assert!(codes.iter().any(|c| c == "ma2.export.slide_code"), "{codes:?}");
    // 1A357K1 passes keys 3, 5 and 7 before coming back to key 1: four straight parts.
    let parts: Vec<(&str, &str)> = text
        .lines()
        .filter(|line| line.starts_with("NMSI_") || line.starts_with("CNSI_"))
        .map(|line| {
            let fields: Vec<&str> = line.split('\t').collect();
            (fields[3], fields[6])
        })
        .collect();
    assert_eq!(parts, [("0", "2"), ("2", "4"), ("4", "6"), ("6", "0")], "{text}");
    // A path with no other key becomes a full circle.
    assert!(text.lines().any(|line| line.starts_with("NMSCR\t")), "{text}");
    let again = Ma2.import(text.as_bytes()).unwrap();
    assert!(again.diagnostics.is_empty(), "{:?}", again.diagnostics);
}

#[test]
fn export_needs_a_ring_chart() {
    let document = Document::new();
    assert!(Ma2.export(&document, &ExportOptions::default()).is_err());
    let (document, _) = import(CANONICAL);
    let options = ExportOptions {
        chart: Some("missing".into()),
    };
    assert!(Ma2.export(&document, &options).is_err());
}

#[test]
fn reports_what_ma2_cannot_hold() {
    let maidata = "&first=0.5\n&inote_5=(120){4}C,E1,1!-5[4:1],2V56[4:1],3-7[4:1],1%%,E\n";
    let mut document = Simai.import(maidata.as_bytes()).unwrap().document;
    let ring = document.charts[0].ring.as_mut().unwrap();
    // The slide on key 3 becomes an EX mine slide, and a copy of it loses its path.
    let mut copy = ring.notes[4].clone();
    if let RingNoteKind::Slide { tracks, .. } = &mut ring.notes[4].kind {
        tracks[0].modifiers.is_ex = true;
        tracks[0].modifiers.is_mine = true;
    }
    if let RingNoteKind::Slide { tracks, .. } = &mut copy.kind {
        tracks[0].segments.clear();
    }
    copy.beat = beats("4");
    ring.notes.push(copy);
    let mut early = ring.notes[0].clone();
    early.beat = beats("-1");
    ring.notes.push(early);

    let (text, codes) = export(&document);
    for code in [
        "ma2.export.offset",
        "ma2.export.hidden_head",
        "ma2.export.bend",
        "ma2.export.ex_slide",
        "ma2.export.mine",
        "ma2.export.empty_slide",
        "ma2.export.raw",
        "ma2.export.negative_beat",
    ] {
        assert!(codes.iter().any(|c| c == code), "{code} missing from {codes:?}\n{text}");
    }
    // Touches in the C area have no index; E touches keep theirs.
    assert!(text.contains("NMTTP\t0\t0\t0\tC\t0\tM1\n"), "{text}");
    assert!(text.contains("NMTTP\t0\t96\t0\tE\t0\tM1\n"), "{text}");
    // 2V56 cannot bend at key 5, so it goes straight to key 5 and then to key 6, in one beat in all.
    assert!(text.contains("NMSI_\t0\t288\t1\t96\t68\t4\nNMSTR"), "{text}");
    assert!(text.contains("CNSI_\t1\t68\t4\t0\t28\t5\n"), "{text}");
    let again = Ma2.import(text.as_bytes()).unwrap();
    assert!(again.diagnostics.is_empty(), "{:?}", again.diagnostics);
}

#[test]
fn per_segment_times_are_kept() {
    let maidata = "&inote_5=(120){4}1-3[4:1]-5[4:1],E\n";
    let document = Simai.import(maidata.as_bytes()).unwrap().document;
    let (text, codes) = export(&document);
    assert!(codes.is_empty(), "{codes:?}");
    // The head waits a beat, each part then takes a beat: 96 ticks each.
    assert!(
        text.contains("NMSI_\t0\t0\t0\t96\t96\t2\nCNSI_\t0\t192\t2\t0\t96\t4\n"),
        "{text}"
    );
    let again = Ma2.import(text.as_bytes()).unwrap();
    let RingNoteKind::Slide { tracks, .. } = &notes(&again.document)[0].kind else {
        panic!("not a slide");
    };
    assert!(matches!(&tracks[0].duration, SlideDuration::PerSegment(spans) if spans.len() == 2));
}

/// Read the emitted connections the same way as the preview and check that a second export is stable.
fn split_slide(body: &str, ticks: &[i128]) -> Document {
    let maidata = format!("&inote_5=(120){{4}}{body},E\n");
    let source = Simai.import(maidata.as_bytes()).unwrap();
    assert!(source.diagnostics.is_empty(), "{:?}", source.diagnostics);
    let (text, codes) = export(&source.document);
    assert_eq!(codes.iter().filter(|s| *s == "ma2.export.split_duration").count(), 1);
    let (again, codes) = import(&text);
    assert!(codes.is_empty(), "{codes:?}\n{text}");
    let RingNoteKind::Slide { tracks, .. } = &notes(&again)[0].kind else {
        panic!("not a slide");
    };
    let spans = ticks
        .iter()
        .map(|t| Span::Beats(Rational::new(*t, 96).unwrap()))
        .collect();
    assert_eq!(tracks[0].duration, SlideDuration::PerSegment(spans), "{body}\n{text}");
    assert_eq!(export(&again).0, text);
    again
}

#[test]
fn equal_paths_take_equal_seconds_across_tempo_changes() {
    for (body, ticks, end) in [
        ("1-3-5[2:1]/2h[4:3],,(240)5", [96, 192], "1.5"),
        ("1-3-5[2:1]/2h[4:3],,(60)5", [96, 48], "1.5"),
        ("1-3-5[4:3]/2h[2:2],,(240)5", [192, 288], "2"),
    ] {
        let chart = split_slide(body, &ticks);
        let tempo = &chart.charts[0].timing.tempo;
        let RingNoteKind::Slide { key, tracks, .. } = &notes(&chart)[0].kind else {
            panic!("not a slide");
        };
        let track = &tracks[0];
        let parts = slide_sections(*key, &track.segments, track, Rational::ZERO, tempo).unwrap();
        assert_eq!(tempo.seconds_at(parts[0].start).unwrap(), beats("0.5"));
        assert_eq!(tempo.seconds_at(parts[1].end).unwrap(), beats(end));
        let timing = SlideTiming::new(*key, &track.segments, track, Rational::ZERO, tempo).unwrap();
        assert!((timing.time_at(0.5) - 0.5).abs() < 1e-12);
        let RingNoteKind::Hold { duration, .. } = &notes(&chart)[1].kind else {
            panic!("not a hold");
        };
        assert_eq!(duration.end_beat(Rational::ZERO, tempo).unwrap(), parts[1].end);
    }
}

#[test]
fn expanding_a_path_only_shares_its_own_duration() {
    split_slide("2-4[4:1]A6K8[4:3],,(240)5", &[96, 288, 288]);
    split_slide("1A3K5[4:1]-7[4:3],,(240)5", &[48, 48, 576]);
    split_slide("2V56[4:1]-2[4:3],,(240)5", &[68, 28, 576]);
    split_slide("1A3K5[4:3]-7[4:1],,(240)5", &[192, 288, 192]);
    split_slide("1A3K5[4:1]A7K1[4:3],,(240)5", &[48, 48, 288, 288]);
}

#[test]
fn short_and_zero_duration_connections_keep_the_rounded_end() {
    split_slide("1-3-5[4:0],,(240)5", &[0, 0]);
    split_slide("1A3K5[4:0]-7[4:1],,(240)5", &[0, 0, 96]);
    // Half a tick shared by two equal parts puts the joint at 96.25, not halfway from 96 to 97.
    split_slide("1A3K5[768:1]-7[4:1],,(240)5", &[0, 1, 96]);
    split_slide("1-3[768:1]A5K7[384:1],,(240)5", &[1, 0, 1]);
    split_slide("1-3-5[4:3],,(171.25)5", &[165, 205]);
}

#[test]
fn a_stationary_part_takes_no_share_of_a_moving_path() {
    split_slide("1-1-3[2:1],,(240)5", &[0, 288]);
    split_slide("1-3-3[2:1],,(240)5", &[288, 0]);
    split_slide("1-1-1[2:1],,(240)5", &[96, 192]);
    split_slide("1-1-1[4:0],,(240)5", &[0, 0]);
}

#[test]
fn crossing_key_eight_and_a_bar_line_preserves_exact_thirds() {
    let body = "7-1-3-5[4:3]/2h[2:2],,(240)5,,(120)3";
    let chart = split_slide(body, &[96, 192, 96]);
    assert!(export(&chart).0.contains("CNSI_\t1\t0\t2\t0\t96\t4\n"));
    let maidata = format!("&inote_5=(120){{4}}{body},E\n");
    let source = Simai.import(maidata.as_bytes()).unwrap();
    assert_eq!(export(&source.document).1, ["ma2.export.split_duration"]);
}
