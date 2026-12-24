use urg_gameplay::demo::Target;
use urg_gameplay::ring::Part;
use urg_playback::AutoFingers;
use urg_renderer::ring::{DrawnRingNote, RingPart, RingScene};
use urg_urc::geometry::{Path, Point as ChartPoint};
use urg_urc::ring::TapStyle;

use super::*;

/// Time from a ring judgment to the last visible particle, in real seconds.
const FLASH_SECONDS: f64 = 0.34;

impl Stage {
    pub(super) fn disc(&mut self, space: Space) {
        let Space { center, scale: r } = space;
        let batch = &mut self.batch;
        batch.circle(center, r * 1.24, VIOLET.fade(0.17).glow());
        batch.circle(center, r * 1.095, DARK.fade(0.40));
        batch.circle(center, r * 1.091, WHITE.fade(0.16).stroke(1.0));
        batch.circle(center, r * 1.006, WHITE.fade(0.74).stroke((r * 0.008).max(1.0)));
        batch.circle(center, r * 0.972, VIOLET.fade(0.26).stroke(1.0));
        for scale in [0.31, 0.6, 0.82] {
            batch.circle(center, r * scale, WHITE.fade(0.08).stroke(1.0));
        }
        for step in 0..96 {
            let a = f64::from(step) * 3.75;
            let major = step % 12 == 0;
            let inset = if major { 1.017 } else { 1.046 };
            let tint = WHITE.fade(if major { 0.78 } else { 0.24 });
            batch.line(
                center.turned(a, r * inset, 0.0),
                center.turned(a, r * 1.065, 0.0),
                1.3,
                tint,
            );
            if major {
                batch.line(
                    center.turned(a, r * 0.35, 0.0),
                    center.turned(a, r * 0.95, 0.0),
                    1.0,
                    WHITE.fade(0.08),
                );
                let point = center.turned(a + 22.5, r, 0.0);
                batch.circle(point, r * 0.076, DARK);
                batch.circle(point, r * 0.071, WHITE.fade(0.78).stroke((r * 0.007).max(1.0)));
                batch.circle(point, r * 0.041, VIOLET.fade(0.40));
                batch.circle(point, r * 0.015, WHITE);
                batch.rect(
                    center.turned(a + 22.5, r * 1.108, 0.0),
                    [r * 0.022, r * 0.13],
                    a + 22.5,
                    r,
                    tint,
                );
            }
        }
    }

    pub(super) fn ring_note(&mut self, space: Space, scene: &RingScene, note: &DrawnRingNote) {
        let turn = note.rotation;
        let point = space.place(note.x, note.y);
        let r = space.scale * 0.084 * note.scale;
        let color = if note.modifiers.is_mine {
            Paint::hex(0xff444c)
        } else if note.modifiers.is_break {
            ORANGE
        } else if note.is_each {
            GOLD
        } else {
            match note.part {
                RingPart::SlidePath { .. } | RingPart::SlideStar { .. } => SKY,
                RingPart::Tap {
                    style: TapStyle::Star | TapStyle::RotatingStar,
                    ..
                } => SKY,
                RingPart::Touch { .. } => MINT,
                _ => PINK,
            }
        }
        .fade(note.opacity);
        let batch = &mut self.batch;
        let white = WHITE.fade(note.opacity);
        let dark = DARK.fade(note.opacity);
        match note.part {
            RingPart::Tap { guide, .. } | RingPart::Hold { guide, .. } => {
                if let Some(radius) = guide.filter(|n| *n < 1.3) {
                    batch.circle(space.center, radius * space.scale, color.fade(0.26).stroke(1.1));
                }
            }
            _ => {}
        }
        match note.part {
            RingPart::SlidePath { track, passed, .. } => {
                for path in scene.slide_paths(note.id, track) {
                    rail(batch, space, path, passed, color);
                }
                return;
            }
            RingPart::Touch {
                spread,
                hold,
                has_border,
                ..
            } => {
                let arm = r * (0.72 + 1.8 * spread);
                for i in 0..4 {
                    let a = turn + f64::from(i) * 90.0;
                    let center = point.turned(a, 0.0, -arm);
                    batch.rect(center, [r * 1.15, r * 0.55], a, r * 0.18, dark);
                    batch.rect(center, [r * 1.00, r * 0.42], a, r * 0.15, color);
                    batch.rect(center, [r * 0.6, r * 0.12], a, r, white);
                }
                batch.circle(point, r * 0.28, color);
                if let Some(progress) = hold {
                    batch.circle(point, r * 1.25, white.fade(0.48).stroke(r * 0.08));
                    batch.arc(point, r * 1.25, [-90.0, progress * 360.0], r * 0.16, GOLD);
                } else if has_border {
                    batch.circle(point, r * 1.2, color.stroke(r * 0.06));
                }
            }
            RingPart::SlideStar { .. }
            | RingPart::Tap {
                style: TapStyle::Star | TapStyle::RotatingStar,
                ..
            } => {
                batch.circle(point, r * 1.9, color.glow());
                for (size, paint) in [(0.76, dark), (0.57, color), (0.26, white)] {
                    for arm in 0..5 {
                        let end = point.turned(turn + f64::from(arm) * 72.0, 0.0, -0.99 * r);
                        batch.line(point, end, size * r, paint);
                    }
                }
                batch.circle(point, r * 0.32, white);
            }
            RingPart::Tap { .. } | RingPart::Hold { .. } => {
                if let RingPart::Hold { tail_x, tail_y, .. } = note.part {
                    let tail = space.place(tail_x, tail_y);
                    batch.line(point, tail, 1.92 * r, dark);
                    batch.line(point, tail, 1.70 * r, color);
                    batch.line(point, tail, 1.05 * r, white.fade(0.82));
                    batch.line(point, tail, 0.62 * r, color);
                }
                batch.circle(point, r * 1.15, dark);
                batch.circle(point, r, color);
                batch.circle(point, r * 0.9, white.stroke(r * 0.14));
                batch.circle(point, r * 0.56, dark);
                batch.circle(point, r * 0.16, color);
            }
        }
        if note.modifiers.is_mine {
            for a in [45.0, -45.0] {
                batch.line(point.turned(a, -r, 0.0), point.turned(a, r, 0.0), r * 0.25, white);
            }
        }
        if note.modifiers.is_ex {
            batch.circle(point, r * 1.24, white.stroke(r * 0.08));
        }
    }

