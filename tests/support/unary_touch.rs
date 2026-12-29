//! Reference timings for the Re:Master Touch decorations, shared by CLI and client previews.

use urg_renderer::lines::Frame;
use urg_urc::Chart;

/// Check each visible group independently of the renderer and the player's auto-play setting.
pub(crate) fn check(chart: &Chart, mut frame_at: impl FnMut(f64) -> Frame) {
    let lines = &chart.lines.as_ref().expect("lines").lines;
    // The opening C and B7 are half a beat apart at 102 BPM. Each shows three fake
    // pieces for about 0.8 s. Both approaches overlap, then each must disappear at its hit.
    for (time, expected) in [
        (1.55, 0),
        (1.57, 3),
        (1.84, 3),
        (1.86, 6),
        (2.33, 6),
        (2.36, 6),
        (2.362, 3),
        (2.654, 3),
        (2.657, 0),
        (5.2, 0),
        (18.7, 3),
        (60.0, 0),
        (162.5, 0),
    ] {
        let frame = frame_at(time);
        let pieces: Vec<_> = frame
            .notes
            .iter()
            .filter_map(|note| {
                let line = &lines[note.line];
                if !line.name.starts_with("touch ") {
                    return None;
                }
                let fake = line.notes.iter().find(|n| n.id == note.id && n.is_fake)?;
                Some(chart.timing.audio_seconds_at(fake.beat).expect("touch timing").to_f64())
            })
            .collect();
        assert_eq!(pieces.len(), expected, "fake touch pieces at {time}s");
        if time < 3.0 {
            for hit in [2.361, 2.361 + 30.0 / 102.0] {
                let count = pieces.iter().filter(|at| (**at - hit).abs() < 1e-6).count();
                let visible = (hit - 0.803..hit).contains(&time);
                assert_eq!(count, if visible { 3 } else { 0 }, "touch at {hit}s seen at {time}s");
            }
        }
    }
}
