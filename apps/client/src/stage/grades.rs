//! Place grade text independently of combo, impact geometry and authored line text.

use std::collections::HashSet;

use urg_library::local::GradePosition;

use super::*;
use urg_library::local::Adjustment;

use crate::grades::{Award, ComboArt, ComboGrade, LABEL_SECONDS, Landing};

fn draw_images(
    (base, overlay): (sprites::Stamp, Option<sprites::Stamp>),
    batch: &mut Batch,
    center: Point,
    bounds: [f64; 2],
    opacity: f64,
    progress: f64,
) {
    base.fit(batch, center, bounds, opacity);
    if let Some(shine) = overlay {
        shine.fit(batch, center, bounds, opacity * (1.0 - progress).powi(2));
    }
}

impl Stage {
    pub(super) fn grades(
        &mut self,
        player: &Player,
        at: f64,
        size: [f64; 2],
        projected: Option<&urg_renderer::lines::LineScene>,
    ) {
        let view = player.view();
        let style = self.grade_style;
        let placement = style.placement(view.is_ring());
        if placement == GradePosition::Hidden || style.feedback.grade_opacity == Some(0) {
            return;
        }
        let life = LABEL_SECONDS * style.feedback.factor(Adjustment::GradeDuration) * player.transport().rate();
        let center = Point(size[0] / 2.0, size[1] / 2.0);
        let side = size[0].min(size[1]);
        let radius = side * 0.402;
        let ring = Space { center, scale: radius };
        // Image labels occupy the same budget as built-in text even though only the latter
        // are passed to the host's font renderer.
        let mut remaining = LABEL_LIMIT.saturating_sub(self.labels.len());
        match view.scene() {
            Scene::Ring { .. } => {
                let labels = view.ring_marks().latest(at - life, at, |mark| style.accepts(mark));
                if let Some(scene) = view.gestures.lines.as_deref()
                    && style.shows_ring(crate::grades::Family::Key, urg_gameplay::ring::Grade::CriticalPerfect)
                {
                    let (width, height) = scene.canvas_size();
                    let space = Space {
                        center,
                        scale: (size[0] / width).min(size[1] / height),
                    };
                    let award = Award::plain(style.perfect_label == urg_library::local::PerfectLabel::Critical);
                    let mut seen = HashSet::new();
                    for hit in view.demo().settled(at - life, at).iter().rev() {
                        if !matches!(hit.target, urg_gameplay::demo::Target::Line { .. }) {
                            continue;
                        }
                        let progress = (at - hit.at) / life;
                        if placement == GradePosition::Combo {
                            // A simultaneous ring Break may need to show its score instead.
                            if labels.last().is_some_and(|mark| mark.at >= hit.at) {
                                break;
                            }
                            self.combo_label(award, progress);
                            return;
                        }
                        if style.outer_distance == 0 || remaining == 0 {
                            break;
                        }
                        if let Some(pose) = scene.impact(hit.id, hit.at) {
                            let spot = space.place(pose.x, pose.y);
                            if seen.insert((spot.0.round() as i64, spot.1.round() as i64)) {
                                let gap = 2.0 - f64::from(style.outer_distance.min(100)) / 100.0;
                                self.grade_at(
                                    spot.offset(0.0, -side * 0.055 * gap),
                                    award,
                                    progress,
                                    size,
                                    &mut remaining,
                                );
                            }
                        }
                    }
                }
                for mark in labels.into_iter().rev() {
                    let progress = (at - mark.at) / life;
                    let award = style.award(mark);
                    if placement == GradePosition::Combo {
                        self.combo_label(award, progress);
                        return;
                    }
                    let distance = match mark.landing {
                        Landing::Key(_) => style.outer_distance,
                        Landing::Touch(_) => style.inner_distance,
                    };
                    // Like the reference ring settings, zero hides this group. As the percentage
                    // decreases, move further away from the impact without moving the effect.
                    if distance == 0 {
                        continue;
                    }
                    let gap = 2.0 - f64::from(distance.min(100)) / 100.0;
                    let point = mark.landing.point();
                    let spot = match mark.landing {
                        Landing::Key(_) => {
                            let inward = 1.0 - 0.22 * gap;
                            ring.place(point.x * inward, point.y * inward)
                        }
                        Landing::Touch(_) => ring.place(point.x, point.y).offset(0.0, -radius * 0.13 * gap),
                    };
                    self.grade_at(spot, award, progress, size, &mut remaining);
                }
            }
            Scene::Lines(scene) => {
                let scene = projected.unwrap_or(scene);
                if !style.shows_line(urg_gameplay::falling::Grade::Perfect) {
                    return;
                }
                let (width, height) = scene.canvas_size();
                let space = Space {
                    center,
                    scale: (size[0] / width).min(size[1] / height),
                };
                let mut seen = HashSet::new();
                for hit in view.demo().settled(at - life, at).iter().rev() {
                    let progress = (at - hit.at) / life;
                    if placement == GradePosition::Combo {
                        self.combo_label(Award::plain(false), progress);
                        return;
                    }
                    if remaining == 0 {
                        break;
                    }
                    let Some(pose) = scene.impact(hit.id, hit.at) else {
                        continue;
                    };
                    let spot = if let Some(piece) = view.touch_piece(hit.id) {
                        let (dx, dy) = piece.side.outward();
                        let half = urg_converter::touch_square_half();
                        space.place(pose.x - dx * half, pose.y - dy * half)
                    } else if let Some(slides) = &view.slides {
                        if let Some(p) = slides.positions.get(&hit.id).filter(|_| slides.ring.is_some()) {
                            ring.place(p.x * 0.78, p.y * 0.78)
                        } else {
                            space.place(pose.x, slides.effect_y(hit.id, pose.y))
                        }
                    } else {
                        space.place(pose.x, pose.y)
                    };
                    let spot = spot.mirrored(size, self.grade_style.line_mirror.axes());
                    // Different lines may cross at the exact same pixel. Show one label there.
                    if seen.insert((spot.0.round() as i64, spot.1.round() as i64)) {
                        self.grade_at(
                            spot.offset(0.0, -side * 0.055),
                            Award::plain(false),
                            progress,
                            size,
                            &mut remaining,
                        );
                    }
                }
            }
        }
    }

