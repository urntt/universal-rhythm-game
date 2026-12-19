use urg_urc::ChartFormat;

use super::*;
use crate::Simai;

fn chart(text: &str) -> Chart {
    let mut document = Simai.import(text.as_bytes()).expect("the chart reads").document;
    document.charts.remove(0)
}

fn ids(chart: &Chart) -> Vec<u64> {
    chart
        .ring
        .as_ref()
        .expect("a ring")
        .notes
        .iter()
        .map(|note| note.id.0)
        .collect()
}

#[test]
fn the_text_is_what_export_writes() {
    let original = chart("&first=0.5\n&inote_5=(150){8}1,,2b,||note\n{4}3-7[8:1],E\n");
    let text = chart_text(&original).expect("the text").text;
    let mut document = urg_urc::Document::new();
    document.charts.push(original.clone());
    let exported = Simai.export(&document, &Default::default()).expect("exports");
    let exported = String::from_utf8(exported.bytes).expect("text");
    assert!(exported.contains(&format!("&inote_5=\n{text}")), "{exported}");
    // Reading the text back gives the same chart, IDs included.
    let back = apply_chart_text(&original, &text).expect("reads");
    assert!(back.diagnostics.is_empty(), "{:?}", back.diagnostics);
    assert_eq!(back.chart, original);
}

#[test]
fn a_chart_without_a_ring_has_no_text() {
    let lines = Chart::new("lines", Rational::from(120));
    assert!(matches!(chart_text(&lines), Err(FormatError::NothingToExport(_))));
}

#[test]
fn exhausted_ids_allow_in_place_edits_but_never_wrap() {
    let mut original = chart("&inote_5=(120){4}1,2,E\n");
    original.ring.as_mut().expect("a ring").notes[0].id = ObjectId(u64::MAX);
    let moved = apply_chart_text(&original, "(120){4}1,3,E").expect("same kind");
    assert_eq!(ids(&moved.chart), [u64::MAX, 2]);
    let extended = apply_chart_text(&original, "(120){4}1,2,3,E");
    assert!(matches!(extended, Err(FormatError::Overflow(_))));
    assert_eq!(ids(&original), [u64::MAX, 2]);
}

#[test]
fn edited_notes_keep_their_ids_where_they_can() {
    let original = chart("&inote_5=(120){4}1,2h[4:1],3/4,5,E\n");
    assert_eq!(ids(&original), [1, 2, 3, 4, 5]);
    // 1 stays, the hold on 2 gets shorter, the pair on beat 2 loses its 3 and gains a 6, 5 moves and a new 8 comes in.
    let edited = apply_chart_text(&original, "(120){4}1,2h[8:1],4/6,,5,8,E\n")
        .expect("reads")
        .chart;
    let notes = &edited.ring.as_ref().expect("a ring").notes;
    let beats: Vec<String> = notes.iter().map(|note| note.beat.to_string()).collect();
    assert_eq!(beats, ["0", "1", "2", "2", "4", "5"]);
    // The tap on 4 is the same note; the tap on 6 takes the old tap on 3 as the same kind at the same beat.
    assert_eq!(ids(&edited), [1, 2, 4, 3, 6, 7]);
}

#[test]
fn the_text_sets_the_tempo_signatures_comments_and_end() {
    let mut original = chart("&inote_5=(120){4}1,2,E\n");
    original.timing.offset = Rational::new(1, 2).expect("an offset");
    let edited = apply_chart_text(&original, "(90){4}||s3/4\n1,||hi\n2,E\n")
        .expect("reads")
        .chart;
    assert_eq!(edited.timing.offset, original.timing.offset);
    assert_eq!(edited.timing.tempo.changes()[0].bpm, Rational::from(90));
    assert_eq!(edited.timing.meters.len(), 1);
    let data = chart_extension(&edited).expect("the extension");
    assert_eq!(data["difficulty"], 5);
    assert_eq!(data["end_beat"], "2");
    assert_eq!(data["comments"][0]["text"], "hi");
    // Taking the end and comments out takes them out of the chart.
    let plain = apply_chart_text(&edited, "(90){4}1,2\n").expect("reads").chart;
    let data = chart_extension(&plain).expect("the extension");
    assert!(data.get("end_beat").is_none() && data.get("comments").is_none());
    assert!(plain.timing.meters.is_empty());
}

#[test]
fn text_without_a_tempo_uses_the_charts_first_bpm() {
    let original = chart("&inote_5=(150){4}1,E\n");
    let edited = apply_chart_text(&original, "{4}1,2,E").expect("reads").chart;
    assert_eq!(
        edited.timing.tempo,
        TempoMap::constant(Rational::from(150)).expect("a tempo")
    );
}

#[test]
fn problems_point_into_the_text() {
    let original = chart("&inote_3=(120){4}1,E\n");
    let edited = apply_chart_text(&original, "(120){4}1,\nzz,E").expect("reads");
    let located = edited
        .diagnostics
        .iter()
        .find_map(|diagnostic| match &diagnostic.location {
            Some(Location::Text { section, position }) => Some((section.clone(), position.line)),
            _ => None,
        })
        .expect("a located problem");
    assert_eq!(located, (Some("inote_3".to_owned()), 2));
}

#[test]
fn new_ids_come_after_every_id_in_the_chart() {
    let mut original = chart("&inote_5=(120){4}1,E\n");
    original.ring.as_mut().expect("a ring").notes[0].id = ObjectId(40);
    let edited = apply_chart_text(&original, "(120){4}1,2,E").expect("reads").chart;
    assert_eq!(ids(&edited), [40, 41]);
}
