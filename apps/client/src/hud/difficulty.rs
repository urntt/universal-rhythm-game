//! Difficulty badge colors shared by both preview hosts.

/// A chart accent, with a separate text color for the player's dark badge.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
pub struct Badge {
    /// Exact chart color or the player's fallback, as 0xRRGGBB.
    pub accent: u32,
    /// A lighter version if the accent would be hard to read on a dark background.
    pub ink: u32,
}

impl Badge {
    /// A decorative border stays visible when the user disables difficulty colors.
    pub const PLAIN: Self = Self {
        accent: 0xada5ba,
        ink: 0xffffff,
    };

    /// The chart's explicit color takes priority. Keep known names stable across packages
    /// with missing difficulties. Only use the zero-based package position as a last resort.
    pub fn of(chart: &urg_urc::Chart, index: usize) -> Self {
        if let Some(rgb) = chart.color {
            return Self {
                accent: packed(rgb),
                ink: readable(rgb),
            };
        }
        let accent = named(&chart.name)
            .or_else(|| named(&chart.level))
            .or_else(|| named(&chart.id))
            .unwrap_or(PALETTE[index % PALETTE.len()]);
        Self { accent, ink: accent }
    }
}

const PALETTE: [u32; 7] = [0x91d9ff, 0x8deabb, 0xffdb85, 0xff919d, 0xd6aeff, 0xffc0e5, 0x9de9e8];

fn named(label: &str) -> Option<u32> {
    let name = label.trim().split([' ', '\t', '/', '·']).next()?;
    let any = |names: &[&str]| names.iter().any(|word| name.eq_ignore_ascii_case(word));
    let index = if any(&["easy", "hd"]) {
        0
    } else if any(&["basic", "ez"]) {
        1
    } else if any(&["advanced"]) {
        2
    } else if any(&["expert", "in"]) {
        3
    } else if any(&["master", "at"]) {
        4
    } else if any(&["remaster", "re:master", "sp"]) {
        5
    } else if any(&["original", "legacy"]) {
        6
    } else {
        return None;
    };
    Some(PALETTE[index])
}

fn packed([r, g, b]: [u8; 3]) -> u32 {
    u32::from_be_bytes([0, r, g, b])
}

fn luminance(rgb: [u8; 3]) -> f64 {
    let [r, g, b] = rgb.map(|v| {
        let s = f64::from(v) / 255.0;
        if s <= 0.04045 {
            s / 12.92
        } else {
            ((s + 0.055) / 1.055).powf(2.4)
        }
    });
    0.2126 * r + 0.7152 * g + 0.0722 * b
}

fn readable(mut rgb: [u8; 3]) -> u32 {
    // The badge is #20182c at 94% opacity. Keep at least 4.5:1 contrast even over white art.
    while luminance(rgb) < 0.32 {
        rgb = rgb.map(|channel| channel + (255 - channel).div_ceil(5));
    }
    packed(rgb)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_written_color_wins_and_dark_ink_is_lifted_independently() {
        let mut chart = urg_urc::Chart::new("expert", 120.into());
        chart.name = "Re:MASTER".into();
        assert_eq!(Badge::of(&chart, 0).accent, PALETTE[5]);
        chart.color = Some([8, 10, 16]);
        let badge = Badge::of(&chart, 3);
        assert_eq!(badge.accent, 0x080a10);
        assert_ne!(badge.ink, badge.accent);
        chart.color = Some([240, 232, 192]);
        assert_eq!(Badge::of(&chart, 4).ink, 0xf0e8c0);
    }

    #[test]
    fn even_black_and_saturated_inks_remain_legible_over_white_art() {
        // Round the brightest possible composited background up in every channel.
        let background = luminance([46, 38, 57]);
        let samples = PALETTE.into_iter().chain([0, 0xff0000, 0x0020ff, 0x00ff00, 0x880022]);
        for sample in samples {
            let [_, r, g, b] = sample.to_be_bytes();
            let [_, r, g, b] = readable([r, g, b]).to_be_bytes();
            assert!((luminance([r, g, b]) + 0.05) / (background + 0.05) >= 4.5);
        }
    }
}
