//! What a resource file holds, from its first bytes (D218), for the twelve kinds of outside material VISION's long-term
//! support range lists.
//!
//! [`sniff`] reads a file's signature, and for text formats a few telling keys, so that a host or the CLI can warn
//! when a resource's content doesn't fit what the chart uses it for ([`fits`]), such as a PNG named `song.mp3`. It
//! never decodes the file; a file it doesn't recognise is simply unknown, never wrong.
//!
//! ```
//! use urg_urc::document::ResourceKind;
//! use urg_urc::media::{Format, fits, sniff};
//!
//! let png = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR";
//! assert_eq!(sniff(png, "song.mp3"), Some(Format::Png));
//! assert!(!fits(ResourceKind::Music, Format::Png));
//! assert!(fits(ResourceKind::Illustration, Format::Png));
//! assert_eq!(sniff(b"fn main() {}", "effect.wgsl"), Some(Format::Wgsl));
//! ```

use crate::document::ResourceKind;
use serde::{Deserialize, Serialize};

/// How many bytes from the start of a file [`sniff`] looks at; give it at least this many when the file is longer.
pub const SNIFF_LENGTH: usize = 64 * 1024;

/// The kinds of material, as VISION's table of long-term support lists them. Image sequences and sprite sheets are
/// made of ordinary images, so no single file is one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Category {
    /// Still images.
    Image,
    /// Vector graphics.
    Vector,
    /// Animated images.
    AnimatedImage,
    /// Video.
    Video,
    /// Vector animation.
    VectorAnimation,
    /// Skeletal animation.
    Skeleton,
    /// Live2D models.
    Live2d,
    /// 3D models.
    Model,
    /// Fonts.
    Font,
    /// Shaders.
    Shader,
    /// Audio.
    Audio,
}

/// A file format [`sniff`] recognises.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Format {
    /// PNG.
    Png,
    /// JPEG.
    Jpeg,
    /// WebP without animation.
    Webp,
    /// AVIF.
    Avif,
    /// SVG.
    Svg,
    /// GIF, animated or not.
    Gif,
    /// Animated PNG.
    Apng,
    /// Animated WebP.
    AnimatedWebp,
    /// MP4 video.
    Mp4,
    /// QuickTime video.
    Mov,
    /// WebM.
    Webm,
    /// Lottie JSON.
    Lottie,
    /// Spine skeleton data, JSON or binary.
    Spine,
    /// DragonBones skeleton data.
    DragonBones,
    /// Live2D Cubism models: `.moc3` or `.model3.json`.
    Live2d,
    /// glTF JSON.
    Gltf,
    /// Binary glTF.
    Glb,
    /// TrueType fonts.
    Ttf,
    /// OpenType fonts with PostScript outlines.
    Otf,
    /// WOFF2 fonts.
    Woff2,
    /// WGSL shaders.
    Wgsl,
    /// GLSL shaders.
    Glsl,
    /// WAV.
    Wav,
    /// Ogg, read as audio.
    Ogg,
    /// MP3.
    Mp3,
    /// FLAC.
    Flac,
    /// AAC, raw or in an MP4 audio file such as `.m4a`.
    Aac,
}

impl Format {
    /// The kind of material it is.
    pub fn category(self) -> Category {
        match self {
            Self::Png | Self::Jpeg | Self::Webp | Self::Avif => Category::Image,
            Self::Svg => Category::Vector,
            Self::Gif | Self::Apng | Self::AnimatedWebp => Category::AnimatedImage,
            Self::Mp4 | Self::Mov | Self::Webm => Category::Video,
            Self::Lottie => Category::VectorAnimation,
            Self::Spine | Self::DragonBones => Category::Skeleton,
            Self::Live2d => Category::Live2d,
            Self::Gltf | Self::Glb => Category::Model,
            Self::Ttf | Self::Otf | Self::Woff2 => Category::Font,
            Self::Wgsl | Self::Glsl => Category::Shader,
            Self::Wav | Self::Ogg | Self::Mp3 | Self::Flac | Self::Aac => Category::Audio,
        }
    }

    /// Its name for messages, such as "PNG image".
    pub fn describe(self) -> &'static str {
        match self {
            Self::Png => "PNG image",
            Self::Jpeg => "JPEG image",
            Self::Webp => "WebP image",
            Self::Avif => "AVIF image",
            Self::Svg => "SVG image",
            Self::Gif => "GIF image",
            Self::Apng => "animated PNG",
            Self::AnimatedWebp => "animated WebP",
            Self::Mp4 => "MP4 video",
            Self::Mov => "QuickTime video",
            Self::Webm => "WebM file",
            Self::Lottie => "Lottie animation",
            Self::Spine => "Spine skeleton",
            Self::DragonBones => "DragonBones skeleton",
            Self::Live2d => "Live2D model",
            Self::Gltf => "glTF model",
            Self::Glb => "binary glTF model",
            Self::Ttf => "TrueType font",
            Self::Otf => "OpenType font",
            Self::Woff2 => "WOFF2 font",
            Self::Wgsl => "WGSL shader",
            Self::Glsl => "GLSL shader",
            Self::Wav => "WAV audio",
            Self::Ogg => "Ogg audio",
            Self::Mp3 => "MP3 audio",
            Self::Flac => "FLAC audio",
            Self::Aac => "AAC audio",
        }
    }
}

