use urg_converter::TouchSide;
use urg_gameplay::falling::touch::{AUTO_FLICK_INTERVAL, AUTO_FLICK_STEP, AUTO_LIFT};
use urg_renderer::lines::{DrawnLine, DrawnNote, LineScene};
use urg_urc::animation::LinePose;
use urg_urc::line::LineNoteKind;

use super::*;
use crate::skins::LineTextures;
use crate::view::TouchPiece;

/// Phira 0.8.3 fades between two and one Bad windows before the onset. This window
/// stays in song seconds even on stationary or reversed lines, including during a Hold.
pub(super) fn visibility(fade: urg_library::local::LineFade, until: f64) -> f64 {
    use urg_library::local::LineFade;

    let window = urg_gameplay::falling::Limits::PHIRA.bad;
    let early = ((until - window) / window).clamp(0.0, 1.0);
    match fade {
        LineFade::Off => 1.0,
        LineFade::FadeIn => 1.0 - early,
        LineFade::FadeOut => early,
    }
}

impl Stage {
    pub(super) fn judgment_line(&mut self, space: Space, line: DrawnLine, textures: &LineTextures) {
        // A line that paints shows its picture in its place, whatever its own opacity (D815).
        if let Some(dots) = &line.paint {
            for dot in dots {
                let center = space.place(dot.x, dot.y);
                let [rx, ry] = dot.radius.map(|radius| radius * space.scale);
                let paint = Paint::rgb(dot.color).fade(dot.opacity);
                if (rx - ry).abs() <= 1e-6 * rx.max(ry) {
                    self.batch.circle(center, rx, paint);
                } else {
                    // An unevenly scaled line leaves a rounded oblong in place of Phira's ellipse.
                    self.batch
                        .rect(center, [2.0 * rx, 2.0 * ry], dot.rotation, rx.min(ry), paint);
                }
            }
            return;
        }
        if line.opacity <= 0.0 {
            return;
        }
        let center = space.place(line.pose.x, line.pose.y);
        let turn = line.pose.rotation;
        let look = line.look;
        let color = look.color.unwrap_or(LINE_COLOR);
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
        // RPE pictures use native dimensions in canvas units and the line's signed scale (D267).
        if !LineTextures::player_first(self.skin.as_deref())
            && let Some(region) = textures.frame(line.line, line.gif)
        {
            let (width, height) = look.texture_size(f64::from(region.width), f64::from(region.height));
            let paint = Paint::rgb(look.color.unwrap_or([255; 3])).fade(line.opacity);
            self.batch
                .chart_sprite(center, [width * space.scale, height * space.scale], turn, region, paint);
            return;
        }
        let w = line.length * space.scale * look.scale_x;
        let h = 4.0 * space.scale * look.scale_y.abs();
        if let Some(sprite) = self.stamp(LineTextures::SLOT) {
            let height = line.length * space.scale * look.scale_y;
            sprite
                .tinted(look.color)
                .draw(&mut self.batch, center, [w, height], turn, line.opacity);
            return;
        }
        let w = w.abs();
        let paint = Paint::rgb(color).fade(line.opacity);
        self.batch.rect(center, [w, h * 5.0], turn, h, paint.fade(0.16).glow());
        self.batch.rect(center, [w, h], turn, h * 0.25, paint);
    }

    pub(super) fn falling_note(
        &mut self,
        space: Space,
        note: &DrawnNote,
        is_each: bool,
        is_ex: bool,
        canvas_width: f64,
    ) {
        let is_each = is_each && self.grade_style.feedback.highlights_multi();
        let point = space.place(note.x, note.y);
        let w = note.width.abs() * space.scale;
        let h = space.scale * 22.0 * note.height_scale.abs();
        let turn = note.rotation;
        let face = turn + if note.is_mirrored { 180.0 } else { 0.0 };
        if let Some(sprite) = self.stamp(crate::skins::line_slot(note.kind, is_each)) {
            let height = canvas_width * urg_urc::line::NOTE_WIDTH * space.scale * note.height_scale.abs();
            let sprite = sprite.tinted(note.tint);
            if let Some(hold) = note.hold {
                let end = space.place(hold.top_x, hold.top_y);
                sprite.hold(
                    &mut self.batch,
                    sprites::Hold {
                        head: point,
                        end,
                        turn,
                        width: w,
                        has_head: hold.has_head,
                        opacity: note.opacity,
                    },
                );
            } else {
                let height = if note.is_mirrored { -height } else { height };
                sprite.draw(&mut self.batch, point, [w, height], turn, note.opacity);
            }
            return;
        }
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
            // Its corners are as round as the body of the other notes, at whichever end of the line it falls from
            // (D828).
            let rim = w * 0.046;
            let round = h * 0.25;
            batch.rect(middle, [w * 0.86 + rim, height], turn, round, color.fade(0.5));
            batch.rect(middle, [w * 0.34, height], turn, h * 0.06, white.fade(0.28));
            // No chart format judges the end of a Hold, so its end is closed by an edge as thin as its sides rather
            // than a bar like its head, as the user chose (D825).
            batch.rect(middle, [w * 0.86 + rim, height], turn, round, color.stroke(rim));
            if is_ex {
                batch.rect(middle, [w * 0.86 + rim, height], turn, round, halo(note.opacity, w));
            }
            if !hold.has_head {
                batch.rect(point, [w * 1.25, h * 3.0], turn, h, color.glow());
                return;
            }
        }
        let height = if note.kind == LineNoteKind::Drag { h * 0.64 } else { h };
        if is_ex {
            // A protected note glows as it does in the ring (D818, D828): bands of white light outside it.
            for (grow, opacity) in [(0.22, 0.62), (0.42, 0.34), (0.62, 0.14)] {
                let reach = h * grow;
                let size = [w * 1.04 + 2.0 * reach, height * 1.32 + 2.0 * reach];
                let band = WHITE.fade(opacity * note.opacity).stroke(h * 0.16);
                batch.rect(point, size, turn, h * 0.25 + reach, band);
            }
        }
        let edge = if is_each { GOLD.fade(note.opacity) } else { dark };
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

