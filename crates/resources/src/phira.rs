//! Phira resource packs (D192), the first step of VISION's cross-format skin conversion: reading a pack's
//! `info.yml`, finding which skin components its files provide, and the geometry a host needs to draw its hold
//! notes and hit effect.
//!
//! The keys and defaults follow Phira's own respack documentation. `hitFx` is the hit effect's frame grid as
//! columns and rows, `holdAtlas` the heights in pixels of the tail (top) and head (bottom) of `hold.png`, and
//! `holdAtlasMH` the same for `hold_mh.png`, the image for holds that share their time with another note. Colours
//! are `0xAARRGGBB`. Unknown keys are ignored, so a pack written for a newer Phira still opens. The name, author and
//! description are left empty when a pack leaves them out; only the geometry is needed to draw the pack.
//!
//! ```
//! use urg_resources::phira::{Info, Tint, provides};
//! use urg_resources::skin::Component;
//!
//! let info = Info::parse(b"name: Demo\nhitFx: [5, 6]\nholdAtlas: [50, 50]\nholdAtlasMH: [50, 110]\n").unwrap();
//! assert_eq!(info.frame_count(), 30);
//! assert_eq!(info.perfect_color(), Tint::from_argb(0xe1ffec9f));
//!
//! let hold = info.hold_parts(400, false).unwrap();
//! assert_eq!((hold.tail.end, hold.head.start), (50, 350));
//!
//! let pack = provides(&info, ["click.png", "hit_fx.png", "click.ogg"]);
//! assert!(pack.provides.contains(&Component::Effects));
//! ```

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::colors::Rgb;
use crate::conversion::Part;
use crate::mix::{Slot, Variant};
use crate::skin::{Component, Pack};

#[cfg(test)]
mod tests;

/// The name of the file that describes a pack.
pub const INFO_FILE: &str = "info.yml";

/// The hit effect image, a grid of [`Info::hit_fx`] frames.
pub const HIT_FX_IMAGE: &str = "hit_fx.png";

/// The note images: each note type, then the same for notes that share their time with another note.
pub const NOTE_IMAGES: [&str; 8] = [
    "click.png",
    "click_mh.png",
    "drag.png",
    "drag_mh.png",
    "flick.png",
    "flick_mh.png",
    "hold.png",
    "hold_mh.png",
];

/// The hit sounds, which Phira replaces with its own when a pack leaves them out.
pub const HIT_SOUNDS: [&str; 3] = ["click.ogg", "drag.ogg", "flick.ogg"];

/// The music for the results screen, also optional.
pub const ENDING_MUSIC: &str = "ending.ogg";

/// How long the hit effect lasts when `hitFxDuration` is left out, in seconds.
pub const DEFAULT_HIT_FX_DURATION: f64 = 0.5;

/// The judgement line's colour while every judgement so far is Perfect, when `colorPerfect` is left out.
pub const DEFAULT_PERFECT_COLOR: u32 = 0xe1ff_ec9f;

/// The judgement line's colour while the combo is unbroken, when `colorGood` is left out.
pub const DEFAULT_GOOD_COLOR: u32 = 0xebb4_e1ff;

/// A colour with opacity, written `0xAARRGGBB` as Phira writes it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Tint {
    /// The colour.
    pub color: Rgb,
    /// The opacity, 0 (clear) to 255 (solid).
    pub alpha: u8,
}

impl Tint {
    /// A colour from `0xAARRGGBB`.
    pub const fn from_argb(value: u32) -> Self {
        let [alpha, r, g, b] = value.to_be_bytes();
        Self {
            color: Rgb::new(r, g, b),
            alpha,
        }
    }

    /// The colour as `0xAARRGGBB`.
    pub const fn argb(self) -> u32 {
        u32::from_be_bytes([self.alpha, self.color.r, self.color.g, self.color.b])
    }

