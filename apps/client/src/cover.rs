//! Static artwork for the player. Both hosts soften a bounded thumbnail once, outside the draw loop.

use image::RgbaImage;
use urg_library::local::CoverBlur;

use crate::choices::CHOICES;

/// Transform one small straight-alpha RGBA thumbnail for the browser. Reject inconsistent or oversized
/// inputs before allocating filter buffers, including from an older shell paired with a newer worker.
#[must_use]
pub fn soften(width: u32, height: u32, bytes: Vec<u8>, mode: CoverBlur) -> Option<Vec<u8>> {
    if width.min(height) == 0
        || width.max(height) > CHOICES.cover_edge
        || bytes.len() != width as usize * height as usize * 4
    {
        return None;
    }
    if mode == CoverBlur::Off {
        return Some(bytes);
    }
    let mut image = RgbaImage::from_raw(width, height, bytes)?;
    premultiply(&mut image);
    Some(filtered(&image, mode).into_raw())
}

fn premultiply(image: &mut RgbaImage) {
    for pixel in image.pixels_mut() {
        let alpha = u16::from(pixel[3]);
        if alpha != 255 {
            for channel in &mut pixel.0[..3] {
                *channel = ((u16::from(*channel) * alpha + 127) / 255) as u8;
            }
        }
    }
}

// Source-relative radii keep the same composition through stage resizes. Work in premultiplied
// coordinates throughout resizing and filtering so invisible RGB does not bleed through transparent edges.
fn filtered(image: &RgbaImage, mode: CoverBlur) -> RgbaImage {
    let radius = match mode {
        CoverBlur::Light => 1.0 / 128.0,
        CoverBlur::Soft => 1.0 / 64.0,
        CoverBlur::Strong => 1.0 / 32.0,
        CoverBlur::Off => 0.0,
    };
    let sigma = radius * image.width().max(image.height()) as f32;
    let mut result = image::imageops::fast_blur(image, sigma);
    for pixel in result.pixels_mut() {
        let alpha = u16::from(pixel[3]);
        if alpha != 0 && alpha != 255 {
            for channel in &mut pixel.0[..3] {
                *channel = ((u16::from(*channel) * 255 + alpha / 2) / alpha).min(255) as u8;
            }
        }
    }
    result
}

/// The original and three small cached backdrops. Prepared on the desktop's existing artwork thread.
#[cfg(feature = "desktop")]
#[derive(Debug, PartialEq)]
pub struct Cover {
    /// The unmodified decoded image for the library, title and unfiltered backdrop.
    pub original: std::sync::Arc<RgbaImage>,
    light: std::sync::Arc<RgbaImage>,
    soft: std::sync::Arc<RgbaImage>,
    strong: std::sync::Arc<RgbaImage>,
}

#[cfg(feature = "desktop")]
impl Cover {
    /// Prepare a decoded image. Even a large image only adds three thumbnails to the retained pixels.
    #[must_use]
    pub fn new(image: RgbaImage) -> Self {
        let (w, h) = image.dimensions();
        let ratio = f64::from(CHOICES.cover_edge) / f64::from(w.max(h).max(1));
        let size = |n| (f64::from(n) * ratio).round().max(1.0) as u32;
        let reduce = |source| image::imageops::thumbnail(source, size(w), size(h));
        let small = if w == 0 || h == 0 {
            RgbaImage::new(1, 1)
        } else if image.pixels().all(|pixel| pixel[3] == 255) {
            reduce(&image)
        } else {
            let mut copy = image.clone();
            premultiply(&mut copy);
            reduce(&copy)
        };
        Self {
            original: image.into(),
            light: filtered(&small, CoverBlur::Light).into(),
            soft: filtered(&small, CoverBlur::Soft).into(),
            strong: filtered(&small, CoverBlur::Strong).into(),
        }
    }

    /// The prepared pixels of the selected strength, reused between frames and difficulties.
    #[must_use]
    pub fn background(&self, mode: CoverBlur) -> &std::sync::Arc<RgbaImage> {
        match mode {
            CoverBlur::Off => &self.original,
            CoverBlur::Light => &self.light,
            CoverBlur::Soft => &self.soft,
            CoverBlur::Strong => &self.strong,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn malformed_pixels_are_rejected_before_blurring() {
        for (w, h, n) in [(0, 0, 0), (0, 1, 0), (1, 1, 3), (1, 1, 5), (u32::MAX, u32::MAX, 0)] {
            assert!(soften(w, h, vec![0; n], CoverBlur::Light).is_none());
        }
        let width = CHOICES.cover_edge + 1;
        assert!(soften(width, 1, vec![0; width as usize * 4], CoverBlur::Strong).is_none());
    }

    #[test]
    fn alpha_edges_keep_their_visible_color_and_strengths_are_distinct() {
        let edge = CHOICES.cover_edge;
        let image = RgbaImage::from_fn(edge, 1, |x, _| {
            if x < edge / 2 {
                image::Rgba([255, 0, 0, 255])
            } else {
                image::Rgba([0, 0, 255, 0])
            }
        });
        let sample = |mode| soften(edge, 1, image.as_raw().clone(), mode).expect("valid strip");
        assert_eq!(sample(CoverBlur::Off), *image.as_raw());
        let mut previous = 0;
        for mode in [CoverBlur::Light, CoverBlur::Soft, CoverBlur::Strong] {
            let pixels = sample(mode);
            let mut spread = 0;
            for &[red, green, blue, alpha] in pixels.as_chunks::<4>().0 {
                if (1..255).contains(&alpha) {
                    assert_eq!([red, green, blue], [255, 0, 0]);
                    spread += 1;
                }
            }
            assert!(spread > previous, "{mode:?}: spread {spread} after {previous}");
            previous = spread;
        }
        assert_eq!(CHOICES.cover_blur[0].id, CoverBlur::default());
    }

    #[cfg(feature = "desktop")]
    #[test]
    fn desktop_preserves_its_source_and_shares_the_web_filter_on_bounded_thumbnails() {
        let edge = CHOICES.cover_edge;
        let source = RgbaImage::from_fn(edge, edge / 2, |x, y| {
            image::Rgba([x as u8, y as u8, if x > y { 63 } else { 99 }, (x + y) as u8])
        });
        let cover = Cover::new(source.clone());
        assert_eq!(**cover.background(CoverBlur::Off), source);
        for mode in [CoverBlur::Light, CoverBlur::Soft, CoverBlur::Strong] {
            let desktop = cover.background(mode);
            assert!(std::sync::Arc::ptr_eq(desktop, cover.background(mode)));
            let web = soften(edge, edge / 2, source.as_raw().clone(), mode).expect("valid pixels");
            assert!(desktop.as_raw() == &web, "{mode:?}");
        }
        let large = Cover::new(RgbaImage::new(1440, 810));
        assert_eq!(large.original.dimensions(), (1440, 810));
        assert_eq!(large.background(CoverBlur::Soft).dimensions(), (edge, 108));
    }
}
