//! Field selection, timing ranks and consistency with the seek index.

use proptest::prelude::*;
use urg_core::Rational;
use urg_playback::timing::{TimingProfile, TimingShift};
use urg_playback::{NoteIndex, Place};
use urg_urc::{Chart, ChartFormat, ObjectId, PlayfieldKind};

fn chart() -> Chart {
    urg_format_simai::Simai
        .import(b"&first=-1\n&inote_5=(120){4}1,2h[4:4],3,4@@@,E\n")
        .expect("Simai input")
        .document
        .charts
        .remove(0)
}

#[test]
fn signed_milliseconds_preserve_tiny_deltas_without_padding_zero() {
    for (delta_seconds, expected) in [
        (0.0, "0"),
        (-0.0, "0"),
        (0.0005, "+0.5"),
        (0.123, "+123"),
        (-0.00000029411765, "-0.000294118"),
        (6.127465e-9, "+0.000006127"),
        (-8.0e-12, "-8.000e-9"),
    ] {
        let shift = TimingShift {
            rank: 1,
            before_seconds: 0.0,
            after_seconds: delta_seconds,
            delta_seconds,
        };
        assert_eq!(shift.signed_milliseconds(), expected);
    }
}

#[test]
fn selecting_a_field_distinguishes_absence_empty_and_playable() {
    let mut chart = chart();
    let ring = PlayfieldKind::Ring;
    let lines = PlayfieldKind::Lines;
    assert!(!chart.has_playfield(lines));
    assert!(NoteIndex::for_playfield(&chart, lines).is_none());
    assert!(TimingProfile::new(&chart, lines).is_none());
    chart.lines = Some(Default::default());
    assert!(chart.has_playfield(lines));
    assert_eq!(NoteIndex::for_playfield(&chart, lines).expect("present").end(), None);
    let empty = TimingProfile::new(&chart, lines).expect("empty");
    assert_eq!(empty.summary().first_start_seconds, None);
    assert_eq!(empty.compare(&empty).starts, None);
    let profile = TimingProfile::new(&chart, ring).expect("ring");
    let summary = profile.summary();
    assert_eq!((summary.judged, summary.raw, summary.fake), (3, 1, 0));
    assert_eq!(summary.first_start_seconds, Some(-1.0));
    assert_eq!(summary.last_end_seconds, Some(1.5));
    assert_eq!(profile.compare(&empty).ends, None);
    let field = NoteIndex::for_playfield(&chart, ring).expect("ring");
    let sample = include_bytes!("../../../tests/samples/rpe/features/chart.json");
    chart.lines = urg_format_rpe::Rpe
        .import(sample)
        .expect("RPE")
        .document
        .charts
        .remove(0)
        .lines;
    let line = chart
        .lines
        .as_mut()
        .expect("lines")
        .lines
        .iter_mut()
        .find(|l| !l.notes.is_empty())
        .expect("notes");
    line.notes[0].is_fake = true;
    let indexed = NoteIndex::for_playfield(&chart, lines).expect("lines");
    assert!(indexed.spans().iter().all(|span| matches!(span.place, Place::Line(_))));
    let summary = TimingProfile::new(&chart, lines).expect("lines").summary();
    assert!(summary.fake > 0);
    assert_eq!(summary.raw, 0);
    assert_eq!(summary.judged + summary.fake, indexed.spans().len());
    assert_eq!(NoteIndex::for_playfield(&chart, ring).expect("ring"), field);
    assert_eq!(TimingProfile::new(&chart, ring), Some(profile));
    assert_eq!(
        NoteIndex::new(&chart).spans().len(),
        indexed.spans().len() + field.spans().len()
    );
}

proptest! {
    #[test]
    fn shifting_and_reordering_chords_changes_both_ranks_by_the_same_amount(
        beats in prop::collection::vec(-16i32..32, 1..64),
        shift in -16i32..32,
    ) {
        let mut chart = chart();
        let ring = chart.ring.as_mut().expect("ring");
        let tap = ring.notes[0].clone();
        ring.notes = beats.iter().enumerate().map(|(i, &beat)| {
            let mut note = tap.clone();
            note.id = ObjectId(i as u64 + 1);
            note.beat = Rational::from(beat);
            note
        }).collect();
        let before = TimingProfile::new(&chart, PlayfieldKind::Ring).expect("ring");
        chart.ring.as_mut().expect("ring").notes.reverse();
        chart.timing.offset = Rational::from(shift - 1);
        let after = TimingProfile::new(&chart, PlayfieldKind::Ring).expect("ring");
        let diff = before.compare(&after);
        prop_assert_eq!(diff.before.judged, beats.len());
        prop_assert_eq!(diff.starts, diff.ends);
        let attack = diff.starts.expect("attacks");
        prop_assert_eq!(attack.rank, 1);
        prop_assert_eq!(attack.delta_seconds, f64::from(shift));
        prop_assert_eq!(after.compare(&before).starts.expect("attacks").delta_seconds, -f64::from(shift));
    }
}
