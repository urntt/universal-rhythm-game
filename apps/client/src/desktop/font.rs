//! Shape UI strings once per content change. Stage text is a bitmap so its chart transform stays intact.

use std::sync::Arc;

use anyhow::Result;
use glyphon::{
    Attrs, Buffer, Cache, Color, Family, FontSystem, Metrics, Resolution, Shaping, SwashCache, TextArea, TextAtlas,
    TextBounds, TextRenderer, Viewport, Weight, Wrap, fontdb,
};
use image::{Rgba, RgbaImage};
use unicode_segmentation::UnicodeSegmentation;
use urg_client::stage::Label;
use wgpu::{Device, Queue, RenderPass, TextureFormat};

use crate::scene::{Align, Rect, Text};

struct Run {
    text: String,
    pixels: f32,
    weight: u16,
    buffer: Buffer,
    width: f32,
    constraint: Option<f32>,
}

impl Run {
    fn new(fonts: &mut FontSystem, text: &str, pixels: f32, weight: u16) -> Self {
        let mut buffer = Buffer::new(fonts, Metrics::new(pixels, pixels * 1.35));
        buffer.set_wrap(fonts, Wrap::None);
        // Many system families ship only regular and bold. Asking for an
        // unavailable exact weight can select an unrelated fallback face.
        let face = if weight >= 600 { Weight::BOLD } else { Weight::NORMAL };
        let attrs = Attrs::new().family(Family::SansSerif).weight(face);
        buffer.set_text(fonts, text, &attrs, Shaping::Advanced);
        buffer.shape_until_scroll(fonts, false);
        let width = buffer.layout_runs().map(|run| run.line_w).fold(0.0, f32::max);
        Self {
            text: text.to_owned(),
            pixels,
            weight,
            buffer,
            width,
            constraint: None,
        }
    }

    fn left(&self, word: &Text, dpi: f32) -> f32 {
        let spare = (word.area.w * dpi - self.width).max(0.0);
        let offset = match word.align {
            Align::Left => 0.0,
            Align::Center => spare * 0.5,
            Align::Right => spare,
        };
        (word.area.x * dpi + offset).round()
    }

    fn caret(&self, word: &Text, byte: usize, dpi: f32) -> Option<Rect> {
        let line = self.buffer.layout_runs().next()?;
        let glyph = line
            .glyphs
            .iter()
            .find(|g| g.start <= byte && byte < g.end)
            .or_else(|| line.glyphs.iter().find(|g| g.end == byte))?;
        let cluster = self.text.get(glyph.start..glyph.end)?;
        let prefix = self.text.get(glyph.start..byte)?;
        let count = cluster.graphemes(true).count().max(1);
        let fraction = prefix.graphemes(true).count() as f32 / count as f32;
        let advance = if glyph.level.is_rtl() { 1.0 - fraction } else { fraction };
        let x = self.left(word, dpi) + glyph.x + glyph.w * advance;
        let visible = word.bounds;
        let left = (visible.x * dpi).floor();
        let right = (visible.right() * dpi).ceil();
        let top = (visible.y * dpi).floor();
        let bottom = (visible.bottom() * dpi).ceil();
        Some(Rect::new(
            x.round().clamp(left, (right - 1.0).max(left)),
            top,
            1.0,
            (bottom - top).max(1.0),
        ))
    }

    fn hit(&self, word: &Text, x: f32, dpi: f32) -> Option<usize> {
        let cursor = self.buffer.hit(x * dpi - self.left(word, dpi), self.pixels * 0.5)?;
        Some(cursor.index)
    }

