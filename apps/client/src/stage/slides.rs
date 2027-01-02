//! The original ring overlay and the two travel heights of a falling slide.

use urg_converter::LANE_SPACING;
use urg_renderer::lines::{HIT_EFFECT_DURATION, LineScene};

use super::*;
use crate::SlidePreview;
use crate::slides::Stop;

const ARROW_GAP: f64 = 48.0;
const MARGIN: f64 = 45.0;

impl Stage {
    pub(super) fn slide_paths(
        &mut self,
        space: Space,
        player: &Player,
        at: f64,
        scene: &LineScene,
        layers: Layers,
        mut counter: Option<&mut NoteCounter>,
    ) {
        let Some(slides) = &player.view().slides else { return };
        let size = [space.center.0 * 2.0, space.center.1 * 2.0];
        let rate = player.transport().rate();
        let shine = break_shine(at / rate);
        if let Some(original) = &slides.ring {
            let (ring, fingers) = original.as_ref();
            let space = Space {
                center: space.center,
                scale: size[0].min(size[1]) * 0.402,
            };
            let notes = ring.preview_with_motion(at, player.preview, self.grade_style.ring_motion());
            self.batch.circle(space.center, space.scale, SKY.fade(0.34).stroke(2.0));
            for note in notes.notes.iter().filter(|note| slides.sources.contains(&note.id)) {
                let first = self.batch.instances();
                self.ring_note(space, ring, note, shine);
                if let Some(counter) = &mut counter {
                    counter.observe(note.id, &self.batch, first, size);
                }
            }
            if layers.effects && player.is_auto() {
                let duration = HIT_EFFECT_DURATION * rate;
                for (finger, elapsed) in fingers.sustained(at) {
                    if slides.sources.contains(&finger.note) {
                        self.sustain(space, space.place(finger.point.x, finger.point.y), elapsed / rate, true);
                    }
                }
                for hit in player.view().demo().settled(at - duration, at) {
                    if let Some(point) = slides.positions.get(&hit.id) {
                        self.ring_burst(space, space.place(point.x, point.y), (at - hit.at) / duration, SKY);
                    }
                }
            }
            if layers.contacts && player.is_auto() {
                for i in 1..=TRACE_SAMPLES {
                    let f = i as f64 / TRACE_SAMPLES as f64;
                    for finger in fingers.at(at - (1.0 - f) * TRAIL_SECONDS * rate) {
                        if slides.sources.contains(&finger.note) {
                            self.contact(space.place(finger.point.x, finger.point.y), space.scale * 0.084, f);
                        }
                    }
                }
            }
            return;
        }
        if !matches!(slides.mode, SlidePreview::Track | SlidePreview::Floating) {
            return;
        }
        let y = slides.line_y();
        if slides.mode == SlidePreview::Floating && !slides.paths.is_empty() {
            let half = 4.0 * LANE_SPACING;
            let left = space.place(-half, y);
            let right = space.place(half, y);
            // MajdataPlay dev's floating line follows the main color at 45% of its opacity.
            let [r, g, b, a] = self.line_tint(player.is_auto());
            let color = Paint::rgb([r, g, b]).fade(0.45 * f64::from(a) / 255.0);
            self.batch
                .line(left, right, 11.0 * space.scale, color.fade(0.16).glow());
            self.batch.line(left, right, 2.5 * space.scale, color);
            for edge in [left, right] {
                self.batch.circle(edge, 5.0 * space.scale, color);
            }
        }
        let Some(now) = scene.scroll_distance(0, at) else {
            return;
        };
        let scroll = player.scroll_rate();
        let reach = space.center.1 / space.scale + MARGIN - y;
        let contacts = layers.contacts && player.is_auto();
        let trail = if contacts { TRAIL_SECONDS * rate } else { 0.0 };
        let unit = space.scale * self.line_size_factor();
        for path in &slides.paths {
            if at > path.end + trail {
                continue;
            }
            let mut paint = if path.track.modifiers.is_break {
                ORANGE.shine(shine)
            } else {
                SKY
            };
            if path.track.modifiers.is_ex {
                paint = paint.shine(0.35);
            }
            for arm in &path.arms {
                if arm.first().is_none_or(|point| (point.distance - now) * scroll > reach) {
                    continue;
                }
                let first = self.batch.instances();
                if at < path.end && self.grade_style.feedback.shows_track() {
                    let before = arm.partition_point(|point| point.time < at);
                    for pair in arm[before.saturating_sub(1)..].windows(2) {
                        let (a, b) = (pair[0], pair[1]);
                        let from = (a.distance - now) * scroll;
                        let to = (b.distance - now) * scroll;
                        if from > reach {
                            break;
                        }
                        let passed = progress(a, b, at);
                        self.slide_segment(space, y, [a.x, from], [b.x, to], passed, paint);
                        if self.batch.is_truncated() {
                            return;
                        }
                    }
                }
                if (path.start..path.end).contains(&at) && self.grade_style.feedback.shows_guide() {
                    let point = space.place(position(arm, at), y);
                    self.batch.star(point, 28.0 * unit, 0.0, DARK);
                    self.batch.star(point, 24.0 * unit, 0.0, paint);
                    self.batch.star(point, 13.0 * unit, 0.0, WHITE);
                }
                // A contact trail is an independent aid. It does not make a hidden Slide visible.
                if let Some(counter) = &mut counter {
                    counter.observe(path.track.target, &self.batch, first, size);
                }
                if contacts && at >= path.start {
                    for i in 1..=TRACE_SAMPLES {
                        let f = i as f64 / TRACE_SAMPLES as f64;
                        let sample = at - (1.0 - f) * trail;
                        if (path.start..=path.end).contains(&sample) {
                            self.contact(space.place(position(arm, sample), y), 20.0 * space.scale, f);
                        }
                    }
                }
            }
            if self.batch.is_truncated() {
                return;
            }
        }
    }

