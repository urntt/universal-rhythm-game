//! A map of URG touch areas. The idle outlines are part of the cached ring layer.
//! Highlight the current contacts, independently of the older samples in the trail.

use std::collections::BTreeSet;
use std::sync::LazyLock;

use urg_gameplay::ring::touch::{FINGER_RADIUS, contact_samples};
use urg_library::local::{Adjustment, SensorStyle, TouchRadius};
use urg_playback::Finger;
use urg_urc::geometry::{Point as RingPoint, touch_area_at, touch_outline, touch_position};
use urg_urc::ring::TouchArea;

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

    pub(super) fn contact_radii(&mut self, space: Space, contacts: &[Finger]) {
        let mode = self.grade_style.touch_radius;
        if mode == TouchRadius::Off {
            return;
        }
        let width = (space.scale * 0.005).clamp(1.0, 3.0);
        let radius = space.scale * FINGER_RADIUS;
        let edge = Paint::hex(0xffffff).fade(0.95);
        let shadow = Paint::hex(0x100c29).fade(0.87);
        for finger in contacts {
            let center = screen(space, finger.point);
            self.batch.circle(center, radius + width, shadow.stroke(width * 3.0));
            self.batch.circle(center, radius, edge.stroke(width));
            self.batch.circle(center, width * 2.1, shadow);
            self.batch.circle(center, width * 1.35, edge);
            if mode == TouchRadius::All {
                let area = touch_area_at(finger.point);
                for sample in contact_samples(finger.point, FINGER_RADIUS).skip(1) {
                    let point = screen(space, sample);
                    let paint = if touch_area_at(sample) == area {
                        PRESSED
                    } else {
                        Paint::hex(0xffc766)
                    };
                    self.batch.circle(point, width * 1.95, shadow);
                    self.batch.circle(point, width * 1.25, paint);
                }
            }
            if self.batch.is_truncated() {
                break;
            }
        }
    }

    pub(super) fn touch_highlights(&mut self, space: Space, contacts: &[Finger]) {
        let opacity = self.grade_style.feedback.factor(Adjustment::SensorOpacity);
        let mut lit = [false; TouchArea::COUNT];
        for finger in contacts {
            for point in contact_samples(finger.point, FINGER_RADIUS) {
                lit[touch_area_at(point).ordinal()] = true;
            }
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
