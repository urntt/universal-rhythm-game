//! Phira's `extra.json`: screen effects drawn over a chart, and videos played with it (D796).
//!
//! The file sits next to the chart in a package. Phira reads it as follows (checked against `prpr/src/parse/extra.rs`
//! and `prpr/src/core/effect.rs` of `TeamFlos/phira`, GPL-3.0; only the behavior is followed, no code is used):
//!
//! - `bpm` is one number or a list of `{time, bpm}` with the time as an RPE beat `[whole, numerator,
//!   denominator]`. It converts the beats of this file to seconds on its own, independent of the chart.
//! - Each of `effects` is drawn from its `start` beat up to, but not including, its `end` beat. `shader` names one
//!   of Phira's ten built-in effects ([`Preset`]) or, starting with `/`, a GLSL ES 1.00 fragment shader file of the
//!   package ([`Shader::Custom`]). `global` draws it over the whole screen rather than the chart only.
//! - Each of `vars` sets a uniform of the shader: a number, a pair of numbers, or a color of four numbers from 0 to
//!   255, either fixed or as a list of RPE-style events `{startTime, endTime, start, end, easingType, easingLeft,
//!   easingRight}`. Between events, and after the last, the value of the previous event's end holds; before the
//!   first, its start. A uniform the file leaves out takes the shader's default.
//! - The shader also gets `time`, the song time in seconds, and `screenSize`, the size of the picture in pixels.
//!
//! The player gives the uniforms a frame needs with [`Extra::active`].

use std::collections::BTreeMap;

use serde_json::Value;
use urg_urc::FormatError;
use urg_urc::animation::ease;
use urg_urc::line::EasingCurve;

/// The name of the file in a package.
pub const FILE: &str = "extra.json";

/// The ID of the resource a package's `extra.json` is kept under in URC.
pub const RESOURCE_ID: &str = "pez_extra";

/// The effects and videos of an `extra.json`, with times in song seconds before the chart's offset.
#[derive(Debug, Clone, PartialEq)]
pub struct Extra {
    /// The screen effects, in the order the file lists them, which is the order they are applied in.
    pub effects: Vec<Effect>,
    /// The videos, in the order the file lists them, which is the order they are drawn in.
    pub videos: Vec<Video>,
}

/// One screen effect.
#[derive(Debug, Clone, PartialEq)]
pub struct Effect {
    /// When it starts, in seconds.
    pub start: f64,
    /// When it ends, in seconds; it is not drawn at this moment.
    pub end: f64,
    /// What it draws.
    pub shader: Shader,
    /// The uniforms the file sets, by name.
    pub vars: BTreeMap<String, Var>,
    /// Whether it covers the whole screen rather than the chart only.
    pub global: bool,
}

/// A video an `extra.json` plays with the chart (D810), as Phira plays it: from `start` once through to its end,
/// without its sound, over the background and under the judgment lines.
#[derive(Debug, Clone, PartialEq)]
pub struct Video {
    /// The file in the package.
    pub path: String,
    /// When it starts, in seconds.
    pub start: f64,
    /// How the picture fills the chart's area.
    pub scale: VideoScale,
    /// Its opacity from 0 to 1, or `None` for fully opaque.
    pub alpha: Option<Var>,
    /// How far it is darkened, from 0 (not at all) to 1 (black), or `None` for not at all.
    pub dim: Option<Var>,
    /// The judgment line it moves with, or `None` to fill the chart's area.
    pub attach: Option<VideoAttach>,
}

impl Video {
    /// Its opacity at `time` seconds.
    pub fn alpha_at(&self, time: f64) -> f64 {
        number(self.alpha.as_ref(), time, 1.0)
    }

    /// How far it is darkened at `time` seconds.
    pub fn dim_at(&self, time: f64) -> f64 {
        number(self.dim.as_ref(), time, 0.0)
    }
}

fn number(var: Option<&Var>, time: f64, default: f64) -> f64 {
    match var.and_then(|var| var.at(time)) {
        Some(Uniform::Float(value)) => f64::from(value),
        _ => default,
    }
}

/// How a video's picture fills its area, as Phira's `scale` names it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum VideoScale {
    /// `cropCenter`: it covers the area, cut evenly at the sides that stick out.
    #[default]
    CropCenter,
    /// `inside`: all of it shows inside the area, which stays clear where it does not reach.
    Inside,
    /// `fit`: it is stretched to the area.
    Fit,
}

