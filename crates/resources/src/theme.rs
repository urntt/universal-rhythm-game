//! The app theme (D182), as VISION's app themes and play skins describe it: light, dark or following the system, an
//! accent color that is fixed or taken from the current artwork, the background, and how see-through, blurred, fast
//! and large the interface is. A [`Theme`] is plain data with serde, kept apart from the play skin.
//!
//! [`artwork_color`] picks the accent from artwork pixels. Pixels that are mostly transparent, gray or dark do not
//! count; the rest go into twelve hue sectors of 30 degrees, each pixel weighing its saturation times its brightness,
//! and the accent is the weighted mean color of the heaviest sector. Mean colors across the whole image tend to come
//! out brown or gray, so the sector keeps the color one would name. Artwork with no such pixels gives none, and the
//! theme falls back to [`DEFAULT_ACCENT`]. [`readable`] then moves the accent toward white or black until it has
//! [`MIN_CONTRAST`] against the surface, so a pale accent stays visible on a light
//! theme.
//!
//! ```
//! use urg_resources::colors::Rgb;
//! use urg_resources::theme::{Brightness, Shade, Theme, artwork_color};
//!
//! // A red square with a gray border.
//! let mut pixels = Vec::new();
//! for index in 0..100 {
//!     let gray = index % 10 == 0;
//!     pixels.extend(if gray { [128, 128, 128, 255] } else { [220, 30, 40, 255] });
//! }
//! assert_eq!(artwork_color(&pixels), Some(Rgb::new(220, 30, 40)));
//!
//! let theme = Theme::default();
//! assert_eq!(theme.brightness, Brightness::System);
//! assert_eq!(theme.shade(Some(Shade::Light)), Shade::Light);
//! let accent = theme.accent_color(Some(&pixels), Shade::Dark);
//! assert!(accent.contrast(Shade::Dark.surface()) >= 3.0);
//! ```

use serde::{Deserialize, Serialize};

use crate::colors::{MIN_CONTRAST, Rgb};

/// The accent when none is chosen and the artwork gives none.
pub const DEFAULT_ACCENT: Rgb = Rgb::new(0x3d, 0x7e, 0xff);
/// The smallest panel opacity.
pub const MIN_PANEL_OPACITY: f64 = 0.3;
/// The strongest background blur, in CSS pixels at a scale of 1.
pub const MAX_BLUR: f64 = 64.0;
/// The slowest interface animations, as a factor of their normal speed.
pub const MIN_ANIMATION_SPEED: f64 = 0.5;
/// The fastest interface animations.
pub const MAX_ANIMATION_SPEED: f64 = 2.0;
/// The smallest interface scale. Text has its own scale in the accessibility settings.
pub const MIN_UI_SCALE: f64 = 0.75;
/// The largest interface scale.
pub const MAX_UI_SCALE: f64 = 1.5;

/// The alpha below which an artwork pixel does not count.
const MIN_ALPHA: u8 = 128;
/// The saturation below which an artwork pixel counts as gray.
const MIN_SATURATION: f64 = 0.25;
/// The brightness below which an artwork pixel counts as dark.
const MIN_VALUE: f64 = 0.2;
/// The number of hue sectors.
const SECTORS: usize = 12;
/// How many steps [`readable`] takes at most toward white or black.
const STEPS: u8 = 32;

/// Light, dark or following the system.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Brightness {
    /// Always light.
    Light,
    /// Always dark.
    Dark,
    /// The system's choice.
    #[default]
    System,
}

/// The brightness actually shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Shade {
    /// Dark text on a light surface.
    Light,
    /// Light text on a dark surface.
    Dark,
}

impl Shade {
    /// The color panels are drawn on.
    pub fn surface(self) -> Rgb {
        match self {
            Self::Light => Rgb::new(0xf5, 0xf5, 0xf5),
            Self::Dark => Rgb::new(0x12, 0x12, 0x12),
        }
    }
}

