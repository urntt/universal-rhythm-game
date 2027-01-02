//! A package's judgment-line textures. A chart change replaces the sheet independently of the play skin.

use std::collections::BTreeMap;
use std::sync::Arc;

use image::RgbaImage;
use serde::Serialize;
use urg_renderer::batch::{ATLAS_EDGE, Region};
use urg_renderer::line_texture::{MAX_FRAMES, decode_gif, wrapped_millis};
use urg_renderer::lines::GifClock;
use urg_resources::mix::{Part, Problem, Slot};
use urg_resources::skin::{Prefer, Source};
use urg_urc::line::JudgeLine;

use super::Skin;
use super::atlas::{place, reader};

const MAX_PIXELS: usize = (ATLAS_EDGE * ATLAS_EDGE) as usize;
const MAX_TEXTURES: usize = 512;

/// The effective source of a drawable line, in the original chart's order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct LineSource {
    /// Zero-based index in the chart, independent of drawing order.
    pub line: usize,
    /// Which image or procedural line is actually drawn.
    pub source: Source,
    /// Why a texture requested by the chart cannot be used.
    pub problem: Option<Problem>,
}

/// Source totals and a bounded list of details suitable for both players' source panels.
#[derive(Debug, Default, Serialize)]
pub struct LineUsage {
    /// Lines using their own chart image.
    pub chart: usize,
    /// Lines using the player's chosen image.
    pub player: usize,
    /// Lines using the procedural drawing.
    pub builtin: usize,
    /// Count of requested chart images that cannot be drawn.
    pub damaged: usize,
    /// Details in chart order. On very large charts prefer showing failed lines.
    pub details: Vec<LineSource>,
}

#[derive(Debug)]
struct Texture {
    // Cumulative frame ends in milliseconds. A static image has one frame ending at zero.
    frames: Vec<(u64, Region)>,
}

impl Texture {
    fn at(&self, clock: Option<GifClock>) -> Region {
        let duration = self.frames.last().map_or(0, |frame| frame.0);
        let Some(clock) = clock.filter(|_| duration > 0) else {
            return self.frames[0].1;
        };
        let millis = wrapped_millis(clock.progress(duration as f64 / 1000.0), duration);
        self.frames[self.frames.partition_point(|(end, _)| *end <= millis)].1
    }
}

#[derive(Debug)]
enum Line {
    Other,
    Plain,
    Image(Arc<Texture>),
    Unavailable(Problem),
}

/// Immutable layout data. Repeated paths, including GIFs, occupy just one area in the chart atlas.
#[derive(Default, Debug)]
pub struct LineTextures {
    lines: Vec<Line>,
    /// Plain or damaged lines that can use a status color when no player texture replaces them.
    pub(super) colorable: usize,
    pixels: Option<Arc<RgbaImage>>,
}

struct Frame {
    region: Region,
    pixels: RgbaImage,
    delay: u32,
}

impl Frame {
    fn new(pixels: RgbaImage, delay: u32) -> Self {
        let region = Region {
            x: 0,
            y: 0,
            width: pixels.width(),
            height: pixels.height(),
        };
        Self { region, pixels, delay }
    }
}

#[derive(Default)]
struct Budget {
    textures: usize,
    pixels: usize,
    frames: usize,
}

impl Budget {
    fn read(&mut self, bytes: &[u8], animated: bool) -> Result<Vec<Frame>, Problem> {
        if self.textures >= MAX_TEXTURES || self.frames >= MAX_FRAMES {
            return Err(Problem::Incompatible);
        }
        self.textures += 1;
        let kind = reader(bytes)?.format();
        let (w, h) = reader(bytes)?.into_dimensions().map_err(|_| Problem::Invalid)?;
        if w == 0 || h == 0 || w > ATLAS_EDGE || h > ATLAS_EDGE {
            return Err(Problem::Incompatible);
        }
        let area = (w * h) as usize;
        let limit = (MAX_PIXELS - self.pixels).min((MAX_FRAMES - self.frames).saturating_mul(area));
        if limit < area {
            return Err(Problem::Incompatible);
        }
        let frames = if animated && kind == Some(image::ImageFormat::Gif) {
            decode_gif(bytes, limit, |width, height, delay, pixels| {
                if (width, height) != (w as usize, h as usize) {
                    return None;
                }
                Some(Frame::new(RgbaImage::from_raw(w, h, pixels.to_vec())?, delay))
            })
            .ok_or(Problem::Invalid)?
        } else {
            let pixels = reader(bytes)?.decode().map_err(|_| Problem::Invalid)?.into_rgba8();
            if pixels.dimensions() != (w, h) {
                return Err(Problem::Invalid);
            }
            vec![Frame::new(pixels, 0)]
        };
        self.pixels += area * frames.len();
        self.frames += frames.len();
        Ok(frames)
    }
}

