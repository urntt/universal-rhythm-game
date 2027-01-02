//! Logical UI coordinates shared by the window, input hit testing and PNG snapshots.

use std::ops::Range;
use std::sync::Arc;

use image::RgbaImage;
use urg_client::stage::{NoteCounter, Stage};
use urg_renderer::batch::{Batch, Paint, Point, STRIDE};

use crate::model::StageTime;

/// Character budget for long or multiline scene labels.
pub const MAX_LABEL_CHARS: usize = 256;

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    pub fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self {
            x,
            y,
            w: w.max(0.0),
            h: h.max(0.0),
        }
    }

    pub fn right(self) -> f32 {
        self.x + self.w
    }

    pub fn bottom(self) -> f32 {
        self.y + self.h
    }

    pub fn cx(self) -> f32 {
        self.x + self.w * 0.5
    }

    pub fn cy(self) -> f32 {
        self.y + self.h * 0.5
    }

    pub fn inset(self, x: f32, y: f32) -> Self {
        Self::new(self.x + x, self.y + y, self.w - 2.0 * x, self.h - 2.0 * y)
    }

    pub fn intersection(self, other: Self) -> Self {
        let x = self.x.max(other.x);
        let y = self.y.max(other.y);
        Self::new(
            x,
            y,
            self.right().min(other.right()) - x,
            self.bottom().min(other.bottom()) - y,
        )
    }

    pub fn contains(self, point: [f32; 2]) -> bool {
        (self.x..self.right()).contains(&point[0]) && (self.y..self.bottom()).contains(&point[1])
    }
}

#[derive(Clone, Copy)]
pub enum Align {
    Left,
    Center,
    Right,
}

pub struct Text {
    pub value: String,
    pub bounds: Rect,
    pub area: Rect,
    pub size: f32,
    pub color: u32,
    pub opacity: f32,
    pub weight: u16,
    pub align: Align,
    pub shorten_middle: bool,
    /// Displayed bytes drawn highlighted in this color behind the text, as a field's selection.
    pub selection: Option<(std::ops::Range<usize>, u32)>,
}

pub struct Picture {
    /// Reuse the layer's texture even if older frames are still cached.
    pub is_movie: bool,
    pub image: Arc<RgbaImage>,
    pub clip: Option<Rect>,
    pub area: Rect,
    pub radius: f32,
    pub gain: f32,
}

/// A picture of an `extra.json` video, placed on the stage (D810).
pub struct Video {
    pub image: Arc<RgbaImage>,
    pub clip: Option<Rect>,
    /// Where it is on the frame, as `urg_client::videos::Placed` says, moved to the frame.
    pub placed: urg_client::videos::Placed,
}

pub enum Layer {
    Shapes(Range<usize>, Option<Rect>),
    Grade(Vec<[f32; STRIDE]>, Option<Rect>),
    Picture(Picture),
    Video(Video),
    Stage(Rect, Option<usize>),
    /// Text drawn as a picture among the layers, such as the combo under the notes (D807), with its weight and the
    /// share of its width left of its center point, 0.5 to center it (D808).
    Caption(urg_client::stage::Label, u16, f32),
}

/// Screen effects drawn over the first `layers` layers, inside `area`.
pub struct ScreenLayer {
    pub area: Rect,
    pub time: f32,
    pub passes: Vec<urg_client::screen::Pass>,
    /// The desktop text of each package shader, or `None` where it was refused (D802).
    pub programs: Vec<Option<String>>,
    pub layers: usize,
    /// How many of the scene's words are drawn under the effects, for a `global` effect over the song's title,
    /// score and combo (D807); 0 otherwise.
    pub words: usize,
}

#[derive(Default)]
pub struct Scene {
    pub size: [f32; 2],
    pub clear: u32,
    pub stage: Stage,
    pub notes: NoteCounter,
    pub stage_time: Option<StageTime>,
    // The Linux loop probe replays every display update, including those between monitor samples.
    #[cfg(all(test, target_os = "linux"))]
    pub drawn_visual: Option<f64>,
    pub shapes: Batch,
    pub words: Vec<Text>,
    pub layers: Vec<Layer>,
    /// Screen effects over the layers drawn before them (D796).
    pub screen: Option<ScreenLayer>,
    /// Words drawn with the stage over its fixed shapes and under its notes, such as the combo on the ring's disc
    /// (D809), each with its weight and anchor.
    pub floor: Vec<(urg_client::stage::Label, u16, f32)>,
    /// A skinned combo grade shares the text's place between the ring and its notes.
    pub floor_grade: Vec<[f32; STRIDE]>,
    first: usize,
    clip: Option<Rect>,
}

