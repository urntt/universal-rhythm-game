//! Reuse the preview's scrolling, focus, drop-down and text controls for play skins.

use urg_resources::mix::{Decision, Scope};
use urg_resources::skin::Component;

use super::*;
use crate::skins::{Command, Tab};

pub(super) enum Item {
    Info(String),
    Menu(Command),
    Name,
}

impl Item {
    pub(super) fn height(&self) -> f32 {
        match self {
            Self::Info(_) => 32.0,
            Self::Menu(_) | Self::Name => ROW,
        }
    }
}

pub(super) fn title(model: &Model) -> &'static str {
    if model.skins.pending.is_some() {
        return model.t("替换单独选择？", "Replace custom choices?");
    }
    match model.skins.tab {
        Tab::Mix => model.t("游玩皮肤", "Play skins"),
        Tab::Sources => model.t("素材来源", "Asset sources"),
        Tab::Fallback => model.t("替代素材", "Fallback assets"),
        Tab::Packs => model.t("本地资源包", "Local packs"),
        Tab::Presets => model.t("管理预设", "Presets"),
        Tab::Confirm => model.t("移除本地副本？", "Remove local copy?"),
    }
}

fn button(icon: Icon, zh: &'static str, en: &'static str, cmd: Command) -> Line {
    Line::Button(icon, zh, en, Action::Skin(cmd))
}

fn menu(cmd: Command) -> Line {
    Line::Skin(Item::Menu(cmd))
}

fn info(value: impl Into<String>) -> Line {
    Line::Skin(Item::Info(value.into()))
}

fn problem_label(model: &Model, problem: urg_resources::mix::Problem) -> &'static str {
    use urg_resources::mix::Problem;
    match problem {
        Problem::Uninstalled => model.t("未安装", "Not installed"),
        Problem::Missing => model.t("缺件", "Missing"),
        Problem::Invalid => model.t("无效", "Invalid"),
        Problem::Incompatible => model.t("不兼容", "Incompatible"),
    }
}

fn line_rows(model: &Model, rows: &mut Vec<Line>) {
    use urg_client::skins::LineTextures;
    use urg_resources::skin::Source;

    let lines = &model.skins.lines;
    if lines.details.is_empty() {
        return;
    }
    rows.push(menu(Command::Priority(Some(Component::JudgementAreas))));
    let selected = model
        .skins
        .selections
        .iter()
        .find(|row| row.scope == Scope::Variant(LineTextures::SLOT));
    if let Some(id) = selected.and_then(|row| row.selected.as_deref()) {
        let mut name = model.pack_name(id);
        if let Some(skin) = model.skins.ready()
            && let Err(problem) = skin.sprite(LineTextures::SLOT)
        {
            name.push_str(" · ");
            name.push_str(problem_label(model, problem));
        }
        rows.push(info(format!("{} · {name}", model.t("判定线", "Judgment line"))));
    }
    rows.push(info(format!(
        "{} {} · {} {} · {} {}",
        model.t("谱面", "Chart"),
        lines.chart,
        model.t("玩家", "Player"),
        lines.player,
        model.t("内置", "Built in"),
        lines.builtin
    )));
    if lines.damaged > 0 {
        rows.push(info(format!(
            "{} · {}",
            model.t("谱面贴图不可用", "Unavailable chart images"),
            lines.damaged
        )));
    }
    for line in &lines.details {
        let source = match line.source {
            Source::Chart => model.t("谱面", "Chart"),
            Source::Player => model.t("玩家", "Player"),
            Source::Default => model.t("内置", "Built in"),
        };
        let mut text = format!("{} {} · {source}", model.t("判定线", "Line"), line.line);
        if let Some(problem) = line.problem {
            text.push_str(" · ");
            text.push_str(model.t("谱面", "Chart"));
            text.push(' ');
            text.push_str(problem_label(model, problem));
        }
        rows.push(info(text));
    }
    if lines.details.len() < lines.player + lines.chart + lines.builtin {
        rows.push(info(model.t("仅列出部分判定线", "Showing a subset of lines")));
    }
}

