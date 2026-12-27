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
        if let Some(field) = fields.active {
            Some((&fields.editor, fields.value(field)))
        } else if browser.editing {
            Some((&browser.editor, &browser.text))
        } else {
            None
        }
    }

    fn edit_text(&mut self, edit: Edit<'_>) {
        let fields = &mut self.model.logs.fields;
        let library = &mut self.model.library;
        let change = if fields.active.is_some() {
            fields.edit(edit)
        } else if library.browser.editing {
            library.browser.edit(edit, &library.entries)
        } else {
            return;
        };
        if change == Change::TooLong {
            self.model
                .tell(self.model.t("文字过长，未插入", "Text too long. Nothing inserted."));
        }
    }

    fn reveal_editor(&mut self) {
        // Scrolling can hide a log field without ending the edit. Bring it back on input.
        if let Some(field) = self.model.logs.fields.active {
            self.ui.focus = Some(Action::Log(Log::Edit(field)));
        }
        self.redraw();
    }

    pub(super) fn ime(&mut self, event: Ime) {
        let fields = &mut self.model.logs.fields;
        let browser = &mut self.model.library.browser;
        let editor = if fields.active.is_some() {
            &mut fields.editor
        } else if browser.editing {
            &mut browser.editor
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
                self.blur_search();
                self.ui.focus = Some(match field {
                    Some(field) => Action::Log(Log::Edit(field)),
                    None => Action::Browse(Browse::Search),
                });
                self.key(code, repeat);
            }
            KeyCode::Escape => {
                self.blur_search();
                self.ui.focus = None;
            }
            KeyCode::Enter | KeyCode::NumpadEnter if repeat => return,
            KeyCode::Enter | KeyCode::NumpadEnter => match field {
                Some(field) if !field.multiline() => self.dispatch(Action::Log(Log::Apply), false, None),
                Some(_) if extend => self.edit_text(Edit::Insert("\n")),
                Some(_) => self.blur_search(),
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
