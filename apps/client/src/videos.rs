//! The videos of a package's `extra.json`, placed on the stage as Phira places them (D810).
//!
//! Checked against `prpr/src/core/video.rs` and `prpr/src/core/chart.rs` of `TeamFlos/phira`, GPL-3.0; only the
//! behavior is followed, no code is used:
//!
//! - A video plays from its start, once, for as long as it lasts, without its sound. Before its start and after its
//!   end nothing is drawn, and neither is it before its first picture has been decoded.
//! - It fills the chart's area, the canvas of the judgment lines fitted to the stage, as its `scale` says:
//!   `cropCenter` covers it and cuts what sticks out, `inside` shows all of it, `fit` stretches it. It is drawn over
//!   the background and under the lines, in the file's order.
//! - Its `alpha` is its opacity and its `dim` darkens it: its colors are multiplied by 1 − dim.
//! - A video attached to a line is centered on the line's position times `positionXFactor` and `positionYFactor`,
//!   and turned by the line's rotation times `rotationFactor`. Phira turns it the other way from the line, so a
//!   factor of 1 turns it counterclockwise as the line turns clockwise; the player does the same. It takes the
//!   line's color, or the color of a line without one. Its `scaleXMode` and `scaleYMode` stretch it by the line's
//!   scale from its left or top edge (1) or cut it to that share about its middle (2); a negative scale mirrors it.
//!   The line's opacity does not fade it, and `alphaFactor` and `tintFactor` are read but not used.

use urg_format_pez::extra::{self, Video, VideoScale};
use urg_renderer::lines::LineScene;
use urg_urc::Document;
use urg_wasm::Chart;

use crate::stage::LINE_COLOR;

/// The videos of a package, with the chart's offset that turns song time into the file's time.
#[derive(Debug, Clone)]
pub struct Videos {
    list: Vec<Video>,
    offset: f64,
}

/// What the host knows of a video it has opened.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Clip {
    /// How long it lasts in seconds, or `None` when its file does not say, which plays it to the end of the song.
    pub duration: Option<f64>,
    /// The size of its pictures in pixels.
    pub size: [f64; 2],
}

/// Where a video is drawn on a frame, in pixels of the stage with `y` down.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Placed {
    /// The video's place in the file.
    pub index: usize,
    /// How far into the video the frame is, in seconds.
    pub elapsed: f64,
    /// The middle of the drawn picture.
    pub center: [f64; 2],
    /// Half its width and height before it is turned.
    pub half: [f64; 2],
    /// The clockwise turn in degrees.
    pub angle: f64,
    /// How much of the picture the drawn part shows across and down, about its middle: a point `local` from the
    /// center samples the picture at `local / (2 × half) × uv_scale + 0.5`. A negative share mirrors it.
    pub uv_scale: [f64; 2],
    /// The opacity from 0 to 1.
    pub opacity: f64,
    /// The color its picture is multiplied by, each channel from 0 to 1, with the dim applied.
    pub color: [f64; 3],
}

impl Videos {
    /// The videos of a package's `extra.json`, if the document keeps one that lists any.
    pub fn of(source: &Chart, document: &Document, chart_offset: f64) -> Option<Self> {
        let resource = document.resource(extra::RESOURCE_ID)?;
        let parsed = extra::parse(source.file_bytes(&resource.path)?).ok()?;
        (!parsed.videos.is_empty()).then_some(Self {
            list: parsed.videos,
            offset: chart_offset,
        })
    }

    /// The videos, in the file's order.
    pub fn list(&self) -> &[Video] {
        &self.list
    }

    /// How far into video `index` song time `seconds` is, or `None` before it starts or after `duration`.
    pub fn elapsed(&self, index: usize, seconds: f64, duration: Option<f64>) -> Option<f64> {
        let video = self.list.get(index)?;
        let elapsed = seconds - self.offset - video.start;
        (elapsed >= 0.0 && duration.is_none_or(|duration| elapsed < duration)).then_some(elapsed)
    }

    /// Where each video that plays at song time `seconds` is drawn on a stage `size` pixels wide and high, over the
    /// lines of `scene`, given what the host knows of each, by its place in the file. A video the host has not opened
    /// is left out.
    pub fn place(&self, scene: &LineScene, seconds: f64, size: [f64; 2], clips: &[Option<Clip>]) -> Vec<Placed> {
        let [r, g, b] = LINE_COLOR;
        self.place_with_indicator(
            scene,
            seconds,
            size,
            clips,
            [r, g, b, crate::skins::Skin::DEFAULT_COLORS[0].alpha],
        )
    }