/// How a video moves with a judgment line (D810), as Phira reads `attach`. Phira reads `alphaFactor` and
/// `tintFactor` but does not use them, so neither does the player.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct VideoAttach {
    /// The line's place in the chart's lines.
    pub line: usize,
    /// How much of the line's horizontal position the video takes.
    pub position_x_factor: f64,
    /// How much of the line's vertical position the video takes.
    pub position_y_factor: f64,
    /// How much of the line's rotation the video takes.
    pub rotation_factor: f64,
    /// `alphaFactor`, kept but not used.
    pub alpha_factor: f64,
    /// `tintFactor`, kept but not used.
    pub tint_factor: f64,
    /// How the line's horizontal scale changes the video: 0 not at all, 1 stretching it from its left edge, 2
    /// cutting it to that share about its middle. A negative scale mirrors it in either mode.
    pub scale_x_mode: u8,
    /// The same for the vertical scale, stretching from its top edge.
    pub scale_y_mode: u8,
}

/// The shader of an effect.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Shader {
    /// One of Phira's built-in effects.
    Preset(Preset),
    /// A GLSL ES 1.00 fragment shader in the package, by its path without the leading `/`.
    Custom(String),
}

/// Phira's built-in screen effects, by the names charts use.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Preset {
    /// `chromatic`: the colors split along the line from the center.
    Chromatic,
    /// `circleBlur`: each pixel takes the brightest one within a circle around it.
    CircleBlur,
    /// `fisheye`: the picture bulges out, or in for a negative power.
    Fisheye,
    /// `glitch`: rows shift sideways and the red and blue channels split, at random moments.
    Glitch,
    /// `grayscale`: the colors fade to their luminance.
    Grayscale,
    /// `noise`: each pixel is taken from a random place nearby.
    Noise,
    /// `pixel`: the picture is drawn in large square pixels.
    Pixel,
    /// `radialBlur`: the picture is smeared toward a center.
    RadialBlur,
    /// `shockwave`: a ring around a center bends the picture.
    Shockwave,
    /// `vignette`: the edges fade to a color.
    Vignette,
}

impl Preset {
    /// Every preset, in the order of their names.
    pub const ALL: [Self; 10] = [
        Self::Chromatic,
        Self::CircleBlur,
        Self::Fisheye,
        Self::Glitch,
        Self::Grayscale,
        Self::Noise,
        Self::Pixel,
        Self::RadialBlur,
        Self::Shockwave,
        Self::Vignette,
    ];

    /// The name a chart uses.
    pub fn name(self) -> &'static str {
        match self {
            Self::Chromatic => "chromatic",
            Self::CircleBlur => "circleBlur",
            Self::Fisheye => "fisheye",
            Self::Glitch => "glitch",
            Self::Grayscale => "grayscale",
            Self::Noise => "noise",
            Self::Pixel => "pixel",
            Self::RadialBlur => "radialBlur",
            Self::Shockwave => "shockwave",
            Self::Vignette => "vignette",
        }
    }

    /// The preset a chart names, if any.
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|preset| preset.name() == name)
    }

    /// The uniforms the preset reads besides `time` and `screenSize`, with the defaults Phira gives them.
    pub fn defaults(self) -> &'static [(&'static str, Uniform)] {
        use Uniform::{Color, Float};
        match self {
            Self::Chromatic => &[("sampleCount", Float(3.0)), ("power", Float(0.01))],
            Self::CircleBlur => &[("size", Float(10.0))],
            Self::Fisheye => &[("power", Float(-0.1))],
            Self::Glitch => &[
                ("power", Float(0.03)),
                ("rate", Float(0.6)),
                ("speed", Float(5.0)),
                ("blockCount", Float(30.5)),
                ("colorRate", Float(0.01)),
            ],
            Self::Grayscale => &[("factor", Float(1.0))],
            Self::Noise => &[("seed", Float(81.0)), ("power", Float(0.03))],
            Self::Pixel => &[("size", Float(10.0))],
            Self::RadialBlur => &[
                ("centerX", Float(0.5)),
                ("centerY", Float(0.5)),
                ("power", Float(0.01)),
                ("sampleCount", Float(6.0)),
            ],
            Self::Shockwave => &[
                ("progress", Float(0.2)),
                ("centerX", Float(0.5)),
                ("centerY", Float(0.5)),
                ("width", Float(0.1)),
                ("distortion", Float(0.8)),
                ("expand", Float(10.0)),
            ],
            Self::Vignette => &[
                ("color", Color([0.0, 0.0, 0.0, 1.0])),
                ("extend", Float(0.25)),
                ("radius", Float(15.0)),
            ],
        }
    }
}

