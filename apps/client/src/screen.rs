//! Phira screen effects over the stage (D796).
//!
//! A package's `extra.json` ([`urg_format_pez::extra`]) lists effects such as a grayscale fade or a shockwave. Each
//! host draws the stage, then runs one pass for each effect active at that moment, in the file's order. The passes
//! read the numbers [`Pass::params`] packs, in the order [`Preset::params`] gives, so the desktop WGSL and the web
//! GLSL agree on them.

pub use urg_format_pez::extra::Preset;
use urg_format_pez::extra::{self, Extra, Shader, Uniform};
use urg_urc::Document;
use urg_wasm::Chart;

/// The number of parameters a pass carries.
pub const PARAMS: usize = 8;

/// One effect to draw over a frame.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Pass {
    /// The built-in effect.
    pub preset: Preset,
    /// Its uniforms, packed as [`Preset::params`] lists them; a color fills four places.
    pub params: [f32; PARAMS],
}

/// The screen effects of a chart, with the time of its first beat.
#[derive(Debug, Clone, PartialEq)]
pub struct Screen {
    extra: Extra,
    offset: f64,
}

/// The order of the uniforms each preset reads. A name taken by a color, `color`, fills four places.
pub trait PresetParams {
    /// The uniform names in packing order.
    fn params(self) -> &'static [&'static str];
}

impl PresetParams for Preset {
    fn params(self) -> &'static [&'static str] {
        match self {
            Preset::Chromatic => &["sampleCount", "power"],
            Preset::CircleBlur | Preset::Pixel => &["size"],
            Preset::Fisheye => &["power"],
            Preset::Glitch => &["power", "rate", "speed", "blockCount", "colorRate"],
            Preset::Grayscale => &["factor"],
            Preset::Noise => &["seed", "power"],
            Preset::RadialBlur => &["centerX", "centerY", "power", "sampleCount"],
            Preset::Shockwave => &["progress", "centerX", "centerY", "width", "distortion", "expand"],
            Preset::Vignette => &["color", "extend", "radius"],
        }
    }
}

fn pack(preset: Preset, uniforms: &[(&str, Uniform)]) -> [f32; PARAMS] {
    let mut params = [0.0; PARAMS];
    let mut at = 0;
    for name in preset.params() {
        let value = uniforms
            .iter()
            .rev()
            .find(|(key, _)| key == name)
            .map(|(_, value)| *value);
        let values: &[f32] = match &value {
            Some(Uniform::Float(value)) => std::slice::from_ref(value),
            Some(Uniform::Vec2(value)) => value,
            Some(Uniform::Color(value)) => value,
            None => &[],
        };
        let width = if *name == "color" { 4 } else { 1 };
        for (slot, value) in params[at..at + width].iter_mut().zip(values) {
            *slot = *value;
        }
        at += width;
    }
    params
}

impl Screen {
    /// The effects of a package's `extra.json`, if the document keeps one and the host has loaded it.
    pub fn of(source: &Chart, document: &Document, chart_offset: f64) -> Option<Self> {
        let resource = document.resource(extra::RESOURCE_ID)?;
        let extra = extra::parse(source.file_bytes(&resource.path)?).ok()?;
        (!extra.effects.is_empty()).then_some(Self {
            extra,
            offset: chart_offset,
        })
    }

    /// The passes at song time `seconds`, with chart time, the shaders' `time`.
    pub fn passes(&self, seconds: f64) -> (f32, Vec<Pass>) {
        let time = seconds - self.offset;
        let passes = self
            .extra
            .active(time)
            .into_iter()
            .filter_map(|active| match active.effect.shader {
                Shader::Preset(preset) => Some(Pass {
                    preset,
                    params: pack(preset, &active.uniforms),
                }),
                Shader::Custom(_) => None,
            })
            .collect();
        (time as f32, passes)
    }

    /// Whether some effects use a shader of the package, which the player does not draw yet.
    pub fn has_custom(&self) -> bool {
        !self.extra.shader_files().is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parameters_pack_in_the_preset_order_and_take_the_defaults_phira_gives() {
        for preset in Preset::ALL {
            let names: Vec<_> = preset.defaults().iter().map(|(name, _)| *name).collect();
            let mut listed = preset.params().to_vec();
            listed.sort_unstable();
            let mut sorted = names.clone();
            sorted.sort_unstable();
            assert_eq!(listed, sorted, "{preset:?} packs every uniform it reads");
            let width: usize = preset
                .params()
                .iter()
                .map(|name| if *name == "color" { 4 } else { 1 })
                .sum();
            assert!(width <= PARAMS);
        }
        let defaults = Preset::Vignette.defaults();
        assert_eq!(
            pack(Preset::Vignette, defaults),
            [0.0, 0.0, 0.0, 1.0, 0.25, 15.0, 0.0, 0.0]
        );
        let custom = [("power", Uniform::Float(0.5)), ("centerY", Uniform::Float(0.25))];
        let mut uniforms = Preset::RadialBlur.defaults().to_vec();
        uniforms.extend(custom);
        assert_eq!(
            pack(Preset::RadialBlur, &uniforms),
            [0.5, 0.25, 0.5, 6.0, 0.0, 0.0, 0.0, 0.0]
        );
    }
}