    fn fit(mut self, fonts: &mut FontSystem, constraint: Option<f32>) -> Self {
        self.constraint = constraint;
        let Some(limit) = constraint.filter(|&width| width < self.width) else {
            return self;
        };
        // Split at actual shaping cluster boundaries, never inside UTF-8, a combining mark
        // sequence or a ligature. The layout can report glyphs in visual rather than logical order.
        let mut edges = vec![0, self.text.len()];
        edges.extend(
            self.buffer
                .layout_runs()
                .flat_map(|line| line.glyphs.iter().map(|g| g.start)),
        );
        edges.sort_unstable();
        edges.dedup();
        let mut low = 0;
        let mut high = edges.len().saturating_sub(1);
        let mut best = None;
        while low < high {
            let kept = (low + high) / 2;
            let head = self.text[..edges[kept.div_ceil(2)]].trim_end();
            let tail = self.text[edges[edges.len() - 1 - kept / 2]..].trim_start();
            let candidate = Self::new(fonts, &format!("{head}…{tail}"), self.pixels, self.weight);
            if candidate.width <= limit {
                best = Some(candidate);
                low = kept + 1;
            } else {
                high = kept;
            }
        }
        // Retain the original text and constraint as the cache key. A resize can restore the full name.
        if let Some(short) = best {
            self.buffer = short.buffer;
            self.width = short.width;
        }
        self
    }
}

struct Caption {
    text: String,
    color: [u8; 3],
    pixels: f32,
    weight: u16,
    impact: bool,
    image: Arc<RgbaImage>,
}

pub struct Fonts {
    system: FontSystem,
    swash: SwashCache,
    atlas: TextAtlas,
    viewport: Viewport,
    renderer: TextRenderer,
    /// The words under a `global` screen effect, drawn before it (D807).
    under: TextRenderer,
    runs: Vec<Run>,
    captions: Vec<Caption>,
}

const INTERFACE: &[u8] = include_bytes!("../../../../assets/fonts/urg-interface.ttf");
const FAMILY: &str = "URG Interface";

fn configure(mut system: FontSystem) -> FontSystem {
    // Keep the host's normal UI face. The subset fills in missing characters, even without fontconfig or network.
    system
        .db_mut()
        .load_font_source(fontdb::Source::Binary(Arc::new(INTERFACE)));
    #[cfg(target_os = "windows")]
    system.db_mut().set_sans_serif_family("Segoe UI");
    #[cfg(target_os = "macos")]
    system.db_mut().set_sans_serif_family("Helvetica Neue");
    // Prefer an installed, scalable sans face even on minimal desktops with no fontconfig aliases.
    if cfg!(target_os = "linux") {
        for family in ["Noto Sans", "DejaVu Sans", "Liberation Sans"] {
            if system
                .db()
                .faces()
                .any(|f| f.families.iter().any(|(name, _)| name == family))
            {
                system.db_mut().set_sans_serif_family(family);
                break;
            }
        }
    }
    let query = fontdb::Query {
        families: &[Family::SansSerif],
        ..Default::default()
    };
    if system.db().query(&query).is_none() {
        system.db_mut().set_sans_serif_family(FAMILY);
    }
    system
}

impl Fonts {
    pub fn new(device: &Device, queue: &Queue, format: TextureFormat) -> Self {
        let system = configure(FontSystem::new());
        let cache = Cache::new(device);
        let viewport = Viewport::new(device, &cache);
        // Non-sRGB surfaces take display values directly, like draw.wgsl.
        let color_mode = if format.is_srgb() {
            glyphon::ColorMode::Accurate
        } else {
            glyphon::ColorMode::Web
        };
        let mut atlas = TextAtlas::with_color_mode(device, queue, &cache, format, color_mode);
        let renderer = TextRenderer::new(&mut atlas, device, Default::default(), None);
        let under = TextRenderer::new(&mut atlas, device, Default::default(), None);
        Self {
            system,
            swash: SwashCache::new(),
            atlas,
            viewport,
            renderer,
            under,
            runs: Vec::new(),
            captions: Vec::new(),
        }
    }