    /// Like [`Self::place`], using the player's effective line tint when a video follows a line without color events.
    pub fn place_with_indicator(
        &self,
        scene: &LineScene,
        seconds: f64,
        size: [f64; 2],
        clips: &[Option<Clip>],
        tint: [u8; 4],
    ) -> Vec<Placed> {
        let (width, height) = scene.canvas_size();
        let scale = (size[0] / width).min(size[1] / height);
        if !(scale.is_finite() && scale > 0.0 && seconds.is_finite()) {
            return Vec::new();
        }
        let area = [width * scale, height * scale];
        let middle = [size[0] / 2.0, size[1] / 2.0];
        let time = seconds - self.offset;
        let mut placed = Vec::new();
        for (index, video) in self.list.iter().enumerate() {
            let Some(clip) = clips.get(index).copied().flatten() else {
                continue;
            };
            let Some(elapsed) = self.elapsed(index, seconds, clip.duration) else {
                continue;
            };
            if !(clip.size[0] > 0.0 && clip.size[1] > 0.0) {
                continue;
            }
            // The area the picture fills, from its top left corner, and the share of the picture it shows.
            let mut rect = [-area[0] / 2.0, -area[1] / 2.0, area[0], area[1]];
            let mut share = shown(video.scale, area, clip.size);
            let mut origin = [0.0, 0.0];
            let mut angle = 0.0;
            let mut color = [1.0; 3];
            let mut opacity = 1.0;
            if let Some(attach) = video.attach {
                let Some((pose, look)) = scene.line_state(attach.line, seconds) else {
                    continue;
                };
                origin = [
                    pose.x * attach.position_x_factor * scale,
                    -pose.y * attach.position_y_factor * scale,
                ];
                angle = -pose.rotation * attach.rotation_factor;
                let [r, g, b, a] = tint;
                let rgb = look.color.unwrap_or_else(|| {
                    opacity = f64::from(a) / 255.0;
                    [r, g, b]
                });
                color = rgb.map(|channel| f64::from(channel) / 255.0);
                for (axis, (mode, factor)) in [(attach.scale_x_mode, look.scale_x), (attach.scale_y_mode, look.scale_y)]
                    .into_iter()
                    .enumerate()
                {
                    match mode {
                        1 => rect[2 + axis] *= factor.abs(),
                        2 => {
                            let clip = factor.abs().min(1.0);
                            rect[axis] += rect[2 + axis] * (1.0 - clip) / 2.0;
                            rect[2 + axis] *= clip;
                            share[axis] *= clip;
                        }
                        _ => continue,
                    }
                    if factor < 0.0 {
                        share[axis] = -share[axis];
                    }
                }
            }
            let alpha = video.alpha_at(time) * opacity;
            let gain = 1.0 - video.dim_at(time);
            // Where the picture does not reach, Phira draws nothing, so the drawn part narrows to the picture.
            let reach = share.map(|share| 1.0f64.min(1.0 / share.abs()));
            let half = [rect[2] / 2.0 * reach[0], rect[3] / 2.0 * reach[1]];
            let local = [rect[0] + rect[2] / 2.0, rect[1] + rect[3] / 2.0];
            let (sin, cos) = angle.to_radians().sin_cos();
            let center = [
                middle[0] + origin[0] + local[0] * cos - local[1] * sin,
                middle[1] + origin[1] + local[0] * sin + local[1] * cos,
            ];
            let uv_scale = [0, 1].map(|axis| share[axis].clamp(-1.0, 1.0));
            if half.iter().chain(&center).chain(&uv_scale).any(|n| !n.is_finite()) {
                continue;
            }
            placed.push(Placed {
                index,
                elapsed,
                center,
                half: half.map(f64::abs),
                angle,
                uv_scale,
                opacity: alpha.clamp(0.0, 1.0),
                color: color.map(|channel| (channel * gain).clamp(0.0, 1.0)),
            });
        }
        placed
    }
}

/// The share of a picture `picture` pixels in size that an area `area` in size shows across and down: below 1 where
/// the picture is cut, above 1 where it does not reach the area's edges.
fn shown(scale: VideoScale, area: [f64; 2], picture: [f64; 2]) -> [f64; 2] {
    let wanted = area[0] / area[1];
    let actual = picture[0] / picture[1];
    match scale {
        VideoScale::CropCenter if wanted > actual => [1.0, actual / wanted],
        VideoScale::CropCenter => [wanted / actual, 1.0],
        VideoScale::Inside if wanted > actual => [wanted / actual, 1.0],
        VideoScale::Inside => [1.0, actual / wanted],
        VideoScale::Fit => [1.0, 1.0],
    }
}

#[cfg(test)]
mod tests;