/// Where the accent color comes from.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "from", rename_all = "snake_case")]
pub enum Accent {
    /// The current artwork, or [`DEFAULT_ACCENT`] when it gives none.
    #[default]
    Artwork,
    /// A color the player picked.
    Fixed {
        /// The color.
        color: Rgb,
    },
}

/// What is shown behind the interface.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Backdrop {
    /// The theme's own background.
    #[default]
    Default,
    /// The artwork of the current song.
    Artwork,
    /// An image the player picked.
    Image {
        /// The image, as the host names it.
        path: String,
    },
    /// A video the player picked, played muted on a loop.
    Video {
        /// The video, as the host names it.
        path: String,
    },
}

/// The app theme.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Theme {
    /// Light, dark or following the system.
    pub brightness: Brightness,
    /// Where the accent color comes from.
    pub accent: Accent,
    /// What is shown behind the interface.
    pub backdrop: Backdrop,
    /// How opaque panels are, from [`MIN_PANEL_OPACITY`] to 1.
    pub panel_opacity: f64,
    /// How much the backdrop is blurred behind panels, from 0 to [`MAX_BLUR`].
    pub blur: f64,
    /// How fast interface animations run, from [`MIN_ANIMATION_SPEED`] to [`MAX_ANIMATION_SPEED`]. Turning
    /// animations off belongs to the accessibility settings.
    pub animation_speed: f64,
    /// How large the interface is drawn, from [`MIN_UI_SCALE`] to [`MAX_UI_SCALE`].
    pub ui_scale: f64,
}

impl Default for Theme {
    fn default() -> Self {
        Self {
            brightness: Brightness::System,
            accent: Accent::Artwork,
            backdrop: Backdrop::Default,
            panel_opacity: 0.85,
            blur: 16.0,
            animation_speed: 1.0,
            ui_scale: 1.0,
        }
    }
}

/// A theme setting out of range.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Problem {
    /// The panel opacity is not from [`MIN_PANEL_OPACITY`] to 1.
    PanelOpacity,
    /// The blur is not from 0 to [`MAX_BLUR`].
    Blur,
    /// The animation speed is not from [`MIN_ANIMATION_SPEED`] to [`MAX_ANIMATION_SPEED`].
    AnimationSpeed,
    /// The interface scale is not from [`MIN_UI_SCALE`] to [`MAX_UI_SCALE`].
    UiScale,
    /// A picked image or video has an empty path.
    EmptyBackdrop,
}

impl Theme {
    /// The settings out of range.
    pub fn check(&self) -> Vec<Problem> {
        let mut problems = Vec::new();
        if !(MIN_PANEL_OPACITY..=1.0).contains(&self.panel_opacity) {
            problems.push(Problem::PanelOpacity);
        }
        if !(0.0..=MAX_BLUR).contains(&self.blur) {
            problems.push(Problem::Blur);
        }
        if !(MIN_ANIMATION_SPEED..=MAX_ANIMATION_SPEED).contains(&self.animation_speed) {
            problems.push(Problem::AnimationSpeed);
        }
        if !(MIN_UI_SCALE..=MAX_UI_SCALE).contains(&self.ui_scale) {
            problems.push(Problem::UiScale);
        }
        if let Backdrop::Image { path } | Backdrop::Video { path } = &self.backdrop
            && path.trim().is_empty()
        {
            problems.push(Problem::EmptyBackdrop);
        }
        problems
    }

    /// The brightness to show, given the system's when it is known. With the system's unknown, dark is shown, as
    /// it glares least during play.
    pub fn shade(&self, system: Option<Shade>) -> Shade {
        match self.brightness {
            Brightness::Light => Shade::Light,
            Brightness::Dark => Shade::Dark,
            Brightness::System => system.unwrap_or(Shade::Dark),
        }
    }

    /// The accent to draw on `shade`'s surface, from the artwork's RGBA pixels when the theme takes it from there.
    pub fn accent_color(&self, artwork: Option<&[u8]>, shade: Shade) -> Rgb {
        let color = match self.accent {
            Accent::Fixed { color } => color,
            Accent::Artwork => artwork.and_then(artwork_color).unwrap_or(DEFAULT_ACCENT),
        };
        readable(color, shade.surface())
    }
}

