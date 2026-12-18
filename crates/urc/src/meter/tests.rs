use super::*;

fn r(text: &str) -> Rational {
    text.parse().expect("a rational")
}

fn meter(beat: &str, numerator: u32, denominator: u32) -> Meter {
    Meter {
        beat: r(beat),
        numerator,
        denominator,
    }
}

#[test]
fn bars_are_common_time_without_signatures() {
    let place = position(&[], r("9")).expect("fits");
    assert_eq!((place.bar, place.beat, place.length), (2, r("1"), r("4")));
    // Before beat 0 the first bar length counts back.
    let lead_in = position(&[], r("-1")).expect("fits");
    assert_eq!((lead_in.bar, lead_in.beat), (-1, r("3")));
    assert_eq!(beat_at(&[], -1, r("3")).expect("fits"), r("-1"));
}

#[test]
fn a_signature_starts_a_new_bar_even_mid_bar() {
    // 4/4 from 0, 6/8 from beat 6 (in the middle of bar 1), 7/8 from beat 12.
    let meters = [meter("6", 6, 8), meter("12", 7, 8)];
    assert_eq!(position(&meters, r("5")).expect("fits").bar, 1);
    let six_eight = position(&meters, r("6")).expect("fits");
    assert_eq!((six_eight.bar, six_eight.beat, six_eight.length), (2, r("0"), r("3")));
    let seven_eight = position(&meters, r("13")).expect("fits");
    assert_eq!(
        (seven_eight.bar, seven_eight.beat, seven_eight.length),
        (4, r("1"), r("7/2"))
    );
    for beat in ["0", "5/2", "6", "31/4", "12", "40"] {
        let place = position(&meters, r(beat)).expect("fits");
        assert_eq!(
            beat_at(&meters, place.bar, place.beat).expect("fits"),
            r(beat),
            "{beat}"
        );
    }
    assert_eq!(
        bar_lines(&meters, r("1"), r("16")).expect("fits"),
        [r("4"), r("6"), r("9"), r("12"), r("31/2")]
    );
}

#[test]
fn a_signature_at_beat_zero_sets_the_first_bars() {
    let meters = [meter("0", 3, 4)];
    assert_eq!(position(&meters, r("7")).expect("fits").bar, 2);
    assert_eq!(beat_at(&meters, 7, r("2")).expect("fits"), r("23"));
}

#[test]
fn validation_finds_bad_and_out_of_order_signatures() {
    let meters = [
        meter("4", 3, 4),
        meter("4", 5, 4),
        meter("2", 3, 4),
        meter("8", 3, 6),
        meter("-1", 4, 4),
        meter("12", 0, 4),
    ];
    assert_eq!(problems(&meters), [1, 2, 3, 4, 5]);
    // Signatures out of order are skipped. A bad one still starts a bar, which counts as 4/4: 3/4 from beat 4
    // makes beat 7 bar 2, so beat 8 starts bar 3 and beat 10 is in it.
    let place = position(&meters, r("10")).expect("fits");
    assert_eq!((place.bar, place.beat, place.length), (3, r("2"), r("4")));
    assert_eq!(meter("0", 3, 6).bar_length(), r("4"));
    assert!(problems(&[meter("0", 4, 4), meter("4", 7, 8)]).is_empty());
}

#[test]
fn a_bar_cut_short_by_a_signature_says_how_long_it_really_is() {
    // 4/4 from the start and 3/4 from beat 5.5: bar 1 runs from beat 4 to 5.5.
    let meters = [meter("0", 4, 4), meter("5.5", 3, 4)];
    let place = position(&meters, r("5")).expect("fits");
    assert_eq!((place.bar, place.beat, place.length), (1, r("1"), r("1.5")));
    assert_eq!(position(&meters, r("3")).expect("fits").length, r("4"));
    assert_eq!(position(&meters, r("5.5")).expect("fits").bar, 2);
}

#[test]
fn bar_lines_stop_at_the_limit() {
    let lines = bar_lines(&[meter("0", 1, 64)], r("0"), r("1000000")).expect("fits");
    assert_eq!(lines.len(), MAX_BAR_LINES);
}

#[test]
fn meters_read_and_write_as_json() {
    let meters: Vec<Meter> =
        serde_json::from_str(r#"[{"beat": "16", "numerator": 3, "denominator": 4}]"#).expect("reads");
    assert_eq!(meters, [meter("16", 3, 4)]);
}

mod properties {
    use proptest::prelude::*;

    use super::*;

    /// Valid signatures after beat 0, each 1 to 16 half beats after the one before.
    fn meters() -> impl Strategy<Value = Vec<Meter>> {
        prop::collection::vec((1i128..=32, 1u32..=16, 0u32..=4), 0..6).prop_map(|parts| {
            let mut beat = Rational::ZERO;
            parts
                .into_iter()
                .map(|(gap, numerator, power)| {
                    beat = beat
                        .checked_add(Rational::new(gap, 2).expect("a rational"))
                        .expect("fits");
                    Meter {
                        beat,
                        numerator,
                        denominator: 1 << power,
                    }
                })
                .collect()
        })
    }

    fn beat() -> impl Strategy<Value = Rational> {
        (-256i128..1024).prop_map(|quarters| Rational::new(quarters, 4).expect("a rational"))
    }

    proptest! {
        #[test]
        fn a_position_leads_back_to_its_beat(meters in meters(), beat in beat()) {
            prop_assert!(problems(&meters).is_empty());
            let place = position(&meters, beat).expect("fits");
            prop_assert!(!place.beat.is_negative() && place.beat < place.length);
            prop_assert_eq!(beat_at(&meters, place.bar, place.beat).expect("fits"), beat);
        }

        #[test]
        fn bar_lines_start_each_bar_in_turn(meters in meters(), from in beat(), span in 0i64..256) {
            let to = from.checked_add(Rational::from(span)).expect("fits");
            let lines = bar_lines(&meters, from, to).expect("fits");
            let mut last: Option<(Rational, i64)> = None;
            for line in lines {
                prop_assert!(from <= line && line <= to);
                let place = position(&meters, line).expect("fits");
                prop_assert!(place.beat.is_zero());
                if let Some((beat, bar)) = last {
                    prop_assert!(beat < line);
                    prop_assert_eq!(place.bar, bar + 1);
                }
                last = Some((line, place.bar));
            }
            // No bar starts between `from` and the first line.
            let first = position(&meters, from).expect("fits");
            let next = beat_at(&meters, first.bar + 1, Rational::ZERO).expect("fits");
            prop_assert!(next > to || last.is_some());
        }

        #[test]
        fn every_signature_starts_a_bar(meters in meters()) {
            for meter in &meters {
                let place = position(&meters, meter.beat).expect("fits");
                prop_assert!(place.beat.is_zero());
                // The bar lasts as the signature says, unless the next signature cuts it short; either way the
                // next bar starts where it ends.
                prop_assert!(place.length.is_positive() && place.length <= meter.bar_length());
                let end = meter.beat.checked_add(place.length).expect("fits");
                let next = position(&meters, end).expect("fits");
                prop_assert_eq!((next.bar, next.beat), (place.bar + 1, Rational::ZERO));
            }
        }
    }
}
