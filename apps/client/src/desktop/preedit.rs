//! Shared, display-only IME preedit and single-line clipping for desktop text inputs.

mod line;

use line::Piece;
pub use line::{Line, Offsets};

const MAX_PREEDIT: usize = 256;

#[derive(Default)]
pub struct Preedit {
    text: String,
    anchor: usize,
}

impl Preedit {
    pub fn is_empty(&self) -> bool {
        self.text.is_empty()
    }

    pub fn clear(&mut self) {
        self.text.clear();
        self.anchor = 0;
    }

    pub fn update(&mut self, text: &str, cursor: Option<(usize, usize)>) {
        self.clear();
        if text.is_empty() {
            return;
        }
        // winit reports UTF-8 byte positions in the original, unfiltered string.
        let end = text.char_indices().nth(MAX_PREEDIT).map_or(text.len(), |(i, _)| i);
        let text = &text[..end];
        if let Some((start, end)) = cursor
            && let Some(selection) = text.get(start..end)
        {
            self.append(&text[..start]);
            self.anchor = self.text.len();
            if selection.is_empty() {
                self.text.push('│');
            } else {
                self.text.push('[');
                self.append(selection);
                self.text.push(']');
            }
            self.append(&text[end..]);
        } else {
            // None asks the host to hide the caret. An unusable range is equally safe to omit.
            self.append(text);
            self.anchor = self.text.len();
        }
    }

    fn append(&mut self, text: &str) {
        self.text.extend(text.chars().filter(|c| !c.is_control()));
    }

    /// Keep the cursor or selection start visible even when both sides overflow.
    pub fn display(&self, before: &str, replaced: &str, after: &str, budget: usize) -> Line {
        let (head, tail) = self.text.split_at(self.anchor);
        let tail = if self.is_empty() { "│" } else { tail };
        let start = before.len();
        let end = start + replaced.len();
        let middle = if tail.is_empty() { end } else { start };
        Line::window(
            Piece::content(before, 0).chain(Piece::pending(head, start, middle)),
            Piece::pending(tail, middle, end).chain(Piece::content(after, end)),
            budget,
        )
    }

    /// Show the moving end of a selection. Brackets belong to the display only.
    pub fn selection(before: &str, selected: &str, after: &str, at_start: bool, budget: usize) -> Line {
        let end = before.len() + selected.len();
        let span = [Piece::mark("[", before.len())]
            .into_iter()
            .chain(Piece::content(selected, before.len()));
        let right = [Piece::mark("]", end)].into_iter().chain(Piece::content(after, end));
        let left = Piece::content(before, 0);
        if at_start {
            Line::window(left, span.chain(right), budget)
        } else {
            Line::window(left.chain(span), right, budget)
        }
    }
}

#[cfg(test)]
mod tests;