impl Scene {
    /// Chart layers may have a narrower viewport than the stage that positions them.
    pub fn stage_clip(&self, area: Rect) -> Rect {
        let [x, y] = self.stage.inset;
        area.inset(x as f32, y as f32)
    }

    /// Where the chart was drawn in this frame.
    pub fn stage_area(&self) -> Option<Rect> {
        self.layers.iter().find_map(|layer| match layer {
            Layer::Stage(area, _) => Some(*area),
            _ => None,
        })
    }

    pub fn begin(&mut self, size: [f32; 2], background: u32) {
        self.size = size;
        self.clear = background;
        self.shapes.clear();
        self.stage.clear();
        self.stage_time = None;
        #[cfg(all(test, target_os = "linux"))]
        {
            self.drawn_visual = None;
        }
        self.words.clear();
        self.layers.clear();
        self.screen = None;
        self.floor.clear();
        self.floor_grade.clear();
        self.first = 0;
        self.clip = None;
    }

    pub fn clip(&mut self, area: Option<Rect>) {
        self.flush();
        self.clip = area;
    }

    pub fn flush(&mut self) {
        let end = self.shapes.instances();
        if end > self.first {
            self.layers.push(Layer::Shapes(self.first..end, self.clip));
            self.first = end;
        }
    }

    pub fn game(&mut self, area: Rect, sample: Option<StageTime>) {
        self.flush();
        self.stage_time = sample;
        self.layers.push(Layer::Stage(area, sample.map(|_| self.notes.count())));
    }

    /// Draw `passes` over everything drawn so far inside `area`, at chart time `time` (D796), and over the words
    /// so far when `covers_words` (D807).
    pub fn screen_effects(
        &mut self,
        area: Rect,
        time: f32,
        passes: Vec<urg_client::screen::Pass>,
        programs: Vec<Option<String>>,
        covers_words: bool,
    ) {
        self.flush();
        if !passes.is_empty() {
            self.screen = Some(ScreenLayer {
                area,
                time,
                passes,
                programs,
                layers: self.layers.len(),
                words: if covers_words { self.words.len() } else { 0 },
            });
        }
    }

    /// Draw `text` centered on `center` at this point among the layers, so what is drawn later covers it, unlike
    /// [`Scene::label`], which is drawn over the whole frame.
    #[allow(clippy::too_many_arguments)]
    pub fn caption(
        &mut self,
        center: (f32, f32),
        text: impl Into<String>,
        size: f32,
        color: u32,
        weight: u16,
        opacity: f32,
    ) {
        let [_, red, green, blue] = color.to_be_bytes();
        let label = urg_client::stage::Label {
            text: text.into(),
            center: point(center.0, center.1),
            angle: 0.0,
            scale: [1.0, 1.0],
            size: size.into(),
            color: [red, green, blue],
            opacity: opacity.into(),
        };
        self.styled_caption(label, weight, 0.5);
    }

    /// Draw `label` with the stage drawn next, over its fixed shapes and under its notes (D809).
    pub fn floor_caption(&mut self, label: urg_client::stage::Label, weight: u16, anchor: f32) {
        self.floor.push((label, weight, anchor));
    }

    /// Transform the HUD label like carried text, without turning a numeric Break back into a word.
    pub fn combo_image(
        &mut self,
        at: (f32, f32),
        anchor: f32,
        size: f32,
        opacity: f32,
        carried: Option<urg_client::attach::Carried>,
        floor: bool,
    ) -> bool {
        let Some(art) = self.stage.combo_grade.as_ref().and_then(|grade| grade.art.as_ref()) else {
            return false;
        };
        let origin = [f64::from(at.0), f64::from(at.1)];
        let [sx, sy] = carried.map_or([1.0; 2], |part| part.scale);
        let (sin, cos) = carried.map_or(0.0, |part| part.angle).to_radians().sin_cos();
        let tint = carried.map_or([255; 3], |part| part.color);
        let alpha = opacity * carried.map_or(1.0, |part| part.opacity as f32);
        let mut rows = Vec::with_capacity(art.layers.len());
        for &source in &art.layers {
            let mut row = source;
            let local = [
                origin[0] + f64::from((row[0] + (0.5 - anchor) * art.size[0]) * size),
                origin[1] + f64::from(row[1] * size),
            ];
            let [x, y] = carried.map_or(local, |part| part.place(local, origin, origin));
            row[0] = x as f32;
            row[1] = y as f32;
            // As in Batch::sprite, a horizontal mirror is a half turn plus a vertical mirror.
            row[2] = (cos * sx.signum()) as f32;
            row[3] = (sin * sx.signum()) as f32;
            row[4] *= size * sx.abs() as f32;
            row[5] *= size * sy.abs() as f32;
            if (sx < 0.0) != (sy < 0.0) {
                row[7] = -1.0 - row[7];
            }
            for (component, channel) in row[8..11].iter_mut().zip(tint) {
                *component *= f32::from(channel) / 255.0;
            }
            row[11] *= alpha;
            if row[4] > 0.0 && row[5] > 0.0 && row[11] > 0.0 && row.iter().all(|v| v.is_finite()) {
                rows.push(row);
            }
        }
        if floor {
            self.floor_grade = rows;
        } else if !rows.is_empty() {
            self.flush();
            self.layers.push(Layer::Grade(rows, self.clip));
        }
        true
    }

