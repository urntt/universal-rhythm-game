//! Scrollable diagnostic forms. Report previews keep every line, including long unbroken text.

use super::*;
use crate::diagnostics::{Command, Export, Field, Mode, PAGE, Viewer};
use urg_client::diagnostics::{CRASH_PAGE, LEVELS, Level, modules, timestamp};

struct Control {
    label: String,
    command: Command,
    enabled: bool,
    primary: bool,
}

impl Control {
    fn new(label: impl Into<String>, command: Command) -> Self {
        Self {
            label: label.into(),
            command,
            enabled: true,
            primary: false,
        }
    }

    fn primary(mut self) -> Self {
        self.primary = true;
        self
    }

    fn enabled(mut self, yes: bool) -> Self {
        self.enabled = yes;
        self
    }
}

enum Row {
    Buttons(Vec<Control>),
    Input(Field, &'static str, &'static str),
    Label(String, u32),
    Section(String),
    Event(String, &'static str, u32),
}

impl Row {
    fn height(&self) -> f32 {
        match self {
            Self::Buttons(_) => 49.0,
            Self::Input(..) => 67.0,
            Self::Label(..) => 21.0,
            Self::Section(_) => 35.0,
            Self::Event(..) => 58.0,
        }
    }
}

pub(crate) fn back(viewer: &Viewer) -> Action {
    match viewer.mode {
        Mode::Events => Action::Page(Page::Settings),
        Mode::Draft if viewer.source().is_some() => Action::Log(Command::Show(Mode::Crash)),
        Mode::Settings | Mode::Draft | Mode::History | Mode::Runtime => Action::Log(Command::Show(Mode::Events)),
        Mode::ClearHistory | Mode::Crash => Action::Log(Command::Show(Mode::History)),
        Mode::Clear => Action::Log(Command::Show(Mode::Settings)),
        Mode::Preview => Action::Log(Command::Show(Mode::Draft)),
    }
}

impl Ui {
    pub(super) fn diagnostics(&mut self, model: &mut Model, area: Rect) {
        let c = self.colors;
        let top = area.y + if area.h < 410.0 { 3.0 } else { 17.0 };
        let events = model.logs.mode == Mode::Events && !model.logs.busy();
        let height = area.bottom() - top - 57.0;
        let split = events && area.w >= 846.0 && height >= 490.0;
        let width = (area.w - 36.0).min(if split { 1080.0 } else { 810.0 });
        let x = area.cx() - width / 2.0;
        let rect = Rect::new(x, top, 36.0, 36.0);
        self.scene.panel(rect, 10.0, Paint::hex(c.raised));
        let target = back(&model.logs);
        let bind_back = |ui: &mut Self| ui.symbol(rect, Icon::Left, c.text, target);
        if !model.logs.confirming() {
            bind_back(self);
        }
        let title = match model.logs.mode {
            Mode::Events => model.t("日志与诊断", "Logs & diagnostics"),
            Mode::Settings => model.t("日志设置", "Log settings"),
            Mode::Clear => model.t("清除运行日志？", "Clear run log?"),
            Mode::History => model.t("崩溃历史", "Crash history"),
            Mode::Runtime => model.t("当前运行环境", "Current environment"),
            Mode::Crash => model.t("崩溃报告", "Crash report"),
            Mode::ClearHistory => model.t("清除崩溃历史？", "Clear crash history?"),
            Mode::Draft => model.t("生成诊断报告", "Create report"),
            Mode::Preview => model.t("报告预览", "Report preview"),
        };
        let size = if width < 380.0 { 17.0 } else { 22.0 };
        self.scene.label(
            Rect::new(x + 48.0, top, width - 48.0, 36.0),
            title,
            size,
            c.text,
            800,
            Align::Left,
        );
        let mut viewport = Rect::new(x - 4.0, top + 44.0, width + 8.0, height);
        let sidebar = (width * 0.36).max(318.0);
        let mut content = rows(model, c, if split { sidebar } else { width });
        let required = |rows: &[Row]| rows.iter().map(Row::height).sum::<f32>() + 6.0;
        if split && required(&content) <= height {
            self.log_rows(
                model,
                content,
                Rect {
                    w: sidebar + 8.0,
                    ..viewport
                },
                0.0,
            );
            viewport.x += sidebar + 32.0;
            viewport.w -= sidebar + 32.0;
            content = Vec::new();
        }
        if events {
            results(&mut content, model, c, viewport.w - 8.0);
        }
        let height = required(&content);
        self.scroll_limit = (height - viewport.h).max(0.0);
        let scroll = model.logs.scroll.clamp(0.0, self.scroll_limit);
        model.logs.scroll = scroll;
        self.log_rows(model, content, viewport, scroll);
        if model.logs.confirming() {
            // The arrow and Cancel share an action. Bind the button first so it gets the focus outline.
            bind_back(self);
        }
        if self.scroll_limit > 0.0 {
            let h = (viewport.h * viewport.h / height).max(12.0);
            let top = viewport.y + scroll / self.scroll_limit * (viewport.h - h);
            self.scene.panel(
                Rect::new(x + width + 6.0, top, 4.0, h),
                2.0,
                Paint::hex(c.muted).fade(0.7),
            );
        }
    }

