//! Small vector controls built from the same device-independent primitives as the chart.

use urg_renderer::batch::Paint;

use crate::scene::{Rect, Scene, point};

#[derive(Clone, Copy)]
pub enum Icon {
    Pulse,
    Library,
    Heart,
    Search,
    Clear,
    Settings,
    Folder,
    Convert,
    Ring,
    Lines,
    Down,
    Play,
    Pause,
    Start,
    Left,
    Right,
    Loop,
    Bookmark,
    Sound,
    Full,
    Speed,
    Zoom,
    Keys,
    /// Three sliders, for the view options (D826).
    Sliders,
}

impl Scene {
    pub fn icon(&mut self, icon: Icon, x: f32, y: f32, width: f32, rgb: u32) {
        let k = width / 24.0;
        let paint = Paint::hex(rgb);
        let x = x - width * 0.5;
        let y = y - width * 0.5;
        let pos = |(a, b): (i32, i32)| point(x + a as f32 * k, y + b as f32 * k);
        let line = |scene: &mut Self, path: &[(i32, i32)], thickness: f32| {
            for pair in path.windows(2) {
                scene
                    .shapes
                    .line(pos(pair[0]), pos(pair[1]), f64::from(thickness * k), paint);
            }
        };
        let stroke = |scene: &mut Self, path: &[(i32, i32)]| line(scene, path, 2.0);
        let circle = |scene: &mut Self, center, r: f32| {
            scene
                .shapes
                .circle(pos(center), f64::from(r * k), paint.stroke(f64::from(2.0 * k)));
        };
        let arc = |scene: &mut Self, center, r: f32, angles| {
            scene
                .shapes
                .arc(pos(center), f64::from(r * k), angles, f64::from(1.9 * k), paint);
        };
        match icon {
            Icon::Heart => stroke(
                self,
                &[
                    (12, 21),
                    (3, 12),
                    (2, 8),
                    (4, 5),
                    (8, 4),
                    (12, 7),
                    (16, 4),
                    (20, 5),
                    (22, 8),
                    (21, 12),
                    (12, 21),
                ],
            ),
            Icon::Search => {
                circle(self, (10, 10), 6.8);
                stroke(self, &[(15, 15), (21, 21)]);
            }
            Icon::Clear => {
                stroke(self, &[(6, 6), (18, 18)]);
                stroke(self, &[(18, 6), (6, 18)]);
            }
            Icon::Pulse => line(
                self,
                &[(1, 13), (5, 13), (9, 4), (12, 20), (16, 7), (18, 13), (23, 13)],
                3.9,
            ),
            Icon::Library => {
                for a in [4, 9, 14] {
                    stroke(self, &[(a, 4), (a, 20)]);
                }
                stroke(self, &[(18, 5), (21, 19)]);
            }
            // A cog: eight square teeth standing on the rim, as the web player's icon draws it (D823).
            Icon::Settings => {
                circle(self, (12, 12), 7.0);
                circle(self, (12, 12), 3.0);
                let center = pos((12, 12));
                for i in 0..8 {
                    let angle = f64::from(i) * 45.0;
                    let start = center.turned(angle, f64::from(k * 7.0), 0.0);
                    let end = center.turned(angle, f64::from(k * 10.0), 0.0);
                    self.shapes.line(start, end, f64::from(k * 3.6), paint);
                }
            }
            Icon::Folder => {
                let r = Rect::new(x + 2.0 * k, y + 7.0 * k, 20.0 * k, 13.0 * k);
                self.panel(r, 3.0 * k, paint.stroke(f64::from(k * 2.0)));
                stroke(self, &[(3, 10), (3, 5), (4, 4), (10, 4), (13, 7)]);
            }
            Icon::Ring => {
                circle(self, (12, 12), 10.0);
                circle(self, (12, 12), 3.5);
                arc(self, (12, 12), 6.1, [190.0, 56.0]);
            }
            Icon::Lines => {
                stroke(self, &[(3, 19), (21, 19)]);
                line(self, &[(6, 6), (10, 6)], 4.0);
                line(self, &[(14, 13), (18, 13)], 4.0);
            }
            Icon::Convert => {
                stroke(self, &[(3, 8), (21, 8), (16, 3)]);
                stroke(self, &[(21, 16), (3, 16), (8, 21)]);
            }
            Icon::Down => stroke(self, &[(6, 9), (12, 15), (18, 9)]),
            Icon::Play => {
                for i in 0..=15 {
                    let t = i as f32 / 15.0;
                    let xx = x + (7.0 + 12.0 * t) * k;
                    let span = 7.5 * (1.0 - t);
                    self.line((xx, y + (12.0 - span) * k), (xx, y + (12.0 + span) * k), 2.7 * k, paint);
                }
            }
            Icon::Pause => {
                for a in [8, 16] {
                    line(self, &[(a, 5), (a, 19)], 4.7);
                }
            }
            Icon::Start => {
                stroke(self, &[(5, 5), (5, 19)]);
                stroke(self, &[(18, 5), (10, 12), (18, 19)]);
            }
            Icon::Left => stroke(self, &[(15, 5), (8, 12), (15, 19)]),
            Icon::Right => stroke(self, &[(9, 5), (16, 12), (9, 19)]),
            Icon::Loop => {
                stroke(self, &[(3, 12), (3, 8), (5, 6), (20, 6), (16, 2)]);
                stroke(self, &[(21, 12), (21, 16), (19, 18), (4, 18), (8, 22)]);
            }
            Icon::Bookmark => stroke(self, &[(6, 3), (18, 3), (18, 21), (12, 17), (6, 21), (6, 3)]),
            Icon::Sound => {
                stroke(self, &[(3, 9), (7, 9), (12, 5), (12, 19), (7, 15), (3, 15), (3, 9)]);
                arc(self, (12, 12), 5.0, [-40.0, 80.0]);
                arc(self, (12, 12), 9.0, [-45.0, 90.0]);
            }
            Icon::Full => {
                for a in [-1, 1] {
                    for b in [-1, 1] {
                        let corner = (12 + 9 * a, 12 + 9 * b);
                        stroke(self, &[(corner.0, 12 + 4 * b), corner, (12 + 4 * a, corner.1)]);
                    }
                }
            }
            Icon::Speed => {
                arc(self, (12, 14), 9.0, [155.0, 230.0]);
                stroke(self, &[(12, 14), (17, 9)]);
                self.disc(x + 12.0 * k, y + 14.0 * k, 2.0 * k, paint);
            }
            Icon::Zoom => {
                circle(self, (10, 10), 7.5);
                line(self, &[(15, 15), (21, 21)], 2.5);
                stroke(self, &[(10, 7), (10, 13)]);
                stroke(self, &[(7, 10), (13, 10)]);
            }
            Icon::Keys => {
                let r = Rect::new(x + 2.0 * k, y + 5.0 * k, 20.0 * k, 14.0 * k);
                self.panel(r, 2.5 * k, paint.stroke(f64::from(k * 2.0)));
                for row in [9.0, 12.0] {
                    for column in [6.0, 10.0, 14.0, 18.0] {
                        self.disc(x + column * k, y + row * k, 1.2 * k, paint);
                    }
                }
                stroke(self, &[(8, 15), (16, 15)]);
            }
            Icon::Sliders => {
                // Three upright tracks with a knob at a different height on each, as the web player draws it.
                for (column, knob) in [(5, 14), (12, 8), (19, 17)] {
                    stroke(self, &[(column, 3), (column, knob - 2)]);
                    stroke(self, &[(column, knob + 2), (column, 21)]);
                    let r = Rect::new(
                        x + (column as f32 - 2.0) * k,
                        y + (knob as f32 - 2.0) * k,
                        4.0 * k,
                        4.0 * k,
                    );
                    self.panel(r, 0.5 * k, paint.stroke(f64::from(2.0 * k)));
                }
            }
        }
    }
}