fn sound_rows(model: &Model, rows: &mut Vec<Line>) {
    use urg_client::Sound;
    use urg_resources::mix::Slot;

    let skins = &model.skins;
    let ready = skins.ready();
    for (role, part) in urg_client::skins::SKIN_SOUNDS {
        let slot = Scope::Variant(Slot::normal(part));
        let id = skins
            .selections
            .iter()
            .find(|row| row.scope == slot)
            .and_then(|row| row.selected.as_deref());
        let name = id
            .map(|id| model.pack_name(id))
            .unwrap_or_else(|| model.t("内置", "Built in").into());
        rows.push(info(format!("{} · {name}", model.skin_part(part))));
        let sample = ready.as_ref().and_then(|skin| skin.sounds.sample(role));
        if let Some(Err(problem)) = sample {
            rows.push(info(problem_label(model, problem)));
        }
        if let Some(count) = skins.sounds.get(&role) {
            rows.push(info(format!(
                "{} {} · {} {} · {} {}",
                model.t("谱面", "Chart"),
                count.chart,
                model.t("玩家", "Player"),
                count.player,
                model.t("内置", "Built in"),
                count.builtin
            )));
            if count.damaged != 0 {
                rows.push(info(format!(
                    "{} · {}",
                    model.t("谱面音无法播放", "Unavailable chart cues"),
                    count.damaged
                )));
            }
        } else {
            rows.push(info(model.t("当前谱面未使用", "Unused in this chart")));
        }
        if let Some(Ok(_)) = sample {
            let (zh, en) = match role {
                Sound::Tap => ("试听 Tap 音", "Listen to Tap sound"),
                Sound::Drag => ("试听 Drag 音", "Listen to Drag sound"),
                Sound::Flick => ("试听 Flick 音", "Listen to Flick sound"),
                Sound::Path => continue,
            };
            rows.push(button(Icon::Right, zh, en, Command::Listen(role)));
        }
    }
}

