//! Review a local chain before any category can be restored. Keep the actions in view on short screens.

use super::*;
use crate::backups::{Command, Task};

impl Ui {
    pub(super) fn backups(&mut self, model: &mut Model, area: Rect) {
        let c = self.colors;
        let width = (area.w - 32.0).min(720.0);
        let left = area.cx() - width * 0.5;
        let top = area.y + if area.h < 410.0 { 3.0 } else { 22.0 };
        let back = Rect::new(left, top, 36.0, 36.0);
        self.scene.panel(back, 10.0, Paint::hex(c.raised));
        self.symbol(back, Icon::Left, c.text, Action::Page(Page::Settings));
        self.scene.label(
            Rect::new(left + 46.0, top, width - 106.0, 36.0),
            model.t("离线备份", "Offline backups"),
            if width < 320.0 { 18.0 } else { 22.0 },
            c.text,
            800,
            Align::Left,
        );
        let state = &model.backups;
        let depth = state.depth();
        let busy = state.task().is_some() || model.library.busy();
        let ready = !busy && !model.library.temporary();
        let reviewing = depth != 0;
        if reviewing {
            let badge = Rect::new(left + width - 58.0, top + 4.0, 58.0, 28.0);
            self.scene.panel(badge, 9.0, Paint::hex(c.accent).fade(0.1));
            self.scene
                .label(badge, format!("{depth} ZIP"), 12.0, c.accent, 700, Align::Center);
        }
        let (message, warning) = backup_status(model);
        let status = wrap(message, width - 4.0);
        let y = top + 41.0;
        for (index, line) in status.iter().enumerate() {
            self.scene.label(
                Rect::new(left, y + index as f32 * 18.0, width, 18.0),
                line,
                13.0,
                if warning { c.accent } else { c.muted },
                550,
                Align::Left,
            );
        }
        let start = y + 18.0 * status.len() as f32 + 8.0;
        let row_height = if area.bottom() - start < 200.0 {
            43.0
        } else if area.h < 540.0 {
            62.0
        } else {
            76.0
        };
        let summary: Vec<_> = backup_summary(model)
            .into_iter()
            .flat_map(|(line, highlight)| wrap(&line, width - 6.0).into_iter().map(move |line| (line, highlight)))
            .collect();
        let height = row_height * 3.0 + 7.0 + summary.len() as f32 * 25.0;
        let viewport = Rect::new(
            left - 4.0,
            start,
            width + 8.0,
            (area.bottom() - start - 62.0).min(height),
        );
        self.scroll_limit = (height - viewport.h).max(0.0);
        model.backups.scroll = model.backups.scroll.clamp(0.0, self.scroll_limit);
        let offset = model.backups.scroll;
        self.scene.clip(Some(viewport));
        let y = start - offset + 4.0;
        for (index, item) in choices(model).into_iter().enumerate() {
            let r = Rect::new(left, y + index as f32 * row_height, width, row_height - 7.0);
            self.backup_choice(r, viewport, item, ready);
        }
        for (index, (line, highlight)) in summary.into_iter().enumerate() {
            self.scene.label(
                Rect::new(
                    left + 3.0,
                    y + 3.0 * row_height + index as f32 * 25.0,
                    width - 6.0,
                    24.0,
                ),
                line,
                13.0,
                if highlight { c.accent } else { c.muted },
                550,
                Align::Left,
            );
        }
        self.scene.clip(None);
        if self.scroll_limit > 0.0 {
            let h = (viewport.h * viewport.h / height).max(12.0);
            let y = start + offset / self.scroll_limit * (viewport.h - h);
            self.scene.panel(
                Rect::new(viewport.right() + 2.0, y, 4.0, h),
                2.0,
                Paint::hex(c.muted).fade(0.65),
            );
        }
        let actions = Rect::new(left, viewport.bottom() + 8.0, width, 42.0);
        self.backup_actions(model, actions, ready);
    }