    pub(super) fn ring_contacts(
        &mut self,
        space: Space,
        player: &Player,
        at: f64,
        fingers: &AutoFingers,
        layers: Layers,
    ) {
        let rate = player.transport().rate();
        if layers.effects {
            let duration = FLASH_SECONDS * rate;
            for hit in player.view().demo().settled(at - duration, at) {
                let track = match hit.target {
                    Target::Ring {
                        part: Part::Path(index),
                        ..
                    } => Some(index),
                    _ => None,
                };
                for finger in fingers.at(hit.at) {
                    if finger.note == hit.id && finger.track == track {
                        let point = space.place(finger.point.x, finger.point.y);
                        self.flash(point, space.scale * 0.14, (at - hit.at) / duration, GOLD);
                    }
                }
                if self.batch.is_truncated() {
                    return;
                }
            }
        }
        if layers.contacts {
            for i in 1..=TRACE_SAMPLES {
                let fraction = i as f64 / TRACE_SAMPLES as f64;
                for finger in fingers.at(at - (1.0 - fraction) * TRAIL_SECONDS * rate) {
                    let point = space.place(finger.point.x, finger.point.y);
                    self.contact(point, space.scale * 0.084, fraction);
                }
            }
        }
    }
}

// Space the chevrons by arc length, independent of the number of vertices per curve. Walk each
// polyline once for all arrows, including the two additional paths of a fan.
fn rail(batch: &mut Batch, space: Space, path: &Path, passed: f64, color: Paint) {
    let length = path.length();
    if length <= 0.0 {
        return;
    }
    let count = (length / 0.115).ceil().clamp(1.0, 192.0);
    let mut index = (passed * count - 0.5).ceil().max(0.0);
    let mut walked = 0.0;
    let r = space.scale * 0.055;
    for pair in path.points.windows(2) {
        let [ChartPoint { x, y }, next] = [pair[0], pair[1]];
        let (dx, dy) = (next.x - x, next.y - y);
        let segment = dx.hypot(dy);
        if segment <= 0.0 {
            continue;
        }
        while index < count && (index + 0.5) * length / count <= walked + segment {
            let f = ((index + 0.5) * length / count - walked) / segment;
            let point = space.place(x + dx * f, y + dy * f);
            let turn = (-dy).atan2(dx).to_degrees();
            let tip = point.turned(turn, r * 0.5, 0.0);
            for side in [-1.0, 1.0] {
                let tail = point.turned(turn, -r * 0.44, side * r);
                batch.line(tail, tip, r * 0.51, color);
                batch.line(tail, tip, r * 0.16, WHITE.fade(0.68));
            }
            index += 1.0;
        }
        walked += segment;
    }
}