    fn log_rows(&mut self, model: &Model, rows: Vec<Row>, viewport: Rect, scroll: f32) {
        let c = self.colors;
        let x = viewport.x + 4.0;
        let width = viewport.w - 8.0;
        let mut y = viewport.y + 4.0 - scroll;
        self.scene.clip(Some(viewport));
        for row in rows {
            let start = y;
            let rect = Rect::new(x, start, width, row.height());
            y += row.height();
            match row {
                Row::Buttons(buttons) => {
                    // Keep the initial Clear button in the Cancel column even if the form scrolls or reflows.
                    let columns = match buttons.as_slice() {
                        [button] if matches!(button.command, Command::Show(Mode::Clear | Mode::ClearHistory)) => 2,
                        _ => buttons.len(),
                    };
                    let w = (width + 8.0) / columns as f32;
                    for (index, button) in buttons.into_iter().enumerate() {
                        let r = Rect::new(x + w * index as f32, start, w - 8.0, 41.0);
                        let active = button.primary && button.enabled;
                        if r.bottom() > viewport.y && r.y < viewport.bottom() {
                            let fill = if active { PINK } else { c.raised };
                            let color = if !button.enabled {
                                c.muted
                            } else if active {
                                INK
                            } else {
                                c.text
                            };
                            self.scene
                                .panel(r, 10.0, Paint::hex(fill).fade(if button.enabled { 1.0 } else { 0.5 }));
                            let size = if r.w < 148.0 { 12.0 } else { 14.0 };
                            self.scene
                                .label(r.inset(4.0, 0.0), button.label, size, color, 650, Align::Center);
                        }
                        if button.enabled {
                            self.log_bind(button.command, r, viewport);
                        }
                    }
                }
                Row::Input(field, label, placeholder) => {
                    let fields = &model.logs.fields;
                    let active = fields.active == Some(field);
                    self.scene
                        .label(Rect::new(x, start, width, 19.0), label, 12.0, c.muted, 550, Align::Left);
                    let box_area = Rect::new(x, start + 21.0, width, 39.0);
                    let marked = active && fields.editor.marked();
                    let fill = if marked {
                        Paint::hex(c.accent).fade(0.24)
                    } else {
                        Paint::hex(c.raised)
                    };
                    self.scene.panel(box_area, 10.0, fill);
                    let budget = ((width - 30.0) / 13.0).floor() as usize;
                    self.input(
                        Action::Log(Command::Edit(field)),
                        box_area.inset(11.0, 0.0),
                        fields.display(field, budget),
                        placeholder,
                        13.0,
                        500,
                    );
                    self.log_bind(Command::Edit(field), box_area, viewport);
                }
                Row::Label(text, color) => {
                    if y > viewport.y && start < viewport.bottom() {
                        self.scene.label(rect, text, 13.0, color, 500, Align::Left);
                    }
                }
                Row::Section(title) => self.scene.label(rect, title, 14.0, c.text, 700, Align::Left),
                Row::Event(header, message, color) => {
                    if y > viewport.y && start < viewport.bottom() {
                        let area = Rect::new(x, start, width, 52.0);
                        self.scene.panel(area, 9.0, Paint::hex(c.surface));
                        self.scene.disc(x + 14.0, start + 15.0, 3.0, Paint::hex(color));
                        let label = |dy| Rect::new(x + 26.0, start + dy, width - 36.0, 20.0);
                        self.scene.label(label(5.0), header, 12.0, color, 550, Align::Left);
                        self.scene.label(label(25.0), message, 14.0, c.text, 550, Align::Left);
                    }
                }
            }
        }
        self.scene.clip(None);
    }