    /// Reads `0xAARRGGBB`, `#AARRGGBB` or, solid, `0xRRGGBB` or `#RRGGBB`. Gives `None` for anything else.
    pub fn from_text(text: &str) -> Option<Self> {
        let text = text.trim();
        let digits = ["0x", "0X", "#"].iter().find_map(|prefix| text.strip_prefix(prefix))?;
        if !digits.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return None;
        }
        let value = u32::from_str_radix(digits, 16).ok()?;
        match digits.len() {
            8 => Some(Self::from_argb(value)),
            6 => Some(Self::from_argb(0xff00_0000 | value)),
            _ => None,
        }
    }
}

impl fmt::Display for Tint {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "0x{:08x}", self.argb())
    }
}

impl Serialize for Tint {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for Tint {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Raw {
            Number(u64),
            Text(String),
        }
        match Raw::deserialize(deserializer)? {
            Raw::Number(value) => u32::try_from(value)
                .map(Self::from_argb)
                .map_err(|_| serde::de::Error::custom("a colour must fit in 0xAARRGGBB")),
            Raw::Text(text) => Self::from_text(&text)
                .ok_or_else(|| serde::de::Error::custom(format!("{text:?} is not a 0xAARRGGBB colour"))),
        }
    }
}

/// A pack's `info.yml`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Info {
    /// The pack's name.
    #[serde(default)]
    pub name: String,
    /// Who made it.
    #[serde(default)]
    pub author: String,
    /// What it is.
    #[serde(default)]
    pub description: String,
    /// The hit effect's frames as columns and rows.
    pub hit_fx: [u32; 2],
    /// The heights in pixels of the tail (top) and head (bottom) of `hold.png`.
    pub hold_atlas: [u32; 2],
    /// The same for `hold_mh.png`.
    #[serde(rename = "holdAtlasMH")]
    pub hold_atlas_mh: [u32; 2],
    /// How long the hit effect lasts, in seconds.
    #[serde(default = "default_hit_fx_duration")]
    pub hit_fx_duration: f64,
    /// How much larger the hit effect is drawn.
    #[serde(default = "default_one")]
    pub hit_fx_scale: f64,
    /// Whether the hit effect turns with the note.
    #[serde(default)]
    pub hit_fx_rotate: bool,
    /// Whether the hit effect takes the judgement line's colour.
    #[serde(default = "default_true")]
    pub hit_fx_tinted: bool,
    /// Whether the particles around the hit effect are hidden.
    #[serde(default)]
    pub hide_particles: bool,
    /// Whether a hold keeps showing its head once the head reaches the line.
    #[serde(default)]
    pub hold_keep_head: bool,
    /// Whether the middle of a hold repeats the image instead of stretching it.
    #[serde(default)]
    pub hold_repeat: bool,
    /// Whether the head and tail are centred on the ends of the middle, overlapping it, instead of beyond them.
    #[serde(default)]
    pub hold_compact: bool,
    /// The judgement line's colour while every judgement so far is Perfect, if the pack sets one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color_perfect: Option<Tint>,
    /// The judgement line's colour while the combo is unbroken, if the pack sets one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color_good: Option<Tint>,
}

fn default_hit_fx_duration() -> f64 {
    DEFAULT_HIT_FX_DURATION
}

fn default_one() -> f64 {
    1.0
}

fn default_true() -> bool {
    true
}

/// Why a pack cannot be used.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum PackError {
    /// `info.yml` is not YAML with the keys a pack needs.
    #[error("info.yml cannot be read: {0}")]
    Info(String),
    /// A setting is outside what can be drawn.
    #[error("{key} must be {expected}")]
    Setting {
        /// The key in `info.yml`.
        key: &'static str,
        /// What it must be.
        expected: &'static str,
    },
    /// The tail and head of a hold image are taller than the image.
    #[error("the hold image is {height} pixels tall, less than its tail and head of {tail} and {head}")]
    HoldTooShort {
        /// The image's height.
        height: u32,
        /// The tail's height from `info.yml`.
        tail: u32,
        /// The head's height from `info.yml`.
        head: u32,
    },
}

