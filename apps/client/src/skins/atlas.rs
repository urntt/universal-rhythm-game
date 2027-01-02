//! Decode the visible mix once, off the frame path. One atlas preserves ordering with vector shapes.

use std::collections::{BTreeMap, BTreeSet};
use std::io::Cursor;
use std::sync::Arc;

use image::{ImageReader, Limits, RgbaImage};
use urg_renderer::batch::{ATLAS_EDGE, Region};
use urg_resources::mix::{Mix, Part, Problem, Scope, Slot, Variant};
use urg_resources::pack::{Asset, Pack};
use urg_resources::phira::{Info, Tint};

#[cfg(test)]
mod tests;
mod usage;

pub use usage::LayerUsage;

/// Why an entire replacement could not be prepared. Keep using the previous composition.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum AtlasError {
    /// The selected images do not fit together on a supported texture.
    #[error("skin images do not fit in the texture atlas")]
    TooLarge,
}

/// End caps and behaviour of a custom Hold, in source pixels.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Stretch {
    /// Top cap.
    pub tail: u32,
    /// Bottom cap.
    pub head: u32,
    /// Keep the head once the line has reached it.
    pub keep_head: bool,
    /// Overlap half the end caps with the body.
    pub compact: bool,
    /// Tile the middle instead of stretching it.
    pub repeat: bool,
}

/// A prepared sprite with no references into temporary archive storage.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Sprite {
    /// Source conventions for layered images and individually positioned parts.
    pub format: urg_resources::pack::Format,
    /// The whole sheet for this sprite.
    pub region: Region,
    /// Horizontal and vertical frame count.
    pub grid: [u32; 2],
    /// Position of the anchor in the frame, from its upper-left corner.
    pub anchor: [f64; 2],
    /// Intrinsic scale, before any player multipliers.
    pub scale: f64,
    /// Multiplicative colour.
    pub tint: [u8; 3],
    /// Intrinsic opacity.
    pub opacity: f64,
    /// Stretch or tile a Hold using its own end caps.
    pub stretch: Option<Stretch>,
    /// Phira hit animation parameters, if applicable.
    pub impact: Option<Impact>,
}

/// Phira animation settings belong to the selected effect, not to the base pack.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Impact {
    /// Duration in real seconds.
    pub seconds: f64,
    /// Whether the effect rotates with its line.
    pub rotate: bool,
    /// Whether to multiply by the line colour.
    pub tinted: bool,
    /// Whether to hide secondary particles.
    pub hide_particles: bool,
    /// Perfect and Good colours in RGBA order.
    pub colors: [[u8; 4]; 2],
}

impl Sprite {
    fn prepare(slot: Slot, asset: &Asset, region: Region, pack: &Pack) -> Result<Self, Problem> {
        let look = &asset.look;
        let mut grid = [look.frames, 1];
        let mut impact = None;
        if slot.part == Part::HitEffect
            && let Some(info) = &pack.phira
        {
            // Reject unbounded lifetimes on this one slot, so a malformed file cannot retain
            // every hit in a long song. The rest of the pack remains usable.
            if info.hit_fx_duration > super::MAX_IMPACT_SECONDS {
                return Err(Problem::Invalid);
            }
            grid = info.hit_fx;
            impact = Some(Impact {
                seconds: info.hit_fx_duration,
                rotate: info.hit_fx_rotate,
                tinted: info.hit_fx_tinted,
                hide_particles: info.hide_particles,
                colors: [info.perfect_color(), info.good_color()]
                    .map(|tint| [tint.color.r, tint.color.g, tint.color.b, tint.alpha]),
            });
        }
        if grid[0] == 0 || grid[1] == 0 || grid[0] > region.width || grid[1] > region.height {
            return Err(Problem::Invalid);
        }
        let stretch = if slot.part == Part::Hold {
            Some(stretch(slot, asset, region.height, pack.phira.as_ref())?)
        } else {
            None
        };
        let base_ppu = if slot.part == Part::Ring { 115.0 } else { 200.0 };
        let scale = look.scale * (base_ppu / asset.pixels_per_unit.unwrap_or(base_ppu));
        if !scale.is_finite() || !(0.0..=urg_resources::urs::MAX_SCALE).contains(&scale) || scale == 0.0 {
            return Err(Problem::Invalid);
        }
        Ok(Self {
            format: pack.metadata.format,
            region,
            grid,
            anchor: look.anchor,
            scale,
            tint: look.tint.map_or([255; 3], |rgb| [rgb.r, rgb.g, rgb.b]),
            opacity: look.opacity,
            stretch,
            impact,
        })
    }