    fn combo_label(&mut self, award: Award, progress: f64) {
        let art = self.grade_sprites(award).and_then(|sprites| {
            let mut batch = Batch::default();
            let wide = matches!(award, Award::Word { critical: true, .. });
            let bounds = [if wide { 10.4 } else { 5.6 }, 1.6];
            draw_images(sprites, &mut batch, Point(0.0, 0.0), bounds, 1.0, progress);
            let layers = batch.data().as_chunks::<{ urg_renderer::batch::STRIDE }>().0;
            // Include any off-centre URS anchor in the box that the host will turn and tint.
            let size = std::array::from_fn(|i| {
                layers
                    .iter()
                    .map(|row| (row[i].abs() + row[i + 4]) * 2.0)
                    .fold(0.0, f32::max)
            });
            (!layers.is_empty()).then(|| ComboArt {
                size,
                layers: layers.to_vec(),
            })
        });
        self.combo_grade = Some(ComboGrade {
            text: award.text(),
            opacity: self.grade_style.grade_alpha(progress),
            scale: self.grade_style.feedback.factor(Adjustment::GradeSize),
            art,
        });
    }

    fn grade_at(&mut self, point: Point, award: Award, progress: f64, size: [f64; 2], remaining: &mut usize) {
        if *remaining == 0 || !(0.0..1.0).contains(&progress) {
            return;
        }
        let [w, h] = size;
        if !(0.0..=w).contains(&point.0) || point.1 < -h * 0.055 || point.1 > h {
            return;
        }
        let font = (w.min(h) * 0.026).clamp(10.0, 20.0) * self.grade_style.feedback.factor(Adjustment::GradeSize);
        let opacity = self.grade_style.grade_alpha(progress);
        *remaining -= 1;
        let wide = matches!(award, Award::Word { critical: true, .. });
        let extent = (font * if wide { 5.6 } else { 3.0 }).min(w / 2.0);
        let cap = font.min(h / 2.0);
        let opening = (1.0 - progress * 4.5).max(0.0).powi(2);
        let scale = 1.0 + 0.13 * opening;
        let center = Point(
            point.0.clamp(extent, w - extent),
            (point.1 + opening * font * 0.28).clamp(cap, h - cap),
        );
        if let Some(sprites) = self.grade_sprites(award) {
            let bounds = [(extent * 1.86 * scale).min(w), (cap * 1.8 * scale).min(h)];
            draw_images(sprites, &mut self.batch, center, bounds, opacity, progress);
            return;
        }
        self.labels.push(Label {
            center,
            text: award.text(),
            angle: 0.0,
            scale: [scale * if wide { 0.8 } else { 1.0 }, scale],
            size: font,
            color: [255, 224, 139],
            opacity,
        });
    }
}
