//! Plain pictures of a frame as SVG (D319), for looking at what a scene draws without a graphics backend: checking a
//! moment of a chart against a player by eye, and attaching a picture to a bug report.
//!
//! The pictures use flat shapes instead of a skin. Judgment lines are drawn as Phira draws a line with no texture,
//! 4000 canvas units long and 6.75 thick, as for an RPE chart, times their scale, in their color or Phira's light
//! yellow; a line with text shows its text instead. Notes are bars as wide as they are drawn and a tenth as thick:
//! Taps blue, Drags yellow, Flicks red and Holds blue with a lighter body; a note that shares its time with another
//! ([`crate::lines::DrawnNote::is_each`]) has a gold outline. Hit effects are rings that grow and fade over their
//! life, light yellow for a Perfect and light blue for a Good. The picture is the canvas, with its center in the
//! middle and `y` up as the scene has it, on a black background.

use std::fmt::Write as _;

use urg_urc::line::{LineNoteKind, NOTE_WIDTH};

use crate::lines::{DrawnEffect, Frame};

/// How long a judgment line with no texture is in canvas units at scale 1, half on each side of its center: Phira's
/// length for RPE charts.
pub const LINE_LENGTH: f64 = 4000.0;

/// How thick a judgment line with no texture is in canvas units at scale 1: Phira's 0.01 of half the RPE canvas
/// width.
pub const LINE_THICKNESS: f64 = 6.75;

/// How thick a note's bar is, as a share of its width.
pub const NOTE_THICKNESS: f64 = 0.1;

/// The color of a line with no color of its own: Phira's line color while every note so far was Perfect.
const LINE_COLOR: [u8; 3] = [0xfe, 0xff, 0xa9];

/// A picture of the judgment lines and notes of `frame` on a `width` × `height` canvas, with the hit effects
/// `effects` on top.
#[must_use]
pub fn lines_svg(frame: &Frame, effects: &[DrawnEffect], width: f64, height: f64) -> String {
    let mut svg = String::new();
    let _ = write!(
        svg,
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="{} {} {} {}" width="{}" height="{}">"#,
        number(-width / 2.0),
        number(-height / 2.0),
        number(width),
        number(height),
        number(width),
        number(height),
    );
    let _ = write!(
        svg,
        r#"<rect x="{}" y="{}" width="{}" height="{}" fill="black"/><g transform="scale(1,-1)">"#,
        number(-width / 2.0),
        number(-height / 2.0),
        number(width),
        number(height),
    );
    for line in &frame.lines {
        if line.opacity <= 0.0 {
            continue;
        }
        let pose = line.pose;
        let color = hex(line.look.color.unwrap_or(LINE_COLOR));
        let _ = write!(
            svg,
            r#"<g transform="translate({},{}) rotate({})" opacity="{}">"#,
            number(pose.x),
            number(pose.y),
            number(-pose.rotation),
            number(line.opacity),
        );
        match &line.look.text {
            Some(text) => {
                let _ = write!(
                    svg,
                    concat!(
                        r#"<text transform="scale({},{})" text-anchor="middle" dominant-baseline="middle" "#,
                        r#"font-size="40" fill="{color}">{}</text>"#
                    ),
                    number(line.look.scale_x),
                    number(-line.look.scale_y),
                    escape(text),
                    color = color,
                );
            }
            None => {
                let length = LINE_LENGTH * line.look.scale_x;
                let thickness = LINE_THICKNESS * line.look.scale_y;
                let _ = write!(
                    svg,
                    r#"<rect x="{}" y="{}" width="{}" height="{}" fill="{color}"/>"#,
                    number(-length.abs() / 2.0),
                    number(-thickness.abs() / 2.0),
                    number(length.abs()),
                    number(thickness.abs()),
                );
            }
        }
        svg.push_str("</g>");
    }
    for note in &frame.notes {
        let color = match note.kind {
            LineNoteKind::Tap | LineNoteKind::Hold => "#0ac3ff",
            LineNoteKind::Drag => "#f0ed69",
            LineNoteKind::Flick => "#fe4365",
        };
        let outline = if note.is_each {
            r##" stroke="#ffd700" stroke-width="3""##
        } else {
            ""
        };
        let thickness = note.width * NOTE_THICKNESS;
        if let Some(hold) = note.hold {
            let _ = write!(
                svg,
                concat!(
                    r#"<line x1="{}" y1="{}" x2="{}" y2="{}" stroke="{color}" stroke-opacity="0.5" "#,
                    r#"stroke-width="{}" opacity="{}"/>"#
                ),
                number(note.x),
                number(note.y),
                number(hold.top_x),
                number(hold.top_y),
                number(note.width * 0.9),
                number(note.opacity),
                color = color,
            );
            if !hold.has_head {
                continue;
            }
        }
        let _ = write!(
            svg,
            concat!(
                r#"<rect x="{}" y="{}" width="{}" height="{}" transform="translate({},{}) rotate({})" "#,
                r#"fill="{color}" opacity="{}"{outline}/>"#
            ),
            number(-note.width / 2.0),
            number(-thickness / 2.0),
            number(note.width),
            number(thickness),
            number(note.x),
            number(note.y),
            number(-note.rotation),
            number(note.opacity),
            color = color,
            outline = outline,
        );
    }
    let radius = NOTE_WIDTH * width / 4.0;
    for effect in effects {
        let color = if effect.is_perfect { "#feffa9" } else { "#a2eeff" };
        let _ = write!(
            svg,
            concat!(
                r#"<circle cx="{}" cy="{}" r="{}" fill="none" stroke="{color}" stroke-width="6" "#,
                r#"opacity="{}"/>"#
            ),
            number(effect.x),
            number(effect.y),
            number(radius * (1.0 + effect.progress)),
            number(1.0 - effect.progress),
            color = color,
        );
    }
    svg.push_str("</g></svg>\n");
    svg
}

