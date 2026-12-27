//! Clipboard access is restricted to explicit copy and paste actions in the local viewer.

use crate::diagnostics::{Command, Export, Field};
use anyhow::Context;

use super::*;

impl App {
    fn clipboard(&mut self) -> Result<&mut arboard::Clipboard> {
        if self.clipboard.is_none() {
            self.clipboard = Some(arboard::Clipboard::new()?);
        }
        self.clipboard.as_mut().context("clipboard unavailable")
    }

    fn copy_text(&mut self, text: String) -> Result<()> {
        self.clipboard()?.set_text(text)?;
        self.model.tell(self.model.t("已复制", "Copied"));
        Ok(())
    }

    pub(super) fn copy_log(&mut self, target: Export) {
        let result = self.model.logs.export(target).and_then(|text| self.copy_text(text));
        if result.is_err() {
            self.model.tell(
                self.model
                    .t("无法复制，请导出文件", "Copy failed. Save a file instead."),
            );
        }
    }

    pub(super) fn export_log(&mut self, target: Export) {
        let title = self.model.t("导出到新文件", "Export as a new file");
        let Some(path) = rfd::FileDialog::new()
            .set_title(title)
            .set_file_name(target.name())
            .save_file()
        else {
            return;
        };
        let message = if self
            .model
            .logs
            .export(target)
            .and_then(|text| target.save(&path, &text))
            .is_ok()
        {
            self.model.t("已导出到本机", "Saved locally")
        } else {
            self.model.t(
                "导出失败，请检查权限并选择新文件",
                "Check permissions and use a new filename.",
            )
        };
        self.model.tell(message);
    }

    fn insert_text(&mut self, text: &str) {
        if !self.model.logs.fields.insert(text) {
            self.model
                .tell(self.model.t("文字过长，未插入", "Text too long. Nothing inserted."));
        }
    }

    fn reveal_log_editor(&mut self) {
        // Scrolling moves the focus outline away without ending the edit. The next
        // input must bring the active field back, unless Tab or Escape already left it.
        if let Some(field) = self.model.logs.fields.editor.field {
            self.ui.focus = Some(Action::Log(Command::Edit(field)));
        }
        self.redraw();
    }

    pub(super) fn log_ime(&mut self, event: Ime) {
        match event {
            Ime::Preedit(text, cursor) => self.model.logs.fields.editor.composing.update(&text, cursor),
            Ime::Commit(text) => {
                self.model.logs.fields.editor.composing.clear();
                self.insert_text(&text);
            }
            Ime::Disabled => {
                self.model.logs.fields.editor.composing.clear();
                self.redraw();
                return;
            }
            Ime::Enabled => return,
        }
        self.reveal_log_editor();
    }

    pub(super) fn log_key(&mut self, field: Field, code: KeyCode, text: Option<&str>, repeat: bool) {
        let editor = &mut self.model.logs.fields;
        if !editor.editor.composing.is_empty() {
            return;
        }
        let shortcut = self.modifiers.control_key() || self.modifiers.super_key();
        match code {
            KeyCode::Tab => {
                self.blur_search();
                self.ui.focus = Some(Action::Log(Command::Edit(field)));
                self.key(code, repeat);
            }
            KeyCode::Escape => {
                self.blur_search();
                self.ui.focus = None;
            }
            KeyCode::Enter | KeyCode::NumpadEnter if !repeat => {
                if field.multiline() && self.modifiers.shift_key() {
                    self.insert_text("\n");
                } else if !field.multiline() {
                    self.dispatch(Action::Log(Command::Apply), false, None);
                } else {
                    self.blur_search();
                }
            }
            KeyCode::KeyA if shortcut => editor.editor.selected = true,
            KeyCode::KeyC | KeyCode::KeyX if shortcut && !repeat && editor.editor.selected => {
                let value = editor.value(field).to_owned();
                if self.copy_text(value).is_err() {
                    self.model.tell(self.model.t("复制失败", "Copy failed."));
                } else if code == KeyCode::KeyX {
                    self.model.logs.fields.shift(false, false, true);
                }
            }
            KeyCode::KeyV if shortcut && !repeat => match self.clipboard().and_then(|c| Ok(c.get_text()?)) {
                Ok(value) => self.insert_text(&value),
                Err(_) => self.model.tell(self.model.t("无法粘贴文字", "Cannot paste text.")),
            },
            KeyCode::Backspace | KeyCode::Delete => editor.shift(code == KeyCode::Delete, shortcut, true),
            KeyCode::ArrowRight | KeyCode::ArrowLeft => editor.shift(code == KeyCode::ArrowRight, shortcut, false),
            KeyCode::Home | KeyCode::End => editor.shift(code == KeyCode::End, true, false),
            _ if !shortcut && !self.modifiers.alt_key() => {
                let Some(text) = text else { return };
                self.insert_text(text);
            }
            _ => return,
        }
        self.reveal_log_editor();
    }

    pub(super) fn log_back(&mut self) {
        let back = crate::ui::diagnostics::back(&self.model.logs);
        self.dispatch(back, false, None);
    }
}