    /// Shape and place `words` for the frame. The first `under` of them are drawn by [`Fonts::render_under`], the
    /// rest by [`Fonts::render`].
    pub fn prepare(
        &mut self,
        device: &Device,
        queue: &Queue,
        size: [u32; 2],
        dpi: f32,
        words: &[Text],
        under: usize,
    ) -> Result<()> {
        self.viewport.update(
            queue,
            Resolution {
                width: size[0],
                height: size[1],
            },
        );
        self.runs.truncate(words.len());
        for (i, word) in words.iter().enumerate() {
            let pixels = (word.size * dpi).max(1.0);
            let constraint = word.shorten_middle.then_some((word.area.w * dpi).floor());
            if let Some(old) = self.runs.get(i)
                && old.text == word.value
                && old.pixels == pixels
                && old.weight == word.weight
                && old.constraint == constraint
            {
                continue;
            }
            let run = Run::new(&mut self.system, &word.value, pixels, word.weight).fit(&mut self.system, constraint);
            if let Some(old) = self.runs.get_mut(i) {
                *old = run;
            } else {
                self.runs.push(run);
            }
        }
        let under = under.min(words.len());
        let pairs = || self.runs.iter().zip(words);
        self.under.prepare(
            device,
            queue,
            &mut self.system,
            &mut self.atlas,
            &self.viewport,
            pairs().take(under).map(|(run, word)| text_area(run, word, dpi)),
            &mut self.swash,
        )?;
        self.renderer.prepare(
            device,
            queue,
            &mut self.system,
            &mut self.atlas,
            &self.viewport,
            pairs().skip(under).map(|(run, word)| text_area(run, word, dpi)),
            &mut self.swash,
        )?;
        Ok(())
    }

    /// Draw the words under a `global` screen effect, prepared by [`Fonts::prepare`].
    pub fn render_under(&self, pass: &mut RenderPass<'_>) -> Result<()> {
        self.under.render(&self.atlas, &self.viewport, pass)?;
        Ok(())
    }

    pub fn render(&self, pass: &mut RenderPass<'_>) -> Result<()> {
        self.renderer.render(&self.atlas, &self.viewport, pass)?;
        Ok(())
    }

    fn field(&self, word: &Text, index: usize, dpi: f32) -> Option<&Run> {
        let run = self.runs.get(index)?;
        // A resize or an input event before submission can leave the previous
        // frame's shaping in the cache. Do not apply its offsets to new text.
        (run.text == word.value && run.pixels == (word.size * dpi).max(1.0) && run.weight == word.weight).then_some(run)
    }

    /// Physical caret rectangle from the exact glyphs prepared for this frame.
    pub fn caret(&self, word: &Text, index: usize, byte: usize, dpi: f32) -> Option<Rect> {
        self.field(word, index, dpi)?.caret(word, byte, dpi)
    }

    /// Display byte nearest a logical pointer coordinate in a single-line editor.
    pub fn hit(&self, word: &Text, index: usize, x: f32, dpi: f32) -> Option<usize> {
        self.field(word, index, dpi)?.hit(word, x, dpi)
    }

    /// Where the selections of the words prepared for this frame lie, in logical coordinates, with their colors.
    /// Each spans its text's line and stays inside the word's visible bounds.
    pub fn selections(&self, words: &[Text], dpi: f32) -> Vec<(Rect, u32)> {
        let found = words.iter().enumerate().filter_map(|(index, word)| {
            let (range, color) = word.selection.as_ref()?;
            let run = self.field(word, index, dpi)?;
            let start = run.caret(word, range.start, dpi)?.x / dpi;
            let end = run.caret(word, range.end, dpi)?.x / dpi;
            let height = (word.size * 1.35).min(word.bounds.h);
            let area = Rect::new(
                start.min(end),
                word.area.cy() - height / 2.0,
                (end - start).abs(),
                height,
            );
            let visible = area.intersection(word.bounds);
            (visible.w > 0.0 && visible.h > 0.0).then_some((visible, *color))
        });
        found.collect()
    }

    pub fn trim(&mut self) {
        self.atlas.trim();
    }

    /// `label`'s text as a picture, for text drawn among the stage's shapes rather than over the frame.
    pub fn caption(&mut self, label: &Label, dpi: f32, weight: u16, impact: bool) -> Arc<RgbaImage> {
        let pixels = (label.size as f32 * dpi).clamp(1.0, 128.0);
        let text: String = label.text.chars().take(512).collect();
        if let Some(found) = self.captions.iter().find(|c| {
            c.text == text && c.pixels == pixels && c.color == label.color && c.weight == weight && c.impact == impact
        }) {
            return found.image.clone();
        }
        let run = Run::new(&mut self.system, &text, pixels, weight);
        let w = (run.width.ceil() as u32).clamp(1, 2048);
        let h = ((pixels * 1.35).ceil() as u32).clamp(1, 256);
        let mut image = RgbaImage::new(w, h);
        let [r, g, b] = label.color;
        run.buffer.draw(
            &mut self.system,
            &mut self.swash,
            Color::rgb(r, g, b),
            |x, y, _, _, color| {
                if let Some(pixel) = image.get_pixel_mut_checked(x as u32, y as u32) {
                    *pixel = Rgba([color.r(), color.g(), color.b(), color.a()]);
                }
            },
        );
        let image = Arc::new(if impact { outline_impact(&image, pixels) } else { image });
        if self.captions.len() >= 32 {
            self.captions.remove(0);
        }
        self.captions.push(Caption {
            text,
            pixels,
            weight,
            impact,
            color: label.color,
            image: image.clone(),
        });
        image
    }
}