    /// A frame in row-major order. Leave non-divisible trailing pixels unused as Phira does.
    pub fn frame(self, index: u32) -> Region {
        let [columns, rows] = self.grid.map(|n| n.max(1));
        let width = self.region.width / columns;
        let height = self.region.height / rows;
        Region {
            x: self.region.x + index % columns * width,
            y: self.region.y + (index / columns) % rows * height,
            width,
            height,
        }
    }
}

fn stretch(slot: Slot, asset: &Asset, height: u32, info: Option<&Info>) -> Result<Stretch, Problem> {
    let result = if let Some(info) = info {
        let parts = info
            .hold_parts(height, slot.variant == Variant::Simultaneous)
            .map_err(|_| Problem::Invalid)?;
        Stretch {
            tail: parts.tail.end,
            head: height - parts.head.start,
            keep_head: info.hold_keep_head,
            compact: info.hold_compact,
            repeat: info.hold_repeat,
        }
    } else {
        let [tail, head] = asset.borders.map(|pixels| pixels.round() as u32);
        Stretch {
            tail,
            head,
            ..Stretch::default()
        }
    };
    // A zero-height middle cannot be tiled or stretched to a positive duration.
    if result.head.saturating_add(result.tail) >= height {
        return Err(Problem::Invalid);
    }
    Ok(result)
}

/// An immutable composition. Clones share pixel data so desktop uploads can reuse the same texture.
#[derive(Debug, Clone, Default)]
pub struct Skin {
    pixels: Option<Arc<RgbaImage>>,
    effect_size: Option<u16>,
    // A resource pack can customize a line without supplying any hit sprites.
    line_colors: [Option<Tint>; 2],
    /// Preference for lines with a chart image and a usable skin replacement.
    pub line_priority: urg_resources::skin::Prefer,
    /// Selected hit sounds and effective component priority.
    pub sounds: super::HitSounds,
    sprites: BTreeMap<Slot, Result<Sprite, Problem>>,
    installed: BTreeSet<String>,
    mix: Mix,
}

type Key<'a> = (&'a str, &'a str);

struct Input<'a> {
    bytes: &'a [u8],
    region: Region,
}

pub(super) fn reader(bytes: &[u8]) -> Result<ImageReader<Cursor<&[u8]>>, Problem> {
    let mut reader = ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .map_err(|_| Problem::Invalid)?;
    let mut limits = Limits::default();
    limits.max_image_width = Some(ATLAS_EDGE);
    limits.max_image_height = Some(ATLAS_EDGE);
    limits.max_alloc = Some(u64::from(ATLAS_EDGE).pow(2) * 8);
    reader.limits(limits);
    Ok(reader)
}

impl<'a> Input<'a> {
    fn new(bytes: &'a [u8]) -> Result<Self, Problem> {
        // Check dimensions before allocating or decoding the full image.
        let (width, height) = reader(bytes)?.into_dimensions().map_err(|_| Problem::Invalid)?;
        if width == 0 || height == 0 || width > ATLAS_EDGE || height > ATLAS_EDGE {
            return Err(Problem::Invalid);
        }
        Ok(Self {
            bytes,
            region: Region {
                x: 0,
                y: 0,
                width,
                height,
            },
        })
    }