/// The value of a uniform.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Uniform {
    /// A number.
    Float(f32),
    /// A pair of numbers.
    Vec2([f32; 2]),
    /// A color, each channel from 0 to 1.
    Color([f32; 4]),
}

impl Uniform {
    fn lerp(self, to: Self, t: f32) -> Self {
        let mix = |a: f32, b: f32| a + (b - a) * t;
        match (self, to) {
            (Self::Float(a), Self::Float(b)) => Self::Float(mix(a, b)),
            (Self::Vec2(a), Self::Vec2(b)) => Self::Vec2([mix(a[0], b[0]), mix(a[1], b[1])]),
            (Self::Color(a), Self::Color(b)) => Self::Color([0, 1, 2, 3].map(|i| mix(a[i], b[i]))),
            _ => self,
        }
    }
}

/// A uniform an effect sets.
#[derive(Debug, Clone, PartialEq)]
pub enum Var {
    /// One value throughout.
    Fixed(Uniform),
    /// Values that change, by time.
    Keys(Vec<Key>),
}

/// A value at a moment, and how the value goes on to the next one.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Key {
    /// When, in seconds.
    pub time: f64,
    /// The value.
    pub value: Uniform,
    /// How it changes to the next key's value, or `None` to hold until it.
    pub easing: Option<Easing>,
}

/// An easing curve over part of its course, as RPE's `easingLeft` and `easingRight` choose.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Easing {
    /// The curve.
    pub curve: EasingCurve,
    /// Where the part starts, from 0 to 1.
    pub left: f64,
    /// Where the part ends, from 0 to 1.
    pub right: f64,
}

impl Easing {
    fn apply(self, t: f64) -> f64 {
        let Self { curve, left, right } = self;
        if left == 0.0 && right == 1.0 {
            return ease(curve, t);
        }
        let from = ease(curve, left);
        let span = ease(curve, right) - from;
        if span == 0.0 || !span.is_finite() {
            return t;
        }
        (ease(curve, left + (right - left) * t) - from) / span
    }
}

impl Var {
    /// The value at `time` seconds.
    pub fn at(&self, time: f64) -> Option<Uniform> {
        let keys = match self {
            Self::Fixed(value) => return Some(*value),
            Self::Keys(keys) => keys,
        };
        let next = keys.partition_point(|key| key.time <= time);
        let Some(from) = next.checked_sub(1).and_then(|index| keys.get(index)) else {
            return keys.first().map(|key| key.value);
        };
        let (Some(to), Some(easing)) = (keys.get(next), from.easing) else {
            return Some(from.value);
        };
        let span = to.time - from.time;
        let t = if span > 0.0 { (time - from.time) / span } else { 1.0 };
        Some(from.value.lerp(to.value, easing.apply(t.clamp(0.0, 1.0)) as f32))
    }
}

/// An effect drawn in a frame, with every uniform it reads.
#[derive(Debug, Clone, PartialEq)]
pub struct Active<'a> {
    /// The effect.
    pub effect: &'a Effect,
    /// Each uniform the preset reads or the file sets, by name, without `time` and `screenSize`.
    pub uniforms: Vec<(&'a str, Uniform)>,
}

impl Extra {
    /// The effects drawn at `time` seconds, in the order they are applied, with their uniforms.
    pub fn active(&self, time: f64) -> Vec<Active<'_>> {
        self.effects
            .iter()
            .filter(|effect| effect.start <= time && time < effect.end)
            .map(|effect| {
                let mut uniforms: Vec<(&str, Uniform)> = match &effect.shader {
                    Shader::Preset(preset) => preset
                        .defaults()
                        .iter()
                        .filter(|(name, _)| !effect.vars.contains_key(*name))
                        .copied()
                        .collect(),
                    Shader::Custom(_) => Vec::new(),
                };
                uniforms.extend(
                    effect
                        .vars
                        .iter()
                        .filter_map(|(name, var)| Some((name.as_str(), var.at(time)?))),
                );
                Active { effect, uniforms }
            })
            .collect()
    }

    /// The custom shader files the effects use, each once.
    pub fn shader_files(&self) -> Vec<&str> {
        let mut files: Vec<&str> = self
            .effects
            .iter()
            .filter_map(|effect| match &effect.shader {
                Shader::Custom(path) => Some(path.as_str()),
                Shader::Preset(_) => None,
            })
            .collect();
        files.sort_unstable();
        files.dedup();
        files
    }
}

/// Seconds from beats along a tempo list that starts at beat 0.
struct Tempo(Vec<(f64, f64)>);