pub(super) fn rows(model: &Model) -> Vec<Line> {
    let skins = &model.skins;
    let mut rows = Vec::new();
    if let Some(error) = model.skin_problem() {
        rows.push(info(error));
    }
    if skins.disabled() {
        rows.push(Line::Hint(
            "当前会话无法更改皮肤。",
            "Skin changes are unavailable in this session.",
        ));
        return rows;
    }
    if skins.busy() {
        rows.push(info(model.t("正在准备皮肤…", "Preparing skin…")));
        return rows;
    }
    if let Some(pending) = &skins.pending {
        let affected = pending.conflict.affected;
        let count = pending.conflict.settings.len();
        rows.push(info(format!(
            "{} · {count}  /  {} · {affected}",
            model.t("单独选择", "Choices"),
            model.t("影响对象", "Affected objects")
        )));
        for &scope in &pending.conflict.settings {
            rows.push(info(model.skin_scope_name(scope)));
        }
        rows.extend([
            button(Icon::Left, "取消", "Cancel", Command::Resolve(Decision::Ask)),
            button(
                Icon::Bookmark,
                "保留单独选择",
                "Keep individual choices",
                Command::Resolve(Decision::Keep),
            ),
            button(
                Icon::Right,
                "一起替换",
                "Replace together",
                Command::Resolve(Decision::Replace),
            ),
        ]);
        return rows;
    }
    let back = || button(Icon::Left, "返回", "Back", Command::Show(Tab::Mix));
    match skins.tab {
        Tab::Sources => {
            rows.push(menu(Command::Priority(None)));
            rows.push(menu(Command::Priority(Some(Component::HitSounds))));
            sound_rows(model, &mut rows);
            line_rows(model, &mut rows);
            rows.push(back());
        }
        Tab::Fallback => {
            for (slot, count, problem, replacement) in skins.fallbacks() {
                let note = model.skin_scope_name(Scope::Variant(slot));
                let reason = problem_label(model, problem);
                let used = replacement.map_or_else(
                    || model.t("内置", "Built-in").to_owned(),
                    |slot| model.skin_scope_name(Scope::Variant(slot)),
                );
                rows.push(info(format!("{note} × {count} · {reason} → {used}")));
            }
            rows.push(back());
        }
        Tab::Mix => {
            rows.extend([
                info(model.skin_current()),
                button(Icon::Bookmark, "管理预设", "Presets", Command::Show(Tab::Presets)),
                button(Icon::Folder, "安装本地皮肤包", "Install local skin", Command::Install),
                button(
                    Icon::Folder,
                    "从文件夹安装",
                    "Install from folder",
                    Command::InstallFolder,
                ),
            ]);
            if let Some(id) = skins.last_install() {
                rows.push(info(format!(
                    "{} · {}",
                    model.t("已安装", "Installed"),
                    model.pack_name(id)
                )));
            }
            if skins.has_missing() {
                rows.push(Line::Hint(
                    "部分皮肤无法读取，请重新安装原包。",
                    "Some copies are unreadable. Reinstall the original packs.",
                ));
            }
            if skins.has_packs() {
                rows.push(button(
                    Icon::Library,
                    "本地资源包",
                    "Local packs",
                    Command::Show(Tab::Packs),
                ));
            } else {
                rows.push(Line::Hint(
                    "选择 URS、Phira 或 MajdataPlay 的 ZIP、AstroDX 皮肤 ADX。",
                    "Choose a URS, Phira ZIP, MajdataPlay ZIP or AstroDX skin ADX.",
                ));
            }
            if let Some(row) = skins.row() {
                rows.push(menu(Command::Scope));
                let mode = if row.explicit.is_none() {
                    model.t("跟随上级", "Inherited")
                } else {
                    model.t("单独选择", "Pinned")
                };
                let source = row
                    .selected
                    .as_deref()
                    .map(|id| model.pack_name(id))
                    .unwrap_or_else(|| model.t("内置", "Built in").into());
                rows.push(info(format!("{mode} · {source}")));
                if !row.available.is_empty() {
                    rows.push(menu(Command::Source));
                    rows.push(button(Icon::Right, "应用所选素材", "Apply selection", Command::Apply));
                }
                if row.explicit.is_some() {
                    rows.push(if row.scope == Scope::Whole {
                        button(Icon::Start, "恢复内置基础皮肤", "Reset base skin", Command::Follow)
                    } else {
                        button(Icon::Start, "恢复跟随上级", "Follow parent", Command::Follow)
                    });
                }
            }
            if skins.fallbacks().next().is_some() {
                rows.push(button(
                    Icon::Search,
                    "替代素材",
                    "Fallback assets",
                    Command::Show(Tab::Fallback),
                ));
            }
            rows.extend([
                button(Icon::Search, "素材来源", "Asset sources", Command::Show(Tab::Sources)),
                menu(Command::Scale(Component::Notes)),
                menu(Command::Scale(Component::Effects)),
                if skins.settings_return.is_some() {
                    Line::Button(Icon::Left, "设置", "Settings", Action::Popup(Popup::Skins))
                } else {
                    Line::Button(Icon::Left, "预览选项", "View options", Action::Popup(Popup::View))
                },
            ]);
        }
        Tab::Presets => rows.extend([
            info(model.skin_current()),
            Line::Hint(
                "单谱优先于玩法和全局。修改预设影响所有使用它的谱面。",
                "Chart overrides playfield, then global. Edits apply everywhere this preset is used.",
            ),
            menu(Command::Target),
            menu(Command::Preset),
            Line::Skin(Item::Name),
            button(
                Icon::Bookmark,
                "复制当前预设并应用",
                "Copy current preset and apply",
                Command::Copy,
            ),
            back(),
        ]),
        Tab::Packs => {
            if skins.has_packs() {
                rows.push(menu(Command::Pack));
                if let Some(pack) = skins.installed() {
                    let meta = &pack.metadata;
                    rows.push(info(format!("{:?} · {}", meta.format, meta.author)));
                    if let Some(license) = &meta.license {
                        rows.push(info(license));
                    }
                    rows.push(info(format!(
                        "{} · {}  /  {} · {}",
                        model.t("识别", "Recognized"),
                        pack.slots.len(),
                        model.t("无效", "Invalid"),
                        pack.invalid.len()
                    )));
                    if pack.skipped != 0 {
                        rows.push(info(format!(
                            "{} · {}",
                            model.t("不安全的路径", "Unsafe paths"),
                            pack.skipped
                        )));
                    }
                    rows.push(button(
                        Icon::Clear,
                        "移除本地副本",
                        "Remove local copy",
                        Command::Show(Tab::Confirm),
                    ));
                    for &slot in pack.slots.iter().chain(&pack.invalid) {
                        let label = model.skin_scope_name(Scope::Variant(slot));
                        rows.push(info(if pack.invalid.contains(&slot) {
                            format!("× {label}")
                        } else {
                            label
                        }));
                    }
                } else {
                    rows.push(Line::Hint("无法读取，请重装。", "Unreadable. Reinstall the pack."));
                    rows.push(button(
                        Icon::Clear,
                        "移除本地副本",
                        "Remove local copy",
                        Command::Show(Tab::Confirm),
                    ));
                }
            }
            rows.push(back());
        }
        Tab::Confirm => {
            if let Some(id) = skins.pack_id() {
                rows.push(info(model.pack_name(id)));
                rows.push(Line::Hint(
                    "保留预设中的选择，重装同一文件即可恢复。",
                    "Keep preset choices. Reinstall the same file to restore them.",
                ));
                rows.push(button(Icon::Left, "取消", "Cancel", Command::Show(Tab::Packs)));
                rows.push(button(
                    Icon::Clear,
                    "移除本地副本",
                    "Remove local copy",
                    Command::Remove,
                ));
            } else {
                rows.push(back());
            }
        }
    }
    rows
}