/// A number with at most two decimals and no trailing zeros, short enough to keep pictures small.
fn number(value: f64) -> String {
    let rounded = (value * 100.0).round() / 100.0;
    let text = format!("{rounded:.2}");
    let text = text.trim_end_matches('0').trim_end_matches('.');
    if text == "-0" { "0".to_owned() } else { text.to_owned() }
}

fn hex([red, green, blue]: [u8; 3]) -> String {
    format!("#{red:02x}{green:02x}{blue:02x}")
}

/// `text` with the characters that mean something in XML written as entities.
fn escape(text: &str) -> String {
    let mut escaped = String::with_capacity(text.len());
    for character in text.chars() {
        match character {
            '&' => escaped.push_str("&amp;"),
            '<' => escaped.push_str("&lt;"),
            '>' => escaped.push_str("&gt;"),
            '"' => escaped.push_str("&quot;"),
            _ => escaped.push(character),
        }
    }
    escaped
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_are_short() {
        assert_eq!(number(1.0), "1");
        assert_eq!(number(-0.001), "0");
        assert_eq!(number(2.345_6), "2.35");
        assert_eq!(number(-675.5), "-675.5");
        assert_eq!(escape(r#"<a & "b">"#), "&lt;a &amp; &quot;b&quot;&gt;");
        assert_eq!(hex([255, 0, 16]), "#ff0010");
    }

    #[test]
    fn a_frame_shows_its_lines_notes_and_effects() {
        use urg_urc::ChartFormat;
        let json = r#"{"META": {"RPEVersion": 150, "offset": 0}, "BPMList": [{"bpm": 120, "startTime": [0, 0, 1]}],
            "judgeLineList": [
                {"notes": [{"type": 1, "startTime": [2, 0, 1], "endTime": [2, 0, 1], "positionX": 0, "above": 1,
                    "isFake": 0, "speed": 1, "size": 1, "yOffset": 0, "visibleTime": 999, "alpha": 255},
                    {"type": 3, "startTime": [2, 0, 1], "endTime": [2, 0, 1], "positionX": 100, "above": 1,
                    "isFake": 0, "speed": 1, "size": 1, "yOffset": 0, "visibleTime": 999, "alpha": 255}],
                 "eventLayers": [{"speedEvents": [{"start": 10, "end": 10, "startTime": [0, 0, 1],
                    "endTime": [0, 0, 1]}]}]},
                {"notes": [], "Texts": "", "extended": {"textEvents": [{"start": "A < B", "end": "A < B",
                    "startTime": [0, 0, 1], "endTime": [0, 0, 1]}]}, "eventLayers": [{}]}
            ]}"#;
        let chart = urg_format_rpe::Rpe
            .import(json.as_bytes())
            .expect("the chart reads")
            .document
            .charts
            .remove(0);
        let scene = crate::lines::LineScene::new(&chart).expect("the chart has lines");
        let (width, height) = scene.canvas_size();
        let before = lines_svg(&scene.auto_frame(0.5), &scene.auto_effects(0.5, 1.0), width, height);
        assert!(before.starts_with(r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="-675 -450 1350 900""#));
        assert_eq!(
            before.matches("<rect").count(),
            4,
            "the background, a line and two notes: {before}"
        );
        assert_eq!(
            before.matches("#ffd700").count(),
            2,
            "the two notes share their time: {before}"
        );
        assert!(before.contains("A &lt; B"), "the second line shows its text: {before}");
        let after = lines_svg(&scene.auto_frame(1.1), &scene.auto_effects(1.1, 1.0), width, height);
        assert_eq!(
            after.matches("<circle").count(),
            2,
            "both notes left an effect: {after}"
        );
    }
}
