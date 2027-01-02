//! Place grade text independently of combo, impact geometry and authored line text.

use std::collections::HashSet;

use urg_library::local::GradePosition;

use super::*;
use crate::grades::{ComboGrade, LABEL_SECONDS, Landing, opacity};

impl Stage {
    pub(super) fn grades(&mut self, player: &Player, at: f64, size: [f64; 2]) {
        let view = player.view();
        let style = self.grade_style;
        let placement = style.placement(view.is_ring());
        if placement == GradePosition::Hidden {
            return;
        }
        let life = LABEL_SECONDS * player.transport().rate();
        let center = Point(size[0] / 2.0, size[1] / 2.0);
        let side = size[0].min(size[1]);
        let radius = side * 0.402;
        let ring = Space { center, scale: radius };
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
                    let text = if style.perfect_label == urg_library::local::PerfectLabel::Critical {
                        "CRITICAL PERFECT"
                    } else {
                        "PERFECT"
                    };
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
                            self.combo_grade = Some(ComboGrade {
                                text: text.to_owned(),
                                opacity: opacity(progress),
                            });
                            return;
                        }
                        if style.outer_distance == 0 || self.labels.len() >= LABEL_LIMIT {
                            break;
                        }
                        if let Some(pose) = scene.impact(hit.id, hit.at) {
                            let spot = space.place(pose.x, pose.y);
                            if seen.insert((spot.0.round() as i64, spot.1.round() as i64)) {
                                let gap = 2.0 - f64::from(style.outer_distance.min(100)) / 100.0;
                                self.grade_at(spot.offset(0.0, -side * 0.055 * gap), text.to_owned(), progress, size);
                            }
                        }
                    }
                }
                for mark in labels.into_iter().rev() {
                    let progress = (at - mark.at) / life;
                    let text = style.label(mark);
                    if placement == GradePosition::Combo {
                        self.combo_grade = Some(ComboGrade {
                            text,
                            opacity: opacity(progress),
                        });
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
                    self.grade_at(spot, text, progress, size);
                }
            }
            Scene::Lines(scene) => {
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
                        self.combo_grade = Some(ComboGrade {
                            text: "PERFECT".to_owned(),
                            opacity: opacity(progress),
                        });
                        return;
                    }
                    if self.labels.len() >= LABEL_LIMIT {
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
                    // Different lines may cross at the exact same pixel. Show one label there.
                    if seen.insert((spot.0.round() as i64, spot.1.round() as i64)) {
                        self.grade_at(spot.offset(0.0, -side * 0.055), "PERFECT".to_owned(), progress, size);
                    }
                }
            }
        }
    }

    fn grade_at(&mut self, point: Point, text: String, progress: f64, size: [f64; 2]) {
        if self.labels.len() >= LABEL_LIMIT || !(0.0..1.0).contains(&progress) {
            return;
        }
        let [w, h] = size;
        if !(0.0..=w).contains(&point.0) || point.1 < -h * 0.055 || point.1 > h {
            return;
        }
        let font = (w.min(h) * 0.026).clamp(10.0, 20.0);
        let wide = text.len() > 10;
        let extent = (font * if wide { 5.6 } else { 3.0 }).min(w / 2.0);
        let cap = font.min(h / 2.0);
        let opening = (1.0 - progress * 4.5).max(0.0).powi(2);
        let scale = 1.0 + 0.13 * opening;
        let center = Point(
            point.0.clamp(extent, w - extent),
            (point.1 + opening * font * 0.28).clamp(cap, h - cap),
        );
        if let Some(sprite) = self.grade_sprite(&text) {
            let width = (extent * 1.86 * scale).min(w);
            sprite.draw(&mut self.batch, center, [width; 2], 0.0, opacity(progress));
            return;
        }
        self.labels.push(Label {
            center,
            text,
            angle: 0.0,
            scale: [scale * if wide { 0.8 } else { 1.0 }, scale],
            size: font,
            color: [255, 224, 139],
            opacity: opacity(progress),
        });
    }
}