impl Ui {
    pub(super) fn skin_item(&mut self, model: &Model, item: Item, area: Rect) {
        let c = self.colors;
        match item {
            Item::Info(text) => self
                .scene
                .name(area.inset(6.0, 0.0), text, 13.0, c.muted, 600, Align::Left),
            Item::Menu(cmd) => {
                let Some(value) = model.skin_value(cmd) else { return };
                let title = model.skin_menu_title(cmd);
                let left = area.w.min(104.0);
                self.scene.label(
                    Rect::new(area.x + 6.0, area.y, left - 6.0, area.h),
                    title,
                    13.0,
                    c.text,
                    600,
                    Align::Left,
                );
                let field = Rect::new(area.x + left, area.y, area.w - left, area.h);
                self.scene.panel(field, 9.0, Paint::hex(c.surface));
                self.scene.name(
                    Rect::new(field.x + 10.0, area.y, field.w - 35.0, area.h),
                    value,
                    13.0,
                    c.text,
                    600,
                    Align::Left,
                );
                self.scene
                    .icon(Icon::Down, field.right() - 16.0, field.cy(), 14.0, c.accent);
                self.bind(field, Action::Skin(cmd));
            }
            Item::Name => {
                let skins = &model.skins;
                let action = Action::Skin(Command::EditName);
                self.scene.panel(area, 9.0, Paint::hex(c.surface));
                let budget = ((area.w - 20.0) / 13.0) as usize;
                let line = match &skins.editor {
                    Some(editor) => editor.display(&skins.name, budget),
                    None => crate::preedit::Line::inactive(&skins.name, budget, false),
                };
                let hint = model.t("新预设名称", "New preset name");
                self.input(action, area.inset(10.0, 0.0), line, hint, 13.0, 550);
                self.bind(area, action);
            }
        }
    }
}
