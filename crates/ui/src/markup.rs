//! Rich text markup (D211): the styles of parts of a text, as VISION's rich text goals list them.
//!
//! Tags are in square brackets: `[b]`, `[i]` and `[u]` for bold, italic and underline, `[color=#RRGGBB]`,
//! `[size=1.5]` for a size relative to the text around it, and `[icon=name]` for an inline icon, which has no
//! closing tag. Each opened tag closes with `[/b]` and so on, innermost first; `\[` and `\\` write a bracket and a
//! backslash. Markup comes from charters and players, so [`parse`] never fails: anything it cannot read stays as
//! written text, with a [`Diagnostic`] saying why, and tags left open close at the end.
//!
//! ```
//! use urg_ui::markup::{Piece, parse, plain};
//!
//! let (pieces, problems) = parse("[b]Hard[/b] [color=#FF3366]Red[/color][icon=star]");
//! assert!(problems.is_empty());
//! assert!(matches!(&pieces[0], Piece::Text { text, style } if text == "Hard" && style.bold));
//! assert_eq!(plain("[b]Hard[/b] [color=#FF3366]Red[/color]"), "Hard Red");
//! ```

use serde::{Deserialize, Serialize};

/// The deepest tags may nest; deeper tags are written as text.
pub const MAX_DEPTH: usize = 16;

/// The smallest and largest relative size, of one tag and of nested tags multiplied together.
pub const SIZE_RANGE: (f64, f64) = (0.25, 4.0);

/// How a piece of text is drawn.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Style {
    /// Bold.
    #[serde(default)]
    pub bold: bool,
    /// Italic.
    #[serde(default)]
    pub italic: bool,
    /// Underlined.
    #[serde(default)]
    pub underline: bool,
    /// The color as `#RRGGBB`, or the surrounding color.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    /// The size relative to the surrounding text.
    #[serde(default = "one")]
    pub size: f64,
}

fn one() -> f64 {
    1.0
}

impl Default for Style {
    fn default() -> Self {
        Self {
            bold: false,
            italic: false,
            underline: false,
            color: None,
            size: 1.0,
        }
    }
}

/// A styled part of the text.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "kind")]
pub enum Piece {
    /// Text.
    Text {
        /// The text.
        text: String,
        /// How it is drawn.
        style: Style,
    },
    /// An inline icon, drawn at the size of the text.
    Icon {
        /// The icon's name, as the skin or the app names it.
        name: String,
        /// The style around it.
        style: Style,
    },
}

/// Why part of the markup was written as text.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "kind")]
pub enum Problem {
    /// A tag URG does not know.
    Unknown {
        /// The tag as written.
        tag: String,
    },
    /// A color that is not `#RRGGBB`, a size out of [`SIZE_RANGE`] or an icon with no name.
    Value {
        /// The tag as written.
        tag: String,
    },
    /// A closing tag that does not match the innermost open tag.
    Unmatched {
        /// The tag as written.
        tag: String,
    },
    /// A tag left open at the end.
    Unclosed {
        /// The tag's name.
        tag: String,
    },
    /// A tag nested deeper than [`MAX_DEPTH`].
    TooDeep,
    /// A `[` with no `]`.
    Bracket,
}

/// A problem and where it starts, as a byte offset in the markup.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Diagnostic {
    /// The byte offset.
    pub at: usize,
    /// What it is.
    pub problem: Problem,
}

#[derive(Clone)]
enum Open {
    Bold,
    Italic,
    Underline,
    Color(String),
    Size(f64),
}

impl Open {
    fn name(&self) -> &'static str {
        match self {
            Self::Bold => "b",
            Self::Italic => "i",
            Self::Underline => "u",
            Self::Color(_) => "color",
            Self::Size(_) => "size",
        }
    }
}

fn style_of(open: &[Open]) -> Style {
    let mut style = Style::default();
    for tag in open {
        match tag {
            Open::Bold => style.bold = true,
            Open::Italic => style.italic = true,
            Open::Underline => style.underline = true,
            Open::Color(color) => style.color = Some(color.clone()),
            Open::Size(size) => style.size = (style.size * size).clamp(SIZE_RANGE.0, SIZE_RANGE.1),
        }
    }
    style
}

fn color(value: &str) -> Option<String> {
    let digits = value.strip_prefix('#')?;
    (digits.len() == 6 && digits.bytes().all(|byte| byte.is_ascii_hexdigit()))
        .then(|| format!("#{}", digits.to_ascii_uppercase()))
}