/// The accent color of artwork given as RGBA bytes, four to a pixel, as the module describes, or none when no pixel
/// is colorful enough. A trailing partial pixel is ignored.
pub fn artwork_color(rgba: &[u8]) -> Option<Rgb> {
    let mut sectors = [[0.0_f64; 4]; SECTORS];
    for pixel in rgba.as_chunks::<4>().0 {
        if pixel[3] < MIN_ALPHA {
            continue;
        }
        let [r, g, b] = [pixel[0], pixel[1], pixel[2]].map(|channel| f64::from(channel) / 255.0);
        let (max, min) = (r.max(g).max(b), r.min(g).min(b));
        let saturation = if max == 0.0 { 0.0 } else { (max - min) / max };
        if saturation < MIN_SATURATION || max < MIN_VALUE {
            continue;
        }
        let delta = max - min;
        let hue = if max == r {
            ((g - b) / delta).rem_euclid(6.0)
        } else if max == g {
            (b - r) / delta + 2.0
        } else {
            (r - g) / delta + 4.0
        } * 60.0;
        // Hue is in [0, 360), so the sector is at most SECTORS - 1.
        let sector = ((hue / 360.0 * SECTORS as f64) as usize).min(SECTORS - 1);
        let weight = saturation * max;
        let sum = &mut sectors[sector];
        sum[0] += weight * f64::from(pixel[0]);
        sum[1] += weight * f64::from(pixel[1]);
        sum[2] += weight * f64::from(pixel[2]);
        sum[3] += weight;
    }
    let heaviest = sectors
        .iter()
        .fold(None::<&[f64; 4]>, |best, sum| match best {
            Some(best) if best[3] >= sum[3] => Some(best),
            _ => Some(sum),
        })
        .filter(|sum| sum[3] > 0.0)?;
    let channel = |at: usize| (heaviest[at] / heaviest[3]).round().clamp(0.0, 255.0) as u8;
    Some(Rgb::new(channel(0), channel(1), channel(2)))
}

