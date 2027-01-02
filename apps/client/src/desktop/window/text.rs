//! Route text and explicit clipboard shortcuts only to the active desktop input.

use anyhow::Context;

use super::*;
use crate::editor::{Change, Destination, Edit, Editor};

impl App {
    fn clipboard(&mut self) -> Result<&mut arboard::Clipboard> {
        if self.clipboard.is_none() {
            self.clipboard = Some(arboard::Clipboard::new()?);
        }
        self.clipboard.as_mut().context("clipboard unavailable")
    }

    pub(super) fn copy_text(&mut self, text: String) -> Result<()> {
        self.clipboard()?.set_text(text)?;
        self.model.tell(self.model.t("已复制", "Copied"));
        Ok(())
    }

    fn active_input(&self) -> Option<(&Editor, &str)> {
        let fields = &self.model.logs.fields;
        let browser = &self.model.library.browser;
        if let Some(editor) = &self.model.skins.editor {
            Some((editor, &self.model.skins.name))
        } else if let Some(speed) = &self.model.speed_edit {
            Some((&speed.editor, &speed.text))
        } else if let Some(field) = fields.active {
            Some((&fields.editor, fields.value(field)))
        } else if browser.editing {
            Some((&browser.editor, &browser.text))
        } else {
            let studio = &self.model.studio;
            Some((studio.width_editor.as_ref()?, &studio.loaded.as_ref()?.form.width))
        }
    }

    pub(super) fn input_action(&self) -> Option<Action> {
        if self.model.skins.editor.is_some() {
            Some(Action::Skin(crate::skins::Command::EditName))
        } else if let Some(speed) = &self.model.speed_edit {
            Some(Action::EditSpeed(speed.which))
        } else if let Some(field) = self.model.logs.fields.active {
            Some(Action::Log(Log::Edit(field)))
        } else if self.model.studio.width_editor.is_some() {
            Some(Action::Convert(Command::EditWidth))
        } else {
            self.model
                .library
                .browser
                .editing
                .then_some(Action::Browse(Browse::Search))
        }
    }

    pub(super) fn place_text(&mut self, action: Action, x: f32, dragging: bool) {
        let active = self.input_action() == Some(action);
        if !active && dragging {
            return;
        }
        if active
            && self
                .active_input()
                .is_some_and(|(editor, _)| !editor.composing.is_empty())
        {
            // A position in preedit text is owned by the system input method.
            return;
        }
        let source = self
            .ui
            .inputs
            .iter()
            .find(|input| input.action == action)
            .and_then(|input| {
                let scene = &self.ui.scene;
                let word = scene.words.get(input.word)?;
                let byte = if x <= word.area.x {
                    0
                } else if x >= word.area.right() {
                    word.value.len()
                } else {
                    self.screen.as_ref()?.field_hit(scene, input.word, x)?
                };
                Some(input.offsets.source(byte))
            });
        if !active {
            self.pointer_action(action, false, None);
        }
        if let Some(index) = source
            && self.input_action() == Some(action)
        {
            self.edit_text(Edit::Move {
                to: Destination::Index(index),
                extend: active && (dragging || self.modifiers.shift_key()),
            });
            self.reveal_editor();
        }
    }

    fn edit_text(&mut self, edit: Edit<'_>) {
        if self.model.speed_edit.is_some() {
            self.model.edit_speed_text(edit);
            return;
        }
        let fields = &mut self.model.logs.fields;
        let library = &mut self.model.library;
        let change = if let Some(editor) = &mut self.model.skins.editor {
            editor.edit(&mut self.model.skins.name, edit, 48, false)
        } else if fields.active.is_some() {
            fields.edit(edit)
        } else if library.browser.editing {
            let change = library.browser.edit(edit, &library.entries);
            if change == Change::Modified {
                // Even whitespace can reset scroll or add a reset button without changing the results.
                self.retire_results();
            }
            change
        } else if self.model.studio.width_editor.is_some() {
            let change = self.model.studio.edit_width(edit);
            if change == Change::Modified {
                // A pending preview and its download buttons belong to the previous mapping.
                if library.opening_task() == Some(LibraryTask::Output) {
                    library.cancel_open();
                    self.pending_preview_focus = None;
                }
                self.model.clear_width_error();
                self.ui.retire_controls();
            }
            change
        } else {
            return;
        };
        if change == Change::TooLong {
            self.model
                .tell(self.model.t("文字过长，未插入", "Text too long. Nothing inserted."));
        }
    }

    fn reveal_editor(&mut self) {
        // Scrolling can hide a field without ending the edit. Bring it back on input.
        if let Some(input) = self.input_action() {
            self.ui.focus = Some(input);
        }
        self.redraw();
    }