/// Whether a file in `format` can serve as a resource of `kind`. [`ResourceKind::Other`] takes anything; music and
/// hit sounds take audio, and music also WebM, which often holds audio alone; illustrations and textures take still,
/// vector and animated images; videos take video.
pub fn fits(kind: ResourceKind, format: Format) -> bool {
    let category = format.category();
    match kind {
        ResourceKind::Music => category == Category::Audio || format == Format::Webm,
        ResourceKind::Hitsound => category == Category::Audio,
        ResourceKind::Illustration | ResourceKind::Texture => {
            matches!(category, Category::Image | Category::Vector | Category::AnimatedImage)
        }
        ResourceKind::Video => category == Category::Video,
        ResourceKind::Other => true,
    }
}

/// What `head`, the start of a file called `name`, holds, or `None` when it isn't recognised.
///
/// Binary formats are known by their signature, whatever the name says. Text formats are known by telling keys in
/// the first [`SNIFF_LENGTH`] bytes, and shaders, which have no signature, by the name's extension alone. Give at
/// least [`SNIFF_LENGTH`] bytes when the file is longer: an animated PNG or WebP is told from a still one by a chunk
/// near the start, and JSON formats by keys that may come a little later.
pub fn sniff(head: &[u8], name: &str) -> Option<Format> {
    let head = &head[..head.len().min(SNIFF_LENGTH)];
    binary(head).or_else(|| text(head, name)).or_else(|| by_extension(name))
}

fn binary(head: &[u8]) -> Option<Format> {
    let at = |offset: usize, signature: &[u8]| head.get(offset..offset + signature.len()) == Some(signature);
    if at(0, b"\x89PNG\r\n\x1a\n") {
        return Some(if has_animation_control(head) {
            Format::Apng
        } else {
            Format::Png
        });
    }
    if at(0, b"RIFF") && at(8, b"WEBP") {
        let is_animated = at(12, b"VP8X") && head.get(20).is_some_and(|flags| flags & 0x02 != 0);
        return Some(if is_animated {
            Format::AnimatedWebp
        } else {
            Format::Webp
        });
    }
    if at(0, b"RIFF") && at(8, b"WAVE") {
        return Some(Format::Wav);
    }
    if at(4, b"ftyp") {
        return Some(match head.get(8..12) {
            Some(b"qt  ") => Format::Mov,
            Some(b"M4A " | b"M4B " | b"M4P ") => Format::Aac,
            Some(b"avif" | b"avis") => Format::Avif,
            _ => Format::Mp4,
        });
    }
    let signatures: [(&[u8], Format); 11] = [
        (b"\xff\xd8\xff", Format::Jpeg),
        (b"GIF87a", Format::Gif),
        (b"GIF89a", Format::Gif),
        (b"OggS", Format::Ogg),
        (b"fLaC", Format::Flac),
        (b"ID3", Format::Mp3),
        (b"glTF", Format::Glb),
        (b"OTTO", Format::Otf),
        (b"wOF2", Format::Woff2),
        (b"MOC3", Format::Live2d),
        (b"\x00\x01\x00\x00", Format::Ttf),
    ];
    if let Some(&(_, format)) = signatures.iter().find(|(signature, _)| at(0, signature)) {
        return Some(format);
    }
    if at(0, b"true") {
        return Some(Format::Ttf);
    }
    if at(0, b"\x1a\x45\xdf\xa3") {
        // Matroska too starts so; only WebM is in the list, and its header names its doctype.
        return contains(head, b"webm").then_some(Format::Webm);
    }
    match head {
        // ADTS: a sync word and layer 0.
        [0xff, second, ..] if second & 0xf6 == 0xf0 => Some(Format::Aac),
        // An MPEG audio frame of layer III, as files without an ID3 tag start.
        [0xff, second, ..] if second & 0xe0 == 0xe0 && second & 0x06 == 0x02 => Some(Format::Mp3),
        _ => None,
    }
}

/// Whether a PNG has an `acTL` chunk before its first `IDAT`, which makes it an animated PNG.
fn has_animation_control(png: &[u8]) -> bool {
    let mut offset = 8;
    while let Some(header) = png.get(offset..offset + 8) {
        let length = u32::from_be_bytes([header[0], header[1], header[2], header[3]]);
        match &header[4..8] {
            b"acTL" => return true,
            b"IDAT" => return false,
            _ => {}
        }
        let Some(next) = usize::try_from(length)
            .ok()
            .and_then(|length| offset.checked_add(length.checked_add(12)?))
        else {
            return false;
        };
        offset = next;
    }
    false
}

