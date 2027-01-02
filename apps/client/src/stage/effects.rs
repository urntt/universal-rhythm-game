//! Original hit feedback. All movement is a function of the event and its age, never the draw count.

use urg_library::local::Adjustment;
use urg_renderer::lines::DrawnEffect;
use urg_resources::mix::Part;
use urg_resources::mix::Slot;

use super::*;

impl Stage {
    /// A pair of short travelling arcs hugs the actual ring. Interior Touch zones instead fold
    /// four little brackets away from their centre, avoiding a second, misleading outer-key flash.
    pub(super) fn ring_burst(&mut self, space: Space, point: Point, progress: f64, color: Paint) {
        let strength = self.grade_style.feedback.factor(Adjustment::HitStrength);
        if strength == 0.0 {
            return;
        }
        let white = WHITE.fade(strength);
        let color = color.fade(strength);
        let size = self.impact_scale();
        let r = space.scale * size;
        let t = progress.clamp(0.0, 1.0);
        if self.custom_burst(point, r * 0.34, t, None, strength) {
            return;
        }
        let alpha = (1.0 - t).powf(1.4);
        let travel = 1.0 - (1.0 - t).powi(3);
        let dx = point.0 - space.center.0;
        let dy = point.1 - space.center.1;
        let distance = dx.hypot(dy);
        let flash = (1.0 - 2.6 * t).max(0.0);
        self.batch
            .circle(point, r * (0.17 - t * 0.06), color.fade(alpha * 0.52).glow());
        self.batch.circle(point, r * 0.043 * flash, white.fade(flash));
        // Only key hits land on the ring itself. Leave room for polar rounding.
        if (distance - space.scale).abs() < space.scale * 1e-6 {
            let angle = dy.atan2(dx).to_degrees();
            for side in [-1.0, 1.0] {
                let start = angle + side * (0.5 + 10.0 * travel) * size;
                let sweep = side * (1.7 + 7.4 * alpha) * size;
                let angles = [start, sweep];
                let radius = distance + r * 0.025 * travel;
                self.batch
                    .arc(space.center, radius, angles, r * 0.049, color.fade(0.24 * alpha));
                self.batch
                    .arc(space.center, radius, angles, r * 0.018, color.fade(alpha));
                if self.grade_style.feedback.particles == Some(false) {
                    continue;
                }
                let tip = space.center.turned(start + sweep, radius, 0.0);
                self.batch.circle(tip, r * 0.016 * (1.0 - t), white.fade(alpha));
                let offset = 0.05 + 0.09 * travel;
                let spark = point.turned(angle, side * r * offset, 0.0);
                self.batch.rect(
                    spark,
                    [r * 0.072 * alpha, r * 0.014],
                    angle,
                    r * 0.007,
                    white.fade(alpha),
                );
            }
        } else {
            for i in 0..4 {
                let angle = f64::from(i) * 90.0 + 45.0;
                let apex = point.turned(angle, r * (0.048 + 0.104 * travel), 0.0);
                for side in [-1.0, 1.0] {
                    let arm = r * (0.016 + 0.027 * alpha);
                    self.batch
                        .line(apex, apex.turned(angle, -arm, side * arm), r * 0.014, color.fade(alpha));
                }
            }
        }
    }

    /// Press and sustain remain visible even when the separate simulated finger trail is off.
    pub(super) fn sustain(&mut self, space: Space, point: Point, elapsed: f64, path: bool) {
        let strength = self.grade_style.feedback.factor(Adjustment::HitStrength);
        if strength == 0.0 {
            return;
        }
        let size = space.scale * self.impact_scale();
        let radius = size * if path { 0.056 } else { 0.080 };
        let color = (if path { SKY } else { GOLD }).fade(strength);
        let onset_time = 0.14 * self.grade_style.feedback.factor(Adjustment::HitDuration);
        let onset = (1.0 - elapsed / onset_time).clamp(0.0, 1.0);
        let turn = elapsed * 110.0;
        self.batch
            .circle(point, radius * (1.6 + onset), color.fade(0.28 + 0.32 * onset).glow());
        for start in [turn, turn + 180.0] {
            self.batch
                .arc(point, radius, [start, 86.0], size * 0.012, color.fade(0.92));
        }
        self.batch
            .circle(point, radius * (0.14 + 0.42 * onset), WHITE.fade(0.78 * strength));
    }