    pub(super) fn ime(&mut self, event: Ime) {
        // Enabling the IME can follow the press that focused this field.
        // Keep its drag anchor until composition or an actual commit begins.
        if matches!(event, Ime::Commit(_)) || matches!(&event, Ime::Preedit(text, _) if !text.is_empty()) {
            self.stop_text_drag();
        }
        let fields = &mut self.model.logs.fields;
        let browser = &mut self.model.library.browser;
        let editor = if let Some(editor) = &mut self.model.skins.editor {
            editor
        } else if let Some(speed) = &mut self.model.speed_edit {
            &mut speed.editor
        } else if fields.active.is_some() {
            &mut fields.editor
        } else if browser.editing {
            &mut browser.editor
        } else if let Some(editor) = &mut self.model.studio.width_editor {
            editor
        } else {
            return;
        };
        match event {
            Ime::Preedit(text, cursor) => editor.composing.update(&text, cursor),
            Ime::Commit(text) => self.edit_text(Edit::Insert(&text)),
            Ime::Disabled => {
                editor.composing.clear();
                self.redraw();
                return;
            }
            Ime::Enabled => return,
        }
        self.reveal_editor();
    }

    pub(super) fn keyboard(&mut self, code: KeyCode, text: Option<&str>, repeat: bool) {
        self.input_seen();
        self.stop_text_drag();
        let Some((editor, buffer)) = self.active_input() else {
            self.key(code, repeat);
            return;
        };
        // While composing, editing keys and shortcuts belong to the input method.
        if !editor.composing.is_empty() {
            return;
        }
        let field = self.model.logs.fields.active;
        // AltGr can arrive as Control+Alt. Never treat its printable characters
        // as clipboard shortcuts, including on layouts that place them on C, X or V.
        let alt = self.modifiers.alt_key();
        let control = self.modifiers.control_key();
        let command = self.modifiers.super_key();
        let shortcut = !alt && (control || command);
        let extend = self.modifiers.shift_key();
        let left = if shortcut {
            Destination::Start
        } else {
            Destination::Previous
        };
        let right = if shortcut { Destination::End } else { Destination::Next };
        match code {
            KeyCode::Tab => {
                self.ui.focus = self.input_action();
                self.blur_input();
                self.key(code, repeat);
            }
            KeyCode::Escape => {
                // Esc puts a note speed back as it was (D813).
                if self.model.speed_edit.is_some()
                    && let Err(error) = self.model.cancel_speed()
                {
                    self.model.tell(format!("{error:#}"));
                }
                self.blur_input();
                self.ui.focus = None;
            }
            KeyCode::ArrowUp | KeyCode::ArrowDown if self.model.speed_edit.is_some() => {
                let steps = if code == KeyCode::ArrowUp { 1 } else { -1 };
                if let Err(error) = self.model.step_speed(steps) {
                    self.model.tell(format!("{error:#}"));
                }
            }
            KeyCode::Enter | KeyCode::NumpadEnter if repeat => return,
            KeyCode::Enter | KeyCode::NumpadEnter => match field {
                Some(field) if !field.multiline() => self.dispatch(Action::Log(Log::Apply), false, None),
                Some(_) if extend => self.edit_text(Edit::Insert("\n")),
                Some(_) => self.blur_input(),
                None if self.model.skins.editor.is_some() => {
                    self.dispatch(Action::Skin(crate::skins::Command::Copy), false, None);
                }
                None if self.model.studio.width_editor.is_some() || self.model.speed_edit.is_some() => {
                    self.blur_input();
                }
                None => {
                    let library = &self.model.library;
                    if let Some(hit) = library.browser.hits.first() {
                        let pick = Browse::Pick(hit.card, library.preferred_level(hit));
                        self.dispatch(Action::Browse(pick), false, None);
                    }
                }
            },
            KeyCode::KeyO if field.is_none() && shortcut => self.key(code, repeat),
            KeyCode::KeyA if shortcut => self.edit_text(Edit::SelectAll),
            KeyCode::KeyC | KeyCode::KeyX if shortcut && !repeat && editor.marked() => {
                let value = editor.selected(buffer).to_owned();
                if self.copy_text(value).is_err() {
                    self.model.tell(self.model.t("复制失败", "Copy failed."));
                } else if code == KeyCode::KeyX {
                    self.edit_text(Edit::Delete(Destination::Previous));
                }
            }
            KeyCode::KeyV if shortcut && !repeat => match self.clipboard().and_then(|c| Ok(c.get_text()?)) {
                Ok(value) => self.edit_text(Edit::Insert(&value)),
                Err(_) => self.model.tell(self.model.t("无法粘贴文字", "Cannot paste text.")),
            },
            KeyCode::Backspace => self.edit_text(Edit::Delete(left)),
            KeyCode::Delete => self.edit_text(Edit::Delete(right)),
            KeyCode::ArrowLeft => self.edit_text(Edit::Move { to: left, extend }),
            KeyCode::ArrowRight => self.edit_text(Edit::Move { to: right, extend }),
            KeyCode::Home => self.edit_text(Edit::Move {
                to: Destination::Start,
                extend,
            }),
            KeyCode::End => self.edit_text(Edit::Move {
                to: Destination::End,
                extend,
            }),
            _ if !shortcut && !command && (!alt || control || cfg!(target_os = "macos")) => {
                let Some(text) = text else { return };
                self.edit_text(Edit::Insert(text));
            }
            _ => return,
        }
        self.reveal_editor();
    }
}
