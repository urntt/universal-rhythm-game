//! Copy and export only the requested local log or reviewed report.

use crate::diagnostics::Export;

use super::*;

impl App {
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

    pub(super) fn log_back(&mut self) {
        let back = crate::ui::diagnostics::back(&self.model.logs);
        self.dispatch(back, false, None);
    }
}
