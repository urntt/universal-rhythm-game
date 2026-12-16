//! Output name templates for `urg batch convert`, such as `{artist}/{title}`.

use std::fmt;
use std::path::{Component, Path, PathBuf};
use std::str::FromStr;

use anyhow::{Result, bail};
use urg_urc::Metadata;

use crate::load::Format;

/// The template used when none is given: the path where the chart was found.
pub const DEFAULT_TEMPLATE: &str = "{path}";

/// A value a template can fill in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Field {
    /// Where the chart was found under the input folder, without an extension.
    Path,
    /// The folder part of `{path}`; empty for charts at the top.
    Dir,
    /// The last part of `{path}`.
    Stem,
    /// The song title, or `{stem}` when the chart has none.
    Title,
    /// The song artist, or `{stem}` when the chart has none.
    Artist,
    /// The format written: `urc`, `simai` or `rpe`.
    To,
}

impl Field {
    const ALL: [(&'static str, Self); 6] = [
        ("path", Self::Path),
        ("dir", Self::Dir),
        ("stem", Self::Stem),
        ("title", Self::Title),
        ("artist", Self::Artist),
        ("to", Self::To),
    ];
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Part {
    Text(String),
    Field(Field),
}

/// A parsed output name template. `{name}` fills in a value, `{{` and `}}` stand for braces, and `/` separates
/// folders. The result is always relative to the output folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NameTemplate {
    source: String,
    parts: Vec<Part>,
}

impl Default for NameTemplate {
    fn default() -> Self {
        Self {
            source: DEFAULT_TEMPLATE.into(),
            parts: vec![Part::Field(Field::Path)],
        }
    }
}

impl fmt::Display for NameTemplate {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.source)
    }
}

impl FromStr for NameTemplate {
    type Err = String;

    fn from_str(source: &str) -> Result<Self, String> {
        let mut parts = Vec::new();
        let mut text = String::new();
        let mut chars = source.chars().peekable();
        while let Some(c) = chars.next() {
            match c {
                '{' if chars.peek() == Some(&'{') => {
                    chars.next();
                    text.push('{');
                }
                '}' if chars.peek() == Some(&'}') => {
                    chars.next();
                    text.push('}');
                }
                '{' => {
                    let mut name = String::new();
                    loop {
                        match chars.next() {
                            Some('}') => break,
                            Some(c) => name.push(c),
                            None => return Err(format!("`{source}` has a `{{` that is not closed")),
                        }
                    }
                    let Some((_, field)) = Field::ALL.iter().find(|(known, _)| *known == name) else {
                        let known: Vec<String> = Field::ALL.iter().map(|(known, _)| format!("{{{known}}}")).collect();
                        return Err(format!("`{{{name}}}` is not a known value; use {}", known.join(", ")));
                    };
                    if !text.is_empty() {
                        parts.push(Part::Text(std::mem::take(&mut text)));
                    }
                    parts.push(Part::Field(*field));
                }
                '}' => {
                    return Err(format!(
                        "`{source}` has a `}}` without a `{{`; write `}}}}` for a brace"
                    ));
                }
                '\\' => return Err(format!("`{source}` has a `\\`; separate folders with `/`")),
                c => text.push(c),
            }
        }
        if !text.is_empty() {
            parts.push(Part::Text(text));
        }
        if parts.is_empty() {
            return Err("the name template is empty".into());
        }
        Ok(Self {
            source: source.into(),
            parts,
        })
    }
}

impl<'de> serde::Deserialize<'de> for NameTemplate {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let source = String::deserialize(deserializer)?;
        source.parse().map_err(serde::de::Error::custom)
    }
}

