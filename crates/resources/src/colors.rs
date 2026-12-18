//! Note colors that stay apart for every player, for VISION's color assistance (D160).
//!
//! A [`Palette`] gives each note kind a color. [`check`] compares every pair as people with normal color vision and
//! with each of the three kinds of dichromacy see them, and each color against the background, so that a skin or a
//! player's own colors can be checked before use. [`Palette::ring`] and [`Palette::falling`] are color-blind-friendly
//! palettes from the Okabe–Ito colors that pass the check on a black background.
//!
//! Dichromacy is simulated with the matrices of Machado, Oliveira and Fernandes (2009) at full severity, applied in
//! linear RGB. Differences are CIE76 distances in CIELAB under D65, and contrast is the WCAG contrast ratio.
//!
//! ```
//! use urg_resources::colors::{Palette, Rgb, check};
//!
//! assert!(check(&Palette::ring(), Rgb::BLACK).is_empty());
//! let mut palette = Palette::ring();
//! palette.colors.insert("each".into(), Rgb::from_hex("#88CC00").expect("a color"));
//! assert!(!check(&palette, Rgb::BLACK).is_empty()); // Too close to another note for some players.
//! ```

use std::collections::BTreeMap;
use std::fmt;

use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// The smallest CIE76 difference two note colors may have under any color vision. About ten times the smallest
/// difference people can see, so that notes stay apart at a glance and while moving.
pub const MIN_DIFFERENCE: f64 = 20.0;

/// The smallest contrast ratio a note color may have against the background: WCAG's minimum for graphics.
pub const MIN_CONTRAST: f64 = 3.0;

/// An sRGB color, written `#RRGGBB` in JSON.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Rgb {
    /// Red, 0 to 255.
    pub r: u8,
    /// Green, 0 to 255.
    pub g: u8,
    /// Blue, 0 to 255.
    pub b: u8,
}

impl Rgb {
    /// Black.
    pub const BLACK: Self = Self::new(0, 0, 0);
    /// White.
    pub const WHITE: Self = Self::new(255, 255, 255);

    /// A color from its channels.
    pub const fn new(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b }
    }

    /// A color from `#RRGGBB`, or `None` for anything else.
    pub fn from_hex(text: &str) -> Option<Self> {
        let digits = text.strip_prefix('#')?;
        if digits.len() != 6 || !digits.is_ascii() {
            return None;
        }
        let channel = |at: usize| u8::from_str_radix(&digits[at..at + 2], 16).ok();
        Some(Self::new(channel(0)?, channel(2)?, channel(4)?))
    }

    fn linear(self) -> [f64; 3] {
        [self.r, self.g, self.b].map(|channel| {
            let value = f64::from(channel) / 255.0;
            if value <= 0.04045 {
                value / 12.92
            } else {
                ((value + 0.055) / 1.055).powf(2.4)
            }
        })
    }

    /// The WCAG relative luminance, from 0 for black to 1 for white.
    pub fn luminance(self) -> f64 {
        luminance(self.linear())
    }

    /// The WCAG contrast ratio with `other`, from 1 to 21.
    pub fn contrast(self, other: Self) -> f64 {
        let (a, b) = (self.luminance(), other.luminance());
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }

    /// The CIE76 difference from `other` as someone with `vision` sees the two.
    pub fn difference(self, other: Self, vision: Vision) -> f64 {
        let (a, b) = (
            lab(vision.simulate(self.linear())),
            lab(vision.simulate(other.linear())),
        );
        a.iter().zip(b).map(|(a, b)| (a - b).powi(2)).sum::<f64>().sqrt()
    }
}

impl fmt::Display for Rgb {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "#{:02X}{:02X}{:02X}", self.r, self.g, self.b)
    }
}

#[cfg(feature = "schema")]
impl schemars::JsonSchema for Rgb {
    fn schema_name() -> std::borrow::Cow<'static, str> {
        "Rgb".into()
    }

    fn json_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
        schemars::json_schema!({
            "description": "An sRGB color written `#RRGGBB`.",
            "type": "string",
            "pattern": "^#[0-9A-Fa-f]{6}$"
        })
    }
}

impl Serialize for Rgb {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for Rgb {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        Self::from_hex(&text).ok_or_else(|| serde::de::Error::custom(format!("`{text}` is not a #RRGGBB color")))
    }
}

/// A kind of color vision.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Vision {
    /// Normal color vision.
    Normal,
    /// No red cones.
    Protanopia,
    /// No green cones, the most common kind.
    Deuteranopia,
    /// No blue cones.
    Tritanopia,
}

impl Vision {
    /// Every kind.
    pub const ALL: [Self; 4] = [Self::Normal, Self::Protanopia, Self::Deuteranopia, Self::Tritanopia];