impl Tempo {
    fn seconds(&self, beat: f64) -> f64 {
        let mut seconds = 0.0;
        for (index, &(start, bpm)) in self.0.iter().enumerate() {
            let end = self.0.get(index + 1).map_or(f64::INFINITY, |next| next.0).min(beat);
            if end > start {
                seconds += (end - start) * 60.0 / bpm;
            }
            if beat < self.0.get(index + 1).map_or(f64::INFINITY, |next| next.0) {
                break;
            }
        }
        // Before the first entry the first tempo extends back, as in a chart.
        if let Some(&(start, bpm)) = self.0.first()
            && beat < start
        {
            seconds -= (start - beat) * 60.0 / bpm;
        }
        seconds
    }
}

fn invalid(reason: impl Into<String>) -> FormatError {
    FormatError::Unreadable {
        message: format!("{FILE}: {}", reason.into()),
        location: None,
    }
}

fn beat(value: &Value, what: &str) -> Result<f64, FormatError> {
    let parts = value
        .as_array()
        .filter(|parts| parts.len() == 3)
        .and_then(|parts| parts.iter().map(Value::as_f64).collect::<Option<Vec<_>>>())
        .ok_or_else(|| invalid(format!("{what} is not a beat [whole, numerator, denominator]")))?;
    let beat = parts[0] + if parts[2] == 0.0 { 0.0 } else { parts[1] / parts[2] };
    beat.is_finite()
        .then_some(beat)
        .ok_or_else(|| invalid(format!("{what} is not a finite beat")))
}

fn uniform(value: &Value) -> Option<Uniform> {
    if let Some(number) = value.as_f64() {
        return Some(Uniform::Float(number as f32));
    }
    let numbers: Vec<f64> = value.as_array()?.iter().map(Value::as_f64).collect::<Option<_>>()?;
    match numbers[..] {
        [x, y] => Some(Uniform::Vec2([x as f32, y as f32])),
        // Phira reads a color as four bytes.
        [r, g, b, a] => Some(Uniform::Color(
            [r, g, b, a].map(|channel| (channel.clamp(0.0, 255.0) / 255.0) as f32),
        )),
        _ => None,
    }
}

fn var(value: &Value, tempo: &Tempo, name: &str) -> Result<Var, FormatError> {
    if let Some(fixed) = uniform(value) {
        return Ok(Var::Fixed(fixed));
    }
    let events = value
        .as_array()
        .filter(|events| !events.is_empty())
        .ok_or_else(|| invalid(format!("`{name}` is neither a value nor a list of events")))?;
    let mut keys = Vec::with_capacity(events.len() * 2);
    for event in events {
        let field = |key: &str| {
            event
                .get(key)
                .ok_or_else(|| invalid(format!("an event of `{name}` has no `{key}`")))
        };
        let start = uniform(field("start")?).ok_or_else(|| invalid(format!("`{name}` has an unreadable start")))?;
        let end = uniform(field("end")?).ok_or_else(|| invalid(format!("`{name}` has an unreadable end")))?;
        let curve = event
            .get("easingType")
            .and_then(Value::as_i64)
            .and_then(|id| urg_format_rpe::curve_from_id(id.max(1)))
            .unwrap_or(EasingCurve::Linear);
        let left = event.get("easingLeft").and_then(Value::as_f64).unwrap_or(0.0);
        let right = event.get("easingRight").and_then(Value::as_f64).unwrap_or(1.0);
        keys.push(Key {
            time: tempo.seconds(beat(field("startTime")?, "an event start")?),
            value: start,
            easing: Some(Easing { curve, left, right }),
        });
        keys.push(Key {
            time: tempo.seconds(beat(field("endTime")?, "an event end")?),
            value: end,
            easing: None,
        });
    }
    // Phira keeps the file's order. A stable sort leaves events that are already in order as they are.
    keys.sort_by(|a, b| a.time.total_cmp(&b.time));
    Ok(Var::Keys(keys))
}

