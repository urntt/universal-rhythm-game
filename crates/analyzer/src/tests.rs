use proptest::prelude::*;
use urg_urc::ChartFormat;

use super::*;

fn simai(text: &str) -> Analysis {
    let document = urg_format_simai::Simai
        .import(text.as_bytes())
        .expect("the chart reads")
        .document;
    analyze(&document.charts[0])
}

#[test]
fn an_empty_chart_measures_nothing() {
    let analysis = simai("&inote_5=(120)E\n");
    assert_eq!(analysis.notes, 0);
    assert_eq!(analysis.length, 0.0);
    assert_eq!(analysis.peak_at, None);
    assert_eq!(analysis.largest_chord, 0);
    assert_eq!(analysis.bpm_min, 120.0);
    let radar = analysis.radar();
    assert_eq!(
        (radar.stream, radar.burst, radar.chords, radar.tempo),
        (0.0, 0.0, 0.0, 0.0)
    );
}

#[test]
fn density_counts_starts_over_the_playing_time() {
    // 32nd notes at 120 BPM: sixteen a second for two seconds.
    let analysis = simai(&format!("&inote_5=(120){{32}}{}E\n", "1,".repeat(32)));
    assert_eq!(analysis.notes, 32);
    assert!((analysis.length - 31.0 / 16.0).abs() < 1e-9);
    assert_eq!(analysis.average_density, 32.0 / analysis.length);
    assert_eq!(analysis.peak_density, 16.0);
    assert_eq!(analysis.peak_at, Some(0.0));
    assert_eq!(analysis.radar().burst, 1.0);
    // One 32nd note in four falls on a half beat.
    assert_eq!(analysis.off_beat_share, 0.75);
}

#[test]
fn chords_and_off_beats_are_shares_of_the_notes() {
    let analysis = simai("&inote_5=(120){4}1/5/3,2,{16}4,5,6,7,\n");
    assert_eq!(analysis.notes, 8);
    assert_eq!(analysis.largest_chord, 3);
    assert_eq!(analysis.chord_share, 3.0 / 8.0);
    // The 16ths from beat 2 fall on 2, 2.25, 2.5 and 2.75.
    assert_eq!(analysis.off_beat_share, 2.0 / 8.0);
}

#[test]
fn tempo_changes_fill_the_tempo_axis_by_octaves() {
    let analysis = simai("&inote_5=(120){4}1,(240)2,(60)3,\n");
    assert_eq!((analysis.bpm_min, analysis.bpm_max), (60.0, 240.0));
    assert_eq!(analysis.speed_changes, 2);
    assert_eq!(analysis.radar().tempo, 1.0);
}

#[test]
fn fake_line_notes_are_left_out() {
    let document = urg_format_rpe::Rpe
        .import(include_bytes!("../../../tests/samples/rpe/features/chart.json"))
        .expect("the chart reads")
        .document;
    let chart = &document.charts[0];
    let all = chart
        .lines
        .as_ref()
        .map_or(0, |lines| lines.lines.iter().map(|line| line.notes.len()).sum());
    let analysis = analyze(chart);
    assert_eq!(analysis.notes, all - 1);
    assert!(analysis.long_share > 0.0);
}

proptest! {
    #[test]
    fn radar_axes_stay_between_0_and_1(
        notes in 0usize..2000,
        length in 0.0..1e4f64,
        peak in 0.0..1e4f64,
        chord in 0.0..1.0f64,
        long in 0.0..1.0f64,
        off in 0.0..1.0f64,
        low in 1.0..1000.0f64,
        high in 1.0..1000.0f64,
    ) {
        let analysis = Analysis {
            notes,
            length,
            average_density: notes as f64 / length.max(1.0),
            peak_density: peak,
            peak_at: None,
            chord_share: chord,
            largest_chord: 0,
            long_share: long,
            off_beat_share: off,
            bpm_min: low.min(high),
            bpm_max: low.max(high),
            speed_changes: 0,
        };
        let radar = analysis.radar();
        for axis in [radar.stream, radar.burst, radar.chords, radar.holds, radar.rhythm, radar.tempo] {
            prop_assert!((0.0..=1.0).contains(&axis));
        }
    }

    #[test]
    fn the_busiest_window_holds_no_fewer_notes_than_any_other(
        mut starts in proptest::collection::vec(0.0..20.0f64, 0..60),
        probe in 0.0..20.0f64,
    ) {
        starts.sort_by(f64::total_cmp);
        let (best, at) = busiest(&starts);
        let count = starts.iter().filter(|&&start| start >= probe && start < probe + PEAK_WINDOW).count();
        prop_assert!(best >= count);
        prop_assert_eq!(at.is_some(), !starts.is_empty());
    }
}

#[test]
fn render_lists_flashing_stretches() {
    let document = urg_format_simai::Simai
        .import(b"&inote_5=(120){4}1,2,E\n")
        .unwrap()
        .document;
    let mut analysis = ChartAnalysis::of(&document.charts[0]);
    assert!(analysis.flashes.is_empty());
    assert!(!render(&analysis).contains("Flashes"));
    analysis.flashes.push(flashes::FlashStretch {
        line: 3,
        start: 1.0,
        end: 2.5,
        steady_at: 0.9,
        flashes: 5,
    });
    assert!(render(&analysis).contains("  Flashes:  line 3 from 1.00 s to 2.50 s, up to 5 a second\n"));
}

#[test]
fn render_lists_sweeps_and_whether_the_other_hand_is_busy() {
    let document = urg_format_simai::Simai
        .import(b"&inote_5=(120){4}1,2,E\n")
        .unwrap()
        .document;
    let mut analysis = ChartAnalysis::of(&document.charts[0]);
    for is_other_hand_busy in [false, true] {
        analysis.sweeps.push(sweeps::Sweep {
            line: 1,
            from: urg_urc::ObjectId(1),
            to: urg_urc::ObjectId(2),
            start: 1.0,
            end: 1.125,
            distance: 0.8,
            speed: 6.4,
            is_other_hand_busy,
        });
    }
    let text = render(&analysis);
    assert!(
        text.contains("  Sweep:    line 1 from 1.00 s, 80% of the line in 0.125 s\n"),
        "{text}"
    );
    assert!(text.contains("in 0.125 s, while the other hand is busy\n"), "{text}");
}