    fn simulate(self, rgb: [f64; 3]) -> [f64; 3] {
        let matrix = match self {
            Self::Normal => return rgb,
            Self::Protanopia => [
                [0.152_286, 1.052_583, -0.204_868],
                [0.114_503, 0.786_281, 0.099_216],
                [-0.003_882, -0.048_116, 1.051_998],
            ],
            Self::Deuteranopia => [
                [0.367_322, 0.860_646, -0.227_968],
                [0.280_085, 0.672_501, 0.047_413],
                [-0.011_820, 0.042_940, 0.968_881],
            ],
            Self::Tritanopia => [
                [1.255_528, -0.076_749, -0.178_779],
                [-0.078_411, 0.930_809, 0.147_602],
                [0.004_733, 0.691_367, 0.303_900],
            ],
        };
        matrix.map(|row| (row[0] * rgb[0] + row[1] * rgb[1] + row[2] * rgb[2]).clamp(0.0, 1.0))
    }
}

fn luminance([r, g, b]: [f64; 3]) -> f64 {
    0.2126 * r + 0.7152 * g + 0.0722 * b
}

/// CIELAB under D65 from linear sRGB.
fn lab([r, g, b]: [f64; 3]) -> [f64; 3] {
    let x = (0.4124 * r + 0.3576 * g + 0.1805 * b) / 0.950_47;
    let y = luminance([r, g, b]);
    let z = (0.0193 * r + 0.1192 * g + 0.9505 * b) / 1.088_83;
    let f = |t: f64| {
        const DELTA: f64 = 6.0 / 29.0;
        if t > DELTA.powi(3) {
            t.cbrt()
        } else {
            t / (3.0 * DELTA * DELTA) + 4.0 / 29.0
        }
    };
    let (fx, fy, fz) = (f(x), f(y), f(z));
    [116.0 * fy - 16.0, 500.0 * (fx - fy), 200.0 * (fy - fz)]
}

/// A color for each note kind, by the kind's name, such as `tap` or `slide`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Palette {
    /// The colors by note kind.
    pub colors: BTreeMap<String, Rgb>,
}

impl Palette {
    fn from_pairs(pairs: &[(&str, Rgb)]) -> Self {
        Self {
            colors: pairs.iter().map(|(kind, color)| ((*kind).to_owned(), *color)).collect(),
        }
    }

    /// A color-blind-friendly palette for the ring play style: reddish purple Taps, yellow simultaneous notes,
    /// vermilion Breaks, sky blue Slides and blue Touches.
    pub fn ring() -> Self {
        Self::from_pairs(&[
            ("tap", Rgb::new(0xCC, 0x79, 0xA7)),
            ("each", Rgb::new(0xF0, 0xE4, 0x42)),
            ("break", Rgb::new(0xD5, 0x5E, 0x00)),
            ("slide", Rgb::new(0x56, 0xB4, 0xE9)),
            ("touch", Rgb::new(0x00, 0x72, 0xB2)),
        ])
    }

    /// A color-blind-friendly palette for the falling play style: sky blue Taps, blue Holds, yellow Drags and
    /// vermilion Flicks.
    pub fn falling() -> Self {
        Self::from_pairs(&[
            ("tap", Rgb::new(0x56, 0xB4, 0xE9)),
            ("hold", Rgb::new(0x00, 0x72, 0xB2)),
            ("drag", Rgb::new(0xF0, 0xE4, 0x42)),
            ("flick", Rgb::new(0xD5, 0x5E, 0x00)),
        ])
    }
}

/// What [`check`] finds.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "problem")]
pub enum Problem {
    /// A note color is hard to see on the background.
    LowContrast {
        /// The note kind.
        kind: String,
        /// Its contrast ratio with the background.
        contrast: f64,
    },
    /// Two note kinds look alike to someone with `vision`.
    TooSimilar {
        /// One note kind.
        first: String,
        /// The other, after `first` in name order.
        second: String,
        /// The color vision that sees them alike: the first such kind in [`Vision::ALL`].
        vision: Vision,
        /// Their difference with that vision.
        difference: f64,
    },
}

