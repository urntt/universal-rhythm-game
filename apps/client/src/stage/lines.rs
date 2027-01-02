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

// Both reference players keep status independent of hit effects. The achievement indicator
// reads the maximum still possible, not the zero-based score accumulating during a song.
fn status_color(
    mode: urg_library::local::LineIndicator,
    palette: [urg_resources::phira::Tint; 2],
    worst_line: urg_gameplay::falling::Grade,
    worst_ring: urg_gameplay::ring::Grade,
    remaining: f64,
) -> [u8; 4] {
    use urg_gameplay::falling::Grade as Falling;
    use urg_gameplay::ring::Grade as Ring;
    use urg_library::local::LineIndicator;

    const GOLD_LINE: [u8; 4] = [255, 209, 77, 230];
    const NEUTRAL: [u8; 4] = [255; 4];
    match mode {
        LineIndicator::White => NEUTRAL,
        LineIndicator::ApFc => {
            let tint = match worst_line {
                Falling::Perfect => palette[0],
                Falling::Good => palette[1],
                Falling::Bad | Falling::Miss => return NEUTRAL,
            };
            [tint.color.r, tint.color.g, tint.color.b, tint.alpha]
        }
        LineIndicator::Judgment => match worst_ring {
            Ring::CriticalPerfect | Ring::Perfect2 | Ring::Perfect3 => GOLD_LINE,
            Ring::Great1 | Ring::Great2 | Ring::Great3 => [199, 115, 255, 230],
            Ring::Good => [102, 242, 115, 230],
            Ring::Miss => NEUTRAL,
        },
        LineIndicator::Achievement if remaining >= 100.5 => GOLD_LINE,
        LineIndicator::Achievement if remaining >= 100.0 => [102, 191, 255, 230],
        LineIndicator::Achievement => NEUTRAL,
    }
}

impl Stage {
    /// RGBA fallback for normal lines. With no scoring session there is no AP or FC to advertise.
    pub fn line_tint(&self, auto: bool) -> [u8; 4] {
        if !auto {
            return [255; 4];
        }
        // The M3 demonstration settles every target perfectly, regardless of seek position.
        status_color(
            self.grade_style.line_indicator,
            self.skin
                .as_deref()
                .map_or(crate::skins::Skin::DEFAULT_COLORS, crate::skins::Skin::line_colors),
            urg_gameplay::falling::Grade::Perfect,
            urg_gameplay::ring::Grade::CriticalPerfect,
            101.0,
        )
    }

    /// Use the chart index, independent of opacity, z-order and custom line graphics.
    /// Anchor to the mirrored origin but keep the text upright, including on negative scales.
    pub(super) fn line_numbers(
        &mut self,
        poses: &std::collections::HashMap<usize, LinePose>,
        space: Space,
        size: [f64; 2],
        axes: [bool; 2],
    ) {
        if self.grade_style.feedback.line_numbers != Some(true) {
            return;
        }
        let mut groups = std::collections::BTreeMap::<_, Vec<usize>>::new();
        for (&index, pose) in poses {
            let point = space.place(pose.x, pose.y).mirrored(size, axes);
            if (0.0..=size[0]).contains(&point.0) && (0.0..=size[1]).contains(&point.1) {
                groups
                    .entry((point.0.round() as i32, point.1.round() as i32))
                    .or_default()
                    .push(index);
            }
        }
        let font = (space.scale * 24.0).clamp(12.0, 24.0);
        let height = font * 1.43;
        for ((x, y), mut indices) in groups {
            if self.batch.is_truncated() {
                break;
            }
            indices.sort_unstable();
            let text = index_label(&indices);
            let width = font * (1.1 + 0.67 * text.len() as f64);
            let anchor = Point(f64::from(x), f64::from(y));
            let pad = (0.5 * width + 2.0).min(size[0] * 0.5);
            let offset = if anchor.1 < height * 1.6 { height } else { -height };
            let center = Point(anchor.0.clamp(pad, size[0] - pad), anchor.1 + offset);
            self.batch.line(anchor, center, 1.0, MINT.fade(0.8));
            self.batch.circle(anchor, font * 0.19, MINT);
            self.batch
                .rect(center, [width, height], 0.0, font * 0.37, DARK.fade(0.94));
            self.batch
                .rect(center, [width, height], 0.0, font * 0.37, MINT.fade(0.75).stroke(1.0));
            self.labels.push(Label {
                text,
                center,
                angle: 0.0,
                scale: [1.0; 2],
                size: font,
                color: [255; 3],
                opacity: 1.0,
            });
        }
    }

