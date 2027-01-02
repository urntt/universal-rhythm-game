//! Boundaries and automatic contact lights for the generated eight-lane layout (D890).

use urg_converter::{LANE_SPACING, LINE_Y};
use urg_gameplay::falling::touch::AUTO_LIFT;
use urg_renderer::lines::LineScene;
use urg_urc::line::LineNoteKind;

use super::{Space, Stage, WHITE};
use crate::slides::Stop;
use crate::{Player, SlidePreview};

const LANES: usize = 8;
const LEFT: f64 = -(LANES as f64) * LANE_SPACING / 2.0;

// MajdataPlay dev LaneHud and LaneVisuals. Measure the fade in real seconds, even on a slow loop.
const FADE: f64 = 0.1;
const ALPHA: f64 = 0.22;
const HEIGHT: f64 = 0.6;

impl Stage {
    pub(super) fn lanes(&mut self, space: Space, player: &Player, at: f64, scene: &LineScene) {
        let feedback = self.grade_style.feedback;
        if !feedback.lane_dividers.unwrap_or(true) {
            return;
        }
        let width = LANE_SPACING * space.scale;
        if feedback.lane_highlight.unwrap_or(false) && player.is_auto() {
            let height = (scene.canvas_size().1 * 0.5 - LINE_Y) * HEIGHT;
            for (lane, light) in lights(player, at, scene).into_iter().enumerate() {
                if light > 0.0 {
                    let x = LEFT + (lane as f64 + 0.5) * LANE_SPACING;
                    let center = space.place(x, LINE_Y + height * 0.5);
                    self.batch.rect(
                        center,
                        [width, height * space.scale],
                        0.0,
                        0.0,
                        WHITE.fade(light * ALPHA).fade_up(),
                    );
                }
            }
        }
        let thickness = (width * 0.02).clamp(1.0, 3.0);
        for i in 0..=LANES {
            let x = LEFT + i as f64 * LANE_SPACING;
            self.batch.rect(
                space.place(x, 0.0),
                [thickness, space.center.1 * 2.0],
                0.0,
                0.0,
                WHITE.fade(0.25),
            );
        }
    }
}

fn lane(x: f64) -> usize {
    (((x - LEFT) / LANE_SPACING).floor() as usize).min(LANES - 1)
}

fn lights(player: &Player, at: f64, scene: &LineScene) -> [f64; LANES] {
    let rate = player.transport().rate();
    let since = at - FADE * rate;
    let view = player.view();
    let mut last = [since; LANES];
    for note in view.notes().overlapping(since - AUTO_LIFT * rate, at) {
        if !note.is_judged || view.slides.as_ref().is_some_and(|slides| slides.hides(note.id)) {
            continue;
        }
        let Some((kind, pose)) = scene.contact(note.id, at) else {
            continue;
        };
        // The four converging pieces share a contact. Correct the horizontal offset before
        // assigning a column, and light both middle lanes for a centered Touch.
        let mut x = pose.x;
        if let Some(piece) = view.touch_piece(note.id) {
            x -= piece.side.outward().0 * urg_converter::touch_square_half();
        }
        let lifted = if kind == LineNoteKind::Hold {
            note.end
        } else {
            note.start + AUTO_LIFT * rate
        };
        let i = lane(x);
        last[i] = last[i].max(lifted);
        if x == 0.0 {
            last[i - 1] = last[i - 1].max(lifted);
        }
    }
    if let Some(slides) = &view.slides
        && matches!(slides.mode, SlidePreview::Track | SlidePreview::Floating)
    {
        for path in &slides.paths {
            if path.end < since || path.start > at {
                continue;
            }
            for arm in &path.arms {
                sweep(&mut last, arm, since.max(path.start), at.min(path.end));
            }
        }
    }
    // Use the cutoff as the origin. Subtracting the window from song time a second time
    // can leave a tiny positive opacity (and eight extra shapes) even before the first hit.
    last.map(|time| ((time - since) / (FADE * rate)).clamp(0.0, 1.0))
}

// Evaluate every crossed column analytically. Sampling only the current frame skips columns at
// high speed and would leave a different trail after a seek than after continuous playback.
fn sweep(last: &mut [f64; LANES], arm: &[Stop], start: f64, end: f64) {
    if arm.is_empty() || start > end {
        return;
    }
    let mut t = start;
    let mut x = super::slides::position(arm, t);
    let mut segment = |next: f64, y: f64| {
        let from = lane(x);
        let to = lane(y);
        if next > t && from != to {
            for edge in from.min(to) + 1..=from.max(to) {
                let exit = if from < to { edge - 1 } else { edge };
                let boundary = LEFT + edge as f64 * LANE_SPACING;
                let crossing = t + (next - t) * ((boundary - x) / (y - x)).clamp(0.0, 1.0);
                last[exit] = last[exit].max(crossing);
            }
        }
        last[to] = last[to].max(next);
        (t, x) = (next, y);
    };
    let first = arm.partition_point(|p| p.time <= start);
    for point in arm[first..].iter().take_while(|p| p.time < end) {
        segment(point.time, point.x);
    }
    segment(end, super::slides::position(arm, end));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sweeps_keep_the_last_exit_time_even_for_an_out_and_back_between_frames() {
        let arm = [(0.0, -3.5), (0.05, 3.5), (0.1, -3.5)].map(|(time, x)| Stop {
            time,
            x: x * LANE_SPACING,
            distance: 0.0,
        });
        let mut last = [0.0; LANES];
        sweep(&mut last, &arm, 0.0, 0.1);
        assert_eq!(last[0], 0.1);
        for (column, &exit) in last.iter().enumerate().skip(1) {
            let expected = 0.1 - (column as f64 - 0.5) * 0.05 / 7.0;
            assert!((exit - expected).abs() < 1e-9, "{last:?}");
        }
        let mut clipped = [0.0; LANES];
        sweep(&mut clipped, &arm, 0.0, 0.025);
        assert_eq!(clipped[4], 0.025);
        assert_eq!(&clipped[5..], &[0.0; 3]);
        assert!(clipped[0] > 0.0 && clipped[0] < clipped[1]);
        sweep(&mut clipped, &arm, 0.05, 0.05);
        assert_eq!(clipped[7], 0.05);
    }
}