    fn copy(&self, pixels: &mut RgbaImage) -> Result<(), Problem> {
        let image = reader(self.bytes)?.decode().map_err(|_| Problem::Invalid)?.into_rgba8();
        let region = self.region;
        if image.dimensions() != (region.width, region.height) {
            return Err(Problem::Invalid);
        }
        image::imageops::replace(pixels, &image, i64::from(region.x), i64::from(region.y));
        Ok(())
    }
}

fn prepare<'a>(
    id: &'a str,
    pack: &'a Pack,
    slot: Slot,
    inputs: &mut BTreeMap<Key<'a>, Result<Input<'a>, Problem>>,
) -> Result<(Key<'a>, Sprite), Problem> {
    let (asset, bytes) = pack.asset(slot)?;
    let path = asset.look.image.as_deref().ok_or(Problem::Invalid)?;
    let key = (id, path);
    let source = inputs
        .entry(key)
        .or_insert_with(|| Input::new(bytes))
        .as_ref()
        .map_err(|e| *e)?;
    Ok((key, Sprite::prepare(slot, asset, source.region, pack)?))
}

impl Skin {
    /// Multiplier on the active burst, including built-in geometry when its sprite is missing.
    pub fn effect_scale(&self) -> f64 {
        f64::from(self.effect_size.unwrap_or(100).clamp(25, 200)) / 100.0
    }

    pub(super) fn apply_profile(&mut self, profile: &super::Profile) {
        use urg_resources::skin::Component;
        self.sounds.prefer = profile.priority.for_component(Component::HitSounds);
        self.line_priority = profile.priority.for_component(Component::JudgementAreas);
        self.effect_size = Some(profile.effect_size);
        for (slot, sprite) in &mut self.sprites {
            let Ok(sprite) = sprite else { continue };
            let percent = match slot.part.component() {
                Component::Notes | Component::SpecialNotes => profile.note_size,
                _ => continue,
            };
            sprite.scale *= f64::from(percent.clamp(25, 200)) / 100.0;
        }
    }

    /// Decode the currently selected images. Each distinct source file is decoded once, even
    /// when multiple parts use it. A bad sprite never replaces an unrelated part.
    ///
    /// # Errors
    ///
    /// Returns [`AtlasError::TooLarge`] when a new composition cannot fit in the atlas.
    pub fn build(mix: &Mix, packs: &BTreeMap<String, Pack>) -> Result<Self, AtlasError> {
        let mut skin = Self {
            sounds: super::HitSounds::collect(mix, packs),
            line_colors: Self::LINE_COLORS.map(|slot| {
                let id = mix.selected(Scope::Variant(slot))?;
                let info = packs.get(id)?.phira.as_ref()?;
                if slot.variant == Variant::Perfect {
                    info.color_perfect
                } else {
                    info.color_good
                }
            }),
            mix: mix.clone(),
            installed: packs.keys().cloned().collect(),
            ..Self::default()
        };
        let mut inputs = BTreeMap::new();
        let mut pending = Vec::new();
        for (id, pack) in packs {
            for slot in pack.slots() {
                if slot.part.is_sound() || mix.selected(Scope::Variant(slot)) != Some(id.as_str()) {
                    continue;
                }
                match prepare(id, pack, slot, &mut inputs) {
                    Ok((key, sprite)) => pending.push((slot, key, sprite)),
                    Err(issue) => {
                        skin.sprites.insert(slot, Err(issue));
                    }
                }
            }
        }
        if pending.is_empty() {
            return Ok(skin);
        }
        let used: BTreeSet<_> = pending.iter().map(|(_, key, _)| *key).collect();
        let mut inputs: Vec<_> = inputs
            .into_iter()
            .filter_map(|(key, input)| input.ok().filter(|_| used.contains(&key)).map(|input| (key, input)))
            .collect();
        let (w, h) = place(inputs.iter_mut().map(|(_, input)| &mut input.region))?;
        let mut pixels = RgbaImage::new(w, h);
        let locations: BTreeMap<_, _> = inputs
            .into_iter()
            .map(|(key, input)| (key, input.copy(&mut pixels).map(|()| input.region)))
            .collect();
        for (slot, key, mut sprite) in pending {
            let ready = locations[&key].map(|region| {
                sprite.region = region;
                sprite
            });
            skin.sprites.insert(slot, ready);
        }
        if skin.sprites.values().any(Result::is_ok) {
            skin.pixels = Some(Arc::new(pixels));
        }
        Ok(skin)
    }