    // Keep the arrows anchored to the start of the segment. Advancing the star clips passed arrows
    // without redistributing the remaining ones. Skip straight to the visible part of a long slide.
    fn slide_segment(
        &mut self,
        space: Space,
        y: f64,
        [x0, h0]: [f64; 2],
        [x1, h1]: [f64; 2],
        passed: f64,
        color: Paint,
    ) {
        let (dx, dy) = (x1 - x0, h1 - h0);
        let length = dx.hypot(dy);
        if length < 0.01 || !length.is_finite() || passed >= 1.0 {
            return;
        }
        let top = space.center.1 / space.scale + MARGIN - y;
        let end = if dy > 0.0 { ((top - h0) / dy).min(1.0) } else { 1.0 };
        if end <= passed {
            return;
        }
        let at = |f: f64| space.place(x0 + f * dx, y + h0 + f * dy);
        let scale = space.scale * self.line_size_factor();
        self.batch.line(at(passed), at(end), 13.0 * scale, color.fade(0.32));
        self.batch.line(at(passed), at(end), 3.0 * scale, WHITE.fade(0.65));
        let steps = (length / ARROW_GAP).round().max(1.0);
        let start = (passed * steps - 0.5).ceil().max(0.0);
        let turn = (-dy).atan2(dx).to_degrees();
        for offset in 0..128 {
            let f = (start + f64::from(offset) + 0.5) / steps;
            if f > end {
                break;
            }
            let center = at(f);
            let tip = center.turned(turn, 9.0 * scale, 0.0);
            for side in [-1.0, 1.0] {
                let tail = center.turned(turn, -7.0 * scale, side * 16.0 * scale);
                self.batch.line(tail, tip, 10.0 * scale, DARK.fade(0.80));
                self.batch.line(tail, tip, 6.0 * scale, color);
            }
        }
    }
}

fn progress(a: Stop, b: Stop, time: f64) -> f64 {
    if a.time >= b.time {
        return f64::from(time >= b.time);
    }
    ((time - a.time) / (b.time - a.time)).clamp(0.0, 1.0)
}

pub(super) fn position(arm: &[Stop], at: f64) -> f64 {
    let next = arm.partition_point(|point| point.time <= at);
    let a = arm[next.saturating_sub(1)];
    let b = arm[next.min(arm.len() - 1)];
    a.x + (b.x - a.x) * progress(a, b, at)
}