    fn backup_choice(&mut self, area: Rect, view: Rect, choice: Choice, ready: bool) {
        let c = self.colors;
        let selected = choice.selected && choice.available;
        let active = choice.available && ready;
        self.scene.panel(area, 12.0, Paint::hex(c.surface));
        let icon = Rect::new(area.x + 15.0, area.cy() - 11.0, 22.0, 22.0);
        if selected {
            self.scene.panel(icon, 7.0, Paint::hex(PINK));
            let x = icon.x;
            let y = icon.cy();
            self.scene.line((x + 5.0, y), (x + 10.0, y + 5.0), 2.4, Paint::hex(INK));
            self.scene
                .line((x + 10.0, y + 5.0), (x + 17.0, y - 5.0), 2.4, Paint::hex(INK));
        } else {
            self.scene.panel(icon, 7.0, Paint::hex(c.muted).fade(0.55).stroke(1.6));
        }
        let compact = area.h < 50.0;
        let label = Rect::new(
            area.x + 51.0,
            area.cy() - if compact { 11.5 } else { 21.0 },
            area.w - 57.0,
            23.0,
        );
        self.scene.label(
            label,
            choice.title,
            15.0,
            if active { c.text } else { c.muted },
            700,
            Align::Left,
        );
        if !compact {
            self.scene.label(
                Rect {
                    y: label.y + 22.0,
                    h: 19.0,
                    ..label
                },
                choice.hint,
                12.0,
                c.muted,
                500,
                Align::Left,
            );
        }
        if active {
            let action = Action::Backup(choice.command);
            if area.y < view.y || area.bottom() > view.bottom() {
                self.offscreen(action, area, view.y, view.bottom());
            } else {
                self.bind(area, action);
            }
        }
    }

    fn backup_actions(&mut self, model: &Model, area: Rect, ready: bool) {
        use Command::*;
        let c = self.colors;
        let state = &model.backups;
        let enabled = ready && state.selected.any();
        let can_restore = enabled && !model.restore_protected();
        let mut actions = Vec::new();
        if state.depth() == 0 {
            actions.push((Inspect, model.t("读取备份", "Inspect backup"), ready));
            actions.push((Export, model.t("新建备份", "Save backup"), enabled));
        } else if state.confirming {
            // Place confirmation away from Restore so a double click cannot perform the restore.
            actions.push((Apply, model.t("确认恢复", "Confirm restore"), can_restore));
            actions.push((Cancel, model.t("取消", "Cancel"), ready));
        } else {
            actions.push((Close, model.t("关闭", "Close"), ready));
            actions.push((Increment, model.t("保存增量", "Increment"), enabled));
            actions.push((Arm, model.t("恢复", "Restore"), can_restore));
        }
        let n = actions.len();
        let w = (area.w + 8.0) / n as f32 - 8.0;
        for (i, (command, label, active)) in actions.into_iter().enumerate() {
            let r = Rect::new(area.x + i as f32 * (w + 8.0), area.y, w, area.h);
            let primary = matches!(command, Export | Apply | Arm);
            let (fill, text) = match (active, primary) {
                (true, true) => (PINK, INK),
                (true, false) => (c.raised, c.text),
                (false, _) => (c.raised, c.muted),
            };
            self.scene.panel(r, 11.0, Paint::hex(fill));
            self.scene
                .label(r, label, if w < 137.0 { 12.0 } else { 14.0 }, text, 700, Align::Center);
            if active {
                self.bind(r, Action::Backup(command));
            }
        }
    }
}

struct Choice {
    command: Command,
    title: &'static str,
    hint: &'static str,
    selected: bool,
    available: bool,
}

fn choices(model: &Model) -> [Choice; 3] {
    let available = model.backups.available();
    let selection = model.backups.selected;
    let choice = |command, title, hint, selected, available| Choice {
        command,
        title,
        selected,
        available,
        hint: if available {
            hint
        } else {
            model.t("备份未包含", "Not in this backup")
        },
    };
    [
        choice(
            Command::Library,
            model.t("曲库", "Library"),
            model.t(
                "收藏、历史、难度、书签和本谱校正",
                "Favorites, history, levels, marks and chart offsets",
            ),
            selection.library,
            available.library,
        ),
        choice(
            Command::Originals,
            model.t("谱包原件", "Originals"),
            model.t("已在本机保留的谱包和配套文件", "Retained charts and media"),
            selection.originals,
            available.originals,
        ),
        choice(
            Command::Settings,
            model.t("偏好设置", "Preferences"),
            if model.profile.safe_mode() {
                model.t("安全模式仅导出原有偏好", "Safe mode exports saved preferences only")
            } else {
                model.t("恢复时会替换本机的播放设置", "Replaces playback preferences")
            },
            selection.settings,
            available.settings,
        ),
    ]
}

