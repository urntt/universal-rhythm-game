//! Atlas sprites use the same coordinates and draw order as their procedural counterparts.

use urg_renderer::batch::{Batch, Paint, Point, Region};
use urg_resources::mix::{Part, Slot, Variant};

use super::Stage;
use crate::skins::Sprite;

/// Horizontal URS strips have no frame rate in version 1. Use song time, including while seeking.
const STRIP_FPS: f64 = 12.0;
/// Bound the cost of a maliciously long hold or a skin with a one-pixel repeating middle.
const MAX_HOLD_TILES: u32 = 256;

pub(super) fn frame_at(seconds: f64) -> u32 {
    (seconds * STRIP_FPS) as u32
}

#[derive(Clone, Copy)]
pub(super) struct Stamp {
    source: Sprite,
    frame: Region,
}

#[derive(Default)]
pub(super) struct Touch {
    pub base: Option<Stamp>,
    pub point: Option<Stamp>,
    pub border: Option<Stamp>,
    pub corners: [Option<Stamp>; 4],
    shared: bool,
}

impl Touch {
    /// MajdataPlay's Touch and Touch Hold prefabs rotate a downward-facing image around
    /// the center. AstroDX instead supplies individual quadrants or a repeated Break/mine.
    pub fn corner(&self, side: usize, angle: f64) -> Option<(Stamp, f64)> {
        match self.corners[side] {
            Some(sprite) if sprite.is_majdata() => Some((sprite, angle + 180.0)),
            Some(sprite) => {
                let repeated = self.shared && sprite.source.format == urg_resources::pack::Format::AstroDx;
                let turn = if repeated { angle } else { 0.0 };
                Some((sprite, turn - 45.0))
            }
            None => self
                .base
                .map(|sprite| (sprite, if sprite.is_majdata() { angle + 180.0 } else { angle })),
        }
    }
}

pub(super) struct Hold {
    pub head: Point,
    pub end: Point,
    pub turn: f64,
    pub width: f64,
    pub has_head: bool,
    pub opacity: f64,
}

impl Stage {
    pub(super) fn grade_sprites(&self, award: crate::grades::Award) -> Option<(Stamp, Option<Stamp>)> {
        let (slot, overlay) = award.art()?;
        let base = self
            .stamp(slot)
            .or_else(|| self.stamp(self.skin.as_ref()?.replacement(slot)?))?;
        Some((base, overlay.and_then(|slot| self.stamp(slot))))
    }

    /// Original hit duration, in seconds, for the selected asset or the actual built-in fallback.
    pub fn original_impact(skin: Option<&crate::skins::Skin>, ring: bool) -> f64 {
        let default = if ring {
            super::ring::FLASH_SECONDS
        } else {
            urg_renderer::lines::HIT_EFFECT_DURATION
        };
        skin.and_then(|skin| skin.sprite(Slot::normal(Part::HitEffect)).ok())
            .and_then(|image| image.impact)
            .map_or(default, |impact| impact.seconds)
    }

    pub(super) fn impact_duration(&self, ring: bool) -> f64 {
        Self::original_impact(self.skin.as_deref(), ring)
            * self
                .grade_style
                .feedback
                .factor(urg_library::local::Adjustment::HitDuration)
    }

    pub(super) fn impact_scale(&self) -> f64 {
        self.skin.as_ref().map_or(1.0, |skin| skin.effect_scale())
    }

    pub(super) fn touch_images(&self, art: crate::skins::TouchArt) -> Touch {
        if self.skin.is_none() {
            return Touch::default();
        }
        let mut touch = Touch {
            base: self.stamp(art.base),
            point: self.stamp(art.point),
            ..Touch::default()
        };
        if let Some((corners, border)) = art.hold {
            touch.corners = corners.map(|slot| self.stamp(slot));
            touch.border = self.stamp(border);
            touch.shared = matches!(border.variant, Variant::Break | Variant::Mine);
        }
        touch
    }

    pub(super) fn stamp(&self, slot: Slot) -> Option<Stamp> {
        let source = self.skin.as_ref()?.sprite(slot).ok()?;
        Some(Stamp {
            source,
            frame: source.frame(self.skin_frame),
        })
    }
}

impl Stamp {
    pub(super) fn is_majdata(self) -> bool {
        self.source.format == urg_resources::pack::Format::Majdata
    }

    /// Select the frame from event age, never the number of display updates. This stays
    /// deterministic at arbitrary playback rates and after paused seeks and loops.
    pub(super) fn impact(mut self, progress: f64, perfect: bool, tint: Option<[u8; 3]>) -> (Self, bool, bool) {
        let [cols, rows] = self.source.grid;
        let last = cols * rows - 1;
        let index = ((progress * f64::from(last + 1)) as u32).min(last);
        self.frame = self.source.frame(index);
        let Some(info) = self.source.impact else {
            return (self.tinted(tint), false, true);
        };
        let [r, g, b, a] = info.colors[usize::from(!perfect)];
        if tint.is_none() && info.tinted {
            self.source.opacity *= f64::from(a) / 255.0;
        }
        let tint = tint.or(info.tinted.then_some([r, g, b]));
        (self.tinted(tint), info.rotate, info.hide_particles)
    }