    pub(super) fn judgment_line(&mut self, space: Space, line: DrawnLine, textures: &LineTextures, tint: [u8; 4]) {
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
        if let Some(text) = look.text {
            if !text.is_empty() {
                self.labels.push(Label {
                    text,
                    center,
                    angle: turn,
                    scale: [look.scale_x, look.scale_y],
                    size: space.scale * 36.0,
                    color: look.color.unwrap_or([255; 3]),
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
        // Authored color events replace both RGB and alpha of the automatic indicator.
        let [r, g, b, a] = tint;
        let (color, alpha) = look.color.map_or(([r, g, b], f64::from(a) / 255.0), |rgb| (rgb, 1.0));
        let paint = Paint::rgb(color).fade(line.opacity * alpha);
        self.batch.rect(center, [w, h * 5.0], turn, h, paint.fade(0.16).glow());
        self.batch.rect(center, [w, h], turn, h * 0.25, paint);
    }

    pub(super) fn line_size_factor(&self) -> f64 {
        self.grade_style
            .feedback
            .factor(urg_library::local::Adjustment::LineSize)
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
        // Scale artwork, never distances in the chart. In particular the Hold tail stays at its original time.
        let unit = space.scale * self.line_size_factor();
        let w = note.width.abs() * unit;
        let h = unit * 22.0 * note.height_scale.abs();
        let turn = note.rotation;
        let face = turn + if note.is_mirrored { 180.0 } else { 0.0 };
        if let Some(sprite) = self.stamp(crate::skins::line_slot(note.kind, is_each)) {
            let height = canvas_width * urg_urc::line::NOTE_WIDTH * unit * note.height_scale.abs();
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
        let adjusted_half = half * self.line_size_factor();
        let size = adjusted_half * space.scale;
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
        // Each corner's line already ends one unscaled half-width from the center. Move just that
        // offset so the pieces meet their held positions without changing their approach speed.
        let extra = adjusted_half - half;
        let apex = space.place(note.x + dx * extra, note.y + dy * extra);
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

// Co-located helper lines are common in converted charts. Keep the first ranges legible
// even when an entire chart shares one origin.
fn index_label(indices: &[usize]) -> String {
    let mut label = String::new();
    let mut count = 0;
    for run in indices.chunk_by(|a, b| a.checked_add(1) == Some(*b)) {
        if label.len() >= 14 {
            label.push_str(&format!(" +{}", indices.len() - count));
            break;
        }
        if !label.is_empty() {
            label.push(',');
        }
        label.push_str(&run[0].to_string());
        if run.len() > 1 {
            label.push('-');
            label.push_str(&run[run.len() - 1].to_string());
        }
        count += run.len();
    }
    label
}

/// The light along a protected Hold's body (D828).
fn halo(opacity: f64, width: f64) -> Paint {
    WHITE.fade(0.55 * opacity).stroke(width * 0.05)
}

#[cfg(test)]
mod tests {
    use urg_gameplay::falling::Grade as Falling;
    use urg_gameplay::ring::Grade as Ring;
    use urg_library::local::LineIndicator::*;
    use urg_resources::phira::Tint;

    use super::*;

    #[test]
    fn line_indices_compact_consecutive_runs_and_count_the_remainder() {
        assert_eq!(super::index_label(&[0, 1, 2, 5, 7, 8]), "0-2,5,7-8");
        assert_eq!(
            super::index_label(&[11, 13, 15, 17, 19, 21, 22, 24]),
            "11,13,15,17,19 +3"
        );
    }

    #[test]
    fn status_recolors_only_plain_lines_and_never_changes_the_judgment() {
        use urg_renderer::batch::STRIDE;

        let mut player = Player::read(
            br#"{"META":{"RPEVersion":150,"offset":0},"BPMList":[{"bpm":120,"startTime":[0,0,1]}],
            "judgeLineList":[
                {"eventLayers":[{"alphaEvents":[{"startTime":[0,0,1],"endTime":[8,0,1],"start":255,"end":255}]}],
                 "notes":[{"type":1,"startTime":[2,0,1],"endTime":[2,0,1],"positionX":0,"above":1}]},
                {"eventLayers":[{"alphaEvents":[{"startTime":[0,0,1],"endTime":[8,0,1],"start":255,"end":255}]}],
                 "extended":{"colorEvents":[{"startTime":[0,0,1],"endTime":[8,0,1],
                     "start":[255,0,0],"end":[255,0,0]}]},"notes":[]}
            ]}"#,
            None,
            None,
        )
        .unwrap();
        let mut stage = Stage::default();
        let sample = |stage: &mut Stage, player: &Player, mode| {
            stage.grade_style.line_indicator = mode;
            let score = stage.draw(player, 1.5, [1350.0, 900.0], Layers::default());
            let lines: Vec<_> = stage
                .batch
                .data()
                .as_chunks::<STRIDE>()
                .0
                .iter()
                .filter(|row| row[4] > 100.0 && row[7] == 0.0)
                .map(|row| [8, 9, 10, 11].map(|channel| (row[channel] * 255.0).round() as u8))
                .collect();
            assert_eq!(lines.len(), 2, "{lines:?}");
            assert!(lines.contains(&[255, 0, 0, 255]));
            (score, lines)
        };
        let (score, ap) = sample(&mut stage, &player, ApFc);
        assert_eq!(score.unwrap().combo, 1);
        assert!(ap.contains(&[255, 236, 159, 225]));
        for mode in [Judgment, Achievement] {
            let (next, values) = sample(&mut stage, &player, mode);
            assert_eq!(next, score);
            assert!(values.contains(&[255, 209, 77, 230]));
        }
        let (_, white) = sample(&mut stage, &player, White);
        assert!(white.contains(&[255; 4]));
        player.set_auto(false);
        assert_eq!(sample(&mut stage, &player, ApFc), (None, white));
    }

    #[test]
    fn indicators_distinguish_combo_loss_judgments_and_inclusive_achievement_bands() {
        let palette = [Tint::from_argb(0xc1ffee11), Tint::from_argb(0xd21285ff)];
        let ap_fc = |grade| status_color(ApFc, palette, grade, Ring::CriticalPerfect, 101.0);
        assert_eq!(ap_fc(Falling::Perfect), [255, 238, 17, 193]);
        assert_eq!(ap_fc(Falling::Good), [18, 133, 255, 210]);
        assert_eq!(ap_fc(Falling::Bad), [255; 4]);
        assert_eq!(ap_fc(Falling::Miss), [255; 4]);
        let progress = |remaining| status_color(Achievement, palette, Falling::Perfect, Ring::Perfect2, remaining);
        assert_eq!(progress(100.5), [255, 209, 77, 230]);
        assert_eq!(progress(100.49999), [102, 191, 255, 230]);
        assert_eq!(progress(100.0), progress(100.49999));
        assert_eq!(progress(99.99999), [255; 4]);
        let judgment = |grade| status_color(Judgment, palette, Falling::Perfect, grade, 99.0);
        assert_eq!(judgment(Ring::Perfect3), progress(101.0));
        for grade in [Ring::Great1, Ring::Great2, Ring::Great3] {
            assert_eq!(judgment(grade), [199, 115, 255, 230]);
        }
        assert_eq!(judgment(Ring::Good), [102, 242, 115, 230]);
        assert_eq!(judgment(Ring::Miss), [255; 4]);
        let mut stage = Stage::default();
        assert_eq!(stage.line_tint(true), [255, 236, 159, 225]);
        for mode in [White, ApFc, Achievement, Judgment] {
            stage.grade_style.line_indicator = mode;
            assert_eq!(stage.line_tint(false), [255; 4]);
        }
    }
}
