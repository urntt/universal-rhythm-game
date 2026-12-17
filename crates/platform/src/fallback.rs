//! What to use when the device cannot do what the player chose, as VISION's compatibility mode and fallbacks
//! describe.
//!
//! Fallbacks only replace what cannot be used at all: a renderer the device lacks, a graphics feature the GPU does
//! not support, a refresh rate the display cannot run at, an audio back end that is missing, or a video the device
//! cannot decode. They never lower the quality the player chose because frames are slow or the device is warm.
//! Compatibility mode, which the player turns on, also turns off the graphics features the host marks as
//! demanding.
//!
//! ```
//! use urg_platform::fallback::{Capabilities, Choices, Renderer, plan};
//!
//! let device = Capabilities { renderers: vec![Renderer::WebGl2], ..Capabilities::default() };
//! let choices = Choices { renderer: Some(Renderer::WebGpu), ..Choices::default() };
//! let plan = plan(&device, &choices);
//! assert_eq!(plan.renderer, Some(Renderer::WebGl2));
//! assert_eq!(plan.measures.len(), 1);
//! ```

use serde::{Deserialize, Serialize};

/// A graphics back end.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Renderer {
    /// WebGPU, in a browser.
    WebGpu,
    /// WebGL 2, in a browser.
    WebGl2,
    /// Vulkan.
    Vulkan,
    /// Metal.
    Metal,
    /// Direct3D 12.
    #[serde(rename = "d3d12")]
    Direct3D12,
    /// OpenGL or OpenGL ES.
    OpenGl,
}

impl Renderer {
    /// The renderer's usual name.
    pub fn name(self) -> &'static str {
        match self {
            Renderer::WebGpu => "WebGPU",
            Renderer::WebGl2 => "WebGL 2",
            Renderer::Vulkan => "Vulkan",
            Renderer::Metal => "Metal",
            Renderer::Direct3D12 => "Direct3D 12",
            Renderer::OpenGl => "OpenGL",
        }
    }
}

/// What the device can do, as the host found out at start.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Capabilities {
    /// The renderers that started, best first.
    pub renderers: Vec<Renderer>,
    /// The optional graphics features the GPU supports, by the host's names.
    pub features: Vec<String>,
    /// Whether video can be decoded in hardware.
    pub hardware_video: bool,
    /// Whether video can be decoded in software.
    pub software_video: bool,
    /// The refresh rates the display can run at, in hertz.
    pub refresh_rates: Vec<f64>,
    /// The audio back ends that opened, the system default first.
    pub audio_backends: Vec<String>,
}

/// A graphics feature the player's settings want.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Feature {
    /// The host's name for it, as in [`Capabilities::features`].
    pub name: String,
    /// Whether compatibility mode turns it off.
    #[serde(default)]
    pub is_demanding: bool,
}

/// What the player chose.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Choices {
    /// The renderer, or `None` for the best one the device has.
    pub renderer: Option<Renderer>,
    /// Whether compatibility mode is on.
    pub compatibility_mode: bool,
    /// The graphics features the quality settings want.
    pub features: Vec<Feature>,
    /// The refresh rate, in hertz, or `None` for the display's own.
    pub refresh_rate: Option<f64>,
    /// The audio back end, or `None` for the system default.
    pub audio_backend: Option<String>,
    /// Whether the chart has a background video to play.
    pub background_video: bool,
    /// Whether the chart has a still background to show instead.
    pub has_still_background: bool,
}

/// How the background video is shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Video {
    /// Decoded in hardware.
    Hardware,
    /// Decoded in software.
    Software,
    /// Not played; the still background is shown.
    StillBackground,
    /// Not played, and there is no still background.
    None,
}

/// What a compatibility measure is about.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Area {
    /// The renderer.
    Renderer,
    /// A graphics feature.
    Feature,
    /// The refresh rate.
    RefreshRate,
    /// The audio back end.
    Audio,
    /// The background video.
    Video,
}

/// Why a measure is in effect.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Reason {
    /// The device cannot do what was chosen.
    Unavailable,
    /// Compatibility mode turned it off.
    CompatibilityMode,
}

/// One compatibility measure in effect: what was wanted and what is used instead.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Measure {
    /// What it is about.
    pub area: Area,
    /// What was wanted, such as `WebGPU`, a feature's name or `144 Hz`.
    pub wanted: String,
    /// What is used instead, or `None` when it is turned off or nothing can be used.
    pub used: Option<String>,
    /// Why.
    pub reason: Reason,
}