fn text(head: &[u8], name: &str) -> Option<Format> {
    let text = match std::str::from_utf8(head) {
        Ok(text) => text,
        // The cut may fall inside a character.
        Err(error) if error.error_len().is_none() => std::str::from_utf8(&head[..error.valid_up_to()]).ok()?,
        Err(_) => return None,
    };
    let text = text.trim_start_matches('\u{feff}').trim_start();
    if text.starts_with('<') {
        return text.contains("<svg").then_some(Format::Svg);
    }
    if !text.starts_with('{') {
        return None;
    }
    let has = |key: &str| text.contains(&format!("\"{key}\""));
    if has("FileReferences") || name.to_ascii_lowercase().ends_with(".model3.json") {
        Some(Format::Live2d)
    } else if has("asset") && has("version") {
        Some(Format::Gltf)
    } else if has("skeleton") && has("spine") {
        Some(Format::Spine)
    } else if has("armature") {
        Some(Format::DragonBones)
    } else if has("v") && has("fr") && has("ip") && has("op") {
        Some(Format::Lottie)
    } else {
        None
    }
}

fn by_extension(name: &str) -> Option<Format> {
    let name = name.to_ascii_lowercase();
    let extension = name.rsplit_once('.')?.1;
    match extension {
        "wgsl" => Some(Format::Wgsl),
        "glsl" | "vert" | "frag" => Some(Format::Glsl),
        "skel" => Some(Format::Spine),
        _ => None,
    }
}

fn contains(haystack: &[u8], needle: &[u8]) -> bool {
    haystack.windows(needle.len()).any(|window| window == needle)
}

/// The width and height in pixels of a PNG (animated or not), JPEG, GIF or WebP image, read from its header (D324),
/// or `None` for anything else or a header too short to tell. SVG and AVIF images are not measured.
pub fn image_size(bytes: &[u8]) -> Option<(u32, u32)> {
    let at = |offset: usize, signature: &[u8]| bytes.get(offset..offset + signature.len()) == Some(signature);
    let be16 = |offset: usize| {
        Some(u32::from(u16::from_be_bytes(
            bytes.get(offset..offset + 2)?.try_into().ok()?,
        )))
    };
    let le16 = |offset: usize| {
        Some(u32::from(u16::from_le_bytes(
            bytes.get(offset..offset + 2)?.try_into().ok()?,
        )))
    };
    let le24 = |offset: usize| {
        let three = bytes.get(offset..offset + 3)?;
        Some(u32::from(three[0]) | u32::from(three[1]) << 8 | u32::from(three[2]) << 16)
    };
    let size = if at(0, b"\x89PNG\r\n\x1a\n") && at(12, b"IHDR") {
        let be32 = |offset: usize| Some(u32::from_be_bytes(bytes.get(offset..offset + 4)?.try_into().ok()?));
        (be32(16)?, be32(20)?)
    } else if at(0, b"GIF87a") || at(0, b"GIF89a") {
        (le16(6)?, le16(8)?)
    } else if at(0, b"RIFF") && at(8, b"WEBP") {
        if at(12, b"VP8 ") && at(23, b"\x9d\x01\x2a") {
            (le16(26)? & 0x3fff, le16(28)? & 0x3fff)
        } else if at(12, b"VP8L") && at(20, b"\x2f") {
            let bits = u32::from_le_bytes(bytes.get(21..25)?.try_into().ok()?);
            ((bits & 0x3fff) + 1, (bits >> 14 & 0x3fff) + 1)
        } else if at(12, b"VP8X") {
            (le24(24)? + 1, le24(27)? + 1)
        } else {
            return None;
        }
    } else if at(0, b"\xff\xd8") {
        jpeg_size(bytes, be16)?
    } else {
        return None;
    };
    Some(size)
}

/// The size in the first frame header (SOF) of a JPEG, found by walking its segments.
fn jpeg_size(bytes: &[u8], be16: impl Fn(usize) -> Option<u32>) -> Option<(u32, u32)> {
    let mut offset = 2;
    loop {
        if *bytes.get(offset)? != 0xff {
            return None;
        }
        let marker = *bytes.get(offset + 1)?;
        match marker {
            // Fill bytes before a marker.
            0xff => offset += 1,
            // Markers without a segment: TEM and the restart markers.
            0x01 | 0xd0..=0xd7 => offset += 2,
            // Start of a frame, other than DHT (C4), JPG (C8) and DAC (CC).
            0xc0..=0xcf if !matches!(marker, 0xc4 | 0xc8 | 0xcc) => {
                return Some((be16(offset + 7)?, be16(offset + 5)?));
            }
            // The image data starts or ends before any frame header.
            0xd9 | 0xda => return None,
            _ => offset += 2 + usize::try_from(be16(offset + 2)?).ok()?,
        }
    }
}

#[cfg(test)]
mod tests;
