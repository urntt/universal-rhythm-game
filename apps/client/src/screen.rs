//! Phira screen effects over the stage (D796).
//!
//! A package's `extra.json` ([`urg_format_pez::extra`]) lists effects such as a grayscale fade or a shockwave. Each
//! host draws the stage, then runs one pass for each effect active at that moment, in the file's order. A built-in
//! effect reads the numbers [`Pass::Preset`] packs, in the order [`Preset::params`] gives, so the desktop WGSL and
//! the web GLSL agree on them. A shader of the package runs as [`custom`] prepares it (D802).

use custom::{Program, Rejection};
pub use urg_format_pez::extra::Preset;
pub use urg_format_pez::extra::shader as custom;
use urg_format_pez::extra::{self, Extra, Shader, Uniform};
use urg_urc::Document;
use urg_wasm::Chart;

/// The number of parameters a pass carries.
pub const PARAMS: usize = 8;

/// One effect to draw over a frame.
#[derive(Debug, Clone, PartialEq)]
pub enum Pass {
    /// A player-requested hue rotation, measured in sixths of a color wheel.
    Rainbow(f32),
    /// A built-in effect.
    Preset {
        /// Which one.
        preset: Preset,
        /// Its uniforms, packed as [`Preset::params`] lists them; a color fills four places.
        params: [f32; PARAMS],
    },
    /// A shader of the package.
    Custom {
        /// Its place in [`Screen::programs`].
        program: usize,
        /// A value for each of its own uniforms, in the order of [`Program::params`], for slots from
        /// [`custom::FIRST_PARAM`].
        values: Vec<[f32; 4]>,
    },
}

impl Pass {
    /// Packed data for the built-in GPU programs. Negative kinds are player effects, leaving
    /// the list of chart preset indices stable. Custom programs have their own uniform slots.
    pub fn packed(&self) -> Option<(i32, [f32; PARAMS])> {
        match self {
            Self::Rainbow(shift) => {
                let mut params = [0.0; PARAMS];
                params[0] = *shift;
                Some((-1, params))
            }
            Self::Preset { preset, params } => {
                let index = Preset::ALL.iter().position(|known| known == preset)?;
                Some((index as i32, *params))
            }
            Self::Custom { .. } => None,
        }
    }
}

/// A frame can have player effects even if the package has no extra.json.
pub struct ScreenFrame {
    /// Chart time in seconds, relative to the first beat.
    pub time: f32,
    /// Effects in drawing order.
    pub passes: Vec<Pass>,
    /// The chart requests that its effects also cover its HUD.
    pub global: bool,
}

impl crate::Player {
    /// Resolve player-requested and authored effects independently for both hosts.
    pub fn screen_frame(&self, visual: f64, authored: bool, rainbow: bool) -> Option<ScreenFrame> {
        let screen = self.view().screen().filter(|_| authored);
        if screen.is_none() && !rainbow {
            return None;
        }
        let elapsed = visual - self.timeline().seconds_at(urg_core::Rational::ZERO);
        let (time, mut passes) = screen.map_or_else(|| (elapsed as f32, vec![]), |s| s.passes(visual));
        if rainbow && elapsed.is_finite() && elapsed >= 0.0 {
            // Phira 0.8.3 advances the hue by half a turn per chart second. Reduce in double precision
            // before sending the phase to the GPU, including when the user seeks or changes speed.
            passes.push(Pass::Rainbow((elapsed.rem_euclid(2.0) * 3.0) as f32));
        }
        (!passes.is_empty()).then(|| ScreenFrame {
            time,
            passes,
            global: screen.is_some_and(|s| s.covers_interface(visual)),
        })
    }
}