/// What to use.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Plan {
    /// The renderer, or `None` when the device has none, which the host reports as a failed start.
    pub renderer: Option<Renderer>,
    /// The names of the graphics features to turn on.
    pub features: Vec<String>,
    /// The refresh rate, or `None` for the display's own.
    pub refresh_rate: Option<f64>,
    /// The audio back end, or `None` when the device has none.
    pub audio_backend: Option<String>,
    /// How the background video is shown.
    pub video: Video,
    /// Every measure in effect, in the order of the fields above.
    pub measures: Vec<Measure>,
}

fn hertz(rate: f64) -> String {
    format!("{rate} Hz")
}

/// What to use on `device` for `choices`.
pub fn plan(device: &Capabilities, choices: &Choices) -> Plan {
    let mut measures = Vec::new();
    let mut measure = |area, wanted: String, used: Option<String>, reason| {
        measures.push(Measure {
            area,
            wanted,
            used,
            reason,
        });
    };

    let best = device.renderers.first().copied();
    let renderer = match choices.renderer {
        Some(chosen) if device.renderers.contains(&chosen) => Some(chosen),
        Some(chosen) => {
            measure(
                Area::Renderer,
                chosen.name().to_owned(),
                best.map(|used| used.name().to_owned()),
                Reason::Unavailable,
            );
            best
        }
        None => best,
    };
    if renderer.is_none() && choices.renderer.is_none() {
        measure(Area::Renderer, "any renderer".to_owned(), None, Reason::Unavailable);
    }

    let mut features = Vec::new();
    for feature in &choices.features {
        if choices.compatibility_mode && feature.is_demanding {
            measure(Area::Feature, feature.name.clone(), None, Reason::CompatibilityMode);
        } else if !device.features.contains(&feature.name) {
            measure(Area::Feature, feature.name.clone(), None, Reason::Unavailable);
        } else if !features.contains(&feature.name) {
            features.push(feature.name.clone());
        }
    }

    let refresh_rate = choices.refresh_rate.map(|wanted| {
        if device.refresh_rates.is_empty() || device.refresh_rates.iter().any(|rate| (rate - wanted).abs() < 0.5) {
            return wanted;
        }
        // The fastest rate the display has that is not faster than the one chosen, or else its slowest.
        let slower = device
            .refresh_rates
            .iter()
            .copied()
            .filter(|rate| *rate <= wanted)
            .reduce(f64::max);
        let used = slower.unwrap_or_else(|| device.refresh_rates.iter().copied().fold(f64::INFINITY, f64::min));
        measure(Area::RefreshRate, hertz(wanted), Some(hertz(used)), Reason::Unavailable);
        used
    });

    let default_backend = device.audio_backends.first().cloned();
    let audio_backend = match &choices.audio_backend {
        Some(chosen) if device.audio_backends.contains(chosen) => Some(chosen.clone()),
        Some(chosen) => {
            measure(
                Area::Audio,
                chosen.clone(),
                default_backend.clone(),
                Reason::Unavailable,
            );
            default_backend
        }
        None => default_backend,
    };

    let video = if !choices.background_video {
        Video::None
    } else if device.hardware_video {
        Video::Hardware
    } else {
        let video = if device.software_video {
            Video::Software
        } else if choices.has_still_background {
            Video::StillBackground
        } else {
            Video::None
        };
        let used = match video {
            Video::Software => Some("software decoding"),
            Video::StillBackground => Some("still background"),
            Video::Hardware | Video::None => None,
        };
        measure(
            Area::Video,
            "hardware decoding".to_owned(),
            used.map(str::to_owned),
            Reason::Unavailable,
        );
        video
    };

    Plan {
        renderer,
        features,
        refresh_rate,
        audio_backend,
        video,
        measures,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn feature(name: &str, is_demanding: bool) -> Feature {
        Feature {
            name: name.to_owned(),
            is_demanding,
        }
    }

    fn desktop() -> Capabilities {
        Capabilities {
            renderers: vec![Renderer::Vulkan, Renderer::OpenGl],
            features: vec!["bloom".to_owned(), "msaa".to_owned()],
            hardware_video: true,
            software_video: true,
            refresh_rates: vec![60.0, 120.0, 144.0],
            audio_backends: vec!["wasapi".to_owned(), "asio".to_owned()],
        }
    }

    #[test]
    fn what_the_device_can_do_is_used_as_chosen() {
        let choices = Choices {
            renderer: Some(Renderer::OpenGl),
            features: vec![feature("bloom", true), feature("msaa", false)],
            refresh_rate: Some(144.0),
            audio_backend: Some("asio".to_owned()),
            background_video: true,
            ..Choices::default()
        };
        let plan = plan(&desktop(), &choices);
        assert_eq!(plan.renderer, Some(Renderer::OpenGl));
        assert_eq!(plan.features, ["bloom", "msaa"]);
        assert_eq!(
            (plan.refresh_rate, plan.audio_backend.as_deref()),
            (Some(144.0), Some("asio"))
        );
        assert_eq!(plan.video, Video::Hardware);
        assert!(plan.measures.is_empty());
    }

    #[test]
    fn what_the_device_lacks_falls_back() {
        let device = Capabilities {
            renderers: vec![Renderer::WebGl2],
            features: vec!["msaa".to_owned()],
            hardware_video: false,
            software_video: true,
            refresh_rates: vec![60.0, 90.0],
            audio_backends: vec!["default".to_owned()],
        };
        let choices = Choices {
            renderer: Some(Renderer::WebGpu),
            features: vec![feature("compute_particles", false), feature("msaa", false)],
            refresh_rate: Some(120.0),
            audio_backend: Some("asio".to_owned()),
            background_video: true,
            ..Choices::default()
        };
        let plan = plan(&device, &choices);
        assert_eq!(plan.renderer, Some(Renderer::WebGl2));
        assert_eq!(plan.features, ["msaa"]);
        assert_eq!(plan.refresh_rate, Some(90.0));
        assert_eq!(plan.audio_backend.as_deref(), Some("default"));
        assert_eq!(plan.video, Video::Software);
        let areas: Vec<_> = plan.measures.iter().map(|measure| measure.area).collect();
        assert_eq!(
            areas,
            [
                Area::Renderer,
                Area::Feature,
                Area::RefreshRate,
                Area::Audio,
                Area::Video
            ]
        );
        assert_eq!(plan.measures[0].used.as_deref(), Some("WebGL 2"));
        assert_eq!(plan.measures[2].used.as_deref(), Some("90 Hz"));
        assert!(
            plan.measures
                .iter()
                .all(|measure| measure.reason == Reason::Unavailable)
        );
    }

    #[test]
    fn compatibility_mode_turns_off_demanding_features() {
        let choices = Choices {
            compatibility_mode: true,
            features: vec![feature("bloom", true), feature("msaa", false)],
            ..Choices::default()
        };
        let plan = plan(&desktop(), &choices);
        assert_eq!(plan.features, ["msaa"]);
        assert_eq!(plan.measures[0].reason, Reason::CompatibilityMode);
        assert_eq!(plan.measures[0].used, None);
    }

    #[test]
    fn videos_fall_back_to_the_still_background_or_nothing() {
        let device = Capabilities {
            hardware_video: false,
            software_video: false,
            ..desktop()
        };
        let with_still = Choices {
            background_video: true,
            has_still_background: true,
            ..Choices::default()
        };
        assert_eq!(plan(&device, &with_still).video, Video::StillBackground);
        let without = Choices {
            background_video: true,
            ..Choices::default()
        };
        let plan_without = plan(&device, &without);
        assert_eq!(
            (plan_without.video, plan_without.measures[0].used.clone()),
            (Video::None, None)
        );
        assert!(plan(&device, &Choices::default()).measures.is_empty());
    }

    #[test]
    fn a_display_slower_than_every_choice_uses_its_slowest_rate() {
        let device = Capabilities {
            refresh_rates: vec![75.0, 60.0],
            ..desktop()
        };
        let choices = Choices {
            refresh_rate: Some(30.0),
            ..Choices::default()
        };
        assert_eq!(plan(&device, &choices).refresh_rate, Some(60.0));
        // A rate within half a hertz, such as 59.94 for 60, counts as the same.
        let choices = Choices {
            refresh_rate: Some(59.94),
            ..Choices::default()
        };
        assert!(plan(&device, &choices).measures.is_empty());
    }

    #[test]
    fn a_device_without_renderers_or_audio_says_so() {
        let plan = plan(&Capabilities::default(), &Choices::default());
        assert_eq!((plan.renderer, plan.audio_backend.as_deref()), (None, None));
        assert_eq!(plan.measures[0].area, Area::Renderer);
        let json = serde_json::to_string(&plan).unwrap();
        assert!(json.contains("\"renderer\":null"));
    }

    #[test]
    fn renderers_have_short_names_in_json() {
        let names = serde_json::to_string(&[
            Renderer::WebGpu,
            Renderer::WebGl2,
            Renderer::Direct3D12,
            Renderer::OpenGl,
        ]);
        assert_eq!(names.unwrap(), r#"["webgpu","webgl2","d3d12","opengl"]"#);
    }
}
