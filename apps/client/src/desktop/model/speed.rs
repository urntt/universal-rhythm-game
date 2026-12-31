//! Note speeds set with a slider and a typed value (D813): the ring's tap and touch speeds and the falling view's
//! multiplier, each kept on its own.

use anyhow::Result;
use urg_client::choices::{CHOICES, Stepper};

use super::Model;
use crate::editor::{Change, Edit, Editor};

/// Which note speed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Speed {
    /// The ring's tap speed, as MajdataPlay's setting.
    Ring,
    /// The ring's touch speed, as MajdataPlay's setting.
    Touch,
    /// The falling view's multiplier.
    Lines,
}

impl Speed {
    pub fn stepper(self) -> Stepper {
        match self {
            Self::Ring | Self::Touch => CHOICES.ring_speed,
            Self::Lines => CHOICES.scroll,
        }
    }

    /// How the value reads: the ring's speeds as numbers, the multiplier with a times sign.
    pub fn label(self, value: f64) -> String {
        match self {
            Self::Lines => format!("×{value:.2}"),
            _ => format!("{value:.2}"),
        }
    }
}

/// The longest typed value: four digits, a point and two decimals.
const MAX_CHARS: usize = 7;

/// A speed being typed, with its slider shown above the player's speed button when `popup` is set.
pub struct SpeedEdit {
    pub which: Speed,
    pub text: String,
    pub editor: Editor,
    /// The value when the edit began, which Esc and an unreadable value go back to.
    pub original: f64,
    pub popup: bool,
}

impl Model {
    pub fn speed(&self, which: Speed) -> f64 {
        match which {
            Speed::Ring => self.settings.ring_speed,
            Speed::Touch => self.settings.touch_speed,
            Speed::Lines => self.settings.scroll,
        }
    }

    /// The speed that a slider shows: the value being typed, kept within the limits, while it reads as a number,
    /// so typing moves the slider before the value is set.
    pub fn shown_speed(&self, which: Speed) -> f64 {
        self.speed_edit
            .as_ref()
            .filter(|edit| edit.which == which)
            .and_then(|edit| edit.text.trim().parse::<f64>().ok())
            .and_then(|value| which.stepper().clamp(value))
            .unwrap_or_else(|| self.speed(which))
    }

    /// The speed that the player's button sets: the ring's tap speed on the ring, the multiplier otherwise.
    pub fn view_speed(&self) -> Speed {
        if self.song.as_ref().is_some_and(|song| song.player.view().is_ring()) {
            Speed::Ring
        } else {
            Speed::Lines
        }
    }

    /// Set a speed, kept within its limits and in hundredths, and give it to the player.
    pub fn set_speed(&mut self, which: Speed, value: f64) -> Result<()> {
        let Some(value) = which.stepper().clamp(value) else {
            return Ok(());
        };
        match which {
            Speed::Ring => self.settings.ring_speed = value,
            Speed::Touch => self.settings.touch_speed = value,
            Speed::Lines => self.settings.scroll = value,
        }
        let (scroll, speeds) = (
            self.settings.scroll,
            [self.settings.ring_speed, self.settings.touch_speed],
        );
        if let Some(song) = &mut self.song {
            song.player.set_scroll_rate(scroll)?;
            song.player.set_ring_speeds(speeds)?;
        }
        if let Some(edit) = &mut self.speed_edit
            && edit.which == which
        {
            edit.text = format!("{value:.2}");
            edit.editor = Editor::at_end(&edit.text);
            let _ = edit.editor.edit(&mut edit.text, Edit::SelectAll, MAX_CHARS, false);
        }
        Ok(())
    }

    /// Start typing a speed, with its whole value selected, and with the slider when `popup`.
    pub fn edit_speed(&mut self, which: Speed, popup: bool) {
        if self.speed_edit.as_ref().is_some_and(|edit| edit.which == which) {
            if let Some(edit) = &mut self.speed_edit {
                edit.popup |= popup;
            }
            return;
        }
        let value = self.speed(which);
        let mut text = format!("{value:.2}");
        let mut editor = Editor::at_end(&text);
        let _ = editor.edit(&mut text, Edit::SelectAll, MAX_CHARS, false);
        self.speed_edit = Some(SpeedEdit {
            which,
            text,
            editor,
            original: value,
            popup,
        });
    }

    /// Type into the speed: digits and one decimal point, a comma read as a point.
    pub fn edit_speed_text(&mut self, edit: Edit<'_>) -> Change {
        let Some(speed) = &mut self.speed_edit else {
            return Change::Unchanged;
        };
        let filtered;
        let edit = match edit {
            Edit::Insert(text) => {
                filtered = text
                    .chars()
                    .map(|c| if c == ',' { '.' } else { c })
                    .filter(|c| c.is_ascii_digit() || *c == '.')
                    .collect::<String>();
                if filtered.is_empty() {
                    return Change::Unchanged;
                }
                Edit::Insert(&filtered)
            }
            edit => edit,
        };
        speed.editor.edit(&mut speed.text, edit, MAX_CHARS, false)
    }

    /// Move the speed being typed by `steps` steps, as the arrow keys do.
    pub fn step_speed(&mut self, steps: i32) -> Result<()> {
        let Some(edit) = &self.speed_edit else { return Ok(()) };
        let which = edit.which;
        let from = edit.text.parse().unwrap_or_else(|_| self.speed(which));
        self.set_speed(which, which.stepper().moved(from, steps))
    }

    /// Finish typing: a number is kept within the limits, and anything else leaves the value it had.
    pub fn commit_speed(&mut self) -> Result<()> {
        let Some(edit) = self.speed_edit.take() else {
            return Ok(());
        };
        match edit.text.trim().parse::<f64>() {
            Ok(value) if value.is_finite() => self.set_speed(edit.which, value),
            _ => self.set_speed(edit.which, edit.original),
        }
    }

    /// Stop typing and go back to the value the edit began with, as Esc does.
    pub fn cancel_speed(&mut self) -> Result<()> {
        let Some(edit) = self.speed_edit.take() else {
            return Ok(());
        };
        self.set_speed(edit.which, edit.original)
    }
}
