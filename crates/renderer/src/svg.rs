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
//!
//! Ring charts (D320) are drawn on a square with the judgment ring as a gray circle and its eight keys as dots. Taps
//! and Holds are pink rings and bars, stars and slides blue, notes on the same beat yellow, breaks orange and mines
//! gray, with a white outline on EX notes. A slide's path is a dashed line from as far as its arrows are hidden to
//! its end, a fan's with its two outer lines; its star is a five-pointed star. A Touch is four dots around its center
//! that close in, with a ring once its time comes, which a Touch Hold fills around as it is held. Guide circles are
//! drawn faintly. Notes on one beat are joined by yellow arcs (D811).

mod gif_frames;

use std::collections::BTreeSet;
use std::fmt::Write as _;

use urg_urc::Chart;
use urg_urc::geometry::{Path, Point};
use urg_urc::line::{LineNoteKind, NOTE_WIDTH};
use urg_urc::ring::{Key, TapStyle};

use crate::lines::{DrawnEffect, Frame};
use crate::ring::{RingFrame, RingPart, RingScene};

/// How thick a judgment line with no texture is in canvas units at scale 1: Phira's 0.01 of half the RPE canvas
/// width.
pub const LINE_THICKNESS: f64 = 6.75;

/// How thick a note's bar is, as a share of the width of a size-1 note, before its height scale (D335).
pub const NOTE_THICKNESS: f64 = 0.1;

/// The color of a line with no color of its own: Phira's line color while every note so far was Perfect.
const LINE_COLOR: [u8; 3] = [0xfe, 0xff, 0xa9];

/// A picture of the judgment lines and notes of `frame` on a `width` × `height` canvas, with the hit effects
/// `effects` on top.
#[must_use]
pub fn lines_svg(
    frame: &Frame,
    effects: &[DrawnEffect],
    width: f64,
    height: f64,
    textures: &[Option<Texture>],
) -> String {
    let mut svg = lines_open(width, height, textures);
    let mut later = Later::default();
    lines_frame(&mut svg, frame, effects, width, height, textures, &mut later);
    later.define(&mut svg, textures);
    svg.push_str(CLOSE);
    svg
}

/// What the frames of a judgment-line picture used that is defined once after them: the colors that tint a
/// texture (D325) and the frames of animated textures after the first, by line and frame (D329).
#[derive(Debug, Default)]
struct Later {
    tints: BTreeSet<[u8; 3]>,
    frames: BTreeSet<(usize, usize)>,
}

impl Later {
    fn define(&self, svg: &mut String, textures: &[Option<Texture>]) {
        tint_filters(svg, &self.tints);
        if self.frames.is_empty() {
            return;
        }
        svg.push_str("<defs>");
        for &(line, frame) in &self.frames {
            if let Some(texture) = textures.get(line).and_then(Option::as_ref)
                && let Some(shown) = texture.frames.get(frame)
            {
                texture_image(svg, &format!("texture-{line}-{frame}"), &shown.href, texture);
            }
        }
        svg.push_str("</defs>");
    }
}

/// Defines the image `href` of `texture`'s size, centered, with the ID `id`.
fn texture_image(svg: &mut String, id: &str, href: &str, texture: &Texture) {
    let _ = write!(
        svg,
        concat!(
            r#"<image id="{id}" href="{}" x="{}" y="{}" width="{}" height="{}" "#,
            r#"preserveAspectRatio="none"/>"#
        ),
        escape(href),
        number(-texture.width / 2.0),
        number(-texture.height / 2.0),
        number(texture.width),
        number(texture.height),
        id = id,
    );
}

/// The start of a judgment-line picture of a `width` × `height` canvas: the background and the line textures, with
/// `y` turned up.
fn lines_open(width: f64, height: f64, textures: &[Option<Texture>]) -> String {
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
        r#"<rect x="{}" y="{}" width="{}" height="{}" fill="black"/>"#,
        number(-width / 2.0),
        number(-height / 2.0),
        number(width),
        number(height),
    );
    if textures.iter().any(Option::is_some) {
        svg.push_str("<defs>");
        for (line, texture) in textures.iter().enumerate() {
            let Some(texture) = texture else {
                continue;
            };
            texture_image(&mut svg, &format!("texture-{line}"), &texture.href, texture);
        }
        svg.push_str("</defs>");
    }
    svg.push_str(r#"<g transform="scale(1,-1)">"#);
    svg
}