/// Give the built-in hit word a dark edge even on bright slides (D918). Grow its alpha mask only on
/// a cache miss, with equal padding on opposite sides so the word keeps its anchor while it fades.
fn outline_impact(face: &RgbaImage, pixels: f32) -> RgbaImage {
    let radius = (pixels * 0.1).clamp(1.0, 6.0);
    let pad = radius.ceil() as u32;
    let mut ink = RgbaImage::new(face.width() + pad * 2, face.height() + pad * 2);
    let mut kernel = Vec::new();
    for y in 0..=2 * pad {
        for x in 0..=2 * pad {
            let distance = (x.abs_diff(pad) as f32).hypot(y.abs_diff(pad) as f32);
            let strength = (radius + 0.5 - distance).clamp(0.0, 1.0);
            if strength > 0.0 {
                kernel.push((x, y, strength));
            }
        }
    }
    for (x, y, pixel) in face.enumerate_pixels().filter(|(_, _, p)| p[3] > 0) {
        for &(dx, dy, strength) in &kernel {
            let covered = ink.get_pixel_mut(x + dx, y + dy);
            let alpha = (f32::from(pixel[3]) * strength).round() as u8;
            if alpha > covered[3] {
                *covered = Rgba([16, 14, 38, alpha]);
            }
        }
    }
    image::imageops::overlay(&mut ink, face, pad.into(), pad.into());
    ink
}

#[cfg(test)]
pub(super) fn bundled_width(word: &Text) -> f32 {
    let mut system = configure(FontSystem::new_with_locale_and_db(
        "en-US".into(),
        fontdb::Database::new(),
    ));
    Run::new(&mut system, &word.value, word.size, word.weight).width
}

