//! Shared, display-only IME preedit and single-line clipping for desktop text inputs.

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
        let right = tail.chars().chain(after.chars());
        let reserve = right.clone().take(budget.div_ceil(2)).count();
        let left = clipped(before.chars().chain(head.chars()).rev(), budget - reserve);
        let right = clipped(right, budget - left.len());
        left.into_iter().rev().chain(right).collect()
    }
}

fn clipped(mut input: impl Iterator<Item = char>, limit: usize) -> Vec<char> {
    let mut chars: Vec<_> = input.by_ref().take(limit).collect();
    if limit > 1 && input.next().is_some() {
        chars[limit - 1] = '…';
    }
    chars
}

#[cfg(test)]
mod tests;