    /// Selected pixels or no texture when every sprite falls back.
    pub fn pixels(&self) -> Option<&Arc<RgbaImage>> {
        self.pixels.as_ref()
    }

    pub(super) const LINE_COLORS: [Slot; 2] = [
        Slot {
            part: Part::LineColor,
            variant: Variant::Perfect,
        },
        Slot {
            part: Part::LineColor,
            variant: Variant::Good,
        },
    ];

    pub(crate) const DEFAULT_COLORS: [Tint; 2] = [
        Tint::from_argb(urg_resources::phira::DEFAULT_PERFECT_COLOR),
        Tint::from_argb(urg_resources::phira::DEFAULT_GOOD_COLOR),
    ];

    /// Independently mixed AP and FC colors. An uninstalled pack falls back to Phira's own defaults.
    pub fn line_colors(&self) -> [Tint; 2] {
        [0, 1].map(|i| self.line_colors[i].unwrap_or(Self::DEFAULT_COLORS[i]))
    }

    pub(super) fn supplied_colors(&self) -> impl Iterator<Item = Slot> {
        Self::LINE_COLORS
            .into_iter()
            .zip(self.line_colors)
            .filter_map(|(slot, color)| color.map(|_| slot))
    }

    /// A missing held sprite can use the resting body. A generic URS label can stand
    /// in for a word, never for a Break's points or their highlight.
    pub fn replacement(&self, slot: Slot) -> Option<Slot> {
        let candidate = match (slot.part, slot.variant) {
            (Part::JudgementText, Variant::Perfect | Variant::CriticalPerfect) => Slot::normal(slot.part),
            _ => slot.resting()?,
        };
        (self.sprite(candidate).is_ok() && self.sprite(slot).is_err()).then_some(candidate)
    }

    /// The composed image for one exact slot. Missing variants never borrow an unrelated image.
    ///
    /// # Errors
    ///
    /// Reports absent, uninstalled, invalid or unsupported selections.
    pub fn sprite(&self, slot: Slot) -> Result<Sprite, Problem> {
        if let Some(sprite) = self.sprites.get(&slot) {
            return *sprite;
        }
        if self
            .mix
            .selected(Scope::Variant(slot))
            .is_some_and(|id| !self.installed.contains(id))
        {
            return Err(Problem::Uninstalled);
        }
        Err(Problem::Missing)
    }
}

// Tallest first keeps each row compact. Try increasingly wide shelves so a small pack does
// not allocate a full-size atlas, and fall back to the maximum width before rejecting a mix.
pub(super) fn place<'a>(regions: impl Iterator<Item = &'a mut Region>) -> Result<(u32, u32), AtlasError> {
    let mut regions: Vec<_> = regions.collect();
    regions.sort_by_key(|r| std::cmp::Reverse((r.height, r.width)));
    let widest = regions.iter().map(|r| r.width).max().unwrap_or(1);
    let mut width = widest.next_power_of_two();
    while width <= ATLAS_EDGE {
        let (mut x, mut y, mut line, mut used) = (0, 0, 0, 0);
        for region in &mut regions {
            if x + region.width > width {
                y += line;
                x = 0;
                line = 0;
            }
            region.x = x;
            region.y = y;
            x += region.width;
            used = used.max(x);
            line = line.max(region.height);
        }
        if y + line <= ATLAS_EDGE {
            return Ok((used, y + line));
        }
        width *= 2;
    }
    Err(AtlasError::TooLarge)
}