#[derive(Default)]
struct Sheet {
    pixels: Option<Arc<RgbaImage>>,
    textures: Vec<Result<Arc<Texture>, Problem>>,
}

fn fit(images: &mut [Vec<Frame>]) -> Result<(u32, u32), super::AtlasError> {
    place(images.iter_mut().flatten().map(|frame| &mut frame.region))
}

// Keep complete animations. On fragmentation, omit only entries that do not fit with those
// already accepted. A tiny texture following an oversized one can still use the remaining space.
fn sheet(mut images: Vec<Vec<Frame>>) -> Sheet {
    if images.is_empty() {
        return Sheet::default();
    }
    let size = fit(&mut images).or_else(|_| {
        for index in 0..images.len() {
            if fit(&mut images[..=index]).is_err() {
                images[index].clear();
            }
        }
        fit(&mut images)
    });
    let Some((w, h)) = size.ok().filter(|&(w, h)| w > 0 && h > 0) else {
        return Sheet {
            pixels: None,
            textures: vec![Err(Problem::Incompatible); images.len()],
        };
    };
    let mut pixels = RgbaImage::new(w, h);
    let mut textures = Vec::with_capacity(images.len());
    for frames in images {
        if frames.is_empty() {
            textures.push(Err(Problem::Incompatible));
            continue;
        }
        let mut end = 0;
        let mut regions = Vec::with_capacity(frames.len());
        for frame in frames {
            let region = frame.region;
            image::imageops::replace(&mut pixels, &frame.pixels, i64::from(region.x), i64::from(region.y));
            end += u64::from(frame.delay);
            regions.push((end, region));
        }
        textures.push(Ok(Arc::new(Texture { frames: regions })));
    }
    Sheet {
        pixels: Some(Arc::new(pixels)),
        textures,
    }
}

fn drawable(line: &JudgeLine) -> bool {
    line.attach_ui.is_none()
        && line.extended.text.is_empty()
        && (line.texture.is_some() || line.extended.paint.is_none())
}

impl LineTextures {
    pub(crate) fn prepare(chart: &urg_urc::Chart, source: &urg_wasm::Chart) -> Self {
        let Some(field) = &chart.lines else {
            return Self::default();
        };
        Self::load(&field.lines, |path| source.file_bytes(path))
    }