    /// Draw `label` at this point among the layers, turned and scaled about `label.center`, with `anchor` of its
    /// width to the left of that point: 0 to start it there, 1 to end it there (D808).
    pub fn styled_caption(&mut self, label: urg_client::stage::Label, weight: u16, anchor: f32) {
        self.flush();
        self.layers.push(Layer::Caption(label, weight, anchor));
    }

    /// Draw a video frame separately from persistent artwork of the same size.
    pub fn movie_frame(&mut self, image: &Arc<RgbaImage>, area: Rect, radius: f32, gain: f32) {
        self.push_picture(image, area, radius, gain, true);
    }

    /// Draw a video picture placed on the stage that starts at `origin` (D810).
    pub fn video(&mut self, image: Arc<RgbaImage>, origin: (f32, f32), mut placed: urg_client::videos::Placed) {
        self.flush();
        placed.center[0] += f64::from(origin.0);
        placed.center[1] += f64::from(origin.1);
        self.layers.push(Layer::Video(Video {
            image,
            clip: self.clip,
            placed,
        }));
    }

    pub fn picture(&mut self, image: &Arc<RgbaImage>, area: Rect, radius: f32, gain: f32) {
        self.push_picture(image, area, radius, gain, false);
    }

    fn push_picture(&mut self, image: &Arc<RgbaImage>, area: Rect, radius: f32, gain: f32, is_movie: bool) {
        self.flush();
        self.layers.push(Layer::Picture(Picture {
            is_movie,
            image: image.clone(),
            clip: self.clip,
            area,
            radius,
            gain,
        }));
    }

    pub fn panel(&mut self, r: Rect, radius: f32, paint: Paint) {
        self.shapes.rect(
            point(r.cx(), r.cy()),
            [r.w.into(), r.h.into()],
            0.0,
            radius.into(),
            paint,
        );
    }

    pub fn line(&mut self, start: (f32, f32), end: (f32, f32), thickness: f32, paint: Paint) {
        self.shapes
            .line(point(start.0, start.1), point(end.0, end.1), thickness.into(), paint);
    }

    pub fn disc(&mut self, x: f32, y: f32, radius: f32, paint: Paint) {
        self.shapes.circle(point(x, y), radius.into(), paint);
    }

    // Preserve distinguishing model numbers and filename extensions on narrow screens.
    pub fn name(&mut self, area: Rect, text: impl Into<String>, size: f32, color: u32, weight: u16, align: Align) {
        let index = self.words.len();
        self.label(area, text, size, color, weight, align);
        if let Some(word) = self.words.get_mut(index) {
            word.shorten_middle = true;
        }
    }

    pub fn label(&mut self, area: Rect, text: impl Into<String>, size: f32, color: u32, weight: u16, align: Align) {
        self.faded_label(area, text, (size, color, weight, 1.0), align);
    }

    pub fn faded_label(
        &mut self,
        area: Rect,
        text: impl Into<String>,
        (size, color, weight, opacity): (f32, u32, u16, f32),
        align: Align,
    ) {
        if area.w <= 1.0 || area.h <= 1.0 || opacity <= 0.0 {
            return;
        }
        let value = text.into();
        if value.is_empty() {
            return;
        }
        let value = if value.len() > 512 || value.contains(['\r', '\n']) {
            value
                .chars()
                .take(MAX_LABEL_CHARS)
                .filter(|c| !c.is_control())
                .collect()
        } else {
            value
        };
        let bounds = self.clip.map_or(area, |clip| area.intersection(clip));
        if bounds.w <= 0.0 || bounds.h <= 0.0 {
            return;
        }
        self.words.push(Text {
            bounds,
            area,
            value,
            size,
            color,
            weight,
            align,
            opacity,
            shorten_middle: false,
            selection: None,
        });
    }
}

pub fn point(x: f32, y: f32) -> Point {
    Point(x.into(), y.into())
}