/// Where `run`, shaped for `word`, is drawn on the frame.
fn text_area<'a>(run: &'a Run, word: &Text, dpi: f32) -> TextArea<'a> {
    let rect = word.area;
    let line = run.pixels * 1.35;
    let [_, red, green, blue] = word.color.to_be_bytes();
    TextArea {
        buffer: &run.buffer,
        left: run.left(word, dpi),
        top: (rect.cy() * dpi - line * 0.5).round(),
        scale: 1.0,
        bounds: TextBounds {
            left: (word.bounds.x * dpi).floor() as i32,
            top: (word.bounds.y * dpi).floor() as i32,
            right: (word.bounds.right() * dpi).ceil() as i32,
            bottom: (word.bounds.bottom() * dpi).ceil() as i32,
        },
        default_color: Color::rgba(red, green, blue, (word.opacity * 255.0).round() as u8),
        custom_glyphs: &[],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn impact_outline_centers_the_original_ink_without_filling_the_box() {
        let solid = Rgba([255, 224, 139, 255]);
        let mut face = RgbaImage::new(11, 1);
        face.put_pixel(0, 0, solid);
        face.put_pixel(10, 0, Rgba([255, 224, 139, 96]));
        let result = outline_impact(&face, 20.0);
        assert_eq!(result.dimensions(), (15, 5));
        assert_eq!(result[(2, 2)], solid);
        assert_eq!(result[(1, 2)], Rgba([16, 14, 38, 255]));
        assert_eq!(result[(13, 2)], Rgba([16, 14, 38, 96]));
        assert_eq!(result[(0, 2)][3], 128);
        assert_eq!(result[(0, 0)][3], 0);
        assert_eq!(result[(7, 2)][3], 0);
    }

    #[test]
    fn field_hits_and_ime_rectangles_share_the_prepared_glyphs_at_every_scale() {
        let mut system = configure(FontSystem::new_with_locale_and_db(
            "en-US".into(),
            fontdb::Database::new(),
        ));
        let mut scene = crate::scene::Scene::default();
        let area = Rect::new(18.25, 4.5, 240.0, 32.0);
        scene.label(area, "Wi曲│库", 14.0, 0, 550, Align::Left);
        let word = &mut scene.words[0];
        for dpi in [1.0, 1.25, 2.0] {
            word.bounds = area;
            let run = Run::new(&mut system, &word.value, word.size * dpi, word.weight);
            let first = run.caret(word, 0, dpi).unwrap();
            let mid = run.caret(word, "Wi".len(), dpi).unwrap();
            let byte = "Wi曲".len();
            let caret = run.caret(word, byte, dpi).unwrap();
            assert_eq!(first.x, (area.x * dpi).round());
            assert!(first.x < mid.x && mid.x < caret.x);
            assert_eq!(caret.w, 1.0);
            assert_eq!(run.hit(word, (mid.x + 1.0) / dpi, dpi), Some(2));
            assert_eq!(run.hit(word, (caret.x - 1.0) / dpi, dpi), Some(byte));
            assert!(run.caret(word, 3, dpi).is_none());
            word.bounds = Rect::new(area.x, area.y + 12.0, 8.0, 20.0);
            let clipped = run.caret(word, byte, dpi).unwrap();
            assert_eq!(clipped.x + 1.0, (word.bounds.right() * dpi).ceil());
            assert_eq!(clipped.y, (word.bounds.y * dpi).floor());
            assert!(clipped.h < caret.h);
        }
    }

    #[test]
    fn all_bundled_interface_characters_have_glyphs() {
        let mut system = configure(FontSystem::new_with_locale_and_db(
            "zh-CN".into(),
            fontdb::Database::new(),
        ));
        let id = system.db().faces().next().unwrap().id;
        let font = system.get_font(id).unwrap();
        let map = font.as_swash().charmap();
        let manifest: serde_json::Value =
            serde_json::from_str(include_str!("../../../../assets/fonts/coverage.json")).unwrap();
        for text in manifest["interface"].as_array().unwrap() {
            for c in text.as_str().unwrap().chars() {
                assert_ne!(map.map(c), 0, "missing U+{:04X}", c as u32);
            }
        }
    }

    #[test]
    fn long_names_keep_both_ends_and_unabridged_cache_keys() {
        let mut system = configure(FontSystem::new_with_locale_and_db(
            "en-US".into(),
            fontdb::Database::new(),
        ));
        for name in [
            "Studio Wireless Headphones (HD 450)",
            "内置扬声器与外接声卡设备接口 02",
            "Long title e\u{301}mix - 002.pez",
        ] {
            let short = Run::new(&mut system, name, 16.0, 650).fit(&mut system, Some(118.0));
            let visible = short.buffer.lines[0].text();
            assert!(visible.contains('…') && short.width <= 118.0, "{visible}");
            assert_eq!(visible.chars().next(), name.chars().next());
            assert_eq!(visible.chars().last(), name.chars().last());
            assert_eq!(short.text, name);
            assert_eq!(short.constraint, Some(118.0));
            let wide = Run::new(&mut system, name, 16.0, 650).fit(&mut system, Some(900.0));
            assert_eq!(wide.buffer.lines[0].text(), name);
        }
    }

    #[test]
    fn interface_shapes_in_both_languages_without_system_fonts() {
        let mut system = configure(FontSystem::new_with_locale_and_db(
            "en-US".into(),
            fontdb::Database::new(),
        ));
        let labels = [("播放器 曲库 谱面转换 打开文件", 700), ("音画校准 Start 1:08.25", 400)];
        for (text, weight) in labels {
            let run = Run::new(&mut system, text, 18.0, weight);
            let glyphs = run
                .buffer
                .layout_runs()
                .flat_map(|line| line.glyphs)
                .collect::<Vec<_>>();
            assert_eq!(glyphs.len(), text.chars().count());
            assert!(glyphs.iter().all(|g| g.glyph_id != 0));
            assert!(run.width >= 100.0);
        }
    }
}