impl NameTemplate {
    /// Fills in the template for a chart found at `path` (relative to its input folder, without an extension).
    ///
    /// # Errors
    ///
    /// Fails when the name comes out empty, or holds `.` or `..` as a folder.
    pub fn render(&self, path: &Path, metadata: &Metadata, to: Format) -> Result<PathBuf> {
        let stem = path
            .file_name()
            .map_or_else(|| "chart".into(), |name| name.to_string_lossy().into_owned());
        let dir = path.parent().map(slashed).unwrap_or_default();
        let mut name = String::new();
        for part in &self.parts {
            match part {
                Part::Text(text) => name.push_str(text),
                Part::Field(Field::Path) => name.push_str(&slashed(path)),
                Part::Field(Field::Dir) => name.push_str(&dir),
                Part::Field(Field::Stem) => name.push_str(&stem),
                Part::Field(Field::Title) => name.push_str(&safe_part(&metadata.title, &stem)),
                Part::Field(Field::Artist) => name.push_str(&safe_part(&metadata.artist, &stem)),
                Part::Field(Field::To) => name.push_str(to.name()),
            }
        }
        let mut rendered = PathBuf::new();
        for part in name.split('/').filter(|part| !part.is_empty()) {
            if part == "." || part == ".." {
                bail!("the name `{name}` from `{self}` holds `{part}` as a folder");
            }
            rendered.push(part);
        }
        if rendered.as_os_str().is_empty() {
            bail!("the name template `{self}` gives an empty name for {}", path.display());
        }
        Ok(rendered)
    }
}

/// Writes a relative path with `/` between its parts on every platform.
fn slashed(path: &Path) -> String {
    let parts: Vec<String> = path
        .components()
        .filter_map(|component| match component {
            Component::Normal(part) => Some(part.to_string_lossy().into_owned()),
            _ => None,
        })
        .collect();
    parts.join("/")
}

/// Characters that Windows, macOS or Linux do not allow in a file name, plus the folder separators.
const UNSAFE_CHARACTERS: [char; 9] = ['/', '\\', ':', '*', '?', '"', '<', '>', '|'];

/// Makes a metadata value safe as one part of a path: unsafe and control characters become `_`, and spaces and
/// dots at either end go, since Windows drops trailing ones. An empty result falls back to `fallback`.
fn safe_part(value: &str, fallback: &str) -> String {
    let replaced: String = value
        .chars()
        .map(|c| {
            if c.is_control() || UNSAFE_CHARACTERS.contains(&c) {
                '_'
            } else {
                c
            }
        })
        .collect();
    let trimmed = replaced.trim_matches(|c: char| c.is_whitespace() || c == '.');
    if trimmed.is_empty() {
        fallback.into()
    } else {
        trimmed.into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn metadata(title: &str, artist: &str) -> Metadata {
        Metadata {
            title: title.into(),
            artist: artist.into(),
            ..Metadata::default()
        }
    }

    fn render(template: &str, path: &str, metadata: &Metadata) -> Result<PathBuf> {
        let template: NameTemplate = template.parse().map_err(anyhow::Error::msg)?;
        template.render(Path::new(path), metadata, Format::Rpe)
    }

    #[test]
    fn the_default_keeps_the_path_where_the_chart_was_found() -> Result<()> {
        let template = NameTemplate::default();
        let rendered = template.render(Path::new("pack/song"), &Metadata::default(), Format::Simai)?;
        assert_eq!(rendered, Path::new("pack").join("song"));
        assert_eq!(template, DEFAULT_TEMPLATE.parse().map_err(anyhow::Error::msg)?);
        Ok(())
    }

    #[test]
    fn fields_fill_in_metadata_and_folders() -> Result<()> {
        let song = metadata("Song", "Artist");
        assert_eq!(
            render("{artist}/{title}", "pack/x", &song)?,
            Path::new("Artist").join("Song")
        );
        assert_eq!(
            render("{dir}/{title} [{to}]", "pack/x", &song)?,
            Path::new("pack").join("Song [rpe]")
        );
        assert_eq!(
            render("{dir}/{stem}", "x", &song)?,
            Path::new("x"),
            "an empty {{dir}} adds no folder"
        );
        assert_eq!(render("{{{stem}}}", "x", &song)?, Path::new("{x}"));
        Ok(())
    }

    #[test]
    fn metadata_cannot_add_folders_or_unsafe_characters() -> Result<()> {
        let song = metadata("../a/b: c?. ", " .. ");
        assert_eq!(render("{title}", "x", &song)?, Path::new("_a_b_ c_"));
        assert_eq!(
            render("{artist}", "dir/x", &song)?,
            Path::new("x"),
            "an empty value falls back to {{stem}}"
        );
        assert!(render("{dir}/../{stem}", "x", &song).is_err());
        Ok(())
    }

    #[test]
    fn bad_templates_are_rejected() {
        for template in ["", "{nope}", "{title", "title}", "a\\b"] {
            assert!(template.parse::<NameTemplate>().is_err(), "{template}");
        }
    }
}
