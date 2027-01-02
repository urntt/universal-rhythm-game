//! Parts of the HUD carried by judgment lines (D808), as Phira draws RPE's `attachUI`.
//!
//! Phira draws such a part moved by the line's position from the middle of the screen, turned by the line's rotation
//! about a point of the part, scaled by the line's scale about another, faded by the line's opacity and drawn in the
//! line's color (checked against `prpr/src/core/chart.rs` and `prpr/src/scene/game.rs` of `TeamFlos/phira`,
//! GPL-3.0; only the behavior is followed, no code is used). The hosts place their own HUD the same way: the combo
//! count, the word under it, the score, and the song's title and artist. The pause button and the progress bar are not
//! on URG's stage, and the difficulty is a control, so those stay where they are.

use urg_urc::line::UiElement;

use crate::Player;

/// How a part of the HUD is drawn while a line carries it, in the pixels of the stage, with `y` down.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Carried {
    /// The part.
    pub element: UiElement,
    /// How far the part moves.
    pub offset: [f64; 2],
    /// The clockwise turn in degrees.
    pub angle: f64,
    /// The horizontal and vertical scale. A negative scale mirrors the part.
    pub scale: [f64; 2],
    /// The opacity from 0 to 1.
    pub opacity: f64,
    /// The color, which multiplies the part's own colors, so white text takes the line's color.
    pub color: [u8; 3],
}

impl Carried {
    /// Where `point` of the part is drawn when it turns about `pivot` and scales about `origin`, all in stage pixels.
    #[must_use]
    pub fn place(&self, point: [f64; 2], pivot: [f64; 2], origin: [f64; 2]) -> [f64; 2] {
        let scaled = [
            origin[0] + (point[0] - origin[0]) * self.scale[0],
            origin[1] + (point[1] - origin[1]) * self.scale[1],
        ];
        let (sin, cos) = self.angle.to_radians().sin_cos();
        let (x, y) = (scaled[0] - pivot[0], scaled[1] - pivot[1]);
        [
            pivot[0] + x * cos - y * sin + self.offset[0],
            pivot[1] + x * sin + y * cos + self.offset[1],
        ]
    }

    /// The part's color `rgb` in the line's color.
    #[must_use]
    pub fn tint(&self, rgb: [u8; 3]) -> [u8; 3] {
        std::array::from_fn(|i| ((u16::from(rgb[i]) * u16::from(self.color[i]) + 127) / 255) as u8)
    }
}

/// The parts of the HUD that lines carry at song time `seconds` on a stage `size` pixels wide and high. Only a chart
/// shown in its own falling layout carries any: a ring chart, or a falling view approximated from one, has no lines
/// of its own.
#[must_use]
pub fn carried(player: &Player, seconds: f64, size: [f64; 2]) -> Vec<Carried> {
    let lines = player.view().lines_for(size);
    carried_on(player, lines.as_deref(), seconds, size)
}

/// Resolve attachments using the same projection as the notes and the chart videos.
#[must_use]
pub fn carried_on(
    player: &Player,
    lines: Option<&urg_renderer::lines::LineScene>,
    seconds: f64,
    size: [f64; 2],
) -> Vec<Carried> {
    let Some(scene) = lines else {
        return Vec::new();
    };
    if player.view().report().is_some() || !seconds.is_finite() {
        return Vec::new();
    }
    let (width, height) = scene.canvas_size();
    let scale = (size[0] / width).min(size[1] / height);
    if !(scale.is_finite() && scale > 0.0) {
        return Vec::new();
    }
    scene
        .attached_ui(seconds)
        .into_iter()
        .map(|part| Carried {
            element: part.element,
            offset: [part.pose.x * scale, -part.pose.y * scale],
            angle: part.pose.rotation,
            scale: part.scale,
            opacity: part.opacity,
            color: part.color,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn part(angle: f64, scale: [f64; 2]) -> Carried {
        Carried {
            element: UiElement::Score,
            offset: [10.0, -5.0],
            angle,
            scale,
            opacity: 1.0,
            color: [255, 128, 0],
        }
    }

    #[test]
    fn a_carried_part_scales_about_its_origin_then_turns_about_its_pivot_then_moves() {
        let unmoved = part(0.0, [1.0, 1.0]).place([4.0, 2.0], [0.0, 0.0], [0.0, 0.0]);
        assert_eq!(unmoved, [14.0, -3.0]);
        let doubled = part(0.0, [2.0, 3.0]).place([4.0, 4.0], [0.0, 0.0], [2.0, 2.0]);
        assert_eq!(doubled, [16.0, 3.0]);
        // A quarter turn clockwise on a screen whose y points down takes the right to below.
        let turned = part(90.0, [1.0, 1.0]).place([5.0, 1.0], [1.0, 1.0], [0.0, 0.0]);
        assert!(
            (turned[0] - 11.0).abs() < 1e-9 && (turned[1] - 0.0).abs() < 1e-9,
            "{turned:?}"
        );
    }

    #[test]
    fn a_carried_part_takes_the_line_color_over_white_and_darkens_other_colors() {
        let part = part(0.0, [1.0, 1.0]);
        assert_eq!(part.tint([255, 255, 255]), [255, 128, 0]);
        assert_eq!(part.tint([128, 64, 255]), [128, 32, 0]);
    }
}