    fn load<'a>(lines: &[JudgeLine], read: impl Fn(&str) -> Option<&'a [u8]>) -> Self {
        Self::load_visible(lines, read, |_| true)
    }

    pub(crate) fn for_gestures(
        chart: &urg_urc::Chart,
        source: &urg_wasm::Chart,
        visible: &std::collections::HashSet<usize>,
    ) -> Self {
        let Some(field) = &chart.lines else {
            return Self::default();
        };
        Self::load_visible(&field.lines, |path| source.file_bytes(path), |i| visible.contains(&i))
    }

    fn load_visible<'a>(
        lines: &[JudgeLine],
        read: impl Fn(&str) -> Option<&'a [u8]>,
        visible: impl Fn(usize) -> bool,
    ) -> Self {
        let mut requested = BTreeMap::<&str, bool>::new();
        for (i, line) in lines.iter().enumerate() {
            if !visible(i) || !drawable(line) {
                continue;
            }
            if let Some(path) = line.texture.as_deref() {
                *requested.entry(path).or_default() |= line.extended.gif.is_some();
            }
        }
        let mut images = Vec::new();
        let mut budget = Budget::default();
        let mut files = BTreeMap::new();
        for (path, animated) in requested {
            let decoded = read(path)
                .ok_or(Problem::Missing)
                .and_then(|bytes| budget.read(bytes, animated));
            files.insert(
                path,
                decoded.map(|frames| {
                    images.push(frames);
                    images.len() - 1
                }),
            );
        }
        let Sheet { pixels, textures } = sheet(images);
        let mut colorable = 0;
        let lines = lines
            .iter()
            .enumerate()
            .map(|(i, line)| {
                if !visible(i) || !drawable(line) {
                    return Line::Other;
                }
                let texture = match line.texture.as_deref() {
                    Some(path) => match files[path].and_then(|index| textures[index].clone()) {
                        Ok(texture) => Line::Image(texture),
                        Err(problem) => Line::Unavailable(problem),
                    },
                    None => Line::Plain,
                };
                if !matches!(texture, Line::Image(_)) && line.extended.color.is_empty() {
                    colorable += 1;
                }
                texture
            })
            .collect();
        Self {
            lines,
            colorable,
            pixels,
        }
    }

    /// The independent RGBA8 sheet for this chart, if it supplied any usable images.
    pub fn pixels(&self) -> Option<&Arc<RgbaImage>> {
        self.pixels.as_ref()
    }

    /// Count the lines eligible for a player texture, excluding text, painting and UI controllers.
    pub fn count(&self) -> usize {
        self.lines.iter().filter(|line| !matches!(line, Line::Other)).count()
    }

    /// Whether a player texture actually takes precedence over this chart's images.
    pub fn player_first(skin: Option<&Skin>) -> bool {
        skin.is_some_and(|skin| skin.line_priority == Prefer::Player && skin.sprite(Self::SLOT).is_ok())
    }

    /// Slot for an independently replaceable judgment-line image.
    pub const SLOT: Slot = Slot::normal(Part::JudgementLine);

    /// The resolved image source of each drawable line. A broken chart image affects only that line.
    pub fn sources(&self, skin: Option<&Skin>) -> impl Iterator<Item = LineSource> + '_ {
        let player_first = Self::player_first(skin);
        let fallback = if skin.is_some_and(|s| s.sprite(Self::SLOT).is_ok()) {
            Source::Player
        } else {
            Source::Default
        };
        self.lines.iter().enumerate().filter_map(move |(line, texture)| {
            let (source, problem) = match texture {
                Line::Other => return None,
                Line::Image(_) if !player_first => (Source::Chart, None),
                Line::Unavailable(problem) => (fallback, Some(*problem)),
                _ => (fallback, None),
            };
            Some(LineSource { line, source, problem })
        })
    }

    /// Summarize line sources off the draw path. Bound rows even for charts with thousands of lines.
    pub fn usage(&self, skin: Option<&Skin>) -> LineUsage {
        const ROWS: usize = 24;
        let mut usage = LineUsage::default();
        let mut other = Vec::new();
        for line in self.sources(skin) {
            match line.source {
                Source::Chart => usage.chart += 1,
                Source::Player => usage.player += 1,
                Source::Default => usage.builtin += 1,
            }
            if line.problem.is_some() {
                usage.damaged += 1;
                if usage.details.len() < ROWS {
                    usage.details.push(line);
                }
            } else if other.len() < ROWS {
                other.push(line);
            }
        }
        usage.details.extend(other.into_iter().take(ROWS - usage.details.len()));
        usage.details.sort_by_key(|line| line.line);
        usage
    }

    /// Select a frame directly by the renderer's GIF clock, without relying on any preceding draw.
    pub fn frame(&self, index: usize, clock: Option<GifClock>) -> Option<Region> {
        match self.lines.get(index)? {
            Line::Image(texture) => Some(texture.at(clock)),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_fragmented_sheet_keeps_small_images_after_an_animation_that_does_not_fit() {
        let frame = |width, height| {
            let mut frame = Frame::new(RgbaImage::new(1, 1), 0);
            frame.region.width = width;
            frame.region.height = height;
            frame
        };
        let contents = sheet(vec![
            vec![frame(1, ATLAS_EDGE)],
            vec![frame(ATLAS_EDGE, 1), frame(ATLAS_EDGE, 1)],
            vec![frame(1, 1)],
        ]);
        assert_eq!(contents.pixels.unwrap().dimensions(), (2, ATLAS_EDGE));
        assert!(contents.textures[0].is_ok());
        assert!(matches!(contents.textures[1], Err(Problem::Incompatible)));
        assert!(contents.textures[2].is_ok());
    }

    #[test]
    fn capped_details_favor_failures_while_totals_still_cover_the_complete_chart() {
        let mut lines = LineTextures::default();
        lines.lines.extend((0..100).map(|_| Line::Plain));
        lines.lines.push(Line::Other);
        lines.lines.push(Line::Unavailable(Problem::Missing));
        let report = lines.usage(None);
        assert_eq!((report.builtin, report.damaged), (101, 1));
        assert!(report.details.len() < report.builtin);
        assert_eq!(report.details.last().map(|line| line.line), Some(101));
        assert_eq!(report.details.last().unwrap().problem, Some(Problem::Missing));
    }
}