/// A span of pixel rows, from `start` up to but not including `end`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rows {
    /// The first row.
    pub start: u32,
    /// The row after the last.
    pub end: u32,
}

/// Where the parts of a hold image are, top to bottom.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct HoldParts {
    /// The tail, drawn at the hold's end.
    pub tail: Rows,
    /// The middle, stretched or repeated along the hold.
    pub body: Rows,
    /// The head, drawn at the hold's start.
    pub head: Rows,
}

/// One frame of the hit effect image, in pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Frame {
    /// Which frame, counting along each row and then down.
    pub index: u32,
    /// The left edge.
    pub x: u32,
    /// The top edge.
    pub y: u32,
    /// The frame's width.
    pub width: u32,
    /// The frame's height.
    pub height: u32,
}

impl Info {
    /// Reads `info.yml` and checks that it can be drawn.
    ///
    /// # Errors
    ///
    /// [`PackError::Info`] for text that is not YAML or lacks `hitFx`, `holdAtlas` or `holdAtlasMH`, and
    /// [`PackError::Setting`] for an empty frame grid or a duration or scale that is not a positive number.
    pub fn parse(bytes: &[u8]) -> Result<Self, PackError> {
        let info: Self = serde_norway::from_slice(bytes).map_err(|error| PackError::Info(error.to_string()))?;
        info.check()?;
        Ok(info)
    }

    /// Checks the settings that drawing depends on.
    ///
    /// # Errors
    ///
    /// [`PackError::Setting`] for the first setting that cannot be drawn.
    pub fn check(&self) -> Result<(), PackError> {
        if self.hit_fx.contains(&0) {
            return Err(PackError::Setting {
                key: "hitFx",
                expected: "at least one column and one row",
            });
        }
        if !(self.hit_fx_duration.is_finite() && self.hit_fx_duration > 0.0) {
            return Err(PackError::Setting {
                key: "hitFxDuration",
                expected: "a positive number of seconds",
            });
        }
        if !(self.hit_fx_scale.is_finite() && self.hit_fx_scale > 0.0) {
            return Err(PackError::Setting {
                key: "hitFxScale",
                expected: "a positive number",
            });
        }
        Ok(())
    }

    /// How many frames the hit effect has.
    pub fn frame_count(&self) -> u32 {
        self.hit_fx[0].saturating_mul(self.hit_fx[1])
    }

    /// The judgement line's colour while every judgement so far is Perfect.
    pub fn perfect_color(&self) -> Tint {
        self.color_perfect.unwrap_or(Tint::from_argb(DEFAULT_PERFECT_COLOR))
    }

    /// The judgement line's colour while the combo is unbroken.
    pub fn good_color(&self) -> Tint {
        self.color_good.unwrap_or(Tint::from_argb(DEFAULT_GOOD_COLOR))
    }

    /// Splits a hold image `height` pixels tall into tail, middle and head, for `hold_mh.png` when `simultaneous`.
    ///
    /// # Errors
    ///
    /// [`PackError::HoldTooShort`] when the tail and head together are taller than the image.
    pub fn hold_parts(&self, height: u32, simultaneous: bool) -> Result<HoldParts, PackError> {
        let [tail, head] = if simultaneous {
            self.hold_atlas_mh
        } else {
            self.hold_atlas
        };
        let ends = tail.checked_add(head).filter(|ends| *ends <= height);
        if ends.is_none() {
            return Err(PackError::HoldTooShort { height, tail, head });
        }
        Ok(HoldParts {
            tail: Rows { start: 0, end: tail },
            body: Rows {
                start: tail,
                end: height - head,
            },
            head: Rows {
                start: height - head,
                end: height,
            },
        })
    }

