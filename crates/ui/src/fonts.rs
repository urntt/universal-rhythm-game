//! Which font draws each character (D219), as VISION's text layout and font rendering describes fallback: built-in,
//! system, imported, skin and chart fonts, tried in turn when the current font lacks a character, and font subsets
//! loaded on demand on the web.
//!
//! A [`Face`] says which characters a font covers. [`order`] lines faces up by where they come from, for chart text
//! or interface text, and [`runs`] splits text into runs that one face each draws. [`subsets`] lists the subsets of
//! [`SUBSET_SIZE`] code points that text needs, so the web only downloads the parts of a CJK font it shows.
//!
//! ```
//! use urg_ui::fonts::{Coverage, Face, Origin, Use, order, runs};
//!
//! let latin = Face::new("Inter", Origin::BuiltIn, Coverage::from_ranges([(' ', '~')]));
//! let cjk = Face::new("Noto Sans CJK", Origin::System, Coverage::from_ranges([('\u{3000}', '\u{9fff}')]));
//! let faces = [cjk, latin];
//! let chain = order(&faces, Use::Interface);
//! assert_eq!(faces[chain[0]].family, "Inter");
//!
//! let text = "Play 音楽";
//! let runs = runs(text, &faces, &chain);
//! assert_eq!(&text[runs[0].range.clone()], "Play ");
//! assert_eq!(runs[1].face, Some(0));
//! ```

use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::ops::Range;

/// How many code points one web font subset holds. Subset `n` covers `n * SUBSET_SIZE` up to, but not including,
/// `(n + 1) * SUBSET_SIZE`, so a subset is one line of a Unicode code chart table and its file can be named by
/// number.
pub const SUBSET_SIZE: u32 = 256;

/// Where a font comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Origin {
    /// Packed with the chart, for its own titles, lyrics and effects.
    Chart,
    /// Packed with the skin or resource pack in use.
    Skin,
    /// Imported by the player.
    Imported,
    /// Shipped with URG.
    BuiltIn,
    /// Installed on the device.
    System,
}

/// What the text is, which decides whose fonts come first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Use {
    /// Text the chart brings and shows in play: its lyrics, effects and title cards. Its own fonts come first.
    Chart,
    /// The rest of the interface, chart titles in the library included. Chart fonts are left out, so one chart can't
    /// change how the library looks.
    Interface,
}

impl Use {
    /// The origins tried, first to last.
    pub fn origins(self) -> &'static [Origin] {
        match self {
            Self::Chart => &[
                Origin::Chart,
                Origin::Skin,
                Origin::Imported,
                Origin::BuiltIn,
                Origin::System,
            ],
            Self::Interface => &[Origin::Skin, Origin::Imported, Origin::BuiltIn, Origin::System],
        }
    }
}

/// The characters a font has, as sorted ranges that neither overlap nor touch.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(from = "Vec<(char, char)>", into = "Vec<(char, char)>")]
pub struct Coverage(Vec<(char, char)>);

impl Coverage {
    /// Coverage of the inclusive ranges given, in any order; ranges that end before they start are dropped, and the
    /// rest are merged.
    pub fn from_ranges(ranges: impl IntoIterator<Item = (char, char)>) -> Self {
        let mut ranges: Vec<_> = ranges.into_iter().filter(|(start, end)| start <= end).collect();
        ranges.sort_unstable();
        let mut merged: Vec<(char, char)> = Vec::with_capacity(ranges.len());
        for (start, end) in ranges {
            match merged.last_mut() {
                Some(last) if u32::from(start) <= u32::from(last.1).saturating_add(1) => last.1 = last.1.max(end),
                _ => merged.push((start, end)),
            }
        }
        Self(merged)
    }

    /// Whether `character` is covered.
    pub fn contains(&self, character: char) -> bool {
        match self.0.binary_search_by(|&(start, _)| start.cmp(&character)) {
            Ok(_) => true,
            Err(0) => false,
            Err(next) => self.0[next - 1].1 >= character,
        }
    }

