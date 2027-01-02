use urg_gameplay::ring::Part;
use urg_library::local::{Adjustment, SlideSpacing};
use urg_playback::AutoFingers;
use urg_renderer::ring::SlideSection;
use urg_renderer::ring::{DrawnEachLine, DrawnRingNote, DrawnTouchStack, RingPart, RingScene};
use urg_resources::mix::Part as Asset;
use urg_resources::mix::Slot;
use urg_urc::geometry::{Path, Point as ChartPoint};
use urg_urc::ring::TapStyle;

use super::*;

/// Time from a ring judgment to the last visible particle, in real seconds.
pub(super) const FLASH_SECONDS: f64 = 0.34;

/// The colors of a firework's rings and sparks, outermost first.
const RAINBOW: [[u8; 3]; 7] = [
    [255, 88, 120],
    [255, 160, 72],
    [255, 226, 92],
    [112, 236, 128],
    [84, 214, 255],
    [112, 140, 255],
    [196, 120, 255],
];

impl Stage {
    pub(super) fn disc(&mut self, space: Space) {
        let Space { center, scale: r } = space;
        if let Some(sprite) = self.stamp(Slot::normal(Asset::Ring)) {
            sprite.draw(&mut self.batch, center, [r * 2.2; 2], 0.0, 1.0);
            return;
        }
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

    /// A Touch's firework (D795): a wide glow that blooms over its whole life, rainbow rings that burst out in the
    /// first half second, and sparks that fly with them. Original artwork, after the shape and timing of the firework
    /// MajdataPlay draws, not its images.
    pub(super) fn firework(&mut self, point: Point, r: f64, progress: f64) {
        let p = progress.clamp(0.0, 1.0);
        let fade = (1.0 - p) * (1.0 - p);
        let batch = &mut self.batch;
        let bloom = r * (0.3 + 1.0 * (1.0 - (1.0 - p).powi(3)));
        batch.circle(
            point,
            bloom,
            Paint::rgb(RAINBOW[(p * 7.0) as usize % 7]).fade(0.3 * fade).glow(),
        );
        batch.circle(point, bloom * 0.45, WHITE.fade(0.35 * fade).glow());
        // The burst opens beyond the middle of the ring at once, spreads over the first 40% and keeps drifting
        // out while it fades, so it stays visible for its whole life as MajdataPlay's does (D799).
        let burst = (p / 0.4).min(1.0);
        let reach = r * (0.22 + 0.68 * (1.0 - (1.0 - burst).powi(3)) + 0.1 * p);
        let ring_fade = (1.0 - p).powf(1.3);
        for (i, color) in RAINBOW.iter().enumerate() {
            let radius = reach * (1.0 - i as f64 * 0.07);
            if radius > 0.0 {
                let paint = Paint::rgb(*color)
                    .fade(ring_fade * 0.85)
                    .stroke((r * 0.018 * (1.0 - p)).max(1.0));
                batch.circle(point, radius, paint);
            }
        }
        for i in 0..21 {
            let turn = f64::from(i) * (360.0 / 21.0) + p * 50.0;
            let far = reach * if i % 3 == 0 { 1.18 } else { 1.04 };
            let near = far - r * 0.16 * (1.0 - p);
            let color = Paint::rgb(RAINBOW[i as usize % 7]).fade(fade);
            batch.line(
                point.turned(turn, near, 0.0),
                point.turned(turn, far, 0.0),
                (r * 0.014 * (1.0 - p)).max(0.6),
                color,
            );
        }
    }

    /// An arc that joins two notes on one beat (D811), thicker as it moves out with them.
    pub(super) fn each_line(&mut self, space: Space, line: &DrawnEachLine) {
        let feedback = self.grade_style.feedback;
        if (line.hold_count != 0 && feedback.hold_size == Some(0))
            || (line.hold_count != 2 && feedback.tap_size == Some(0))
        {
            return;
        }
        let radius = space.scale * line.radius;
        let width = (space.scale * 0.022 * line.radius).max(1.0);
        // The batch measures angles clockwise from the right, the ring clockwise from the top.
        let angles = [line.from - 90.0, line.span];
        self.batch.arc(
            space.center,
            radius,
            angles,
            width * 2.2,
            GOLD.fade(0.22 * line.opacity).glow(),
        );
        self.batch
            .arc(space.center, radius, angles, width, GOLD.fade(0.9 * line.opacity));
    }

    /// Outlines around the front Touch of an area for the second and third Touch waiting behind it (D812), in their
    /// own colors, as MajdataPlay's touch borders show them.
    pub(super) fn touch_stack(&mut self, space: Space, stack: &DrawnTouchStack) {
        let center = space.place(stack.x, stack.y);
        // The same size as a Touch, whose corners meet at this distance from its center.
        let size = space.scale * 0.084 * 1.3 * self.grade_style.feedback.factor(Adjustment::TouchSize);
        if size == 0.0 {
            return;
        }
        for (index, (modifiers, is_each)) in stack.behind.iter().enumerate() {
            let is_each = *is_each && self.grade_style.feedback.highlights_multi();
            let paint = if modifiers.is_mine {
                MINE
            } else if modifiers.is_break {
                ORANGE
            } else if is_each {
                GOLD
            } else {
                MINT
            };
            // Clear of the Touch's own diamond, so the outline reads as a frame of its own.
            let reach = size * (1.85 + 0.35 * index as f64);
            let art = crate::skins::RingArt::new(Asset::TOUCH_LAYERS[index], *modifiers, is_each, false);
            if let Some(image) = self.stamp(art.base) {
                image.draw(&mut self.batch, center, [reach * 2.0; 2], 0.0, stack.opacity);
                continue;
            }
            let corners = [0.0, 90.0, 180.0, 270.0].map(|angle| center.turned(angle, reach, 0.0));
            let width = (size * 0.09).max(1.0);
            for side in 0..4 {
                let (a, b) = (corners[side], corners[(side + 1) % 4]);
                self.batch.line(a, b, width * 2.4, DARK.fade(0.5 * stack.opacity));
                self.batch.line(a, b, width, paint.fade(stack.opacity));
            }
        }
    }

    /// A retained action uses its falling skin slot but approaches the key with the ring's speed.
    pub(super) fn ring_gesture(
        &mut self,
        space: Space,
        note: &DrawnRingNote,
        kind: urg_urc::line::LineNoteKind,
        each: bool,
    ) {
        let center = space.place(note.x, note.y);
        let turn = note.rotation;
        let r = space.scale * 0.084 * note.scale * self.grade_style.feedback.factor(Adjustment::TapSize);
        if r == 0.0 {
            return;
        }
        if let Some(sprite) = self.stamp(crate::skins::line_slot(kind, each)) {
            sprite.draw(&mut self.batch, center, [2.6 * r; 2], turn, note.opacity);
            return;
        }
        let flick = kind == urg_urc::line::LineNoteKind::Flick;
        let paint = if flick { PINK } else { GOLD }.fade(note.opacity);
        let edge = if each { GOLD } else { DARK }.fade(note.opacity);
        let white = WHITE.fade(note.opacity);
        let bar = if flick { 0.45 } else { 0.30 };
        self.batch
            .rect(center, [2.64 * r, (bar + 0.24) * r], turn, 0.18 * r, edge);
        self.batch.rect(center, [2.36 * r, bar * r], turn, 0.11 * r, paint);
        self.batch
            .rect(center, [2.0 * r, bar * r * 0.46], turn, 0.05 * r, white);
        if flick {
            for y in [0.48, 0.94] {
                let tip = center.turned(turn, 0.0, -(y + 0.4) * r);
                for side in [-1.0, 1.0] {
                    let tail = center.turned(turn, side * r * 0.72, -y * r);
                    self.batch.line(tail, tip, r * 0.26, paint);
                    self.batch.line(tail, tip, r * 0.10, white);
                }
            }
        } else {
            self.batch.rect(center, [0.92 * r; 2], turn + 45.0, r * 0.14, paint);
            self.batch.rect(center, [0.55 * r; 2], turn + 45.0, r * 0.1, white);
        }
    }

    /// Draw one note of the ring. `shine` is how far through its flash a Break is, from 0 to 1 (D818).
    pub(super) fn ring_note(&mut self, space: Space, scene: &RingScene, note: &DrawnRingNote, shine: f64) {
        // The moving guide is a different part from the pressable head and from a star-shaped Tap.
        let visibility = self.grade_style.feedback;
        if matches!(note.part, RingPart::SlidePath { .. }) && !visibility.shows_track()
            || matches!(note.part, RingPart::SlideStar { .. }) && !visibility.shows_guide()
        {
            return;
        }
        let turn = note.rotation;
        let point = space.place(note.x, note.y);
        // Match MajdataPlay's TapDrop and SlideDrop. The arrow scale changes neither the
        // moving star nor the spacing of arrows along the rail. A star-shaped head is a Tap.
        let scale = match note.part {
            RingPart::Tap { .. } => visibility.factor(Adjustment::TapSize),
            RingPart::Hold { .. } => visibility.factor(Adjustment::HoldSize),
            RingPart::Touch { .. } => visibility.factor(Adjustment::TouchSize),
            RingPart::SlidePath { .. } => visibility.factor(Adjustment::SlideSize),
            RingPart::SlideStar { .. } => 1.0,
        };
        if scale == 0.0 {
            return;
        }
        let r = space.scale * 0.084 * note.scale * scale;
        let asset = match note.part {
            RingPart::Tap {
                style: TapStyle::Ring, ..
            } => Asset::Tap,
            RingPart::Tap { .. } | RingPart::SlideStar { .. } => Asset::Slide,
            RingPart::Hold { .. } => Asset::Hold,
            RingPart::SlidePath { .. } => Asset::SlidePath,
            RingPart::Touch { .. } => Asset::Touch,
        };
        let double = matches!(note.part, RingPart::Tap { .. }) && scene.is_double_star(note.id);
        let is_each = note.is_each && self.grade_style.feedback.highlights_multi();
        let art = crate::skins::RingArt::new(asset, note.modifiers, is_each, double);
        let ex = art.ex.and_then(|slot| self.stamp(slot));
        // MajdataPlay's EX image is a separate, tinted layer above the note (D856).
        // The ordinary, simultaneous or Break image underneath has its own source.
        let overlay = ex.filter(|stamp| stamp.is_majdata()).map(|stamp| {
            let tint = if note.modifiers.is_break || is_each {
                [255, 254, 119]
            } else if asset == Asset::Slide {
                [255; 3]
            } else {
                [255, 172, 225]
            };
            stamp.tinted(Some(tint))
        });
        let state = match note.part {
            RingPart::Hold {
                played: urg_renderer::Played::Holding,
                ..
            } => art.base.held(),
            RingPart::Hold {
                played: urg_renderer::Played::Missed,
                ..
            } => Some(Slot {
                part: asset,
                variant: urg_resources::mix::Variant::Released,
            }),
            _ => None,
        };
        let sprite = state
            .and_then(|slot| self.stamp(slot))
            .or_else(|| ex.filter(|stamp| !stamp.is_majdata()))
            .or_else(|| self.stamp(art.base));
        let draw_sprite = |batch: &mut Batch, sprite: sprites::Stamp| {
            if let RingPart::Hold { tail_x, tail_y, .. } = note.part {
                sprite.hold(
                    batch,
                    sprites::Hold {
                        head: point,
                        end: space.place(tail_x, tail_y),
                        turn,
                        width: r * 2.3,
                        has_head: true,
                        opacity: note.opacity,
                    },
                );
            } else {
                let width = r * if asset == Asset::Slide { 2.7 } else { 2.3 };
                sprite.draw(batch, point, [width; 2], turn, note.opacity);
            }
        };
        // A Break flashes as a whole, as MajdataPlay's Break material does; the rest of the notes keep their colors.
        let shine = if note.modifiers.is_break { shine } else { 0.0 };
        let color = if note.modifiers.is_mine {
            MINE
        } else if note.modifiers.is_break {
            ORANGE
        } else if is_each {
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
        .shine(shine)
        .fade(note.opacity);
        let batch = &mut self.batch;
        let white = WHITE.shine(shine).fade(note.opacity);
        let dark = DARK.shine(shine).fade(note.opacity);
        // A protected (EX) note glows behind its body, as MajdataPlay's EX effect does (D818).
        // Three bands of light outside the note, brightest next to it, read as a halo at any size.
        if note.modifiers.is_ex && overlay.is_none() && !matches!(note.part, RingPart::SlidePath { .. }) {
            let reach = if matches!(note.part, RingPart::Touch { .. }) {
                1.75
            } else {
                1.0
            };
            for (radius, opacity) in [(1.42, 0.62), (1.62, 0.34), (1.82, 0.14)] {
                let band = WHITE.fade(opacity * note.opacity).stroke(r * 0.24 * reach);
                batch.circle(point, r * radius * reach, band);
            }
        }
        match note.part {
            RingPart::Tap { guide, .. } | RingPart::Hold { guide, .. } => {
                if let Some(radius) = guide.filter(|n| *n < 1.3) {
                    batch.circle(space.center, radius * space.scale, color.fade(0.26).stroke(1.1));
                }
            }
            _ => {}
        }
        match (&note.part, sprite) {
            (&RingPart::SlidePath { track, passed, .. }, sprite) => {
                let mut paths = scene.slide_paths(note.id, track);
                let Some(main) = paths.next() else { return };
                let arrow = sprite.map(|image| (image, note.opacity));
                let rail = Rail {
                    space,
                    color,
                    sprite: arrow,
                    scale,
                };
                if let (Some(left), Some(right)) = (paths.next(), paths.next()) {
                    let paths = [main, left, right];
                    if self.skin.is_some() {
                        let bands = Asset::FAN_BANDS.map(|part| self.stamp(Slot { part, ..art.base }));
                        if bands.iter().any(Option::is_some) {
                            let fan = Fan {
                                bands,
                                scale,
                                arrow,
                                color,
                                opacity: note.opacity,
                            };
                            fan.draw(&mut self.batch, space, paths, passed);
                            return;
                        }
                    }
                    for path in paths {
                        rail.whole(&mut self.batch, path, passed);
                    }
                } else {
                    let sections = scene.slide_sections(note.id, track);
                    rail.draw(&mut self.batch, main, sections, passed, self.grade_style.slide_spacing);
                }
                return;
            }
            (
                &RingPart::Touch {
                    spread,
                    hold,
                    has_border,
                    ..
                },
                _,
            ) => {
                if has_border
                    && hold.is_none()
                    && let Some(arrival) = self.stamp(Slot::normal(Asset::TouchArrival))
                {
                    arrival.draw(
                        &mut self.batch,
                        point,
                        [r * 1.3 * 1.28 * MAJ_TOUCH_UNIT; 2],
                        0.0,
                        note.opacity,
                    );
                }
                // Four corners close in from the four sides and meet as a diamond at its time (D806). A Touch Hold
                // has a color for each corner and fills a ring as it is held; an EACH one has a gold outline.
                let colors = if hold.is_some() && !note.modifiers.is_break && !note.modifiers.is_mine {
                    HOLD_CORNERS.map(|paint| paint.fade(note.opacity))
                } else {
                    [color; 4]
                };
                let edge = if is_each { GOLD } else { DARK }.fade(note.opacity);
                // Upright in every area, as the user chose (D806).
                let images = self.touch_images(crate::skins::TouchArt::new(art.base, hold.is_some()));
                self.touch(
                    point,
                    r * 1.3,
                    spread * 1.3,
                    colors,
                    edge,
                    hold.filter(|_| has_border),
                    note.opacity,
                    images,
                );
                if let RingPart::Touch { firework: true, .. } = note.part {
                    self.firework_mark(point, r * 1.3, note.opacity);
                }
            }
            (_, Some(sprite)) => draw_sprite(batch, sprite),
            (
                RingPart::SlideStar { .. }
                | RingPart::Tap {
                    style: TapStyle::Star | TapStyle::RotatingStar,
                    ..
                },
                None,
            ) => {
                // A solid five-pointed star with a white edge inside a dark outline, as the user chose (D825).
                batch.circle(point, r * 1.9, color.glow());
                batch.star(point, r * 1.36, turn, dark);
                batch.star(point, r * 1.2, turn, color);
                batch.star(point, r * 1.2, turn, white.stroke(r * 0.16));
                if double {
                    batch.star(point, r * 0.72, turn + 36.0, dark);
                    batch.star(point, r * 0.55, turn + 36.0, white);
                }
                if let RingPart::Tap {
                    style: TapStyle::RotatingStar,
                    ..
                } = note.part
                {
                    spin_mark(batch, point, r, turn, white, dark);
                }
            }
            (RingPart::Tap { .. } | RingPart::Hold { .. }, None) => {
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
        if let Some(layer) = overlay {
            draw_sprite(&mut self.batch, layer);
        } else if note.modifiers.is_ex && !matches!(note.part, RingPart::SlidePath { .. } | RingPart::Touch { .. }) {
            self.batch.circle(point, r * 1.24, white.stroke(r * 0.08));
        }
    }

    /// The middle of a Touch that sets off a firework (D828): a ring of the firework's own colors in place of the
    /// white dot, so it can be told from a plain Touch before it is hit.
    pub(super) fn firework_mark(&mut self, center: Point, size: f64, opacity: f64) {
        self.batch.circle(center, size * 0.42, DARK.fade(opacity));
        let sweep = 360.0 / RAINBOW.len() as f64;
        for (index, color) in RAINBOW.into_iter().enumerate() {
            let start = index as f64 * sweep;
            let paint = Paint::rgb(color).fade(opacity);
            self.batch.arc(center, size * 0.27, [start, sweep], size * 0.2, paint);
        }
        self.batch.circle(center, size * 0.1, WHITE.fade(opacity));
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
            let duration = self.impact_duration(true) * rate;
            for (finger, elapsed) in fingers.sustained(at) {
                let point = space.place(finger.point.x, finger.point.y);
                self.sustain(space, point, elapsed / rate, finger.track.is_some());
                if self.batch.is_truncated() {
                    return;
                }
            }
            for hit in player.view().ring_marks().between(at - duration, at) {
                if hit.is_press {
                    continue;
                }
                let position = hit.landing.point();
                let point = space.place(position.x, position.y);
                let paint = if matches!(hit.part, Part::Path(_)) { SKY } else { GOLD };
                self.ring_burst(space, point, (at - hit.at) / duration, paint);
                if self.batch.is_truncated() {
                    return;
                }
            }
        }
        if layers.contacts {
            for i in 1..=TRACE_SAMPLES {
                let fraction = i as f64 / TRACE_SAMPLES as f64;
                let time = at - (1.0 - fraction) * TRAIL_SECONDS * rate;
                for finger in player.view().gestures.contacts(fingers, time) {
                    let point = space.place(finger.point.x, finger.point.y);
                    self.contact(point, space.scale * 0.084, fraction);
                }
            }
        }
    }
}

struct Fan {
    bands: [Option<sprites::Stamp>; Asset::FAN_BANDS.len()],
    scale: f64,
    arrow: Option<(sprites::Stamp, f64)>,
    color: Paint,
    opacity: f64,
}

impl Fan {
    // Approximate projections of MajdataPlay's Wifi strip centers along the diameter,
    // normalized to URG's key positions. Spacing increases as the fan widens.
    const CENTERS: [f64; Asset::FAN_BANDS.len()] = [
        0.062, 0.118, 0.181, 0.252, 0.320, 0.406, 0.488, 0.570, 0.650, 0.732, 0.825,
    ];

    fn draw(self, batch: &mut Batch, space: Space, paths: [&Path; 3], passed: f64) {
        let ends = paths.map(|path| {
            let a = path.point_at(0.0);
            let b = path.point_at(1.0);
            let delta = (b.x - a.x, b.y - a.y);
            let turn = (-delta.1).atan2(delta.0).to_degrees();
            (a, delta, turn)
        });
        for (fraction, band) in Self::CENTERS.into_iter().zip(self.bands) {
            if fraction < passed {
                continue;
            }
            let place =
                |(a, (dx, dy), _): (ChartPoint, (f64, f64), f64)| space.place(a.x + dx * fraction, a.y + dy * fraction);
            if let Some(band) = band {
                let main = ends[0];
                band.fan_band(
                    batch,
                    place(main),
                    space.scale * self.scale,
                    main.2,
                    fraction,
                    self.opacity,
                );
            } else {
                // Replace only this missing band. The three arrows stay aligned with the
                // moving stars and disappear together as the player passes this row.
                for end in ends {
                    arrow(
                        batch,
                        place(end),
                        end.2,
                        space.scale * 0.055 * self.scale,
                        self.color,
                        self.arrow,
                    );
                }
            }
        }
    }
}

fn arrow(batch: &mut Batch, point: Point, turn: f64, r: f64, color: Paint, sprite: Option<(sprites::Stamp, f64)>) {
    if let Some((sprite, opacity)) = sprite {
        sprite.draw(batch, point, [r * 2.0; 2], turn, opacity);
        return;
    }
    let tip = point.turned(turn, r * 0.5, 0.0);
    for side in [-1.0, 1.0] {
        let tail = point.turned(turn, -r * 0.44, side * r);
        batch.line(tail, tip, r * 0.51, color);
        batch.line(tail, tip, r * 0.16, WHITE.fade(0.68));
    }
}

// Space the arrows by arc length. A joint on a chained Slide is not an interior vertex of
// a sampled curve. Only the former can reset spacing or gain an extra arrow (D891).
#[derive(Clone, Copy)]
struct Rail {
    space: Space,
    color: Paint,
    sprite: Option<(sprites::Stamp, f64)>,
    scale: f64,
}

impl Rail {
    const GAP: f64 = 0.115;
    const LIMIT: f64 = 192.0;

    fn whole(&self, batch: &mut Batch, path: &Path, passed: f64) {
        self.section(batch, &path.points, path.length(), passed, false);
    }

    fn draw(&self, batch: &mut Batch, path: &Path, sections: &[SlideSection], passed: f64, spacing: SlideSpacing) {
        if sections.is_empty() || spacing == SlideSpacing::Continuous {
            self.whole(batch, path, passed);
            return;
        }
        let fill = |part: &SlideSection| spacing == SlideSpacing::ArcFill && part.arc_joint;
        let mut length = 0.0;
        let mut arrows = 0.0;
        for part in sections {
            length += part.length;
            arrows += (part.length / Self::GAP).ceil() + f64::from(fill(part));
        }
        // Bound the whole track before clipping passed arrows, so the visible tail never
        // shifts when a dense chain falls back to one uniformly spaced path.
        if arrows > Self::LIMIT {
            self.whole(batch, path, passed);
            return;
        }
        let mut distance = passed * length;
        let mut first = 0;
        for part in sections {
            if part.length > 0.0 && distance <= part.length + 32.0 * f64::EPSILON * length {
                let points = &path.points[first..=part.end];
                self.section(batch, points, part.length, distance.max(0.0) / part.length, fill(part));
            }
            distance -= part.length;
            first = part.end;
        }
    }

    fn section(&self, batch: &mut Batch, points: &[ChartPoint], length: f64, passed: f64, fill: bool) {
        if !length.is_finite() || length <= 0.0 {
            return;
        }
        // Keep one step clear of each endpoint. Only an arc joint may use the end itself.
        // Accumulated arc lengths differ by a few ulps between native and Wasm math libraries.
        let tolerance = 32.0 * f64::EPSILON * points.len() as f64;
        let steps = (length / Self::GAP - tolerance).ceil().clamp(1.0, Self::LIMIT) + 1.0;
        let count = steps - 1.0 + f64::from(fill);
        let mut index = (passed * steps - tolerance).ceil().max(1.0);
        let mut walked = 0.0;
        let Self {
            space,
            color,
            sprite,
            scale,
        } = *self;
        let r = space.scale * 0.055 * scale;
        for (i, pair) in points.windows(2).enumerate() {
            let [ChartPoint { x, y }, next] = [pair[0], pair[1]];
            let (dx, dy) = (next.x - x, next.y - y);
            let segment = dx.hypot(dy);
            if segment <= 0.0 {
                continue;
            }
            while index <= count {
                let target = index * length / steps;
                let remaining = walked + segment - target;
                if remaining < -tolerance * length {
                    break;
                }
                let mut direction = (dx, dy);
                let point = if remaining <= tolerance * length {
                    // At a vertex use the angular bisector, independent of the lengths of the neighboring
                    // segments. A U-turn has no unique bisector, so retain the incoming direction.
                    if let Some(after) = points[i + 2..].iter().find(|&&p| p != next) {
                        let outgoing = (after.x - next.x).hypot(after.y - next.y);
                        let tx = dx / segment + (after.x - next.x) / outgoing;
                        let ty = dy / segment + (after.y - next.y) / outgoing;
                        if tx.hypot(ty) > tolerance {
                            direction = (tx, ty);
                        }
                    }
                    space.place(next.x, next.y)
                } else {
                    let f = (target - walked) / segment;
                    space.place(x + dx * f, y + dy * f)
                };
                let turn = (-direction.1).atan2(direction.0).to_degrees();
                arrow(batch, point, turn, r, color, sprite);
                index += 1.0;
            }
            walked += segment;
        }
    }
}

/// Two curved arrows around a star that turns as it falls (D828), turning with it, so that a rotating star Tap is
/// told from a plain one even before it starts to turn.
fn spin_mark(batch: &mut Batch, center: Point, r: f64, turn: f64, white: Paint, dark: Paint) {
    let radius = r * 1.62;
    for half in [0.0, 180.0] {
        let start = turn + half + 20.0;
        let sweep = 110.0;
        for (paint, width) in [(dark, r * 0.3), (white, r * 0.15)] {
            batch.arc(center, radius, [start, sweep], width, paint);
            // The head points the way the star turns, clockwise.
            let tip = center.turned(start + sweep + 14.0, radius, 0.0);
            for side in [-1.0, 1.0] {
                let back = center.turned(start + sweep - 4.0, radius + side * r * 0.36, 0.0);
                batch.line(back, tip, width, paint);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use urg_renderer::batch::STRIDE;

    use super::*;

    fn corner(last: ChartPoint) -> Batch {
        let mut batch = Batch::default();
        let mid = ChartPoint { x: 0.17, y: 0.0 };
        let path = Path {
            points: vec![ChartPoint::CENTER, mid, mid, last],
            approximate: false,
        };
        let space = Space {
            center: Point(200.0, 200.0),
            scale: 100.0,
        };
        Rail {
            space,
            color: SKY,
            sprite: None,
            scale: 1.0,
        }
        .whole(&mut batch, &path, 0.0);
        batch
    }

    #[test]
    fn an_arrow_at_a_corner_bisects_both_segments_despite_rounding_and_repeated_points() {
        let first = corner(ChartPoint {
            x: 0.17,
            y: 0.17 + 1e-15,
        });
        let second = corner(ChartPoint {
            x: 0.17,
            y: 0.17 - 1e-15,
        });
        assert_eq!(first.instances(), 12);
        let a = &first.data()[4 * STRIDE..8 * STRIDE];
        let b = &second.data()[4 * STRIDE..8 * STRIDE];
        assert!(a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-5));
        // The two wing directions add to the bisector of east and north, even in screen coordinates.
        let (x, y) = (a[2] + a[2 * STRIDE + 2], a[3] + a[2 * STRIDE + 3]);
        assert!(x > 0.0 && (x + y).abs() < 1e-5);
        let reverse = corner(ChartPoint::CENTER);
        assert_eq!(reverse.instances(), 12);
        assert!(reverse.data().iter().all(|n| n.is_finite()));
    }
}
