//! Graphics quality, frame rate caps and vertical sync, as VISION's quality and frame rate settings describe them.
//!
//! The player picks the quality by hand; URG never changes it on its own while running. [`Quality::preset`] gives
//! the settings of the low, medium, high and ultra presets, and [`Quality::preset_name`] which preset some settings
//! match, or custom. [`FrameCaps`] holds a global cap and one per [`Screen`]; [`present_mode`] maps the
//! [`VSync`] choice to the present modes the device supports, falling back when one is missing.
//!
//! ```
//! use urg_platform::graphics::{present_mode, PresentMode, Preset, Quality, VSync};
//!
//! assert_eq!(Quality::preset(Preset::High).preset_name(), Preset::High);
//! assert_eq!(present_mode(VSync::Fast, &[PresentMode::Fifo, PresentMode::Mailbox]), PresentMode::Mailbox);
//! assert_eq!(present_mode(VSync::Fast, &[PresentMode::Fifo]), PresentMode::Fifo);
//! ```

use serde::{Deserialize, Serialize};

/// A quality preset.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Preset {
    /// For weak devices.
    Low,
    /// The default.
    Medium,
    /// For capable devices.
    High,
    /// Everything at its best.
    Ultra,
    /// Settings that match no preset.
    Custom,
}

/// How much of something to draw.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Level {
    /// None at all.
    Off,
    /// A little, cheaply.
    Low,
    /// Some.
    Medium,
    /// All of it, at its best.
    High,
}

/// Anti-aliasing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AntiAliasing {
    /// None.
    Off,
    /// A fast post-processing filter.
    Fxaa,
    /// Multisampling with this many samples.
    Msaa(u8),
}

/// Texture filtering.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TextureFiltering {
    /// Bilinear.
    Linear,
    /// Trilinear, between mipmaps.
    Trilinear,
    /// Anisotropic, at most this many samples.
    Anisotropic(u8),
}

/// The quality settings.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Quality {
    /// The rendering resolution as a share of the window's, from 0.25 to 2.
    pub render_scale: f32,
    /// Anti-aliasing.
    pub anti_aliasing: AntiAliasing,
    /// Texture filtering.
    pub texture_filtering: TextureFiltering,
    /// How many particles, and how well drawn.
    pub particles: Level,
    /// Shader effects and post-processing.
    pub effects: Level,
    /// The background video's quality.
    pub video: Level,
    /// Blur in the interface.
    pub blur: bool,
    /// Shadows in the interface.
    pub shadows: bool,
    /// Transparency in the interface.
    pub transparency: bool,
}

/// The smallest render scale.
pub const MIN_RENDER_SCALE: f32 = 0.25;
/// The largest render scale.
pub const MAX_RENDER_SCALE: f32 = 2.0;

impl Default for Quality {
    fn default() -> Self {
        Quality::preset(Preset::Medium)
    }
}

impl Quality {
    /// The settings of `preset`; [`Preset::Custom`] gives the medium settings, to change from there.
    pub fn preset(preset: Preset) -> Self {
        match preset {
            Preset::Low => Quality {
                render_scale: 0.75,
                anti_aliasing: AntiAliasing::Off,
                texture_filtering: TextureFiltering::Linear,
                particles: Level::Low,
                effects: Level::Off,
                video: Level::Low,
                blur: false,
                shadows: false,
                transparency: false,
            },
            Preset::Medium | Preset::Custom => Quality {
                render_scale: 1.0,
                anti_aliasing: AntiAliasing::Fxaa,
                texture_filtering: TextureFiltering::Trilinear,
                particles: Level::Medium,
                effects: Level::Medium,
                video: Level::Medium,
                blur: false,
                shadows: true,
                transparency: true,
            },
            Preset::High => Quality {
                render_scale: 1.0,
                anti_aliasing: AntiAliasing::Msaa(4),
                texture_filtering: TextureFiltering::Anisotropic(8),
                particles: Level::High,
                effects: Level::High,
                video: Level::High,
                blur: true,
                shadows: true,
                transparency: true,
            },
            Preset::Ultra => Quality {
                render_scale: 1.5,
                anti_aliasing: AntiAliasing::Msaa(8),
                texture_filtering: TextureFiltering::Anisotropic(16),
                particles: Level::High,
                effects: Level::High,
                video: Level::High,
                blur: true,
                shadows: true,
                transparency: true,
            },
        }
    }