/// The screen effects of a chart, with the time of its first beat.
#[derive(Debug, Clone, PartialEq)]
pub struct Screen {
    extra: Extra,
    offset: f64,
    programs: Vec<(String, Result<Program, Rejection>)>,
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
        let programs = extra
            .shader_files()
            .into_iter()
            .map(|path| {
                let program = source
                    .file_bytes(path)
                    .map_or(Err(Rejection::Missing), Program::prepare);
                (path.to_owned(), program)
            })
            .collect();
        (!extra.effects.is_empty()).then_some(Self {
            extra,
            offset: chart_offset,
            programs,
        })
    }

    /// The package's shaders, by path, each ready or with why it is not drawn.
    pub fn programs(&self) -> &[(String, Result<Program, Rejection>)] {
        &self.programs
    }

    /// Whether an effect at song time `seconds` is `global`: it covers the song's title, score and combo too, not
    /// only the chart (D807). The passes then all apply over those.
    pub fn covers_interface(&self, seconds: f64) -> bool {
        self.extra
            .active(seconds - self.offset)
            .iter()
            .any(|active| active.effect.global)
    }

    /// The passes at song time `seconds`, with chart time, the shaders' `time`.
    pub fn passes(&self, seconds: f64) -> (f32, Vec<Pass>) {
        let time = seconds - self.offset;
        let passes = self
            .extra
            .active(time)
            .into_iter()
            .filter_map(|active| match &active.effect.shader {
                Shader::Preset(preset) => Some(Pass::Preset {
                    preset: *preset,
                    params: pack(*preset, &active.uniforms),
                }),
                Shader::Custom(path) => {
                    let index = self.programs.iter().position(|(known, _)| known == path)?;
                    let program = self.programs[index].1.as_ref().ok()?;
                    let values = program
                        .params
                        .iter()
                        .map(|param| {
                            let set = active.uniforms.iter().rev().find(|(name, _)| *name == param.name);
                            match set.map(|(_, value)| *value) {
                                Some(Uniform::Float(x)) => [x, 0.0, 0.0, 0.0],
                                Some(Uniform::Vec2([x, y])) => [x, y, 0.0, 0.0],
                                Some(Uniform::Color(color)) => color,
                                None => param.default,
                            }
                        })
                        .collect();
                    Some(Pass::Custom { program: index, values })
                }
            })
            .collect();
        (time as f32, passes)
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

    #[cfg(feature = "desktop")]
    fn sample(body: &str) -> String {
        format!(
            "precision mediump float;\nvarying vec2 uv;\nuniform sampler2D screenTexture;\nvoid main() {{\n{body}\n}}\n"
        )
    }

    #[cfg(feature = "desktop")]
    #[test]
    fn the_desktop_text_passes_naga_validation() -> Result<(), Box<dyn std::error::Error>> {
        let samples = [
            sample("gl_FragColor = texture2D(screenTexture, uv, 1.0);"),
            "#ifdef GL_ES\nprecision highp float;\n#endif\nuniform sampler2D screenTexture;\nvarying vec2 uv;\n\
             uniform int count; uniform bool on;\nvoid main() { vec4 c = texture2D(screenTexture, uv);\n\
             if (on && count > 2) c.rgb = 1.0 - c.rgb; gl_FragColor = c; }"
                .to_owned(),
            "uniform sampler2D screenTexture;\nvarying vec2 uv;\n\
             vec4 pick(sampler2D tex, vec2 at) { return texture2D(tex, at); }\n\
             void main() { gl_FragColor = pick(screenTexture, uv); }"
                .to_owned(),
            sample(
                "float s = 0.0; int k = 0; for (int i = 0; i < 8; i++) { s += 1.0; } while (k < 2) k++; \
                    gl_FragColor = vec4(s);",
            ),
            // A shader that ignores the picture and never declares `uv`.
            "void main() { gl_FragColor = vec4(gl_FragCoord.xy / 100.0, 0.0, 1.0); }".to_owned(),
        ];
        for source in samples {
            let program = custom::Program::prepare(source.as_bytes())?;
            let mut frontend = naga::front::glsl::Frontend::default();
            let options = naga::front::glsl::Options::from(naga::ShaderStage::Fragment);
            let module = frontend
                .parse(&options, &program.desktop)
                .map_err(|error| format!("{error:?}\n{}", program.desktop))?;
            naga::valid::Validator::new(naga::valid::ValidationFlags::all(), naga::valid::Capabilities::empty())
                .validate(&module)?;
        }
        Ok(())
    }
}