/// Colors in `palette` that are hard to see on `background` or to tell apart, under [`MIN_CONTRAST`] and
/// [`MIN_DIFFERENCE`]. Each pair is reported once, for the first color vision that sees it alike.
pub fn check(palette: &Palette, background: Rgb) -> Vec<Problem> {
    let mut problems = Vec::new();
    for (kind, color) in &palette.colors {
        let contrast = color.contrast(background);
        if contrast < MIN_CONTRAST {
            problems.push(Problem::LowContrast {
                kind: kind.clone(),
                contrast,
            });
        }
    }
    let colors: Vec<_> = palette.colors.iter().collect();
    for (at, (first, a)) in colors.iter().enumerate() {
        for (second, b) in &colors[at + 1..] {
            let alike = Vision::ALL
                .into_iter()
                .map(|vision| (vision, a.difference(**b, vision)))
                .find(|(_, difference)| *difference < MIN_DIFFERENCE);
            if let Some((vision, difference)) = alike {
                problems.push(Problem::TooSimilar {
                    first: (*first).clone(),
                    second: (*second).clone(),
                    vision,
                    difference,
                });
            }
        }
    }
    problems
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rgb() -> impl proptest::strategy::Strategy<Value = Rgb> {
        use proptest::strategy::Strategy;
        proptest::array::uniform3(0_u8..=255).prop_map(|[r, g, b]| Rgb::new(r, g, b))
    }

    proptest::proptest! {
        #[test]
        fn colors_compare_the_same_both_ways(a in rgb(), b in rgb()) {
            proptest::prop_assert_eq!(Rgb::from_hex(&a.to_string()), Some(a));
            let contrast = a.contrast(b);
            proptest::prop_assert!((1.0..=21.0 + 1e-9).contains(&contrast), "{}", contrast);
            proptest::prop_assert!((contrast - b.contrast(a)).abs() < 1e-12);
            for vision in Vision::ALL {
                let difference = a.difference(b, vision);
                proptest::prop_assert!(difference.is_finite() && difference >= 0.0);
                proptest::prop_assert!((difference - b.difference(a, vision)).abs() < 1e-9);
                proptest::prop_assert_eq!(a.difference(a, vision), 0.0);
            }
        }
    }

    #[test]
    fn hex_colors_read_and_write() {
        assert_eq!(Rgb::from_hex("#0072b2"), Some(Rgb::new(0, 0x72, 0xB2)));
        assert_eq!(Rgb::from_hex("0072B2"), None);
        assert_eq!(Rgb::from_hex("#0072B"), None);
        assert_eq!(Rgb::from_hex("#00é2B2"), None);
        assert_eq!(Rgb::new(0, 0x72, 0xB2).to_string(), "#0072B2");
        let palette: Palette = serde_json::from_str(r##"{"tap": "#FF0000"}"##).unwrap();
        assert_eq!(serde_json::to_string(&palette).unwrap(), r##"{"tap":"#FF0000"}"##);
        assert!(serde_json::from_str::<Palette>(r#"{"tap": "red"}"#).is_err());
    }

    #[test]
    fn contrast_follows_wcag() {
        assert!((Rgb::WHITE.contrast(Rgb::BLACK) - 21.0).abs() < 1e-9);
        assert!((Rgb::BLACK.contrast(Rgb::BLACK) - 1.0).abs() < 1e-9);
        // #767676 is the lightest grey with 4.5:1 on white.
        assert!(Rgb::new(0x76, 0x76, 0x76).contrast(Rgb::WHITE) > 4.5);
        assert!(Rgb::new(0x77, 0x77, 0x77).contrast(Rgb::WHITE) < 4.5);
    }

    #[test]
    fn red_and_green_look_alike_without_red_or_green_cones() {
        let (red, green) = (Rgb::new(0xD0, 0x30, 0x30), Rgb::new(0x50, 0x90, 0x20));
        assert!(red.difference(green, Vision::Normal) > 50.0);
        assert!(red.difference(green, Vision::Deuteranopia) < MIN_DIFFERENCE);
        assert!(red.difference(green, Vision::Tritanopia) > MIN_DIFFERENCE);
        assert!(Rgb::WHITE.difference(Rgb::WHITE, Vision::Tritanopia) < 1e-9);
    }

    #[test]
    fn the_palettes_pass_on_black() {
        assert_eq!(check(&Palette::ring(), Rgb::BLACK), []);
        assert_eq!(check(&Palette::falling(), Rgb::BLACK), []);
        let low: Vec<_> = check(&Palette::falling(), Rgb::new(0, 0x60, 0xA0))
            .into_iter()
            .filter_map(|problem| match problem {
                Problem::LowContrast { kind, .. } => Some(kind),
                Problem::TooSimilar { .. } => None,
            })
            .collect();
        assert_eq!(low, ["flick", "hold", "tap"]);
    }

    #[test]
    fn pairs_report_the_first_vision_that_sees_them_alike() {
        let palette = Palette::from_pairs(&[
            ("tap", Rgb::new(0xB8, 0x86, 0x0B)),
            ("drag", Rgb::new(0x6B, 0x8E, 0x23)),
        ]);
        let problems = check(&palette, Rgb::BLACK);
        let [
            Problem::TooSimilar {
                first, second, vision, ..
            },
        ] = &problems[..]
        else {
            panic!("one pair alike: {problems:?}");
        };
        assert_eq!(
            (first.as_str(), second.as_str(), *vision),
            ("drag", "tap", Vision::Protanopia)
        );
    }
}
