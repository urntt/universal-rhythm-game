//! Note times worked out from imported charts.

use urg_playback::{NoteIndex, Place};
use urg_urc::ChartFormat;

fn simai(text: &str) -> NoteIndex {
    let document = urg_format_simai::Simai
        .import(text.as_bytes())
        .expect("the chart reads")
        .document;
    NoteIndex::new(&document.charts[0])
}

#[test]
fn ring_notes_span_their_holds_and_slides() {
    // 120 BPM with beat 0 at 1 s: a tap at 1 s, a hold of 2 beats, then a slide that waits a beat and moves for 2.
    let index = simai("&first=1\n&inote_5=(120){4}1,2h[2:1],3-7[2:1],E\n");
    let spans = index.spans();
    assert_eq!(spans.len(), 3);
    assert_eq!((spans[0].start, spans[0].end, spans[0].place), (1.0, 1.0, Place::Ring));
    assert_eq!((spans[1].start, spans[1].end), (1.5, 2.5));
    assert_eq!((spans[2].start, spans[2].end), (2.0, 3.5));
    assert_eq!(index.end(), Some(3.5));
    assert_eq!(spans[1].remaining(2.0), 0.5);
    assert_eq!(spans[1].remaining(0.0), 1.0);
    assert_eq!(spans[1].progress(2.0), 0.5);
    assert_eq!(spans[0].progress(0.5), 0.0);
    assert_eq!(spans[0].progress(1.0), 1.0);
}

#[test]
fn overlapping_finds_notes_still_going_and_ones_ahead() {
    let index = simai("&first=1\n&inote_5=(120){4}1h[1:1],,,,,,,,2,E\n");
    let at = |from, to| {
        index
            .overlapping(from, to)
            .iter()
            .map(|span| span.start)
            .collect::<Vec<_>>()
    };
    assert_eq!(at(2.0, 2.0), [1.0], "the hold from 1 s to 3 s is still going");
    assert_eq!(at(3.2, 4.0), Vec::<f64>::new());
    assert_eq!(at(3.0, 5.0), [1.0, 5.0]);
    assert_eq!(at(5.1, 9.0), Vec::<f64>::new());
}

#[test]
fn raw_notes_are_left_out_and_density_counts_starts() {
    let index = simai("&inote_5=(240){1}1,2,3,4,1@@@,E\n");
    assert_eq!(index.spans().len(), 4);
    assert_eq!(index.density(2.0), [2, 2]);
    assert_eq!(index.density(0.0), Vec::<u32>::new());
    assert_eq!(index.density(f64::NAN), Vec::<u32>::new());
    assert_eq!(simai("&inote_5=E\n").density(1.0), Vec::<u32>::new());
    assert_eq!(simai("&inote_5=E\n").end(), None);
}

#[test]
fn line_notes_keep_their_line_and_fake_notes_are_not_judged() {
    let bytes = std::fs::read(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/samples/rpe/features/chart.json"
    ))
    .expect("the sample exists");
    let document = urg_format_rpe::Rpe.import(&bytes).expect("the sample reads").document;
    let chart = &document.charts[0];
    let index = NoteIndex::new(chart);
    let lines = chart.lines.as_ref().expect("judgment lines");
    let total: usize = lines.lines.iter().map(|line| line.notes.len()).sum();
    assert_eq!(index.spans().len(), total);
    let fakes = lines
        .lines
        .iter()
        .flat_map(|line| &line.notes)
        .filter(|note| note.is_fake)
        .count();
    assert_eq!(index.spans().iter().filter(|span| !span.is_judged).count(), fakes);
    for span in index.spans() {
        let Place::Line(line) = span.place else {
            panic!("a line note on the ring");
        };
        assert!(lines.lines[line].notes.iter().any(|note| note.id == span.id));
        assert!(span.end >= span.start);
    }
    assert!(index.spans().windows(2).all(|pair| pair[0].start <= pair[1].start));
}
