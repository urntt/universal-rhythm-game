//! A map of URG touch areas. The idle outlines are part of the cached ring layer.
//! Highlight the current contacts, independently of the older samples in the trail.

use std::collections::BTreeSet;
use std::sync::LazyLock;

use urg_library::local::{Adjustment, AreaFeedback, SensorStyle, TouchRadius};
use urg_playback::Finger;
use urg_urc::geometry::{Point as RingPoint, touch_area_at, touch_outline, touch_position};
use urg_urc::ring::{TouchArea, TouchGroup};

use super::{Paint, Point, Space, Stage};

const IDLE: Paint = Paint::hex(0xff6384);
const PRESSED: Paint = Paint::hex(0x53ffb4);

struct Region {
    center: RingPoint,
    outline: Vec<RingPoint>,
}

struct Panel {
    regions: Vec<Region>,
    edges: Vec<[RingPoint; 2]>,
}

static PANEL: LazyLock<Panel> = LazyLock::new(|| {
    let mut regions = Vec::new();
    let mut edges = Vec::new();
    let mut seen = BTreeSet::new();
    // Neighboring outlines use the same segment in opposite directions. Match vertices across
    // rotations (including the 360-degree seam) so each idle edge is blended exactly once.
    let vertex = |p: RingPoint| [(p.x * 1e9).round() as i64, (p.y * 1e9).round() as i64];
    for area in TouchArea::all() {
        let outline = touch_outline(area);
        for pair in outline.windows(2) {
            let (a, b) = (pair[0], pair[1]);
            if !seen.contains(&(vertex(b), vertex(a))) {
                seen.insert((vertex(a), vertex(b)));
                edges.push([a, b]);
            }
        }
        regions.push(Region {
            center: touch_position(area),
            outline,
        });
    }
    Panel { regions, edges }
});

impl Stage {
    pub(super) fn touch_boundaries(&mut self, space: Space) {
        if self.grade_style.sensor_style != SensorStyle::Outline {
            return;
        }
        let color = IDLE.fade(self.grade_style.feedback.factor(Adjustment::SensorOpacity));
        let width = (space.scale * 0.005).clamp(1.0, 3.0);
        for &[a, b] in &PANEL.edges {
            self.batch.line(screen(space, a), screen(space, b), width, color);
        }
        for region in &PANEL.regions {
            self.batch
                .circle(screen(space, region.center), (space.scale * 0.012).max(1.0), color);
        }
    }

    pub(super) fn area_feedback(
        &mut self,
        space: Space,
        player: &crate::Player,
        fingers: &urg_playback::AutoFingers,
        at: f64,
    ) {
        let mode = self.grade_style.area_feedback;
        let strength = self.grade_style.feedback.factor(Adjustment::HitStrength);
        if mode == AreaFeedback::Off || strength <= 0.0 || !at.is_finite() {
            return;
        }
        let duration = 0.21 * player.transport().rate() * self.grade_style.feedback.factor(Adjustment::HitDuration);
        let down = player.view().area_presses(fingers);
        for area in TouchArea::all() {
            let outer = area.group() == TouchGroup::A;
            if area.group() == TouchGroup::D
                || (mode == AreaFeedback::Outer && !outer)
                || (mode == AreaFeedback::Inner && outer)
            {
                continue;
            }
            let events = &down[area.ordinal()];
            let n = events.partition_point(|&t| t <= at);
            if n == 0 || at - events[n - 1] >= duration {
                continue;
            }
            let t = (at - events[n - 1]) / duration;
            let opacity = strength * (1.0 - t).powi(2);
            let pulse = Paint::hex(0x69ffdc).fade(opacity);
            let r = space.scale;
            let p = touch_position(area);
            if outer {
                let angle = (-p.y).atan2(p.x).to_degrees();
                let spread = 9.0 + 11.0 * (1.0 - (1.0 - t).powi(3));
                let center = space.center.turned(angle, r * 1.045, 0.0);
                self.batch.circle(center, r * 0.20, pulse.fade(0.64).glow());
                self.batch.arc(
                    space.center,
                    r * 1.078,
                    [angle - spread, 2.0 * spread],
                    r * 0.016,
                    pulse,
                );
            } else {
                let center = screen(space, p);
                self.batch.circle(center, r * 0.22, pulse.fade(0.6).glow());
                self.batch
                    .circle(center, r * (0.095 + 0.085 * t), pulse.stroke((r * 0.01).max(1.0)));
            }
        }
    }