enum Tag {
    Open(Open),
    Close(&'static str),
    Icon(String),
}

fn read_tag(body: &str) -> Result<Tag, Problem> {
    let tag = || format!("[{body}]");
    if let Some(name) = body.strip_prefix('/') {
        return match name {
            "b" => Ok(Tag::Close("b")),
            "i" => Ok(Tag::Close("i")),
            "u" => Ok(Tag::Close("u")),
            "color" => Ok(Tag::Close("color")),
            "size" => Ok(Tag::Close("size")),
            _ => Err(Problem::Unknown { tag: tag() }),
        };
    }
    let (name, value) = body
        .split_once('=')
        .map_or((body, None), |(name, value)| (name, Some(value)));
    match (name, value) {
        ("b", None) => Ok(Tag::Open(Open::Bold)),
        ("i", None) => Ok(Tag::Open(Open::Italic)),
        ("u", None) => Ok(Tag::Open(Open::Underline)),
        ("color", Some(value)) => color(value)
            .map(|value| Tag::Open(Open::Color(value)))
            .ok_or(Problem::Value { tag: tag() }),
        ("size", Some(value)) => value
            .parse::<f64>()
            .ok()
            .filter(|size| (SIZE_RANGE.0..=SIZE_RANGE.1).contains(size))
            .map(|size| Tag::Open(Open::Size(size)))
            .ok_or(Problem::Value { tag: tag() }),
        ("icon", Some(value)) if !value.trim().is_empty() => Ok(Tag::Icon(value.trim().to_owned())),
        ("icon", _) => Err(Problem::Value { tag: tag() }),
        _ => Err(Problem::Unknown { tag: tag() }),
    }
}

/// `text` written so that [`parse`] shows it exactly as it is, with no tags: for putting a player's name or a song
/// title into markup.
pub fn escape(text: &str) -> String {
    let mut escaped = String::with_capacity(text.len());
    for character in text.chars() {
        if matches!(character, '[' | '\\') {
            escaped.push('\\');
        }
        escaped.push(character);
    }
    escaped
}

/// The pieces of `source` and what could not be read as markup.
pub fn parse(source: &str) -> (Vec<Piece>, Vec<Diagnostic>) {
    let mut pieces: Vec<Piece> = Vec::new();
    let mut diagnostics = Vec::new();
    let mut open: Vec<Open> = Vec::new();
    let mut text = String::new();
    let flush = |text: &mut String, open: &[Open], pieces: &mut Vec<Piece>| {
        if text.is_empty() {
            return;
        }
        let style = style_of(open);
        match pieces.last_mut() {
            Some(Piece::Text {
                text: last,
                style: last_style,
            }) if *last_style == style => last.push_str(text),
            _ => pieces.push(Piece::Text {
                text: text.clone(),
                style,
            }),
        }
        text.clear();
    };
    let mut chars = source.char_indices().peekable();
    while let Some((at, character)) = chars.next() {
        match character {
            '\\' if matches!(chars.peek(), Some((_, '[' | '\\'))) => {
                if let Some((_, escaped)) = chars.next() {
                    text.push(escaped);
                }
            }
            '[' => {
                let Some(length) = source[at + 1..].find(']') else {
                    diagnostics.push(Diagnostic {
                        at,
                        problem: Problem::Bracket,
                    });
                    text.push('[');
                    continue;
                };
                let body = &source[at + 1..at + 1 + length];
                let written = &source[at..at + length + 2];
                match read_tag(body) {
                    Ok(Tag::Open(_)) if open.len() >= MAX_DEPTH => {
                        diagnostics.push(Diagnostic {
                            at,
                            problem: Problem::TooDeep,
                        });
                        text.push_str(written);
                    }
                    Ok(Tag::Open(tag)) => {
                        flush(&mut text, &open, &mut pieces);
                        open.push(tag);
                    }
                    Ok(Tag::Close(name)) if open.last().is_some_and(|tag| tag.name() == name) => {
                        flush(&mut text, &open, &mut pieces);
                        open.pop();
                    }
                    Ok(Tag::Close(_)) => {
                        diagnostics.push(Diagnostic {
                            at,
                            problem: Problem::Unmatched {
                                tag: written.to_owned(),
                            },
                        });
                        text.push_str(written);
                    }
                    Ok(Tag::Icon(name)) => {
                        flush(&mut text, &open, &mut pieces);
                        pieces.push(Piece::Icon {
                            name,
                            style: style_of(&open),
                        });
                    }
                    Err(problem) => {
                        diagnostics.push(Diagnostic { at, problem });
                        text.push_str(written);
                    }
                }
                for _ in 0..body.chars().count() + 1 {
                    chars.next();
                }
            }
            _ => text.push(character),
        }
    }
    flush(&mut text, &open, &mut pieces);
    for tag in open.iter().rev() {
        diagnostics.push(Diagnostic {
            at: source.len(),
            problem: Problem::Unclosed {
                tag: tag.name().to_owned(),
            },
        });
    }
    (pieces, diagnostics)
}

/// The text of `source` without its markup, for search, sorting and screen readers. Icons are left out.
pub fn plain(source: &str) -> String {
    parse(source)
        .0
        .into_iter()
        .filter_map(|piece| match piece {
            Piece::Text { text, .. } => Some(text),
            Piece::Icon { .. } => None,
        })
        .collect()
}

#[cfg(test)]
mod tests;
