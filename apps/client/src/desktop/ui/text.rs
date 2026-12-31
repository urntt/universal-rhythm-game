//! Link the shaped label of each visible field to its original editor.

use super::*;
use crate::preedit::{Line, Offsets};

pub struct Input {
    pub action: Action,
    pub word: usize,
    pub caret: Option<usize>,
    pub offsets: Offsets,
}

impl Ui {
    pub(super) fn input(&mut self, action: Action, area: Rect, line: Line, hint: &str, size: f32, weight: u16) {
        let word = self.scene.words.len();
        let (text, color) = if line.text.is_empty() {
            (hint.to_owned(), self.colors.muted)
        } else {
            (line.text, self.colors.text)
        };
        self.scene.label(area, text, size, color, weight, Align::Left);
        // A selection is highlighted behind its text rather than marked with characters (D814).
        if let (Some(range), Some(label)) = (line.selection, self.scene.words.get_mut(word)) {
            label.selection = Some((range, self.colors.accent));
        }
        // A scrolled-out label has no glyphs. Do not use the next label's run.
        if self.scene.words.len() > word {
            self.inputs.push(Input {
                action,
                word,
                caret: line.caret,
                offsets: line.offsets,
            });
        }
    }

    pub fn ime_target(&self) -> Option<(usize, usize)> {
        self.inputs.iter().find_map(|input| Some((input.word, input.caret?)))
    }
}