    fn log_bind(&mut self, command: Command, r: Rect, viewport: Rect) {
        let action = Action::Log(command);
        if r.y >= viewport.y && r.bottom() <= viewport.bottom() {
            self.bind(r, action);
        } else {
            self.offscreen(action, r, viewport.y, viewport.bottom());
        }
    }
}

fn hint(out: &mut Vec<Row>, text: &str, width: f32, color: u32) {
    out.extend(wrap(text, width).into_iter().map(|line| Row::Label(line, color)));
}

fn threshold(model: &Model, level: Option<Level>) -> String {
    level.map_or_else(|| model.t("关闭", "Off").to_owned(), |level| format!("{level:?}"))
}

fn rows(model: &Model, c: Colors, width: f32) -> Vec<Row> {
    use Command::*;
    use Control as Button;
    use Row::{Buttons, Input, Section};
    let tr = |zh, en| model.t(zh, en);
    let logs = &model.logs;
    let mut out = Vec::new();
    if logs.busy() {
        out.push(Section(tr("正在读取…", "Working…").into()));
        return out;
    }
    if logs.unavailable() {
        hint(
            &mut out,
            tr(
                "存储不可用，当前仅临时使用。磁盘上的旧记录可能仍在。",
                "Session only. Previous records may remain on disk.",
            ),
            width,
            c.accent,
        );
    } else if model.profile.root().is_none() {
        out.push(Row::Label(tr("仅本次会话", "Session only").into(), c.muted));
    } else if model.profile.read_only() {
        out.push(Row::Label(tr("只读预览", "Read-only preview").into(), c.muted));
    }
    if logs.dropped() > 0 {
        out.push(Row::Label(
            format!("{} · {}", tr("已跳过", "Skipped"), logs.dropped()),
            c.accent,
        ));
    }
    let day = tr(" 天", " d");
    let yes = |value| if value { tr("开", "On") } else { tr("关", "Off") };
    let option = |label, value, command| Button::new(format!("{label} · {value}"), command);
    match logs.mode {
        Mode::Events => filters(&mut out, model),
        Mode::Settings => {
            let prefs = logs.preferences;
            out.push(Buttons(vec![option(
                tr("记录级别", "Log level"),
                threshold(model, prefs.level),
                Record,
            )]));
            out.push(Buttons(vec![
                option(tr("保留", "Keep"), format!("{}{day}", prefs.days), Days),
                option(tr("上限", "Limit"), format!("{} MB", prefs.capacity), Capacity),
            ]));
            out.push(Buttons(vec![option(
                tr("崩溃报告保留", "Keep crash reports"),
                format!("{}{day}", prefs.crash_days),
                CrashDays,
            )]));
            hint(
                &mut out,
                tr(
                    "降低上限会清理旧记录。关闭运行日志保留已有内容，崩溃报告单独保存。",
                    "Lower limits prune history. Off keeps existing logs. Crash reports are separate.",
                ),
                width,
                c.muted,
            );
            out.push(Buttons(vec![
                Button::new(tr("应用设置", "Apply settings"), Save).primary(),
            ]));
            out.push(Buttons(vec![Button::new(
                tr("清除运行日志", "Clear run log"),
                Show(Mode::Clear),
            )]));
        }
        Mode::Clear => {
            hint(
                &mut out,
                tr(
                    "将清除本机当前配置目录的运行日志。已导出的文件、曲库和设置不受影响。",
                    "Clear the log for this profile. Exported files, library and settings are kept.",
                ),
                width,
                c.accent,
            );
            out.push(Buttons(vec![
                Button::new(tr("取消", "Cancel"), Show(Mode::Settings)).primary(),
                Button::new(tr("确认清除", "Confirm clear"), Clear),
            ]));
        }
        Mode::History => history(&mut out, model, c, width),
        Mode::ClearHistory => {
            hint(
                &mut out,
                tr(
                    "将清除本机当前配置目录的所有崩溃报告，保留已导出文件和运行日志。",
                    "Clear all crash reports for this profile. Exported files and run logs are kept.",
                ),
                width,
                c.accent,
            );
            out.push(Buttons(vec![
                Button::new(tr("取消", "Cancel"), Show(Mode::History)).primary(),
                Button::new(tr("确认清除", "Confirm clear"), ClearHistory),
            ]));
        }
        Mode::Draft => {
            let draft = &logs.fields.draft;
            if let Some(crash) = logs.source() {
                out.push(Section(timestamp(crash.at())));
                hint(
                    &mut out,
                    tr(
                        "仅附故障时或之前的匹配事件，可能来自其他窗口。",
                        "Matches up to the crash time may include other windows.",
                    ),
                    width,
                    c.muted,
                );
                if crash.has_stack() {
                    out.push(Buttons(vec![option(
                        tr("堆栈", "Stack"),
                        yes(logs.stack).into(),
                        Stack,
                    )]));
                }
            }
            let optional = tr("选填，请勿输入隐私信息", "Optional. Omit personal data.");
            out.push(Input(
                Field::Description,
                tr("问题描述", "Problem description"),
                optional,
            ));
            out.push(Input(Field::Steps, tr("复现步骤", "Steps to reproduce"), optional));
            out.push(Buttons(vec![option(
                tr("运行环境", "Runtime environment"),
                yes(draft.environment).to_owned(),
                Environment,
            )]));
            let count = logs.attachable().min(urg_logging::report::MAX_LOG_ENTRIES);
            out.push(Buttons(vec![Button::new(
                format!(
                    "{} · {count} · {}",
                    tr("最近匹配事件", "Latest matches"),
                    yes(draft.log)
                ),
                Log,
            )]));
            hint(
                &mut out,
                tr(
                    "Shift+Enter 换行，预览遮盖识别出的敏感内容。",
                    "Shift+Enter for a new line. Preview masks recognized sensitive text.",
                ),
                width,
                c.muted,
            );
            out.push(Buttons(vec![
                Button::new(tr("生成预览", "Preview report"), Show(Mode::Preview)).primary(),
            ]));
        }
        Mode::Preview | Mode::Crash | Mode::Runtime => {
            use crate::diagnostics::Export as Target;
            let crash = logs.mode == Mode::Crash;
            let target = match logs.mode {
                Mode::Crash => Target::Crash,
                Mode::Runtime => Target::Runtime,
                _ => Target::Report,
            };
            if crash {
                out.push(Section(tr("仅本机 · 未上传", "Local only · Not uploaded").to_owned()));
                out.push(Buttons(vec![
                    option(
                        tr("环境", "System"),
                        yes(logs.fields.draft.environment).into(),
                        Environment,
                    ),
                    option(tr("堆栈", "Stack"), yes(logs.stack).into(), Stack)
                        .enabled(logs.source().is_some_and(|item| item.has_stack())),
                ]));
                out.push(Buttons(vec![
                    Button::new(tr("生成诊断报告", "Create report"), Show(Mode::Draft)).enabled(!logs.dirty()),
                ]));
            }
            hint(
                &mut out,
                tr(
                    "仅保存在本机，分享前请检查全文。",
                    "Local only. Check the full text before sharing.",
                ),
                width,
                c.muted,
            );
            out.push(Buttons(vec![
                if crash {
                    Button::new(tr("历史", "History"), Show(Mode::History))
                } else if logs.mode == Mode::Runtime {
                    Button::new(tr("日志", "Logs"), Show(Mode::Events))
                } else {
                    Button::new(tr("修改内容", "Edit"), Show(Mode::Draft))
                },
                Button::new(tr("复制", "Copy"), Copy(target)),
                Button::new(tr("另存为", "Save as"), Export(target)).primary(),
            ]));
            for line in review_lines(&logs.preview, width) {
                let color = if line.starts_with('[') { c.accent } else { c.text };
                out.push(Row::Label(line, color));
            }
        }
    }
    out
}

fn history(out: &mut Vec<Row>, model: &Model, c: Colors, width: f32) {
    use Row::{Buttons, Section};
    let tr = |zh, en| model.t(zh, en);
    let logs = &model.logs;
    let count = logs.history_count();
    let offset = logs.history_offset();
    let end = (offset + CRASH_PAGE).min(count);
    if count == 0 {
        hint(out, tr("暂无崩溃报告", "No crash reports."), width, c.muted);
        return;
    }
    out.push(Section(format!(
        "{} · {}–{end} / {count}",
        tr("未上传", "Not uploaded"),
        offset + 1
    )));
    if count > CRASH_PAGE {
        out.push(Buttons(vec![
            Control::new(tr("较新", "Newer"), Command::History(offset.saturating_sub(CRASH_PAGE))).enabled(offset > 0),
            Control::new(tr("较早", "Older"), Command::History(end)).enabled(end < count),
        ]));
    }
    for (index, crash) in logs.crashes().iter().enumerate() {
        out.push(Buttons(vec![Control::new(
            timestamp(crash.at()),
            Command::Inspect(index),
        )]));
    }
    out.push(Buttons(vec![Control::new(
        tr("清除崩溃历史", "Clear crash history"),
        Command::Show(Mode::ClearHistory),
    )]));
}

fn filters(out: &mut Vec<Row>, model: &Model) {
    use Command as Cmd;
    use Control as Button;
    use Row::{Buttons, Input};
    let tr = |zh, en| model.t(zh, en);
    let logs = &model.logs;
    let dirty = logs.dirty();
    out.push(Buttons(vec![
        Button::new(tr("生成诊断报告", "Create report"), Cmd::Show(Mode::Draft))
            .enabled(!dirty)
            .primary(),
        Button::new(tr("日志设置", "Log settings"), Cmd::Show(Mode::Settings)),
    ]));
    out.push(Buttons(vec![
        Button::new(
            format!("{} · {}", tr("崩溃历史", "Crash history"), logs.history_count()),
            Cmd::Show(Mode::History),
        ),
        Button::new(tr("当前运行环境", "Environment"), Cmd::Show(Mode::Runtime)),
    ]));
    out.push(Input(
        Field::Search,
        tr("搜索模块或消息", "Find module or message"),
        if cfg!(target_os = "macos") { "⌘F" } else { "Ctrl+F" },
    ));
    let all = tr("全部", "All");
    let severity = LEVELS[logs.level].map_or_else(|| all.to_owned(), |value| format!("{value:?}"));
    let module = if logs.module == 0 {
        all
    } else {
        modules()[logs.module - 1]
    };
    out.push(Buttons(vec![
        Button::new(format!("{} · {severity}", tr("级别", "Level")), Cmd::Level),
        Button::new(format!("{} · {module}", tr("模块", "Module")), Cmd::Module),
    ]));
    out.push(Input(Field::From, tr("起始 · UTC", "From · UTC"), "YYYY-MM-DD HH:MM"));
    out.push(Input(
        Field::Until,
        tr("截止 · UTC，不含", "Until · UTC, exclusive"),
        "YYYY-MM-DD HH:MM",
    ));
    out.push(Buttons(vec![
        Button::new(tr("筛选", "Filter"), Cmd::Apply).primary(),
        Button::new(tr("重置", "Reset"), Cmd::Reset),
        Button::new(tr("刷新", "Refresh"), Cmd::Refresh),
    ]));
}

fn results(out: &mut Vec<Row>, model: &Model, c: Colors, width: f32) {
    use Command as Cmd;
    use Control as Button;
    use Row::{Buttons, Section};
    let tr = |zh, en| model.t(zh, en);
    let logs = &model.logs;
    // The live song can still explain the warning after dismissal, including with logging disabled.
    if let Some(detail) = model
        .song
        .as_ref()
        .and_then(|song| song.issues.message(model.settings.language))
    {
        out.push(Section(tr("当前谱面媒体", "Current chart media").into()));
        hint(out, &detail, width, c.text);
    }
    let count = logs.selected.len();
    if logs.dirty() {
        hint(
            out,
            tr("请应用或重置筛选条件", "Apply or reset changed filters."),
            width,
            c.accent,
        );
        return;
    }
    let level = threshold(model, logs.policy().level);
    out.push(Section(format!(
        "{} · {count} / {} · {level}",
        tr("匹配", "Matches"),
        logs.total()
    )));
    let mut buttons = vec![
        Button::new(tr("复制筛选结果", "Copy matches"), Cmd::Copy(Export::Filtered)).enabled(count > 0),
        Button::new(tr("导出筛选结果", "Save matches"), Cmd::Export(Export::Filtered)).enabled(count > 0),
    ];
    if width < 408.0 {
        out.push(Buttons(std::mem::take(&mut buttons)));
    }
    buttons.push(Button::new(tr("导出全部", "Save all"), Cmd::Export(Export::All)).enabled(logs.total() > 0));
    out.push(Buttons(buttons));
    if count == 0 {
        hint(out, tr("没有匹配的事件", "No matching events."), width, c.muted);
    }
    if count > PAGE {
        out.push(Buttons(vec![
            Button::new(tr("较新", "Newer"), Cmd::Newer).enabled(logs.offset > 0),
            Button::new(tr("较早", "Older"), Cmd::Older).enabled(logs.offset + PAGE < count),
        ]));
    }
    for item in logs.selected.iter().rev().skip(logs.offset).take(PAGE) {
        let (level, module, message) = item.event.description();
        let color = if level <= Level::Warn { c.accent } else { c.muted };
        let text = format!("{} · {level:?} · {module}", timestamp(item.at));
        if width >= 416.0 {
            out.push(Row::Event(text, message, color));
        } else {
            hint(out, &text, width, color);
            hint(out, message, width, c.text);
        }
    }
}

// Unlike transient hints, a report must not ellipsize long content. Preserve spacing and
// blank lines so a user can review the whole text before deciding to export.
pub(crate) fn review_lines(text: &str, width: f32) -> Vec<String> {
    let max = (width / 9.0).max(2.0) as usize;
    let mut out = Vec::new();
    for line in text.lines() {
        let mut used = 0;
        let mut start = 0;
        for (at, c) in line.char_indices() {
            let cost = if c.is_ascii() && !"MWmw@%#&".contains(c) { 1 } else { 2 };
            if used + cost > max {
                out.push(line[start..at].to_owned());
                start = at;
                used = 0;
            }
            used += cost;
        }
        out.push(line[start..].to_owned());
    }
    out
}