    /// Slender chips fan out from the impact and fall away. Repeated Hold particles are smaller
    /// than the release, keeping the judge line legible when multiple generations overlap.
    pub(super) fn falling_burst(&mut self, point: Point, radius: f64, effect: &DrawnEffect, paint: Paint) {
        let strength = self.grade_style.feedback.factor(Adjustment::HitStrength);
        if strength == 0.0 {
            return;
        }
        let radius = radius * self.impact_scale() * self.grade_style.feedback.factor(Adjustment::LineSize);
        if self.custom_burst(point, radius * 2.0, effect.progress, Some(effect), strength) {
            return;
        }
        let repeat = effect.phase == EffectPhase::Pulse;
        let radius = radius * if repeat { 0.67 } else { 1.0 };
        let t = effect.progress;
        let life = 1.0 - t;
        let travel = 1.0 - life.powi(3);
        let particles = self.grade_style.feedback.particles.unwrap_or(true);
        let flash = strength
            * if particles {
                (1.0 - t * 3.8).max(0.0)
            } else {
                life.powi(3)
            };
        let alpha = strength * life * if repeat { 0.70 } else { 1.0 };
        self.batch.circle(point, radius * 0.96, paint.fade(0.47 * flash).glow());
        let edge = radius * (0.18 + 0.33 * travel);
        self.batch.rect(
            point,
            [edge, edge],
            45.0 + effect.rotation,
            edge * 0.14,
            WHITE.fade(flash).stroke((radius * 0.045).max(0.8)),
        );
        if !particles {
            return;
        }
        let count = if repeat { 5 } else { 9 };
        let seed = (effect.id.0 % 37) as f64;
        for index in 0..count {
            let i = f64::from(index);
            let turn = effect.rotation + seed + i * 137.508;
            let spread = 0.54 + (i * 0.42 + seed * 0.61).fract() * 0.64;
            let distance = radius * (0.09 + spread * travel);
            let chip = point.turned(turn, distance, 0.0).offset(0.0, radius * t * (t - 0.6));
            let size = radius * (0.045 + 0.070 * (i * 0.62 + 0.34).fract()) * life.sqrt();
            let color = if index % 3 == 0 { WHITE } else { paint };
            if index % 3 == 1 {
                self.batch.circle(chip, size * 0.45, color.fade(alpha));
            } else {
                let angle = turn + 45.0 + t * (74.0 + i * 6.0);
                self.batch
                    .rect(chip, [size, size * 1.45], angle, size * 0.10, color.fade(alpha));
            }
        }
    }

    fn custom_burst(&mut self, point: Point, width: f64, t: f64, effect: Option<&DrawnEffect>, strength: f64) -> bool {
        let Some(sprite) = self.stamp(Slot::normal(Part::HitEffect)) else {
            return false;
        };
        let (sprite, rotate, hidden) =
            sprite.impact(t, effect.is_none_or(|e| e.is_perfect), effect.and_then(|e| e.tint));
        let turn = if rotate {
            effect.map_or(0.0, |e| e.rotation)
        } else {
            0.0
        };
        let alpha = strength * if t <= 0.5 { 1.0 - t * 0.6 } else { 1.4 * (1.0 - t) };
        sprite.draw(&mut self.batch, point, [width; 2], turn, alpha);
        if !hidden && self.grade_style.feedback.particles.unwrap_or(true) {
            let seed = effect.map_or(0.0, |e| (e.id.0 % 37) as f64);
            let side = width * 0.102 * (1.0 - t * 0.5);
            for i in 0..4 {
                let angle = seed + f64::from(i) * 92.5;
                let at = point.turned(angle, width * (0.12 + t * 0.68), 0.0);
                self.batch
                    .rect(at, [side; 2], angle + 110.0 * t, 0.0, sprite.ink().fade(alpha));
            }
        }
        true
    }
}