    /// The frame of a hit effect image `width` by `height` pixels to draw `elapsed` seconds after the hit, or `None`
    /// before the hit and once the effect is over. Frames run along each row and then down, evenly through
    /// [`Info::hit_fx_duration`]; pixels left over when the image does not divide evenly are not drawn.
    pub fn hit_fx_frame(&self, elapsed: f64, width: u32, height: u32) -> Option<Frame> {
        if !(elapsed >= 0.0 && elapsed < self.hit_fx_duration) {
            return None;
        }
        let [columns, rows] = self.hit_fx;
        let count = self.frame_count();
        if count == 0 {
            return None;
        }
        // The cast saturates, and the quotient is below the count, so the frame stays in the grid.
        let index = ((elapsed / self.hit_fx_duration * f64::from(count)) as u32).min(count - 1);
        let (frame_width, frame_height) = (width / columns, height / rows);
        Some(Frame {
            index,
            x: index % columns * frame_width,
            y: index / columns * frame_height,
            width: frame_width,
            height: frame_height,
        })
    }
}

/// What is missing from a pack, by file name, for a pack whose root holds `files`.
///
/// Phira's documentation lists every note image and the hit effect without marking them optional, so each one
/// that is absent is reported. Hit sounds and the results music are optional and never reported.
pub fn missing<'a>(files: impl IntoIterator<Item = &'a str>) -> Vec<&'static str> {
    let present: BTreeSet<&str> = files.into_iter().collect();
    NOTE_IMAGES
        .iter()
        .chain([&HIT_FX_IMAGE])
        .filter(|name| !present.contains(**name))
        .copied()
        .collect()
}

/// Exact usable file names reported by the pack, before decoding. A single multi-hit
/// image is only a candidate for its own note type, never for every simultaneous note.
pub fn assets<'a>(files: impl IntoIterator<Item = &'a str>) -> BTreeMap<Slot, &'static str> {
    let present: BTreeSet<&str> = files.into_iter().collect();
    let mut assets = BTreeMap::new();
    for (part, pair) in [Part::Tap, Part::Drag, Part::Flick, Part::Hold]
        .into_iter()
        .zip(NOTE_IMAGES.as_chunks::<2>().0)
    {
        for (index, &file) in pair.iter().enumerate() {
            if present.contains(file) {
                assets.insert(Slot::note(part.into(), index == 1), file);
            }
        }
    }
    for (part, file) in [Part::TapSound, Part::DragSound, Part::FlickSound, Part::HitEffect]
        .into_iter()
        .zip(HIT_SOUNDS.into_iter().chain([HIT_FX_IMAGE]))
    {
        if present.contains(file) {
            assets.insert(Slot::normal(part.into()), file);
        }
    }
    assets
}

/// Coarse part names for the original conversion API. Use [`assets`] for playback.
pub fn parts<'a>(files: impl IntoIterator<Item = &'a str>) -> BTreeSet<Part> {
    assets(files)
        .into_keys()
        .filter_map(|slot| match slot.variant {
            Variant::Simultaneous => Some(Part::Simultaneous),
            _ => slot.part.standard(),
        })
        .collect()
}

/// The skin components a pack provides, for a pack whose root holds `files`: notes for any note image, effects for
/// the hit effect, hit sounds for any of them, and judgement areas when `info.yml` sets a judgement-line colour.
/// The results music belongs to no play-skin component, so it is left to the host.
pub fn provides<'a>(info: &Info, files: impl IntoIterator<Item = &'a str>) -> Pack {
    let present: BTreeSet<&str> = files.into_iter().collect();
    let has_any = |names: &[&str]| names.iter().any(|name| present.contains(name));
    let mut components = Vec::new();
    if has_any(&NOTE_IMAGES) {
        components.push(Component::Notes);
    }
    if present.contains(HIT_FX_IMAGE) {
        components.push(Component::Effects);
    }
    if has_any(&HIT_SOUNDS) {
        components.push(Component::HitSounds);
    }
    if info.color_perfect.is_some() || info.color_good.is_some() {
        components.push(Component::JudgementAreas);
    }
    Pack::new(components)
}
