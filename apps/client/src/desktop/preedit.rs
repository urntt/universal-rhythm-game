//! Shared, display-only IME preedit and single-line clipping for desktop text inputs.

use unicode_segmentation::UnicodeSegmentation;

use crate::scene::MAX_LABEL_CHARS;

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
    pub fn display(&self, before: &str, after: &str, budget: usize) -> String {
        let (head, tail) = self.text.split_at(self.anchor);
        let tail = if self.is_empty() { "│" } else { tail };
        window(
            before.graphemes(true).chain(head.graphemes(true)),
            tail.graphemes(true).chain(after.graphemes(true)),
            budget,
        )
    }

    /// Show the moving end of a selection. Brackets belong to the display only.
    pub fn selection(before: &str, selected: &str, after: &str, at_start: bool, budget: usize) -> String {
        let span = ["["].into_iter().chain(selected.graphemes(true));
        let right = ["]"].into_iter().chain(after.graphemes(true));
        if at_start {
            window(before.graphemes(true), span.chain(right), budget)
        } else {
            window(before.graphemes(true).chain(span), right, budget)
        }
    }
}

fn window<'a>(
    left: impl DoubleEndedIterator<Item = &'a str>,
    right: impl Iterator<Item = &'a str> + Clone,
    budget: usize,
) -> String {
    // Reserve at most half for the tail. Give unused space to the other side
    // when the caret is at the start or end of a long field.
    let tail = right.clone().take(budget.div_ceil(2));
    let reserve = tail.clone().count();
    let chars = tail.map(|s| s.chars().count()).sum::<usize>().min(MAX_LABEL_CHARS / 2);
    let left = clipped(left.rev(), budget - reserve, MAX_LABEL_CHARS - chars);
    let used = left.iter().map(|s| s.chars().count()).sum::<usize>();
    let right = clipped(right, budget - left.len(), MAX_LABEL_CHARS - used);
    left.into_iter().rev().chain(right).collect()
}

fn clipped<'a>(input: impl Iterator<Item = &'a str>, limit: usize, mut remaining: usize) -> Vec<&'a str> {
    // A single grapheme can contain thousands of marks. Keep both halves within
    // the scene label's character limit without losing the caret or splitting it.
    let mut result = Vec::new();
    for cluster in input {
        if result.len() == limit {
            if limit > 1 {
                result[limit - 1] = "…";
            }
            break;
        }
        let size = cluster.chars().count();
        if size > remaining {
            if remaining > 0 {
                result.push("…");
            }
            break;
        }
        result.push(cluster);
        remaining -= size;
    }
    result
}

#[cfg(test)]
mod tests;