    pub(super) fn contact_radii(&mut self, space: Space, contacts: &[Finger]) {
        let mode = self.grade_style.touch_radius;
        if mode == TouchRadius::Off {
            return;
        }
        let width = (space.scale * 0.005).clamp(1.0, 3.0);
        let radii = self.grade_style.feedback.contact_radii();
        let radius = space.scale * radii.base();
        let edge = Paint::hex(0xffffff).fade(0.95);
        let shadow = Paint::hex(0x100c29).fade(0.87);
        for finger in contacts {
            let center = screen(space, finger.point);
            if radius > 0.0 {
                self.batch.circle(center, radius + width, shadow.stroke(width * 3.0));
                self.batch.circle(center, radius, edge.stroke(width));
            }
            self.batch.circle(center, width * 2.1, shadow);
            self.batch.circle(center, width * 1.35, edge);
            if mode == TouchRadius::All {
                let area = touch_area_at(finger.point);
                let mut drawn = [0.0; 5];
                for (group, reach) in radii.reaches() {
                    if reach > radii.base() && !drawn.contains(&reach) {
                        drawn[group as usize] = reach;
                        self.batch
                            .circle(center, space.scale * reach, edge.fade(0.45).stroke(width));
                    }
                }
                radii.visit(finger.point, |sample, touched, extended| {
                    if sample == finger.point {
                        return;
                    }
                    if extended {
                        self.batch
                            .circle(screen(space, sample), width * 0.8, Paint::hex(0x94c9ff));
                        return;
                    }
                    let point = screen(space, sample);
                    let paint = if touched == area { PRESSED } else { Paint::hex(0xffc766) };
                    self.batch.circle(point, width * 1.95, shadow);
                    self.batch.circle(point, width * 1.25, paint);
                });
            }
            if self.batch.is_truncated() {
                break;
            }
        }
    }

    pub(super) fn touch_highlights(&mut self, space: Space, contacts: &[Finger]) {
        let opacity = self.grade_style.feedback.factor(Adjustment::SensorOpacity);
        let mut lit = [false; TouchArea::COUNT];
        let radii = self.grade_style.feedback.contact_radii();
        for finger in contacts {
            radii.visit(finger.point, |_, area, _| lit[area.ordinal()] = true);
        }
        let style = self.grade_style.sensor_style;
        if style != SensorStyle::Outline {
            // Paint each area exactly once. Adding the pressed tint on top of the idle tint
            // would change both the hue and the opacity, especially in Classic.
            for (region, active) in PANEL.regions.iter().zip(lit) {
                let fill = match style {
                    SensorStyle::Brightness => Paint::hex(0).fade(opacity * if active { 2.0 } else { 0.5 }),
                    SensorStyle::Classic => Paint::hex(if active { 0x5d0d06 } else { 0x000d69 }).fade(opacity),
                    SensorStyle::Outline => continue,
                };
                let center = screen(space, region.center);
                for pair in region.outline.windows(2) {
                    self.batch
                        .triangle(center, screen(space, pair[0]), screen(space, pair[1]), fill);
                }
            }
        }
        let pressed = match style {
            SensorStyle::Outline => PRESSED,
            SensorStyle::Brightness => Paint::hex(0xffffff),
            SensorStyle::Classic => Paint::hex(0xff8d83),
        };
        for (region, active) in PANEL.regions.iter().zip(lit) {
            if !active {
                continue;
            }
            let center = screen(space, region.center);
            let width = (space.scale * 0.011).clamp(1.5, 6.0);
            let accent = pressed.fade(opacity * 3.0);
            for pair in region.outline.windows(2) {
                self.batch
                    .line(screen(space, pair[0]), screen(space, pair[1]), width, accent);
            }
            // Size and shape distinguish pressed sensors even without color.
            self.batch
                .circle(center, space.scale * 0.13, pressed.fade(opacity * 2.4).glow());
            self.batch.circle(center, space.scale * 0.048, accent.stroke(width));
            self.batch
                .circle(center, space.scale * 0.021, pressed.fade(opacity * 4.0));
        }
    }
}

fn screen(space: Space, p: RingPoint) -> Point {
    space.place(p.x, p.y)
}