fn read_video(video: &Value, tempo: &Tempo) -> Option<Video> {
    let path = video.get("path")?.as_str()?.to_owned();
    let start = video
        .get("time")
        .map_or(Ok(0.0), |time| beat(time, "a video time"))
        .ok()?;
    let scale = match video.get("scale").map(Value::as_str) {
        None => VideoScale::CropCenter,
        Some(Some("cropCenter")) => VideoScale::CropCenter,
        Some(Some("inside")) => VideoScale::Inside,
        Some(Some("fit")) => VideoScale::Fit,
        Some(_) => return None,
    };
    // Phira holds a default from the start of the song when the first event starts after beat 0.
    let animation = |name: &str, default: f32| -> Option<Option<Var>> {
        let Some(value) = video.get(name) else {
            return Some(None);
        };
        let mut var = var(value, tempo, name).ok()?;
        if let Var::Keys(keys) = &mut var {
            let first = value
                .as_array()?
                .first()?
                .get("startTime")
                .and_then(|time| beat(time, name).ok())?;
            if first != 0.0 {
                keys.insert(
                    0,
                    Key {
                        time: 0.0,
                        value: Uniform::Float(default),
                        easing: None,
                    },
                );
            }
        }
        Some(Some(var))
    };
    let alpha = animation("alpha", 1.0)?;
    let dim = animation("dim", 0.0)?;
    let attach = match video.get("attach") {
        None | Some(Value::Null) => None,
        Some(attach) => {
            let factor = |name: &str| attach.get(name).map_or(Some(1.0), Value::as_f64);
            let mode = |name: &str| {
                attach
                    .get(name)
                    .map_or(Some(0), |mode| mode.as_u64().and_then(|mode| u8::try_from(mode).ok()))
            };
            Some(VideoAttach {
                line: usize::try_from(attach.get("line")?.as_u64()?).ok()?,
                position_x_factor: factor("positionXFactor")?,
                position_y_factor: factor("positionYFactor")?,
                rotation_factor: factor("rotationFactor")?,
                alpha_factor: factor("alphaFactor")?,
                tint_factor: factor("tintFactor")?,
                scale_x_mode: mode("scaleXMode")?,
                scale_y_mode: mode("scaleYMode")?,
            })
        }
    };
    Some(Video {
        path,
        start: tempo.seconds(start),
        scale,
        alpha,
        dim,
        attach,
    })
}

/// Read an `extra.json`.
///
/// # Errors
///
/// Returns [`FormatError::Unreadable`] when the file is not JSON or a field cannot be read as Phira reads it, such as
/// a beat that is not three numbers or an unknown built-in shader.
pub fn parse(bytes: &[u8]) -> Result<Extra, FormatError> {
    let root: Value = serde_json::from_slice(bytes).map_err(|error| invalid(format!("not JSON: {error}")))?;
    let tempo = match root.get("bpm") {
        Some(Value::Number(bpm)) => vec![(0.0, bpm.as_f64().unwrap_or(0.0))],
        Some(Value::Array(list)) => list
            .iter()
            .map(|item| {
                let bpm = item
                    .get("bpm")
                    .and_then(Value::as_f64)
                    .ok_or_else(|| invalid("a tempo has no bpm"))?;
                Ok((beat(item.get("time").unwrap_or(&Value::Null), "a tempo time")?, bpm))
            })
            .collect::<Result<_, FormatError>>()?,
        _ => return Err(invalid("`bpm` is missing")),
    };
    if tempo.is_empty() || tempo.iter().any(|&(_, bpm)| !(bpm.is_finite() && bpm > 0.0)) {
        return Err(invalid("every tempo must be a positive number"));
    }
    let mut tempo = tempo;
    tempo.sort_by(|a: &(f64, f64), b| a.0.total_cmp(&b.0));
    let tempo = Tempo(tempo);
    let mut effects = Vec::new();
    for (index, effect) in root
        .get("effects")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .enumerate()
    {
        let at = |key: &str| -> Result<f64, FormatError> {
            let value = effect
                .get(key)
                .ok_or_else(|| invalid(format!("effect {index} has no `{key}`")))?;
            Ok(tempo.seconds(beat(value, key)?))
        };
        let name = effect
            .get("shader")
            .and_then(Value::as_str)
            .ok_or_else(|| invalid(format!("effect {index} has no shader")))?;
        let shader = match name.strip_prefix('/') {
            Some(path) => Shader::Custom(path.to_owned()),
            None => Shader::Preset(
                Preset::from_name(name)
                    .ok_or_else(|| invalid(format!("effect {index}: no built-in shader `{name}`")))?,
            ),
        };
        let mut vars = BTreeMap::new();
        if let Some(map) = effect.get("vars").and_then(Value::as_object) {
            for (name, value) in map {
                vars.insert(name.clone(), var(value, &tempo, name)?);
            }
        }
        effects.push(Effect {
            start: at("start")?,
            end: at("end")?,
            shader,
            vars,
            global: effect.get("global").and_then(Value::as_bool).unwrap_or(false),
        });
    }
    // A video that cannot be read is left out, and the others still play.
    let videos = root
        .get("videos")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|video| read_video(video, &tempo))
        .collect();
    Ok(Extra { effects, videos })
}

pub mod shader;

#[cfg(test)]
mod tests;