    /// The ranges, sorted and merged.
    pub fn ranges(&self) -> &[(char, char)] {
        &self.0
    }
}

impl From<Vec<(char, char)>> for Coverage {
    fn from(ranges: Vec<(char, char)>) -> Self {
        Self::from_ranges(ranges)
    }
}

impl From<Coverage> for Vec<(char, char)> {
    fn from(coverage: Coverage) -> Self {
        coverage.0
    }
}

/// One font the renderer can use.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Face {
    /// Its family name.
    pub family: String,
    /// Where it comes from.
    pub origin: Origin,
    /// The characters it has.
    pub coverage: Coverage,
}

impl Face {
    /// A face of `family` from `origin` covering `coverage`.
    pub fn new(family: impl Into<String>, origin: Origin, coverage: Coverage) -> Self {
        Self {
            family: family.into(),
            origin,
            coverage,
        }
    }
}

/// The positions in `faces` to try for text of `use_`, first to last: by origin as [`Use::origins`] orders them,
/// and in the order given within an origin, so the host lists a skin's or the player's preferred font first.
pub fn order(faces: &[Face], use_: Use) -> Vec<usize> {
    use_.origins()
        .iter()
        .flat_map(|&origin| (0..faces.len()).filter(move |&index| faces[index].origin == origin))
        .collect()
}

/// A stretch of text drawn with one face.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Run {
    /// The byte range in the text.
    pub range: Range<usize>,
    /// The position of the face in the faces given, or `None` when no face has the characters, so the renderer
    /// draws its missing-character box.
    pub face: Option<usize>,
}

/// Splits `text` into runs that one face each draws, trying the faces in `chain` (positions in `faces`, as
/// [`order`] gives them) for each character in turn.
///
/// A character that joins or changes the one before it, such as a combining accent, a variation selector, a
/// zero-width joiner or an emoji skin tone, stays with that character's face, so it is never drawn apart from it;
/// so does whitespace, which nearly every face has, unless no face has the character before it (D362). Adjacent runs
/// with the same face are merged.
pub fn runs(text: &str, faces: &[Face], chain: &[usize]) -> Vec<Run> {
    let mut runs: Vec<Run> = Vec::new();
    let mut previous_joins = false;
    for (start, character) in text.char_indices() {
        let end = start + character.len_utf8();
        // Whitespace stays only with a face that draws it: after a missing character it would show as a box too.
        let after_face = runs.last().is_some_and(|run| run.face.is_some());
        let stays = !runs.is_empty()
            && (previous_joins || joins_previous(character) || (character.is_whitespace() && after_face));
        previous_joins = character == '\u{200d}';
        let face = if stays {
            runs.last().and_then(|run| run.face)
        } else {
            chain
                .iter()
                .copied()
                .find(|&index| faces.get(index).is_some_and(|face| face.coverage.contains(character)))
        };
        match runs.last_mut() {
            Some(last) if last.face == face => last.range.end = end,
            _ => runs.push(Run {
                range: start..end,
                face,
            }),
        }
    }
    runs
}

/// Whether `character` belongs with the character before it.
fn joins_previous(character: char) -> bool {
    matches!(
        character,
        '\u{0300}'..='\u{036f}'
            | '\u{1ab0}'..='\u{1aff}'
            | '\u{1dc0}'..='\u{1dff}'
            | '\u{20d0}'..='\u{20ff}'
            | '\u{fe20}'..='\u{fe2f}'
            | '\u{3099}'..='\u{309a}'
            | '\u{fe00}'..='\u{fe0f}'
            | '\u{200c}'..='\u{200d}'
            | '\u{1f3fb}'..='\u{1f3ff}'
            | '\u{e0020}'..='\u{e007f}'
            | '\u{e0100}'..='\u{e01ef}'
    )
}

/// The web font subsets that `text` needs, by number (see [`SUBSET_SIZE`]), without duplicates and in order.
pub fn subsets(text: &str) -> BTreeSet<u32> {
    text.chars()
        .map(|character| u32::from(character) / SUBSET_SIZE)
        .collect()
}

#[cfg(test)]
mod tests;