    /// A piece of a converging Touch (D806), drawn as one corner of the Touch it belongs to; its judged piece also
    /// draws the dot in the middle and, once a Touch Hold is reached, the whole Touch with its ring.
    pub(super) fn touch_piece(
        &mut self,
        space: Space,
        note: &DrawnNote,
        piece: &TouchPiece,
        pose: Option<&LinePose>,
        at: f64,
    ) {
        let piece = &TouchPiece {
            is_each: piece.is_each && self.grade_style.feedback.highlights_multi(),
            ..*piece
        };
        let half = urg_converter::touch_square_half();
        let size = half * space.scale;
        let (dx, dy) = piece.side.outward();
        let is_hold = piece.end > piece.start;
        let angle = match piece.side {
            TouchSide::Top => 0.0,
            TouchSide::Right => 90.0,
            TouchSide::Bottom => 180.0,
            TouchSide::Left => 270.0,
        };
        let base = match (piece.is_break, piece.is_each) {
            (true, _) => ORANGE,
            (false, true) => GOLD,
            _ => MINT,
        };
        let color = piece.tint.map_or(base, Paint::rgb).fade(note.opacity);
        let edge = if piece.is_each { GOLD } else { DARK }.fade(note.opacity);
        let corner = |side: usize| {
            if is_hold && piece.tint.is_none() && !piece.is_break {
                HOLD_CORNERS[side].fade(note.opacity)
            } else {
                color
            }
        };
        let landing = pose.map_or((note.x, note.y), |pose| (pose.x, pose.y));
        let center = space.place(landing.0 - dx * half, landing.1 - dy * half);
        let images = self.touch_images(crate::skins::TouchArt::from_piece(piece));
        if is_hold && at >= piece.start {
            // Held: the corners have met. Only the judged piece is still drawn, so it draws all four.
            if piece.is_judged {
                let progress = (at - piece.start) / (piece.end - piece.start);
                let colors = [0, 1, 2, 3].map(corner);
                self.touch(center, size, 0.0, colors, edge, Some(progress), note.opacity, images);
                if piece.firework {
                    self.firework_mark(center, size, note.opacity);
                }
            }
            return;
        }
        let side = match piece.side {
            TouchSide::Top => 0,
            TouchSide::Right => 1,
            TouchSide::Bottom => 2,
            TouchSide::Left => 3,
        };
        let apex = space.place(note.x, note.y);
        self.touch_corner(
            apex,
            angle,
            size,
            [corner(side), edge],
            note.opacity,
            images.corner(side, angle),
        );
        if piece.is_ex && side == 0 {
            // A protected Touch keeps the ring's halo around its middle (D818, D828), drawn once, by its top piece.
            for (radius, opacity) in [(1.42, 0.62), (1.62, 0.34), (1.82, 0.14)] {
                let band = WHITE.fade(opacity * note.opacity).stroke(size * 0.18);
                self.batch.circle(center, size * radius, band);
            }
        }
        if piece.is_judged {
            if !piece.firework || images.point.is_some() {
                self.touch_point(center, size, edge, note.opacity, images.point);
            }
            if piece.firework {
                self.firework_mark(center, size, note.opacity);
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
            if player
                .view()
                .slides
                .as_ref()
                .is_some_and(|slides| slides.hides(note.id))
            {
                continue;
            }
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
                let (mut x, mut y) = pose.point(0.0, across);
                // A converged Touch is played in the middle of its corners (D806).
                if let Some(piece) = player.view().touch_piece(note.id) {
                    let ((dx, dy), half) = (piece.side.outward(), urg_converter::touch_square_half());
                    (x, y) = (x - dx * half, y - dy * half);
                }
                self.contact(space.place(x, y), size, fraction);
            }
            if self.batch.is_truncated() {
                return;
            }
        }
    }
}

/// The light along a protected Hold's body (D828).
fn halo(opacity: f64, width: f64) -> Paint {
    WHITE.fade(0.55 * opacity).stroke(width * 0.05)
}