/// `accent`, moved toward white or black, whichever stands out more on `surface`, until it has [`MIN_CONTRAST`]
/// against `surface`. A color that already does comes back as it is. One of the two always has a contrast of at
/// least √21 ≈ 4.6, so the result always reaches [`MIN_CONTRAST`].
pub fn readable(accent: Rgb, surface: Rgb) -> Rgb {
    // The two contrasts are equal at a luminance of about 0.18, not at 0.5: a mid gray surface reads better with
    // black.
    let target = if Rgb::WHITE.contrast(surface) > Rgb::BLACK.contrast(surface) {
        Rgb::WHITE
    } else {
        Rgb::BLACK
    };
    let mix = |from: u8, to: u8, step: u8| {
        let (from, to) = (f64::from(from), f64::from(to));
        (from + (to - from) * f64::from(step) / f64::from(STEPS)).round() as u8
    };
    (0..=STEPS)
        .map(|step| {
            Rgb::new(
                mix(accent.r, target.r, step),
                mix(accent.g, target.g, step),
                mix(accent.b, target.b, step),
            )
        })
        .find(|color| color.contrast(surface) >= MIN_CONTRAST)
        .unwrap_or(target)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pixels(colors: &[([u8; 4], usize)]) -> Vec<u8> {
        colors.iter().flat_map(|(color, count)| color.repeat(*count)).collect()
    }

    #[test]
    fn gray_dark_and_clear_pixels_give_no_accent() {
        let art = pixels(&[([128, 128, 128, 255], 10), ([10, 0, 30, 255], 10), ([255, 0, 0, 0], 10)]);
        assert_eq!(artwork_color(&art), None);
        assert_eq!(artwork_color(&[]), None);
        assert_eq!(Theme::default().accent_color(Some(&art), Shade::Dark), DEFAULT_ACCENT);
    }

    #[test]
    fn the_heaviest_hue_wins_over_the_mean() {
        // Mostly blue with some red: the mean would be purple.
        let art = pixels(&[([20, 60, 230, 255], 30), ([230, 20, 20, 255], 20)]);
        assert_eq!(artwork_color(&art), Some(Rgb::new(20, 60, 230)));
        // Reds on both sides of hue 0 fall in different sectors; the larger stays.
        let art = pixels(&[([255, 0, 10, 255], 5), ([255, 10, 0, 255], 6)]);
        assert_eq!(artwork_color(&art), Some(Rgb::new(255, 10, 0)));
    }

    #[test]
    fn a_pale_accent_darkens_on_a_light_surface() {
        let pale = Rgb::new(255, 240, 120);
        assert!(pale.contrast(Shade::Light.surface()) < MIN_CONTRAST);
        let shown = readable(pale, Shade::Light.surface());
        assert!(shown.contrast(Shade::Light.surface()) >= MIN_CONTRAST);
        assert!(shown.r < pale.r);
        assert_eq!(readable(pale, Shade::Dark.surface()), pale);
        let fixed = Theme {
            accent: Accent::Fixed { color: pale },
            ..Theme::default()
        };
        assert_eq!(fixed.accent_color(None, Shade::Dark), pale);
    }

    #[test]
    fn an_accent_on_a_mid_gray_surface_darkens() {
        // Gray at a luminance of about 0.4: white would reach only about 2.3 against it, black about 9.
        let surface = Rgb::new(170, 170, 170);
        let shown = readable(Rgb::new(200, 200, 255), surface);
        assert!(shown.contrast(surface) >= MIN_CONTRAST, "{shown}");
        assert!(shown.r < 200, "{shown}");
    }

    proptest::proptest! {
        #[test]
        fn a_readable_accent_always_stands_out(
            accent in proptest::array::uniform3(0_u8..=255),
            surface in proptest::array::uniform3(0_u8..=255),
        ) {
            let rgb = |[r, g, b]: [u8; 3]| Rgb::new(r, g, b);
            let (accent, surface) = (rgb(accent), rgb(surface));
            let shown = readable(accent, surface);
            proptest::prop_assert!(shown.contrast(surface) >= MIN_CONTRAST, "{} on {}", shown, surface);
            if accent.contrast(surface) >= MIN_CONTRAST {
                proptest::prop_assert_eq!(shown, accent);
            }
        }
    }

    #[test]
    fn brightness_follows_the_system_or_stays_dark() {
        let theme = Theme::default();
        assert_eq!(theme.shade(None), Shade::Dark);
        assert_eq!(theme.shade(Some(Shade::Light)), Shade::Light);
        let light = Theme {
            brightness: Brightness::Light,
            ..Theme::default()
        };
        assert_eq!(light.shade(Some(Shade::Dark)), Shade::Light);
    }

    #[test]
    fn out_of_range_settings_are_reported() {
        assert!(Theme::default().check().is_empty());
        let theme = Theme {
            panel_opacity: 0.1,
            blur: -1.0,
            animation_speed: 3.0,
            ui_scale: f64::NAN,
            backdrop: Backdrop::Image { path: " ".into() },
            ..Theme::default()
        };
        assert_eq!(
            theme.check(),
            [
                Problem::PanelOpacity,
                Problem::Blur,
                Problem::AnimationSpeed,
                Problem::UiScale,
                Problem::EmptyBackdrop
            ]
        );
        let json = serde_json::to_value(Theme::default()).unwrap();
        assert_eq!(json["accent"]["from"], "artwork");
        assert_eq!(json["backdrop"]["kind"], "default");
        let fixed: Theme = serde_json::from_str(r##"{"accent": {"from": "fixed", "color": "#112233"}}"##).unwrap();
        assert_eq!(
            fixed.accent,
            Accent::Fixed {
                color: Rgb::new(0x11, 0x22, 0x33)
            }
        );
    }
}