    /// The preset these settings match, or [`Preset::Custom`].
    pub fn preset_name(&self) -> Preset {
        [Preset::Low, Preset::Medium, Preset::High, Preset::Ultra]
            .into_iter()
            .find(|preset| Quality::preset(*preset) == *self)
            .unwrap_or(Preset::Custom)
    }

    /// The settings with the render scale kept within [`MIN_RENDER_SCALE`] and [`MAX_RENDER_SCALE`], and
    /// multisampling rounded down to 1, 2, 4 or 8 samples.
    #[must_use]
    pub fn clamped(mut self) -> Self {
        self.render_scale = if self.render_scale.is_finite() {
            self.render_scale.clamp(MIN_RENDER_SCALE, MAX_RENDER_SCALE)
        } else {
            1.0
        };
        if let AntiAliasing::Msaa(samples) = self.anti_aliasing {
            self.anti_aliasing = match samples {
                0 | 1 => AntiAliasing::Off,
                2 | 3 => AntiAliasing::Msaa(2),
                4..=7 => AntiAliasing::Msaa(4),
                _ => AntiAliasing::Msaa(8),
            };
        }
        self
    }
}

/// A frame rate cap.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Cap {
    /// At most this many frames per second.
    Limit(f64),
    /// URG does not limit the frame rate; vertical sync and the device still may.
    Unlimited,
}

/// Where the player is, for frame rate caps.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Screen {
    /// The main menu and settings.
    Menu,
    /// The library.
    Library,
    /// A chart preview.
    Preview,
    /// Playing or practising.
    Play,
    /// The chart editor.
    Editor,
}

/// The frame rate caps: a global one and, where the player set one, one per screen.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct FrameCaps {
    /// The cap for every screen without its own.
    pub global: Cap,
    /// The main menu's own cap.
    pub menu: Option<Cap>,
    /// The library's own cap.
    pub library: Option<Cap>,
    /// The preview's own cap.
    pub preview: Option<Cap>,
    /// Play's own cap.
    pub play: Option<Cap>,
    /// The editor's own cap.
    pub editor: Option<Cap>,
}

impl Default for FrameCaps {
    /// No cap from URG, so the display's refresh rate under vertical sync decides.
    fn default() -> Self {
        FrameCaps {
            global: Cap::Unlimited,
            menu: None,
            library: None,
            preview: None,
            play: None,
            editor: None,
        }
    }
}

impl FrameCaps {
    /// The cap on `screen`. A limit that is not a positive number counts as none.
    pub fn cap(&self, screen: Screen) -> Cap {
        let own = match screen {
            Screen::Menu => self.menu,
            Screen::Library => self.library,
            Screen::Preview => self.preview,
            Screen::Play => self.play,
            Screen::Editor => self.editor,
        };
        match own.unwrap_or(self.global) {
            Cap::Limit(rate) if rate.is_finite() && rate > 0.0 => Cap::Limit(rate),
            _ => Cap::Unlimited,
        }
    }
}

/// The vertical sync choice.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VSync {
    /// Frames in order at each refresh, without tearing.
    #[default]
    On,
    /// Frames as soon as they are ready, which may tear.
    Off,
    /// In order at each refresh, but a late frame shows at once.
    Adaptive,
    /// The newest ready frame at each refresh, without tearing.
    Fast,
}

/// A present mode, as wgpu names them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PresentMode {
    /// `Fifo`, which every device supports.
    Fifo,
    /// `FifoRelaxed`.
    FifoRelaxed,
    /// `Immediate`.
    Immediate,
    /// `Mailbox`.
    Mailbox,
}