    pub(super) fn ink(self) -> Paint {
        self.paint(1.0)
    }

    pub(super) fn tinted(mut self, tint: Option<[u8; 3]>) -> Self {
        if let Some(tint) = tint {
            for (channel, factor) in self.source.tint.iter_mut().zip(tint) {
                *channel = ((u16::from(*channel) * u16::from(factor) + 127) / 255) as u8;
            }
        }
        self
    }

    fn paint(self, opacity: f64) -> Paint {
        Paint::rgb(self.source.tint).fade(opacity * self.source.opacity)
    }

    /// Reference sizes are the rendered widths of a square image on the two axes. Respect
    /// non-uniform chart controls before applying the skin's own aspect ratio and multiplier.
    pub(super) fn draw(self, batch: &mut Batch, at: Point, reference: [f64; 2], turn: f64, opacity: f64) {
        let aspect = f64::from(self.frame.height) / f64::from(self.frame.width);
        let width = reference[0] * self.source.scale;
        let height = reference[1] * aspect * self.source.scale;
        let [u, v] = self.source.anchor;
        let center = at.turned(turn, width * (0.5 - u), height * (0.5 - v));
        batch.sprite(center, [width, height], turn, self.frame, self.paint(opacity));
    }

    /// Square or very tall replacements must not cover several neighbouring labels.
    pub(super) fn fit(self, batch: &mut Batch, at: Point, bounds: [f64; 2], opacity: f64) {
        let width = bounds[0].min(bounds[1] * f64::from(self.frame.width) / f64::from(self.frame.height));
        self.draw(batch, at, [width; 2], 0.0, opacity);
    }

    pub(super) fn fan_band(
        self,
        batch: &mut Batch,
        center: Point,
        radius: f64,
        turn: f64,
        fraction: f64,
        opacity: f64,
    ) {
        if self.is_majdata() {
            // Wifi strips use 100 pixels per unit at a radius of 4.8. They are mirrored
            // horizontally and drawn for key 1 (22.5 degrees clockwise from the top).
            let width = radius * f64::from(self.frame.width) / 480.0;
            self.draw(batch, center, [-width, width], turn - 112.5, opacity);
        } else {
            let width = radius * (0.15 + fraction * std::f64::consts::SQRT_2);
            self.draw(batch, center, [width; 2], turn - 90.0, opacity);
        }
    }

    pub(super) fn hold(self, batch: &mut Batch, hold: Hold) {
        let caps = self.source.stretch.unwrap_or_default();
        let image = self.frame;
        let width = hold.width * self.source.scale;
        if width <= 0.0 || !width.is_finite() {
            return;
        }
        let unit = width / f64::from(image.width);
        let paint = self.paint(hold.opacity);
        let dx = hold.end.0 - hold.head.0;
        let dy = hold.end.1 - hold.head.1;
        let height = dx.hypot(dy);
        let (sin, cos) = hold.turn.to_radians().sin_cos();
        let flip = if dx * sin - dy * cos < 0.0 { -1.0 } else { 1.0 };
        let mut strip = |start: u32, rows: u32, bottom: f64, length: f64| {
            if rows == 0 || length <= 0.0 {
                return;
            }
            let center = hold.head.turned(
                hold.turn,
                width * (0.5 - self.source.anchor[0]),
                -flip * (bottom + length * 0.5),
            );
            let region = Region {
                y: image.y + start,
                height: rows,
                ..image
            };
            batch.sprite(center, [width, flip * length], hold.turn, region, paint);
        };
        let body = image.height - caps.tail - caps.head;
        let tile = unit * f64::from(body);
        if caps.repeat && tile > 0.0 && height <= f64::from(MAX_HOLD_TILES) * tile {
            for i in 0..(height / tile).ceil() as u32 {
                let at = f64::from(i) * tile;
                let length = (height - at).min(tile);
                let rows = ((length / unit).round() as u32).clamp(1, body);
                // The tile starts at the bottom, so crop the top of the last copy at the tail.
                strip(caps.tail + body - rows, rows, at, length);
            }
        } else {
            strip(caps.tail, body, 0.0, height);
        }
        let overlap = if caps.compact { 0.5 } else { 0.0 };
        if hold.has_head || caps.keep_head {
            let length = f64::from(caps.head) * unit;
            strip(image.height - caps.head, caps.head, -length * (1.0 - overlap), length);
        }
        let length = f64::from(caps.tail) * unit;
        strip(0, caps.tail, height - length * overlap, length);
    }
}