/// Writes the lines, notes and effects of one frame of a `width` × `height` canvas. Notes wholly outside the canvas
/// are left out, which keeps pictures of charts with many notes far along their lines small. The colors that tint a
/// texture and the frames of animated textures after the first are added to `later`, to be defined once.
fn lines_frame(
    svg: &mut String,
    frame: &Frame,
    effects: &[DrawnEffect],
    width: f64,
    height: f64,
    textures: &[Option<Texture>],
    later: &mut Later,
) {
    for line in &frame.lines {
        // A line that paints shows its picture in its place, whatever its own opacity (D815).
        if let Some(dots) = &line.paint {
            for dot in dots {
                let _ = write!(
                    svg,
                    concat!(
                        r#"<ellipse cx="{x}" cy="{y}" rx="{}" ry="{}" transform="rotate({} {x} {y})" "#,
                        r#"fill="{}" opacity="{}"/>"#
                    ),
                    number(dot.radius[0]),
                    number(dot.radius[1]),
                    number(-dot.rotation),
                    hex(dot.color),
                    number(dot.opacity),
                    x = number(dot.x),
                    y = number(dot.y),
                );
            }
            continue;
        }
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
        let texture = textures.get(line.line).and_then(Option::as_ref);
        match (&line.look.text, texture) {
            (None, Some(texture)) => {
                // Phira multiplies a texture by the line's color, or by white when the line has none (D325).
                let tint = match line.look.color {
                    Some(tint) if tint != [u8::MAX; 3] => {
                        later.tints.insert(tint);
                        format!(r#" filter="url(#tint-{})""#, &hex(tint)[1..])
                    }
                    _ => String::new(),
                };
                // An animated texture shows the frame its GIF events reach, and its first frame without them (D329).
                let shown = line
                    .gif
                    .map_or(0, |clock| texture.frame_at(clock.progress(texture.length())));
                let id = if shown == 0 {
                    format!("texture-{}", line.line)
                } else {
                    later.frames.insert((line.line, shown));
                    format!("texture-{}-{shown}", line.line)
                };
                let _ = write!(
                    svg,
                    r##"<use href="#{id}" transform="scale({},{})"{tint}/>"##,
                    number(line.look.scale_x),
                    number(-line.look.scale_y),
                );
            }
            (Some(text), _) => {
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
            (None, None) => {
                let length = line.length * line.look.scale_x;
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
        let (far_x, far_y) = note.hold.map_or((note.x, note.y), |hold| (hold.top_x, hold.top_y));
        let reach = note.width.abs();
        let is_outside = note.x.min(far_x) - reach > width / 2.0
            || note.x.max(far_x) + reach < -width / 2.0
            || note.y.min(far_y) - reach > height / 2.0
            || note.y.max(far_y) + reach < -height / 2.0;
        if is_outside || note.opacity <= 0.0 {
            continue;
        }
        let base = match note.kind {
            LineNoteKind::Tap | LineNoteKind::Hold => [0x0a, 0xc3, 0xff],
            LineNoteKind::Drag => [0xf0, 0xed, 0x69],
            LineNoteKind::Flick => [0xfe, 0x43, 0x65],
        };
        // As in Phira, a tint multiplies the note's own colors (D332).
        let color = hex(note.tint.map_or(base, |tint| multiply(base, tint)));
        let outline = if note.is_each {
            r##" stroke="#ffd700" stroke-width="3""##
        } else {
            ""
        };
        let thickness = NOTE_WIDTH * width * NOTE_THICKNESS * note.height_scale;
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
        let judged = if effect.is_perfect {
            [0xfe, 0xff, 0xa9]
        } else {
            [0xa2, 0xee, 0xff]
        };
        // As in Phira, a note's hit effect tint takes the place of the judgment's color (D332).
        let color = hex(effect.tint.unwrap_or(judged));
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
}

/// How far a ring picture reaches from its center, with the judgment ring as radius 1.
pub const RING_REACH: f64 = 1.15;

/// How large a ring note is drawn, with the judgment ring as radius 1: the radius of a Tap at full size.
pub const RING_NOTE_RADIUS: f64 = 0.09;

/// A picture of the ring notes of `frame`, made by `scene`, on a `size` × `size` square.
#[must_use]
pub fn ring_svg(scene: &RingScene, frame: &RingFrame, size: f64) -> String {
    let mut svg = ring_open(size);
    ring_frame(&mut svg, scene, frame, size / 2.0 / RING_REACH);
    svg.push_str(CLOSE);
    svg
}

/// The start of a ring picture `size` pixels wide and high: the background, the judgment ring and its keys.
fn ring_open(size: f64) -> String {
    let ring = size / 2.0 / RING_REACH;
    let at = |value: f64| number(value * ring);
    let mut svg = String::new();
    let _ = write!(
        svg,
        concat!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="{low} {low} {size} {size}" width="{size}" "#,
            r#"height="{size}"><rect x="{low}" y="{low}" width="{size}" height="{size}" fill="black"/>"#,
            r##"<g transform="scale(1,-1)"><circle cx="0" cy="0" r="{ring}" fill="none" stroke="#808080" "##,
            r#"stroke-width="{line}"/>"#
        ),
        low = number(-size / 2.0),
        size = number(size),
        ring = number(ring),
        line = number(ring * 0.01),
    );
    for key in (1..=8).filter_map(|number| Key::new(number).ok()) {
        let point = urg_urc::geometry::key_position(key);
        let _ = write!(
            svg,
            r##"<circle cx="{}" cy="{}" r="{}" fill="#808080"/>"##,
            at(point.x),
            at(point.y),
            at(0.02),
        );
    }
    svg
}

/// Writes the notes of one ring frame, with the judgment ring `ring` pixels in radius.
fn ring_frame(svg: &mut String, scene: &RingScene, frame: &RingFrame, ring: f64) {
    let at = |value: f64| number(value * ring);
    let note_radius = RING_NOTE_RADIUS * ring;
    // Arcs that join notes on one beat, under the notes (D811).
    for line in &frame.each_lines {
        let steps = (line.span / 7.5).ceil().max(1.0) as u32;
        let points: Vec<String> = (0..=steps)
            .map(|step| {
                let point = Point::polar(line.radius, line.from + line.span * f64::from(step) / f64::from(steps));
                format!("{},{}", at(point.x), at(point.y))
            })
            .collect();
        let _ = write!(
            svg,
            r##"<polyline points="{}" fill="none" stroke="#ffd700" stroke-width="{}" opacity="{}"/>"##,
            points.join(" "),
            number(ring * 0.015),
            number(line.opacity),
        );
    }
    for note in &frame.notes {
        if note.opacity <= 0.0 {
            continue;
        }
        let modifiers = note.modifiers;
        let is_blue = matches!(
            note.part,
            RingPart::Tap {
                style: TapStyle::Star | TapStyle::RotatingStar,
                ..
            } | RingPart::Touch { .. }
                | RingPart::SlidePath { .. }
                | RingPart::SlideStar { .. }
        );
        let color = if modifiers.is_mine {
            "#808080"
        } else if modifiers.is_break {
            "#ff8c1a"
        } else if note.is_each {
            "#ffd700"
        } else if is_blue {
            "#3fc6ff"
        } else {
            "#ff6fb5"
        };
        let outline = if modifiers.is_ex {
            format!(r#" stroke="white" stroke-width="{}""#, number(ring * 0.01))
        } else {
            String::new()
        };
        let radius = note_radius * note.scale;
        let _ = write!(svg, r#"<g opacity="{}">"#, number(note.opacity));
        let guide = match note.part {
            RingPart::Tap { guide, .. } | RingPart::Hold { guide, .. } => guide,
            _ => None,
        };
        if let Some(guide) = guide {
            let _ = write!(
                svg,
                r#"<circle cx="0" cy="0" r="{}" fill="none" stroke="{color}" stroke-opacity="0.3" stroke-width="{}"/>"#,
                at(guide),
                number(ring * 0.005),
                color = color,
            );
        }
        match &note.part {
            RingPart::Tap { style, .. } => match style {
                TapStyle::Star | TapStyle::RotatingStar => {
                    star(
                        svg,
                        note.x * ring,
                        note.y * ring,
                        note.rotation,
                        radius,
                        color,
                        &outline,
                    );
                }
                TapStyle::Ring => {
                    let _ = write!(
                        svg,
                        r#"<circle cx="{}" cy="{}" r="{}" fill="none" stroke="{color}" stroke-width="{}"/>"#,
                        at(note.x),
                        at(note.y),
                        number(radius),
                        number(radius * 0.35),
                        color = color,
                    );
                    if modifiers.is_ex {
                        let _ = write!(
                            svg,
                            r#"<circle cx="{}" cy="{}" r="{}" fill="none"{outline}/>"#,
                            at(note.x),
                            at(note.y),
                            number(radius * 1.25),
                            outline = outline,
                        );
                    }
                }
            },
            RingPart::Hold { tail_x, tail_y, .. } => {
                let _ = write!(
                    svg,
                    concat!(
                        r#"<line x1="{}" y1="{}" x2="{}" y2="{}" stroke="{color}" stroke-width="{}" "#,
                        r#"stroke-linecap="round"{outline}/>"#
                    ),
                    at(note.x),
                    at(note.y),
                    at(*tail_x),
                    at(*tail_y),
                    number(radius * 2.0),
                    color = color,
                    outline = outline,
                );
            }
            RingPart::Touch {
                spread,
                has_border,
                hold,
                ..
            } => {
                let reach = radius * (0.6 + 1.2 * spread);
                for corner in [45.0, 135.0, 225.0, 315.0] {
                    let piece = Point::polar(reach, corner);
                    let _ = write!(
                        svg,
                        r#"<circle cx="{}" cy="{}" r="{}" fill="{color}"{outline}/>"#,
                        number(note.x * ring + piece.x),
                        number(note.y * ring + piece.y),
                        number(radius * 0.4),
                        color = color,
                        outline = outline,
                    );
                }
                if *has_border {
                    let border = radius * 1.4;
                    let around = std::f64::consts::TAU * border;
                    let dash = match hold {
                        Some(filled) => format!(
                            r#" stroke-dasharray="{} {}""#,
                            number(around * filled.clamp(0.0, 1.0)),
                            number(around)
                        ),
                        None => String::new(),
                    };
                    let _ = write!(
                        svg,
                        r#"<circle cx="{}" cy="{}" r="{}" fill="none" stroke="{color}" stroke-width="{}"{dash}/>"#,
                        at(note.x),
                        at(note.y),
                        number(border),
                        number(radius * 0.25),
                        color = color,
                        dash = dash,
                    );
                }
            }
            RingPart::SlidePath { track, passed, .. } => {
                for path in scene.slide_lines(note.id, *track) {
                    let points: Vec<String> = rest_of(path, *passed)
                        .iter()
                        .map(|point| format!("{},{}", at(point.x), at(point.y)))
                        .collect();
                    let _ = write!(
                        svg,
                        concat!(
                            r#"<polyline points="{}" fill="none" stroke="{color}" stroke-width="{}" "#,
                            r#"stroke-dasharray="{} {}"/>"#
                        ),
                        points.join(" "),
                        number(radius * 0.6),
                        number(radius * 0.6),
                        number(radius * 0.4),
                        color = color,
                    );
                }
            }
            RingPart::SlideStar { .. } => {
                star(
                    svg,
                    note.x * ring,
                    note.y * ring,
                    note.rotation,
                    radius,
                    color,
                    &outline,
                );
            }
        }
        svg.push_str("</g>");
    }
}

/// A five-pointed star centered at `x`, `y` with points `radius` from its center, turned `rotation` degrees
/// clockwise from pointing up.
fn star(svg: &mut String, x: f64, y: f64, rotation: f64, radius: f64, color: &str, outline: &str) {
    let points: Vec<String> = (0..10)
        .map(|corner| {
            let reach = if corner % 2 == 0 { radius } else { radius * 0.45 };
            let point = Point::polar(reach, rotation + 36.0 * f64::from(corner));
            format!("{},{}", number(x + point.x), number(y + point.y))
        })
        .collect();
    let _ = write!(
        svg,
        r#"<polygon points="{}" fill="{color}"{outline}/>"#,
        points.join(" "),
        color = color,
        outline = outline,
    );
}

/// The corners of `path` from `from` (0 to 1) of the way along it, by length, to its end.
fn rest_of(path: &Path, from: f64) -> Vec<Point> {
    let mut remaining = from.clamp(0.0, 1.0) * path.length();
    let mut points = vec![path.point_at(from)];
    for pair in path.points.windows(2) {
        let segment = (pair[1].x - pair[0].x).hypot(pair[1].y - pair[0].y);
        if remaining < segment {
            points.push(pair[1]);
        }
        remaining -= segment;
    }
    points
}

/// An image drawn in place of a judgment line (D324), as [`lines_svg`] takes it for each line that has one.
#[derive(Debug, Clone, PartialEq)]
pub struct Texture {
    /// Where the picture loads the image from: a file name next to it, or a `data:` address that holds the image.
    pub href: String,
    /// The image's width in pixels.
    pub width: f64,
    /// The image's height in pixels.
    pub height: f64,
    /// The frames of an animated GIF, in order, each a whole picture, or nothing for an image that does not move;
    /// `href` is then the first frame (D329).
    pub frames: Vec<TextureFrame>,
}

/// One frame of an animated [`Texture`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TextureFrame {
    /// Where the picture loads the frame from, as [`Texture::href`].
    pub href: String,
    /// How many milliseconds the frame shows.
    pub delay: u32,
}

impl Texture {
    /// The PNG, JPEG, GIF or WebP image `bytes` held in the picture itself as a `data:` address, so the picture
    /// shows it wherever it is opened, or `None` when it is no such image or its size can't be read. A GIF of more
    /// than one frame is held frame by frame as PNG images, so the picture shows the frame each moment needs and not
    /// whatever the viewer plays (D329).
    #[must_use]
    pub fn embedded(bytes: &[u8]) -> Option<Self> {
        use urg_urc::media::{Format, image_size, sniff};
        let format = sniff(bytes, "")?;
        if format == Format::Gif
            && let Some(decoded) = gif_frames::frames(bytes)
            && decoded.len() > 1
        {
            let (width, height) = image_size(bytes)?;
            let frames: Vec<TextureFrame> = decoded
                .into_iter()
                .map(|frame| TextureFrame {
                    href: format!("data:image/png;base64,{}", base64(&frame.png)),
                    delay: frame.delay,
                })
                .collect();
            return Some(Self {
                href: frames[0].href.clone(),
                width: f64::from(width),
                height: f64::from(height),
                frames,
            });
        }
        let media_type = match format {
            Format::Png | Format::Apng => "image/png",
            Format::Jpeg => "image/jpeg",
            Format::Gif => "image/gif",
            Format::Webp | Format::AnimatedWebp => "image/webp",
            _ => return None,
        };
        let (width, height) = image_size(bytes)?;
        Some(Self {
            href: format!("data:{media_type};base64,{}", base64(bytes)),
            width: f64::from(width),
            height: f64::from(height),
            frames: Vec::new(),
        })
    }

    /// How many seconds the animation takes to play once, 0 for an image that does not move.
    #[must_use]
    pub fn length(&self) -> f64 {
        self.total_delay() as f64 / 1000.0
    }

    fn total_delay(&self) -> u64 {
        self.frames.iter().map(|frame| u64::from(frame.delay)).sum()
    }

    /// Which frame shows `progress` of the way through the animation, 0 at the first frame's start and 1 at the last
    /// frame's end, as Phira picks it: whole milliseconds into the animation, below 0 read as 0 and past its end
    /// wrapped round. An image that does not move, or whose frames all have no delay, shows frame 0.
    #[must_use]
    pub fn frame_at(&self, progress: f64) -> usize {
        let total = self.total_delay();
        if total == 0 {
            return 0;
        }
        // The cast truncates towards 0 and saturates, as Phira's does.
        let mut time = (progress * total as f64) as u64 % total;
        for (index, frame) in self.frames.iter().enumerate() {
            let delay = u64::from(frame.delay);
            if time < delay {
                return index;
            }
            time -= delay;
        }
        self.frames.len() - 1
    }
}

/// The textures of the judgment lines of `chart`, by their place in its lines, for [`lines_svg`] (D324): each line's
/// image as `read` gives the bytes of its resource path, or `None` for a line without one, or whose image `read`
/// can't find or [`Texture::embedded`] can't read.
pub fn line_textures<Bytes: AsRef<[u8]>>(chart: &Chart, read: impl Fn(&str) -> Option<Bytes>) -> Vec<Option<Texture>> {
    let Some(playfield) = &chart.lines else {
        return Vec::new();
    };
    playfield
        .lines
        .iter()
        .map(|line| {
            let bytes = read(line.texture.as_deref()?)?;
            Texture::embedded(bytes.as_ref())
        })
        .collect()
}

/// `bytes` in standard Base64 with padding.
fn base64(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut text = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for group in bytes.chunks(3) {
        let value = group.iter().enumerate().fold(0u32, |value, (place, &byte)| {
            value | u32::from(byte) << (16 - 8 * place)
        });
        for place in 0..4 {
            if place <= group.len() {
                text.push(char::from(ALPHABET[(value >> (18 - 6 * place) & 0x3f) as usize]));
            } else {
                text.push('=');
            }
        }
    }
    text
}

/// Defines a filter for each color in `tints` that multiplies what it is applied to by that color, as a tinted
/// texture is drawn (D325). The colors are multiplied as they are stored, without turning them into linear light.
fn tint_filters(svg: &mut String, tints: &BTreeSet<[u8; 3]>) {
    if tints.is_empty() {
        return;
    }
    svg.push_str("<defs>");
    for &tint in tints {
        let [red, green, blue] = tint.map(|channel| fine(f64::from(channel) / f64::from(u8::MAX)));
        let _ = write!(
            svg,
            concat!(
                r#"<filter id="tint-{}" color-interpolation-filters="sRGB"><feColorMatrix type="matrix" "#,
                r#"values="{} 0 0 0 0 0 {} 0 0 0 0 0 {} 0 0 0 0 0 1 0"/></filter>"#
            ),
            &hex(tint)[1..],
            red,
            green,
            blue,
        );
    }
    svg.push_str("</defs>");
}

/// The most frames an animated picture holds (D323): two minutes at 30 frames per second.
pub const MAX_ANIMATION_FRAMES: usize = 3600;

/// An animated picture of `frames` of judgment lines, each with its hit effects, on a `width` × `height` canvas
/// (D323). The frames show one after another, `fps` each second, and start over after the last; a viewer that does
/// not play SVG animations shows the first.
#[must_use]
pub fn lines_animation(
    frames: &[(Frame, Vec<DrawnEffect>)],
    width: f64,
    height: f64,
    fps: f64,
    textures: &[Option<Texture>],
) -> String {
    let mut svg = lines_open(width, height, textures);
    let mut later = Later::default();
    for (index, (frame, effects)) in frames.iter().enumerate() {
        open_step(&mut svg, index, frames.len(), fps);
        lines_frame(&mut svg, frame, effects, width, height, textures, &mut later);
        svg.push_str("</g>");
    }
    later.define(&mut svg, textures);
    svg.push_str(CLOSE);
    svg
}

/// An animated picture of ring `frames` made by `scene` on a `size` × `size` square, played as
/// [`lines_animation`] plays its frames (D323).
#[must_use]
pub fn ring_animation(scene: &RingScene, frames: &[RingFrame], size: f64, fps: f64) -> String {
    let mut svg = ring_open(size);
    for (index, frame) in frames.iter().enumerate() {
        open_step(&mut svg, index, frames.len(), fps);
        ring_frame(&mut svg, scene, frame, size / 2.0 / RING_REACH);
        svg.push_str("</g>");
    }
    svg.push_str(CLOSE);
    svg
}

/// Opens the group of frame `index` of `count`, shown only during its share of a loop of `count` frames at `fps`.
fn open_step(svg: &mut String, index: usize, count: usize, fps: f64) {
    let shown = if index == 0 { "inline" } else { "none" };
    if count <= 1 {
        svg.push_str("<g>");
        return;
    }
    let share = |step: usize| fine(step as f64 / count as f64);
    let (values, times) = if index == 0 {
        ("inline;none", format!("0;{}", share(1)))
    } else if index + 1 == count {
        ("none;inline", format!("0;{}", share(index)))
    } else {
        ("none;inline;none", format!("0;{};{}", share(index), share(index + 1)))
    };
    let _ = write!(
        svg,
        concat!(
            r#"<g display="{shown}"><animate attributeName="display" values="{values}" keyTimes="{times}" "#,
            r#"dur="{}s" calcMode="discrete" repeatCount="indefinite"/>"#
        ),
        fine(count as f64 / fps),
        shown = shown,
        values = values,
        times = times,
    );
}

/// A number with at most six decimals and no trailing zeros, for times in an animation.
fn fine(value: f64) -> String {
    let text = format!("{value:.6}");
    text.trim_end_matches('0').trim_end_matches('.').to_owned()
}

/// The end of every picture.
const CLOSE: &str = "</g></svg>\n";

/// A number with at most two decimals and no trailing zeros, short enough to keep pictures small.
fn number(value: f64) -> String {
    // Past 2^52 every value is a whole number, and multiplying it by 100 could overflow.
    let rounded = if value.abs() < 4.5e15 {
        (value * 100.0).round() / 100.0
    } else {
        value
    };
    let text = format!("{rounded:.2}");
    let text = text.trim_end_matches('0').trim_end_matches('.');
    if text == "-0" { "0".to_owned() } else { text.to_owned() }
}

fn hex([red, green, blue]: [u8; 3]) -> String {
    format!("#{red:02x}{green:02x}{blue:02x}")
}

/// Two colors multiplied channel by channel, as a tint multiplies what it is laid on.
fn multiply(base: [u8; 3], tint: [u8; 3]) -> [u8; 3] {
    // Each product is at most 255 × 255, so the rounded quotient fits a channel.
    std::array::from_fn(|channel| ((u32::from(base[channel]) * u32::from(tint[channel]) + 127) / 255) as u8)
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
    fn textures_are_held_in_the_picture() {
        assert_eq!(base64(b""), "");
        assert_eq!(base64(b"M"), "TQ==");
        assert_eq!(base64(b"Ma"), "TWE=");
        assert_eq!(base64(b"Man"), "TWFu");
        assert_eq!(base64(b"Many"), "TWFueQ==");
        assert!(Texture::embedded(b"not an image").is_none());
        let mut gif = b"GIF89a".to_vec();
        gif.extend_from_slice(&[3, 0, 2, 0]);
        let texture = Texture::embedded(&gif).expect("a GIF texture");
        assert_eq!((texture.width, texture.height), (3.0, 2.0));
        assert!(
            texture.href.starts_with("data:image/gif;base64,R0lGODlh"),
            "{}",
            texture.href
        );
    }

    #[test]
    fn tinted_notes_and_their_hit_effects_take_the_tint() {
        use urg_urc::ChartFormat;
        let note = |time: u32, tint: &str| {
            format!(
                r#"{{"type": 1, "startTime": [{time}, 0, 1], "endTime": [{time}, 0, 1], "positionX": 0, "above": 1,
                    "isFake": 0, "speed": 1, "size": 1, "yOffset": 0, "visibleTime": 999, "alpha": 255{tint}}}"#
            )
        };
        let json = format!(
            r#"{{"META": {{"RPEVersion": 150, "offset": 0}}, "BPMList": [{{"bpm": 120, "startTime": [0, 0, 1]}}],
                "judgeLineList": [{{"eventLayers": [{{"speedEvents": [{{"start": 1, "end": 1,
                "startTime": [0, 0, 1], "endTime": [0, 0, 1]}}]}}], "notes": [{}, {}]}}]}}"#,
            note(2, r#", "tint": [255, 0, 128], "tintHitEffects": [1, 2, 3]"#),
            note(3, ""),
        );
        let chart = urg_format_rpe::Rpe
            .import(json.as_bytes())
            .expect("the chart reads")
            .document
            .charts
            .remove(0);
        let scene = crate::lines::LineScene::new(&chart).expect("the chart has lines");
        let (width, height) = scene.canvas_size();
        let svg = lines_svg(&scene.auto_frame(0.0), &[], width, height, &[None]);
        assert!(svg.contains(r##"fill="#0a0080""##), "the tinted Tap: {svg}");
        assert!(svg.contains(r##"fill="#0ac3ff""##), "the other Tap: {svg}");
        // The notes are hit at 1 and 1.5 seconds.
        let effects = |at: f64| {
            lines_svg(
                &scene.auto_frame(at),
                &scene.auto_effects(at, 1.0),
                width,
                height,
                &[None],
            )
        };
        let svg = effects(1.2);
        assert!(svg.contains(r##"stroke="#010203""##), "the tinted effect: {svg}");
        assert!(!svg.contains(r##"stroke="#feffa9""##), "{svg}");
        let svg = effects(1.6);
        assert!(svg.contains(r##"stroke="#feffa9""##), "the other effect: {svg}");
        assert_eq!(multiply([255, 128, 1], [255, 255, 255]), [255, 128, 1]);
        assert_eq!(multiply([200, 100, 50], [128, 0, 255]), [100, 0, 50]);
    }

    #[test]
    fn animated_textures_show_the_frame_their_gif_events_reach() {
        use urg_urc::ChartFormat;
        let texture = Texture::embedded(&gif_frames::tests::three_frames()).expect("an animated texture");
        assert_eq!(texture.frames.len(), 3);
        assert!(texture.href.starts_with("data:image/png;base64,"), "{}", texture.href);
        assert_eq!(texture.href, texture.frames[0].href);
        assert!((texture.length() - 0.6).abs() < 1e-12);
        let picked: Vec<usize> = [0.0, 0.1, 0.2, 0.5, 0.99, 1.0, 1.25, -0.5]
            .iter()
            .map(|&progress| texture.frame_at(progress))
            .collect();
        assert_eq!(picked, [0, 0, 1, 2, 2, 0, 1, 0]);
        // Two lines with the texture, at 120 BPM: the first plays it, held at half way from 1 to 2 seconds.
        let line = |extended: &str| {
            format!(
                r#"{{"notes": [], "Texture": "anim.gif", "eventLayers": [{{"alphaEvents": [{{"start": 255,
                    "end": 255, "startTime": [0, 0, 1], "endTime": [0, 0, 1]}}]}}], "extended": {{{extended}}}}}"#
            )
        };
        let json = format!(
            r#"{{"META": {{"RPEVersion": 150, "offset": 0}}, "BPMList": [{{"bpm": 120, "startTime": [0, 0, 1]}}],
                "judgeLineList": [{}, {}]}}"#,
            line(r#""gifEvents": [{"start": 0.5, "end": 0.5, "startTime": [2, 0, 1], "endTime": [4, 0, 1]}]"#),
            line(""),
        );
        let chart = urg_format_rpe::Rpe
            .import(json.as_bytes())
            .expect("the chart reads")
            .document
            .charts
            .remove(0);
        let scene = crate::lines::LineScene::new(&chart).expect("the chart has lines");
        let textures = [Some(texture.clone()), Some(texture)];
        let (width, height) = scene.canvas_size();
        let shown = |at: f64| {
            let svg = lines_svg(&scene.auto_frame(at), &[], width, height, &textures);
            assert!(
                svg.contains(r##"<use href="#texture-1""##),
                "the second line shows its first frame: {svg}"
            );
            ["texture-0\"", "texture-0-1\"", "texture-0-2\""]
                .iter()
                .position(|id| svg.contains(&format!("<use href=\"#{id}")))
                .expect("the first line shows a frame")
        };
        // At its own speed it is a quarter of the way through at 0.15 seconds; then held half way, the third frame;
        // and on from half way after 2 seconds, back to the start at 2.3 seconds.
        let frames: Vec<usize> = [0.0, 0.15, 1.5, 2.1, 2.35].iter().map(|&at| shown(at)).collect();
        assert_eq!(frames, [0, 1, 2, 2, 0]);
        let held = lines_svg(&scene.auto_frame(1.5), &[], width, height, &textures);
        assert_eq!(
            held.matches(r#"<image id="texture-0-2" href="data:image/png;base64,"#)
                .count(),
            1
        );
        let animation = lines_animation(
            &[0.15, 0.2, 1.5].map(|at| (scene.auto_frame(at), Vec::new())),
            width,
            height,
            30.0,
            &textures,
        );
        assert_eq!(
            animation.matches(r#"<image id="texture-0-1""#).count(),
            1,
            "each frame is defined once"
        );
        assert_eq!(animation.matches(r##"<use href="#texture-0-1""##).count(), 2);
    }

    #[test]
    fn numbers_are_short() {
        assert_eq!(number(1.0), "1");
        assert_eq!(number(-0.001), "0");
        assert_eq!(number(2.345_6), "2.35");
        assert_eq!(number(-675.5), "-675.5");
        assert_eq!(number(1e307), format!("{:.0}", 1e307), "large numbers stay finite");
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
                 "eventLayers": [{"alphaEvents": [{"start": 255, "end": 255,
                    "startTime": [0, 0, 1], "endTime": [0, 0, 1]}],
                    "speedEvents": [{"start": 10, "end": 10, "startTime": [0, 0, 1],
                    "endTime": [0, 0, 1]}]}],
                 "extended": {"colorEvents": [{"start": [255, 0, 16], "end": [255, 0, 16], "startTime": [0, 0, 1],
                    "endTime": [0, 0, 1]}]}},
                {"notes": [], "Texts": "", "extended": {"textEvents": [{"start": "A < B", "end": "A < B",
                    "startTime": [0, 0, 1], "endTime": [0, 0, 1]}]},
                 "eventLayers": [{"alphaEvents": [{"start": 255, "end": 255,
                    "startTime": [0, 0, 1], "endTime": [0, 0, 1]}]}]}
            ]}"#;
        let chart = urg_format_rpe::Rpe
            .import(json.as_bytes())
            .expect("the chart reads")
            .document
            .charts
            .remove(0);
        let scene = crate::lines::LineScene::new(&chart).expect("the chart has lines");
        let (width, height) = scene.canvas_size();
        let before = lines_svg(
            &scene.auto_frame(0.5),
            &scene.auto_effects(0.5, 1.0),
            width,
            height,
            &[],
        );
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
        let early = lines_svg(&scene.auto_frame(-100.0), &[], width, height, &[]);
        assert_eq!(
            early.matches("<rect").count(),
            2,
            "notes far off the canvas are left out: {early}"
        );
        let after = lines_svg(
            &scene.auto_frame(1.1),
            &scene.auto_effects(1.1, 1.0),
            width,
            height,
            &[],
        );
        assert_eq!(
            after.matches("<circle").count(),
            2,
            "both notes left an effect: {after}"
        );
        let mut gif = b"GIF89a".to_vec();
        gif.extend_from_slice(&[3, 0, 2, 0]);
        let textures = [Texture::embedded(&gif), None];
        let textured = lines_svg(&scene.auto_frame(0.5), &[], width, height, &textures);
        assert!(textured.contains(r##"<use href="#texture-0""##), "{textured}");
        assert!(
            textured.contains(r##"filter="url(#tint-ff0010)""##),
            "the texture takes the line's color: {textured}"
        );
        assert!(
            textured.contains(r#"values="1 0 0 0 0 0 0 0 0 0 0 0 0.062745 0 0 0 0 0 1 0""#),
            "{textured}"
        );
        let frames = [0.5, 0.6].map(|at| (scene.auto_frame(at), Vec::new()));
        let animation = lines_animation(&frames, width, height, 10.0, &textures);
        assert_eq!(
            animation.matches(r#"<filter id="tint-ff0010""#).count(),
            1,
            "each tint is defined once: {animation}"
        );
    }

    #[test]
    fn lines_are_drawn_at_the_length_of_their_playfield() {
        use urg_urc::ChartFormat;
        let json = r#"{"META": {"RPEVersion": 150, "offset": 0}, "BPMList": [{"bpm": 120, "startTime": [0, 0, 1]}],
            "judgeLineList": [{"notes": [], "eventLayers": [{"alphaEvents": [{"start": 255, "end": 255,
                "startTime": [0, 0, 1], "endTime": [0, 0, 1]}]}]}]}"#;
        let mut chart = urg_format_rpe::Rpe
            .import(json.as_bytes())
            .expect("the chart reads")
            .document
            .charts
            .remove(0);
        let line = |chart: &urg_urc::Chart| {
            let scene = crate::lines::LineScene::new(chart).expect("the chart has lines");
            let (width, height) = scene.canvas_size();
            lines_svg(&scene.auto_frame(0.0), &[], width, height, &[])
        };
        let rpe = line(&chart);
        assert!(rpe.contains(r#"x="-2000" y="-3.38" width="4000""#), "{rpe}");
        chart.lines.as_mut().expect("lines").line_length = 7762.5;
        let official = line(&chart);
        assert!(
            official.contains(r#"x="-3881.25" y="-3.38" width="7762.5""#),
            "{official}"
        );
        let scene = crate::lines::LineScene::new(&chart)
            .expect("the chart has lines")
            .with_line_length(2000.0);
        let (width, height) = scene.canvas_size();
        let packaged = lines_svg(&scene.auto_frame(0.0), &[], width, height, &[]);
        assert!(packaged.contains(r#"x="-1000" y="-3.38" width="2000""#), "{packaged}");
    }

    #[test]
    fn note_sizes_widen_notes_and_raise_them_only_when_scaled_uniformly() {
        use urg_urc::ChartFormat;
        let json = r#"{"META": {"RPEVersion": 150, "offset": 0}, "BPMList": [{"bpm": 120, "startTime": [0, 0, 1]}],
            "judgeLineList": [{"notes": [{"type": 1, "startTime": [2, 0, 1], "endTime": [2, 0, 1], "positionX": 0,
                "above": 1, "isFake": 0, "speed": 1, "size": 2, "yOffset": 0, "visibleTime": 999, "alpha": 255}],
                "eventLayers": [{"speedEvents": [{"start": 10, "end": 10, "startTime": [0, 0, 1],
                    "endTime": [0, 0, 1]}]}]}]}"#;
        let chart = urg_format_rpe::Rpe
            .import(json.as_bytes())
            .expect("the chart reads")
            .document
            .charts
            .remove(0);
        let note = |is_uniform: bool| {
            let scene = crate::lines::LineScene::new(&chart)
                .expect("the chart has lines")
                .with_uniform_note_scale(is_uniform);
            let frame = scene.auto_frame(0.5);
            let (width, height) = scene.canvas_size();
            (frame.notes[0].clone(), lines_svg(&frame, &[], width, height, &[]))
        };
        let thickness = NOTE_WIDTH * 1350.0 * NOTE_THICKNESS;
        let (kept, svg) = note(false);
        assert_eq!(kept.height_scale, 1.0);
        assert_eq!(kept.width, 2.0 * NOTE_WIDTH * 1350.0);
        assert!(svg.contains(&format!(r#"height="{}""#, number(thickness))), "{svg}");
        let (uniform, svg) = note(true);
        assert_eq!(uniform.height_scale, 2.0);
        assert!(
            svg.contains(&format!(r#"height="{}""#, number(2.0 * thickness))),
            "{svg}"
        );
    }

    #[test]
    fn a_ring_frame_shows_every_kind_of_note() {
        use urg_urc::ChartFormat;
        let text = "&inote_5=(60){4}1/7,2h[4:1],3-6[4:1],4w8[4:1]/B2,C1h[4:1],5b,6x\n";
        let document = urg_format_simai::Simai
            .import(text.as_bytes())
            .expect("the chart reads")
            .document;
        let scene = RingScene::new(&document.charts[0], crate::ring::RingSettings::default()).expect("ring notes");
        let mut seen = String::new();
        for step in -10..140 {
            let svg = ring_svg(&scene, &scene.auto_frame(f64::from(step) * 0.05), 800.0);
            assert!(svg.starts_with(r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="-400 -400 800 800""#));
            assert!(svg.ends_with("</g></svg>\n"), "{svg}");
            assert!(svg.matches("<circle").count() >= 9, "the ring and its keys: {svg}");
            seen.push_str(&svg);
        }
        for (part, what) in [
            ("<line ", "a Hold"),
            ("<polyline ", "a slide path"),
            ("<polygon ", "a slide star"),
            ("stroke-dasharray=\"", "a Touch Hold filling"),
            ("#ffd700", "notes on the same beat"),
            (
                r##"fill="none" stroke="#ffd700""##,
                "an arc joining notes on the same beat",
            ),
            ("#ff8c1a", "a break"),
            (r#"stroke="white""#, "an EX note"),
            ("#ff6fb5", "a Tap"),
        ] {
            assert!(seen.contains(part), "{what} is drawn");
        }
        let fan = scene
            .auto_frame(3.0)
            .notes
            .into_iter()
            .find(|note| matches!(note.part, RingPart::SlidePath { .. }))
            .expect("the fan's path shows");
        assert_eq!(scene.slide_lines(fan.id, 0).len(), 3, "a fan has three lines");
        assert!(scene.slide_lines(fan.id, 1).is_empty());
    }

    #[test]
    fn animations_show_each_frame_in_its_turn() {
        use urg_urc::ChartFormat;
        let document = urg_format_simai::Simai
            .import(b"&inote_5=(60){4}1,2,3,4,E\n")
            .expect("the chart reads")
            .document;
        let scene = RingScene::new(&document.charts[0], crate::ring::RingSettings::default()).expect("ring notes");
        let frames: Vec<RingFrame> = (0..4).map(|step| scene.auto_frame(f64::from(step) * 0.5)).collect();
        let svg = ring_animation(&scene, &frames, 400.0, 2.0);
        assert!(svg.ends_with("</g></svg>\n"));
        assert_eq!(svg.matches("<animate ").count(), 4, "{svg}");
        assert!(svg.contains(
            r#"<g display="inline"><animate attributeName="display" values="inline;none" keyTimes="0;0.25" dur="2s""#
        ));
        assert!(svg.contains(r#"values="none;inline;none" keyTimes="0;0.5;0.75""#));
        assert!(svg.contains(r#"values="none;inline" keyTimes="0;0.75""#));
        assert_eq!(fine(1.0 / 3.0), "0.333333");
        let single = ring_animation(&scene, &frames[..1], 400.0, 2.0);
        assert!(!single.contains("<animate") && single.contains("<g>"), "{single}");
    }

    #[test]
    fn the_rest_of_a_path_starts_where_its_arrows_are_hidden() {
        let path = Path {
            points: vec![
                Point { x: 0.0, y: 0.0 },
                Point { x: 1.0, y: 0.0 },
                Point { x: 1.0, y: 1.0 },
            ],
            approximate: false,
        };
        assert_eq!(rest_of(&path, 0.0).len(), 3);
        assert_eq!(
            rest_of(&path, 0.75),
            vec![Point { x: 1.0, y: 0.5 }, Point { x: 1.0, y: 1.0 }]
        );
        assert_eq!(rest_of(&path, 1.0), vec![Point { x: 1.0, y: 1.0 }]);
    }
}
