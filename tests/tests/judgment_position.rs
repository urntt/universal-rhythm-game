//! Where a note is when it is judged: on its judgment line, or for a converted Touch left hovering, on the mark
//! that shows where it is played (D793, D806).

use std::io::{Cursor, Read};

use urg_converter::{FireworkLayout, Options, Target, TouchLayout, convert_with};
use urg_format_simai::Simai;
use urg_renderer::Played;
use urg_renderer::lines::LineScene;
use urg_urc::{ChartFormat, Document};

/// The player's mapping for a falling view of a ring chart, with Touches on the line or left hovering.
fn mapping(touches: TouchLayout) -> Options {
    Options {
        touches,
        fireworks: FireworkLayout::Lines,
        ..Options::default()
    }
}

fn unary() -> Document {
    let package = std::fs::read(urg_tests::root().join("assets/songs/unary/Unary.adx")).unwrap();
    let mut zip = zip::ZipArchive::new(Cursor::new(package)).unwrap();
    let mut text = Vec::new();
    zip.by_name("Unary/maidata.txt")
        .unwrap()
        .read_to_end(&mut text)
        .unwrap();
    Simai.import(&text).unwrap().document
}

/// Checks every note of every chart just before its time. Returns how many were checked.
fn check(document: &Document, touches: TouchLayout) -> usize {
    let (lines, _) = convert_with(document, Target::Lines, &mapping(touches)).unwrap();
    let mut checked = 0;
    for chart in &lines.charts {
        let scene = LineScene::new(chart).unwrap().with_offset_targets(true);
        let playfield = chart.lines.as_ref().unwrap();
        for (index, line) in playfield.lines.iter().enumerate() {
            for note in &line.notes {
                let time = chart.timing.audio_seconds_at(note.beat).unwrap().to_f64();
                let near = |at: f64| {
                    scene
                        .frame(at, |_| Played::Waiting)
                        .notes
                        .into_iter()
                        .find(|drawn| drawn.line == index && drawn.id == note.id)
                };
                let what = format!("{} note {} of line {index} at {time:.3}s", chart.id, note.id);
                let Some(drawn) = near(time - 1e-4) else {
                    panic!("{what} has disappeared before its time");
                };
                if drawn.hold.is_some() {
                    continue;
                }
                // Where it is judged: the outlined mark when it hovers, otherwise the line itself. A fake note, such as
                // the marker beside a Break, is never judged and keeps its place.
                let expected = if note.is_fake {
                    note.y_offset * note.speed
                } else {
                    drawn.target.map_or(0.0, |target| target.above)
                };
                let step = near(time - 2e-4).map_or(0.0, |earlier| (earlier.above - drawn.above).abs());
                assert!(
                    (drawn.above - expected).abs() <= 1.0 + 2.0 * step,
                    "{what} is drawn {} above its line but judged at {expected}",
                    drawn.above
                );
                if touches == TouchLayout::Line {
                    assert!(drawn.target.is_none(), "{what} still hovers");
                }
                checked += 1;
            }
        }
    }
    checked
}

#[test]
fn every_converted_note_of_unary_reaches_its_judgment_line() {
    let document = unary();
    assert!(check(&document, TouchLayout::Line) > 1000);
}

#[test]
fn hovering_touches_of_unary_reach_the_marks_that_show_where_they_are_judged() {
    let document = unary();
    assert!(check(&document, TouchLayout::Hover) > 1000);
}

#[test]
fn every_note_of_the_feature_sample_reaches_its_judgment_position() {
    let text = urg_tests::sample("simai/features/maidata.txt");
    let document = Simai.import(&text).unwrap().document;
    for touches in [TouchLayout::Line, TouchLayout::Hover] {
        assert!(check(&document, touches) > 0);
    }
}