/// The present mode for `vsync` among the `supported` ones.
///
/// Each choice falls back to the nearest mode that keeps what it is for: adaptive and fast keep the picture free of
/// tearing with `Fifo`, and off keeps the latency low with `Mailbox` before `Fifo`. `Fifo` is the last resort,
/// since every device supports it, even when `supported` leaves it out.
pub fn present_mode(vsync: VSync, supported: &[PresentMode]) -> PresentMode {
    let wanted: &[PresentMode] = match vsync {
        VSync::On => &[PresentMode::Fifo],
        VSync::Off => &[PresentMode::Immediate, PresentMode::Mailbox],
        VSync::Adaptive => &[PresentMode::FifoRelaxed],
        VSync::Fast => &[PresentMode::Mailbox],
    };
    wanted
        .iter()
        .copied()
        .find(|mode| supported.contains(mode))
        .unwrap_or(PresentMode::Fifo)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn presets_rise_in_quality_and_name_themselves() {
        let presets = [Preset::Low, Preset::Medium, Preset::High, Preset::Ultra];
        for pair in presets.windows(2) {
            let (lower, higher) = (Quality::preset(pair[0]), Quality::preset(pair[1]));
            assert!(lower.render_scale <= higher.render_scale && lower.particles <= higher.particles);
            assert!(lower.effects <= higher.effects && lower.video <= higher.video);
        }
        for preset in presets {
            assert_eq!(Quality::preset(preset).preset_name(), preset);
            assert_eq!(Quality::preset(preset).clamped(), Quality::preset(preset));
        }
        let mut custom = Quality::preset(Preset::High);
        custom.blur = false;
        assert_eq!(custom.preset_name(), Preset::Custom);
        assert_eq!(Quality::default().preset_name(), Preset::Medium);
    }

    #[test]
    fn clamping_keeps_settings_the_renderer_can_use() {
        let mut quality = Quality {
            render_scale: 9.0,
            anti_aliasing: AntiAliasing::Msaa(6),
            ..Quality::default()
        };
        assert_eq!(quality.clamped().render_scale, MAX_RENDER_SCALE);
        assert_eq!(quality.clamped().anti_aliasing, AntiAliasing::Msaa(4));
        quality.render_scale = f32::NAN;
        quality.anti_aliasing = AntiAliasing::Msaa(1);
        assert_eq!(
            (quality.clamped().render_scale, quality.clamped().anti_aliasing),
            (1.0, AntiAliasing::Off)
        );
        quality.render_scale = 0.0;
        assert_eq!(quality.clamped().render_scale, MIN_RENDER_SCALE);
    }

    #[test]
    fn a_screen_uses_its_own_cap_or_the_global_one() {
        let caps = FrameCaps {
            global: Cap::Limit(60.0),
            play: Some(Cap::Unlimited),
            editor: Some(Cap::Limit(-5.0)),
            ..FrameCaps::default()
        };
        assert_eq!(caps.cap(Screen::Library), Cap::Limit(60.0));
        assert_eq!(caps.cap(Screen::Play), Cap::Unlimited);
        assert_eq!(caps.cap(Screen::Editor), Cap::Unlimited);
        assert_eq!(FrameCaps::default().cap(Screen::Menu), Cap::Unlimited);
    }

    #[test]
    fn vsync_falls_back_to_what_keeps_its_purpose() {
        use PresentMode::{Fifo, FifoRelaxed, Immediate, Mailbox};
        let all = [Fifo, FifoRelaxed, Immediate, Mailbox];
        assert_eq!(present_mode(VSync::On, &all), Fifo);
        assert_eq!(present_mode(VSync::Off, &all), Immediate);
        assert_eq!(present_mode(VSync::Adaptive, &all), FifoRelaxed);
        assert_eq!(present_mode(VSync::Fast, &all), Mailbox);
        assert_eq!(present_mode(VSync::Off, &[Fifo, Mailbox]), Mailbox);
        assert_eq!(present_mode(VSync::Off, &[]), Fifo);
        assert_eq!(present_mode(VSync::Adaptive, &[Fifo, Immediate]), Fifo);
    }

    #[test]
    fn settings_use_plain_json() {
        let json = serde_json::to_string(&Quality::preset(Preset::High)).unwrap();
        assert!(json.contains(r#""anti_aliasing":{"msaa":4}"#));
        let caps: FrameCaps = serde_json::from_str(r#"{"global": {"limit": 144}, "menu": "unlimited"}"#).unwrap();
        assert_eq!(
            (caps.cap(Screen::Play), caps.cap(Screen::Menu)),
            (Cap::Limit(144.0), Cap::Unlimited)
        );
    }
}
