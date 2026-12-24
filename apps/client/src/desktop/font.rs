//! Shape UI strings once per content change. Stage text is a bitmap so its chart transform stays intact.

use std::sync::Arc;

use anyhow::Result;
use glyphon::{
    Attrs, Buffer, Cache, Color, Family, FontSystem, Metrics, Resolution, Shaping, SwashCache, TextArea, TextAtlas,
    TextBounds, TextRenderer, Viewport, Weight, Wrap,
};
use image::{Rgba, RgbaImage};
use urg_client::stage::Label;
use wgpu::{Device, Queue, RenderPass, TextureFormat};

use crate::scene::{Align, Text};

struct Run {
    text: String,
    pixels: f32,
    weight: u16,
    buffer: Buffer,
    width: f32,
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
        }
    }
}

struct Caption {
    text: String,
    color: [u8; 3],
    pixels: f32,
    image: Arc<RgbaImage>,
}

pub struct Fonts {
    system: FontSystem,
    swash: SwashCache,
    atlas: TextAtlas,
    viewport: Viewport,
    renderer: TextRenderer,
    runs: Vec<Run>,
    captions: Vec<Caption>,
}

impl Fonts {
    pub fn new(device: &Device, queue: &Queue, format: TextureFormat) -> Self {
        let mut system = FontSystem::new();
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
        Self {
            system,
            swash: SwashCache::new(),
            atlas,
            viewport,
            renderer,
            runs: Vec::new(),
            captions: Vec::new(),
        }
    }

    pub fn prepare(&mut self, device: &Device, queue: &Queue, size: [u32; 2], dpi: f32, words: &[Text]) -> Result<()> {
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
            if let Some(old) = self.runs.get(i)
                && old.text == word.value
                && old.pixels == pixels
                && old.weight == word.weight
            {
                continue;
            }
            let run = Run::new(&mut self.system, &word.value, pixels, word.weight);
            if let Some(old) = self.runs.get_mut(i) {
                *old = run;
            } else {
                self.runs.push(run);
            }
        }
        let areas = self.runs.iter().zip(words).map(|(run, word)| {
            let rect = word.area;
            let line = run.pixels * 1.35;
            let spare = (rect.w * dpi - run.width).max(0.0);
            let left = rect.x * dpi
                + match word.align {
                    Align::Left => 0.0,
                    Align::Center => spare * 0.5,
                    Align::Right => spare,
                };
            let [_, red, green, blue] = word.color.to_be_bytes();
            TextArea {
                buffer: &run.buffer,
                left: left.round(),
                top: (rect.cy() * dpi - line * 0.5).round(),
                scale: 1.0,
                bounds: TextBounds {
                    left: (word.bounds.x * dpi).floor() as i32,
                    top: (word.bounds.y * dpi).floor() as i32,
                    right: (word.bounds.right() * dpi).ceil() as i32,
                    bottom: (word.bounds.bottom() * dpi).ceil() as i32,
                },
                default_color: Color::rgb(red, green, blue),
                custom_glyphs: &[],
            }
        });
        self.renderer.prepare(
            device,
            queue,
            &mut self.system,
            &mut self.atlas,
            &self.viewport,
            areas,
            &mut self.swash,
        )?;
        Ok(())
    }

    pub fn render(&self, pass: &mut RenderPass<'_>) -> Result<()> {
        self.renderer.render(&self.atlas, &self.viewport, pass)?;
        Ok(())
    }

    pub fn trim(&mut self) {
        self.atlas.trim();
    }

    pub fn caption(&mut self, label: &Label, dpi: f32) -> Arc<RgbaImage> {
        let pixels = (label.size as f32 * dpi).clamp(1.0, 128.0);
        let text: String = label.text.chars().take(512).collect();
        if let Some(found) = self
            .captions
            .iter()
            .find(|c| c.text == text && c.pixels == pixels && c.color == label.color)
        {
            return found.image.clone();
        }
        let run = Run::new(&mut self.system, &text, pixels, 500);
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
        let image = Arc::new(image);
        if self.captions.len() >= 32 {
            self.captions.remove(0);
        }
        self.captions.push(Caption {
            text,
            pixels,
            color: label.color,
            image: image.clone(),
        });
        image
    }
}
