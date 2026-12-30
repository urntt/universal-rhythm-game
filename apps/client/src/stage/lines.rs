use urg_gameplay::falling::touch::{AUTO_FLICK_INTERVAL, AUTO_FLICK_STEP, AUTO_LIFT};
use urg_renderer::lines::{DrawnLine, DrawnNote, LineScene};
use urg_urc::line::LineNoteKind;

use super::*;

/// How far in canvas units a hovering note is from where it is judged when its mark starts to show (D793): half
/// the default canvas height.
const TARGET_REACH: f64 = 450.0;

impl Stage {
    pub(super) fn judgment_line(&mut self, space: Space, line: DrawnLine) {
        if line.opacity <= 0.0 {
            return;
        }
        let center = space.place(line.pose.x, line.pose.y);
        let turn = line.pose.rotation;
        let look = line.look;
        let color = look.color.unwrap_or([255, 247, 215]);
        if let Some(text) = look.text {
            if !text.is_empty() {
                self.labels.push(Label {
                    text,
                    center,
                    angle: turn,
                    scale: [look.scale_x, look.scale_y],
                    size: space.scale * 36.0,
                    color,
                    opacity: line.opacity,
                });
            }
            return;
        }
        let w = line.length * space.scale * look.scale_x.abs();
        let h = 4.0 * space.scale * look.scale_y.abs();
        let paint = Paint::rgb(color).fade(line.opacity);
        self.batch.rect(center, [w, h * 5.0], turn, h, paint.fade(0.16).glow());
        self.batch.rect(center, [w, h], turn, h * 0.25, paint);
    }

    pub(super) fn falling_note(&mut self, space: Space, note: &DrawnNote) {
        let point = space.place(note.x, note.y);
        let w = note.width.abs() * space.scale;
        let h = space.scale * 22.0 * note.height_scale.abs();
        let turn = note.rotation;
        let face = turn + if note.is_mirrored { 180.0 } else { 0.0 };
        let color = note
            .tint
            .map(Paint::rgb)
            .unwrap_or(match note.kind {
                LineNoteKind::Tap => SKY,
                LineNoteKind::Hold => MINT,
                LineNoteKind::Drag => GOLD,
                LineNoteKind::Flick => PINK,
            })
            .fade(note.opacity);
        let white = WHITE.fade(note.opacity);
        let dark = DARK.fade(note.opacity);
        let batch = &mut self.batch;
        if let Some(hold) = note.hold {
            let tail = space.place(hold.top_x, hold.top_y);
            let middle = Point((tail.0 + point.0) * 0.5, (tail.1 + point.1) * 0.5);
            let height = (tail.0 - point.0).hypot(tail.1 - point.1);
            // A filled body with a light core reads as one long note, as in Phira, rather than an empty frame (D798).
            batch.rect(middle, [w * 0.88, height], turn, 0.0, color.fade(0.5));
            batch.rect(middle, [w * 0.34, height], turn, 0.0, white.fade(0.28));
            for side in [-1.0, 1.0] {
                let edge = middle.turned(turn, side * w * 0.43, 0.0);
                batch.rect(edge, [w * 0.046, height], turn, 0.0, color);
            }
            batch.rect(tail, [w, h * 0.6], turn, 0.14 * h, color);
            batch.rect(tail, [w * 0.84, h * 0.22], turn, 0.1 * h, white);
            if !hold.has_head {
                batch.rect(point, [w * 1.25, h * 3.0], turn, h, color.glow());
                return;
            }
        }
        let height = if note.kind == LineNoteKind::Drag { h * 0.64 } else { h };
        if let Some(target) = note.target {
            // Outline where a hovering note is judged, brighter as it closes in, so a converted Touch that
            // disappears in mid-air shows where it was played (D793).
            let gap = (note.above - target.above).abs();
            let closeness = (1.0 - gap / TARGET_REACH).clamp(0.0, 1.0);
            if closeness > 0.0 {
                let mark = space.place(target.x, target.y);
                let paint = color.fade(0.35 + 0.45 * closeness).stroke((h * 0.08).max(1.0));
                batch.rect(mark, [w * 1.1, height * 1.5], turn, h * 0.25, paint);
                batch.line(
                    mark.turned(turn, 0.0, -height),
                    mark.turned(turn, 0.0, height),
                    (h * 0.06).max(1.0),
                    color.fade(0.3 * closeness),
                );
            }
        }
        let edge = if note.is_each { GOLD.fade(note.opacity) } else { dark };
        batch.rect(point, [w * 1.04, height * 1.32], turn, h * 0.25, edge);
        batch.rect(point, [w, height], turn, h * 0.18, color);
        batch.rect(point, [w * 0.88, height * 0.48], turn, h * 0.10, white);
        batch.rect(point, [w * 0.70, height * 0.20], turn, h * 0.06, color.fade(0.75));
        if note.kind == LineNoteKind::Flick {
            for y in [0.95, 1.7] {
                let center = point.turned(face, 0.0, -h * (y + 0.55));
                for side in [-1.0, 1.0] {
                    batch.line(point.turned(face, w * 0.24 * side, -h * y), center, h * 0.40, color);
                }
            }
        }
    }

    pub(super) fn line_contacts(&mut self, space: Space, player: &Player, at: f64, scene: &LineScene) {
        let rate = player.transport().rate();
        let (width, _) = scene.canvas_size();
        let size = width * space.scale * 0.017;
        let notes = player
            .view()
            .notes()
            .overlapping(at - (TRAIL_SECONDS + AUTO_LIFT) * rate, at);
        for note in notes.into_iter().filter(|note| note.is_judged) {
            for i in 1..=TRACE_SAMPLES {
                let fraction = i as f64 / TRACE_SAMPLES as f64;
                let t = at - (1.0 - fraction) * TRAIL_SECONDS * rate;
                if t < note.start || t > note.end.max(note.start + AUTO_LIFT * rate) {
                    continue;
                }
                let Some((kind, pose)) = scene.contact(note.id, t) else {
                    continue;
                };
                if kind == LineNoteKind::Hold && t > note.end {
                    continue;
                }
                let across = if kind == LineNoteKind::Flick {
                    ((t - note.start) / rate / AUTO_FLICK_INTERVAL).min(2.0) * AUTO_FLICK_STEP * width
                } else {
                    0.0
                };
                let (x, y) = pose.point(0.0, across);
                self.contact(space.place(x, y), size, fraction);
            }
            if self.batch.is_truncated() {
                return;
            }
        }
    }
}