fn backup_status(model: &Model) -> (&str, bool) {
    let state = &model.backups;
    if let Some(task) = state.task() {
        return (
            match task {
                Task::Export | Task::Increment => model.t("正在保存并校验备份…", "Saving and verifying…"),
                Task::Inspect => model.t("正在检查备份链…", "Checking the backup chain…"),
                Task::Restore => model.t("正在校验并恢复…", "Checking and restoring…"),
            },
            false,
        );
    }
    if model.library.temporary() {
        return (
            model.t("需要可写的本地数据目录", "A writable data folder is required."),
            false,
        );
    }
    if let Some(error) = &state.error {
        return (error, true);
    }
    if state.confirming {
        return (
            if state.summary.repairs > 0 {
                model.t(
                    "合并数据并修复原件？将保留损坏副本。",
                    "Merge and repair? Damaged copies will be kept.",
                )
            } else {
                model.t("确认合并所选内容？按 Esc 取消。", "Merge selected data? Esc cancels.")
            },
            true,
        );
    }
    if let Some(message) = &state.success {
        return (message, false);
    }
    if !state.selected.any() {
        return (model.t("请选择至少一类内容", "Select at least one category."), true);
    }
    if state.depth() != 0 {
        return (
            model.t("选择恢复内容或保存本机增量", "Restore or save local changes."),
            false,
        );
    }
    (
        model.t("选择要保存在 ZIP 中的本机内容", "Choose local data for a ZIP archive."),
        false,
    )
}

fn backup_summary(model: &Model) -> Vec<(String, bool)> {
    let state = &model.backups;
    if state.depth() == 0 {
        return vec![
            (
                model
                    .t(
                        "读取备份时请同时选择完整包和后续增量。",
                        "Select a full backup and all increments.",
                    )
                    .to_owned(),
                false,
            ),
            (
                model
                    .t("备份未加密，请妥善保存。", "Backups are not encrypted.")
                    .to_owned(),
                false,
            ),
        ];
    }
    let s = state.summary;
    let mut lines = Vec::new();
    if state.selected.library {
        lines.push((
            format!(
                "{}   ·   {}",
                model.count(s.added, "个新增谱包", "new package", "new packages"),
                model.count(s.matched, "个已有谱包", "match", "matches")
            ),
            false,
        ));
        lines.push((
            format!(
                "+{}   ·   {}",
                model.count(s.bookmarks, "个书签", "bookmark", "bookmarks"),
                model.missing_originals(s.missing)
            ),
            s.missing != 0,
        ));
        if s.offsets > 0 {
            lines.push((
                format!(
                    "+{}",
                    model.count(s.offsets, "项本谱校正", "chart offset", "chart offsets")
                ),
                false,
            ));
        }
        if s.matched > 0 {
            lines.push((
                model
                    .t(
                        "补全缺失的校正和标签，保留已有记录",
                        "Fill missing offsets and labels. Keep local values.",
                    )
                    .to_owned(),
                false,
            ));
        }
    }
    if state.selected.originals {
        lines.push((
            format!(
                "{}   ·   {:.2} MiB",
                model.count(s.originals, "个文件", "file", "files"),
                s.bytes as f64 / 1048576.0
            ),
            false,
        ));
    }
    if state.selected.settings {
        lines.push((
            if model.restore_protected() {
                model.t(
                    "恢复前取消勾选偏好或退出安全模式",
                    "Deselect preferences or leave safe mode.",
                )
            } else {
                model.t("恢复后将使用备份中的设置", "Restore overwrites local preferences.")
            }
            .to_owned(),
            true,
        ));
    }
    if s.repairs > 0 {
        lines.push((
            format!(
                "{}   ·   {}",
                model.count(s.repairs, "个损坏文件", "damaged file", "damaged files"),
                model.t("修复并保留旧副本", "Repair and keep old copies")
            ),
            true,
        ));
    }
    lines
}
