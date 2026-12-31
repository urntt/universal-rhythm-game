//! Map one clipped line of desktop text back to the byte offsets in its field.

use std::ops::Range;

use unicode_segmentation::UnicodeSegmentation;

use crate::scene::MAX_LABEL_CHARS;

/// A visible slice. The caret and hit positions refer to the display after
/// inserting marks and clipping, never to matching characters in the value.
#[derive(Default)]
pub struct Line {
    pub text: String,
    pub caret: Option<usize>,
    pub offsets: Offsets,
    /// The displayed bytes of a selection, drawn highlighted behind the text.
    pub selection: Option<Range<usize>>,
}

/// Pairs of displayed and original UTF-8 byte positions, one per grapheme edge.
#[derive(Default)]
pub struct Offsets(Vec<(usize, usize)>);

impl Offsets {
    pub fn source(&self, byte: usize) -> usize {
        let end = self.0.partition_point(|&(display, _)| display <= byte);
        self.0[..end].last().map_or(0, |&(_, source)| source)
    }
}

#[derive(Clone, Copy)]
pub(super) struct Piece<'a> {
    text: &'a str,
    first: usize,
    last: usize,
    selected: bool,
}

impl<'a> Piece<'a> {
    /// Preserve the original endpoints for a click after cancellation, before the next redraw.
    pub(super) fn pending(text: &'a str, first: usize, end: usize) -> impl DoubleEndedIterator<Item = Self> + Clone {
        text.grapheme_indices(true).map(move |(i, value)| Self {
            text: value,
            first,
            last: if i + value.len() == text.len() { end } else { first },
            selected: false,
        })
    }

    pub(super) fn content(text: &'a str, base: usize) -> impl DoubleEndedIterator<Item = Self> + Clone {
        text.grapheme_indices(true).map(move |(i, text)| Self {
            text,
            first: base + i,
            last: base + i + text.len(),
            selected: false,
        })
    }

    /// Selected text, which the field highlights instead of marking it with characters.
    pub(super) fn selected(text: &'a str, base: usize) -> impl DoubleEndedIterator<Item = Self> + Clone {
        Self::content(text, base).map(|piece| Self {
            selected: true,
            ..piece
        })
    }
}

impl Line {
    /// Unfocused search shows its tail. Reports show their beginning.
    pub fn inactive(text: &str, budget: usize, from_end: bool) -> Self {
        let mut line = Self::default();
        let pieces = Piece::content(text, 0);
        if from_end {
            for piece in clipped(pieces.rev(), budget, MAX_LABEL_CHARS).into_iter().rev() {
                line.append(piece);
            }
        } else {
            for piece in clipped(pieces, budget, MAX_LABEL_CHARS) {
                line.append(piece);
            }
        }
        line
    }

    pub(super) fn window<'a>(
        left: impl DoubleEndedIterator<Item = Piece<'a>>,
        right: impl Iterator<Item = Piece<'a>> + Clone,
        budget: usize,
    ) -> Self {
        // Give unused space to the other side at the beginning or end of a field.
        let tail = right.clone().take(budget.div_ceil(2));
        let reserve = tail.clone().count();
        let chars = tail
            .map(|p| p.text.chars().count())
            .sum::<usize>()
            .min(MAX_LABEL_CHARS / 2);
        let left = clipped(left.rev(), budget - reserve, MAX_LABEL_CHARS - chars);
        let room = budget - left.len();
        let mut line = Self::default();
        for piece in left.into_iter().rev() {
            line.append(piece);
        }
        line.caret = Some(line.text.len());
        let remaining = MAX_LABEL_CHARS - line.text.chars().count();
        for piece in clipped(right, room, remaining) {
            line.append(piece);
        }
        line
    }

    fn append(&mut self, piece: Piece<'_>) {
        if self.text.is_empty() {
            self.offsets.0.push((0, piece.first));
        }
        let start = self.text.len();
        self.text.push_str(if piece.text == "\n" { "⏎" } else { piece.text });
        self.offsets.0.push((self.text.len(), piece.last));
        if piece.selected {
            let range = self.selection.get_or_insert(start..start);
            range.end = self.text.len();
        }
    }
}

fn clipped<'a>(input: impl Iterator<Item = Piece<'a>>, limit: usize, mut remaining: usize) -> Vec<Piece<'a>> {
    // Keep a grapheme with thousands of marks from pushing the caret out of the label.
    let mut result: Vec<Piece<'_>> = Vec::new();
    for mut piece in input {
        if result.len() == limit {
            if limit > 1 {
                result[limit - 1].text = "…";
            }
            break;
        }
        let size = piece.text.chars().count();
        if size > remaining {
            if remaining > 0 {
                piece.text = "…";
                result.push(piece);
            }
            break;
        }
        result.push(piece);
        remaining -= size;
    }
    result
}
