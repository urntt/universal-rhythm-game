//! Selection and cursor movement shared by the library and local diagnostic fields.

use std::ops::Range;

use unicode_segmentation::UnicodeSegmentation;

use crate::preedit::{Line, Preedit};

#[cfg(test)]
mod tests;

#[derive(Clone, Copy)]
pub enum Destination {
    Start,
    /// Byte offset in the text seen when the input was drawn.
    Index(usize),
    Previous,
    Next,
    End,
}

impl Destination {
    fn offset(self, text: &str, at: usize) -> usize {
        match self {
            Self::Start => 0,
            Self::Index(index) => boundary(text, index),
            Self::Previous => text[..at].grapheme_indices(true).next_back().map_or(0, |(i, _)| i),
            Self::Next => text[at..].graphemes(true).next().map_or(at, |s| at + s.len()),
            Self::End => text.len(),
        }
    }
}

fn boundary(text: &str, index: usize) -> usize {
    // A pointer may arrive before a pending redraw with newer text.
    if index >= text.len() {
        return text.len();
    }
    text.grapheme_indices(true)
        .find_map(|(at, _)| (at >= index).then_some(at))
        .unwrap_or(text.len())
}

pub enum Edit<'a> {
    Insert(&'a str),
    SelectAll,
    Move { to: Destination, extend: bool },
    Delete(Destination),
}

#[derive(Debug, PartialEq, Eq)]
pub enum Change {
    Unchanged,
    Modified,
    TooLong,
}

/// Every offset is a byte index at a grapheme boundary in the active buffer.
#[derive(Default)]
pub struct Editor {
    pub composing: Preedit,
    position: usize,
    anchor: usize,
}

impl Editor {
    pub fn at_end(text: &str) -> Self {
        Self {
            position: text.len(),
            anchor: text.len(),
            ..Self::default()
        }
    }

    fn range(&self) -> Range<usize> {
        self.anchor.min(self.position)..self.anchor.max(self.position)
    }

    pub fn selected<'a>(&self, text: &'a str) -> &'a str {
        &text[self.range()]
    }

    pub fn marked(&self) -> bool {
        self.anchor != self.position && self.composing.is_empty()
    }

    pub fn display(&self, text: &str, budget: usize) -> Line {
        let range = self.range();
        let before = &text[..range.start];
        let after = &text[range.end..];
        if self.marked() {
            Preedit::selection(before, self.selected(text), after, self.position == range.start, budget)
        } else {
            // A pending replacement can be cancelled. Keep both endpoints and the original bytes.
            self.composing.display(before, self.selected(text), after, budget)
        }
    }

    pub fn edit(&mut self, text: &mut String, change: Edit<'_>, limit: usize, multiline: bool) -> Change {
        let mut range = self.range();
        let mut insertion = String::new();
        match change {
            Edit::SelectAll => {
                self.anchor = 0;
                self.position = text.len();
                return Change::Unchanged;
            }
            Edit::Move { to, extend } => {
                self.position = match (to, !extend && !range.is_empty()) {
                    (Destination::Previous, true) => range.start,
                    (Destination::Next, true) => range.end,
                    _ => to.offset(text, self.position),
                };
                if !extend {
                    self.anchor = self.position;
                }
                return Change::Unchanged;
            }
            Edit::Delete(to) => {
                if range.is_empty() {
                    let target = to.offset(text, self.position);
                    range = target.min(self.position)..target.max(self.position);
                }
                if range.is_empty() {
                    return Change::Unchanged;
                }
            }
            Edit::Insert(input) => {
                self.composing.clear();
                let kept = text[..range.start].chars().count() + text[range.end..].chars().count();
                let room = limit.saturating_sub(kept);
                insertion.extend(
                    input
                        .chars()
                        .filter(|&c| !c.is_control() || multiline && c == '\n')
                        .take(room + 1),
                );
                if insertion.chars().count() > room {
                    return Change::TooLong;
                }
                if insertion.is_empty() {
                    return Change::Unchanged;
                }
            }
        }
        let caret = range.start + insertion.len();
        text.replace_range(range, &insertion);
        // Inserting a base before an accent or deleting the gap between two regional
        // indicators can join graphemes across the edit. Never leave a split cluster.
        self.position = boundary(text, caret);
        self.anchor = self.position;
        Change::Modified
    }
}
