//! Desktop conversion, validation and readback. Wide windows align all three panes.
//! A narrow window keeps the same order in a single scrollable column.

use crate::convert::labels as choices;
mod result;

use super::*;
use crate::Sample;
use crate::convert::{Choice, Command, FileKind, Preview, Section, Side, Task};
use crate::preedit::Line;
use urg_client::exchange::Restoration;

#[derive(Clone, Copy)]
enum Tone {
    Normal,
    Muted,
    Alert,
    Good,
}

const WIDTH_PRESET: f32 = 120.0;
const INPUT_GAP: f32 = 6.0;
const INPUT_PAD: f32 = 9.0;

enum Row {
    Text(String, Tone),
    Choice(&'static str, String, Command),
    /// A choice that is on or off, drawn as a switch (D794).
    Switch(&'static str, bool, Command),
    /// A page of a section's details, with buttons for the previous and the next page.
    Pager(&'static str, String, Section),
    LaneWidth {
        title: &'static str,
        hint: &'static str,
        line: Line,
        marked: bool,
    },
    Actions(Vec<(&'static str, Command)>, bool),
}

/// What the converter page says under the mines choice when it is set to noise areas (D830).
const NOISE_NOTE_ZH: &str = "噪域只写进官方谱面和含 RPE 谱面的 Phira 谱面包。官方 Phira 会忽略噪域，地雷就等于省略；\
    支持噪域的版本里，碰到噪域不算 Miss，只是手指抬起前不再判定。";
const NOISE_NOTE_EN: &str = "Noise areas are written only to official charts and to Phira packages with an RPE chart. \
    Official Phira ignores them, so the mines are simply gone; in builds that read them, touching one is not a miss, \
    but the finger stops judging until it lifts.";
impl Row {
    fn height(&self) -> f32 {
        match self {
            Self::Text(_, _) => 24.0,
            Self::Choice(..) | Self::Switch(..) | Self::Pager(..) | Self::LaneWidth { .. } => 46.0,
            Self::Actions(..) => 49.0,
        }
    }
}

struct Pane {
    icon: Icon,
    title: &'static str,
    rows: Vec<Row>,
    width: f32,
}

impl Pane {
    fn new(icon: Icon, title: &'static str, width: f32) -> Self {
        Self {
            icon,
            title,
            rows: Vec::new(),
            width,
        }
    }

    fn height(&self) -> f32 {
        76.0 + self.rows.iter().map(Row::height).sum::<f32>()
    }

    fn text(&mut self, text: impl Into<String>, tone: Tone) {
        self.rows.push(Row::Text(text.into(), tone));
    }

    fn message(&mut self, value: &str, tone: Tone) {
        for line in wrap(value, self.width - 40.0) {
            self.text(line, tone);
        }
    }

    fn diagnostic(&mut self, model: &Model, item: &urg_core::Diagnostic) {
        self.message(&item.code, Tone::Alert);
        if let Some(location) = &item.location {
            self.message(&location.to_string(), Tone::Muted);
        }
        let explanation = model.explain(item);
        self.message(explanation, Tone::Normal);
        if explanation != item.message {
            // Static translations cannot reproduce the chart's exact beats, paths or object IDs.
            self.message(&item.message, Tone::Muted);
        }
    }

    fn set(&mut self, title: &'static str, value: impl Into<String>, choice: Choice) {
        self.rows
            .push(Row::Choice(title, value.into(), Command::Change(choice)));
    }

    fn browse(&mut self, model: &Model, section: Section, label: &'static str) -> usize {
        let studio = &model.studio;
        let count = studio.count(section);
        let index = studio.index(section);
        if count > 0 {
            self.rows
                .push(Row::Pager(label, format!("{} / {count}", index + 1), section));
        }
        index
    }

    fn actions(&mut self, items: Vec<(&'static str, Command)>, primary: bool) {
        self.rows.push(Row::Actions(items, primary));
    }

    fn source(model: &Model, width: f32) -> Self {
        let studio = &model.studio;
        let mut pane = Self::new(Icon::Folder, model.t("输入与校验", "Input and validation"), width);
        if model.song.is_some() {
            pane.actions(
                vec![(model.t("使用播放器当前谱面", "Use chart from player"), Command::Current)],
                false,
            );
        }
        pane.actions(
            vec![
                ("Unary  ·  ADX", Command::Demo(Sample::Adx)),
                ("Unary  ·  PEZ", Command::Demo(Sample::Pez)),
            ],
            false,
        );
        let Some(input) = &studio.input else {
            pane.message(
                model.t(
                    "拖入谱包，或用“打开文件”同时选择谱面和素材。",
                    "Drop a package here or open a chart together with its media.",
                ),
                Tone::Muted,
            );
            return pane;
        };
        pane.text(&input.name, Tone::Normal);
        let detected = studio
            .loaded
            .as_ref()
            .map(|v| choices::format(v.source.chart.format()))
            .unwrap_or("—");
        let reader = input.format.map_or_else(
            || format!("{} · {detected}", model.t("自动", "Auto")),
            |f| choices::format(f).to_owned(),
        );
        pane.set(model.t("读取格式", "Read as"), reader, Choice::Reader);
        if let Some(level) = studio.level_folder() {
            pane.set(model.t("曲目目录", "Level folder"), level, Choice::Level);
        }
        if studio.can_restore() {
            pane.rows.push(Row::Switch(
                model.t("恢复原谱", "Restore source"),
                studio.restore,
                Command::Change(Choice::Restore),
            ));
        }
        if let Some(loaded) = &studio.loaded {
            let source = &loaded.source;
            if studio.restore {
                let (text, tone) = match source.inspection.restoration {
                    Some(Restoration::Restored) => (
                        model.t("已恢复包内原谱。", "Restored the embedded original."),
                        Tone::Good,
                    ),
                    Some(Restoration::Outdated) => (
                        model.t(
                            "原谱与成品不符，已读取成品。",
                            "Original does not match. Using the exported chart.",
                        ),
                        Tone::Alert,
                    ),
                    Some(Restoration::Invalid) => (
                        model.t(
                            "包内原谱无效，已读取成品。",
                            "Invalid embedded original. Using the exported chart.",
                        ),
                        Tone::Alert,
                    ),
                    None => (
                        model.t(
                            "未找到可读原谱，已读取成品。",
                            "No readable original found. Using the exported chart.",
                        ),
                        Tone::Alert,
                    ),
                };
                pane.message(text, tone);
            }
            let info = &source.inspection.info;
            let label = format!("{}  ·  {}", info.title, info.artist);
            if !info.title.is_empty() || !info.artist.is_empty() {
                pane.text(label, Tone::Normal);
            }
            pane.text(
                format!(
                    "{}   /   {}",
                    model.count(info.charts.len(), "个难度", "chart", "charts"),
                    model.count(info.resources.len(), "个资源", "resource", "resources")
                ),
                Tone::Muted,
            );
            let count = studio.count(Section::Input);
            if count == 0 {
                pane.text(
                    model.t("读取与校验完成，未发现问题", "Read and validated without issues"),
                    Tone::Good,
                );
            } else {
                let index = pane.browse(model, Section::Input, model.t("读取与校验", "Input details"));
                if let Some(diagnostic) = source.diagnostics().nth(index) {
                    pane.diagnostic(model, diagnostic);
                } else if let Some(missing) = source.inspection.missing.get(index - source.diagnostics().count()) {
                    pane.text(model.t("缺少素材", "Missing resource"), Tone::Alert);
                    pane.message(&missing.path, Tone::Muted);
                }
            }
        }
        if studio.has_package() {
            pane.actions(
                vec![(model.t("解包输入", "Unpack input"), Command::Unpack(Side::Input))],
                false,
            );
        }
        pane
    }

    fn options(model: &Model, width: f32) -> Self {
        let mut pane = Self::new(Icon::Convert, model.t("转换选项", "Output options"), width);
        let Some(loaded) = &model.studio.loaded else {
            pane.message(
                model.t(
                    "选择输入后可指定输出格式和难度。",
                    "Choose an input to select a format and difficulty.",
                ),
                Tone::Muted,
            );
            return pane;
        };
        let form = &loaded.form;
        for key in form.controls(loaded.source.inspection.info.charts.len()) {
            if key == Choice::Width {
                let field = width - 28.0 - WIDTH_PRESET - INPUT_GAP - 2.0 * INPUT_PAD;
                let budget = (field / 13.0) as usize;
                let editor = model.studio.width_editor.as_ref();
                let line = match editor {
                    Some(editor) => editor.display(&form.width, budget),
                    None => Line::inactive(&form.width, budget, false),
                };
                pane.rows.push(Row::LaneWidth {
                    title: model.t("轨道宽度", "Lane width"),
                    hint: model.t("自动", "Auto"),
                    line,
                    marked: editor.is_some_and(|editor| editor.marked()),
                });
                if form.lane_width().is_err() {
                    pane.message(
                        model.t(
                            "请填正数或留空（示例 142.5）",
                            "Enter a positive number, e.g. 142.5, or leave blank.",
                        ),
                        Tone::Alert,
                    );
                }
            } else if key == Choice::Original {
                let (title, _) = choices::describe(model, loaded, key);
                pane.rows.push(Row::Switch(title, form.keep, Command::Change(key)));
            } else {
                let (title, value) = choices::describe(model, loaded, key);
                pane.set(title, value, key);
                if key == Choice::Mines && form.rules.mines == urg_converter::MineLayout::Block {
                    pane.message(model.t(NOISE_NOTE_ZH, NOISE_NOTE_EN), Tone::Muted);
                }
            }
        }
        let run = if form.dest == crate::convert::Destination::Archive {
            model.t("打包并检查", "Pack and check")
        } else {
            model.t("转换并检查", "Convert and check")
        };
        pane.actions(vec![(run, Command::Run)], true);
        pane
    }
}

impl Ui {
    pub(super) fn convert(&mut self, model: &mut Model, area: Rect) {
        let c = self.colors;
        let wide = area.w >= 1040.0;
        let margin = if wide { 30.0 } else { 14.0 };
        let width = (area.w - margin * 2.0).min(if wide { 1440.0 } else { 690.0 });
        let left = area.cx() - width * 0.5;
        let h = if area.h < 400.0 { 42.0 } else { 64.0 };
        let head = Rect::new(left, area.y, width, h);
        let title = model.t("谱面转换", "Convert charts");
        self.scene.label(
            head,
            title,
            if h < 60.0 { 18.0 } else { 25.0 },
            c.text,
            800,
            Align::Left,
        );
        let task = model.studio.task();
        let status = match task {
            Some(Task::Opening | Task::Reading) => model.t("读取中…", "Reading…"),
            Some(Task::Converting) => model.t("转换中…", "Converting…"),
            Some(Task::Saving) => model.t("保存中…", "Saving…"),
            Some(Task::Unpacking) => model.t("解包中…", "Unpacking…"),
            None if model.library.opening_task() == Some(crate::library::Task::Output) => {
                model.t("准备预览…", "Opening…")
            }
            None => model.t("本地处理", "Local only"),
        };
        let status = if model.studio.queued_input.is_none() {
            status.to_owned()
        } else if width < 420.0 {
            model.t("待换谱", "Queued").to_owned()
        } else {
            format!("{status} · {}", model.t("下一份谱面已排队", "Next chart queued"))
        };
        self.scene.label(head, status, 13.0, c.muted, 500, Align::Right);

        let top = head.bottom();
        let viewport = area.bottom() - top - 10.0;
        let gap = 14.0;
        let w = if wide { (width - 2.0 * gap) / 3.0 } else { width };
        let panes = [Pane::source(model, w), Pane::options(model, w), Pane::result(model, w)];
        let mut boxes = Vec::new();
        let mut total: f32 = 0.0;
        for (i, pane) in panes.iter().enumerate() {
            let x = left + if wide { i as f32 * (w + gap) } else { 0.0 };
            let y = if wide || i == 0 { 0.0 } else { total + gap };
            let bounds = Rect::new(x, y, w, pane.height());
            total = total.max(bounds.bottom());
            boxes.push(bounds);
        }
        self.scroll_limit = (total - viewport).max(0.0);
        if std::mem::take(&mut model.studio.reveal_output) {
            model.studio.scroll = boxes[2].y;
            if matches!(self.focus, Some(Action::Convert(_))) {
                // On failure keep the error visible. Selecting an input again
                // would scroll the result out of a single-column window.
                self.focus = (self.focus == Some(Action::Convert(Command::Run)) && model.studio.product.is_some())
                    .then_some(Action::Convert(Command::Preview(Preview::File)));
            }
        }
        let scroll = model.studio.scroll.clamp(0.0, self.scroll_limit);
        model.studio.scroll = scroll;
        for (pane, mut r) in panes.into_iter().zip(boxes) {
            r.y += top - scroll;
            self.pane(pane, r, [top, top + viewport], task.is_none());
        }
        if self.scroll_limit > 0.0 {
            let length = (viewport * viewport / total).max(15.0);
            let y = top + scroll / self.scroll_limit * (viewport - length);
            self.scene.panel(
                Rect::new(left + width + 5.0, y, 4.0, length),
                2.0,
                Paint::hex(c.muted).fade(0.58),
            );
        }
    }

    fn pane(&mut self, pane: Pane, r: Rect, [top, bottom]: [f32; 2], enabled: bool) {
        let c = self.colors;
        if r.y < bottom && r.bottom() > top {
            let y = r.y.max(top);
            let visible = Rect::new(r.x, y, r.w, r.bottom().min(bottom) - y);
            self.scene.panel(visible, 15.0, Paint::hex(c.surface));
        }
        let heading = Rect::new(r.x + 48.0, r.y + 9.0, r.w - 63.0, 38.0);
        if heading.y >= top && heading.bottom() <= bottom {
            self.scene.icon(pane.icon, r.x + 26.0, heading.cy(), 20.0, c.accent);
            self.scene.label(heading, pane.title, 17.0, c.text, 700, Align::Left);
        }
        let mut y = r.y + 55.0;
        for item in pane.rows {
            let h = item.height();
            let row = Rect::new(r.x + 14.0, y, r.w - 28.0, h - 3.0);
            y += h;
            if row.y < top || row.bottom() > bottom {
                if enabled {
                    let mut visit = |cmd| self.offscreen(Action::Convert(cmd), row, top, bottom);
                    match item {
                        Row::Text(..) => {}
                        Row::Choice(_, _, cmd) | Row::Switch(_, _, cmd) => visit(cmd),
                        Row::Pager(_, _, section) => {
                            visit(Command::Back(section));
                            visit(Command::Browse(section));
                        }
                        Row::LaneWidth { .. } => {
                            visit(Command::Change(Choice::Width));
                            visit(Command::EditWidth);
                        }
                        Row::Actions(items, _) => {
                            for (_, cmd) in items {
                                visit(cmd);
                            }
                        }
                    }
                }
                continue;
            }
            match item {
                Row::Text(text, tone) => {
                    let color = match tone {
                        Tone::Normal => c.text,
                        Tone::Muted => c.muted,
                        Tone::Alert => {
                            if c.bg == LIGHT.bg {
                                0x934500
                            } else {
                                0xffd197
                            }
                        }
                        Tone::Good => {
                            if c.bg == LIGHT.bg {
                                0x006752
                            } else {
                                MINT
                            }
                        }
                    };
                    self.scene
                        .label(row.inset(3.0, 0.0), text, 13.0, color, 500, Align::Left);
                }
                Row::Choice(title, value, command) => {
                    let r = row.inset(0.0, 2.0);
                    self.scene.panel(r, 8.0, Paint::hex(c.raised));
                    let split = (r.w * 0.44).min(153.0);
                    let name = Rect::new(r.x + 10.0, r.y, split - 10.0, r.h);
                    let val = Rect::new(name.right() + 3.0, r.y, r.w - split - 28.0, r.h);
                    self.scene.label(name, title, 13.0, c.muted, 500, Align::Left);
                    self.scene.label(val, value, 13.0, c.text, 650, Align::Right);
                    // Expanding the details shows more rows; every other choice opens a list (D794).
                    let icon = match command {
                        Command::Change(Choice::Advanced) => Icon::Right,
                        _ => Icon::Down,
                    };
                    self.scene.icon(icon, r.right() - 13.0, r.cy(), 13.0, c.muted);
                    if enabled {
                        self.bind(r, Action::Convert(command));
                    }
                }
                Row::Switch(title, on, command) => {
                    let r = row.inset(0.0, 2.0);
                    self.scene.panel(r, 8.0, Paint::hex(c.raised));
                    let name = Rect::new(r.x + 10.0, r.y, r.w - 70.0, r.h);
                    self.scene.label(name, title, 13.0, c.muted, 500, Align::Left);
                    let knob = Rect::new(r.right() - 52.0, r.cy() - 11.0, 40.0, 22.0);
                    let track = if on {
                        Paint::hex(c.accent)
                    } else {
                        Paint::hex(c.surface)
                    };
                    self.scene.panel(knob, 11.0, track);
                    if !on {
                        self.scene.panel(knob, 11.0, Paint::hex(c.muted).fade(0.45).stroke(1.0));
                    }
                    let x = if on { knob.right() - 11.0 } else { knob.x + 11.0 };
                    self.scene
                        .disc(x, knob.cy(), 8.0, Paint::hex(if on { WHITE } else { c.muted }));
                    if enabled {
                        self.bind(r, Action::Convert(command));
                    }
                }
                Row::Pager(title, value, section) => {
                    let r = row.inset(0.0, 2.0);
                    self.scene.panel(r, 8.0, Paint::hex(c.raised));
                    let split = (r.w * 0.44).min(153.0);
                    let name = Rect::new(r.x + 10.0, r.y, split - 10.0, r.h);
                    self.scene.label(name, title, 13.0, c.muted, 500, Align::Left);
                    let next = Rect::new(r.right() - 34.0, r.y + 4.0, 30.0, r.h - 8.0);
                    let back = Rect::new(next.x - 34.0, next.y, 30.0, next.h);
                    let val = Rect::new(name.right() + 3.0, r.y, back.x - name.right() - 9.0, r.h);
                    self.scene.label(val, value, 13.0, c.text, 650, Align::Right);
                    self.symbol(back, Icon::Left, c.muted, Action::Convert(Command::Back(section)));
                    self.symbol(next, Icon::Right, c.muted, Action::Convert(Command::Browse(section)));
                }
                Row::LaneWidth {
                    title,
                    hint,
                    line,
                    marked,
                } => {
                    let r = row.inset(0.0, 2.0);
                    let preset = Rect::new(r.x, r.y, WIDTH_PRESET, r.h);
                    let x = preset.right() + INPUT_GAP;
                    let field = Rect::new(x, r.y, r.right() - x, r.h);
                    self.scene.panel(preset, 8.0, Paint::hex(c.raised));
                    self.scene
                        .label(preset.inset(10.0, 0.0), title, 13.0, c.text, 600, Align::Left);
                    self.scene
                        .icon(Icon::Right, preset.right() - 13.0, preset.cy(), 13.0, c.muted);
                    let fill = if marked {
                        Paint::hex(c.accent).fade(0.24)
                    } else {
                        Paint::hex(c.raised)
                    };
                    self.scene.panel(field, 8.0, fill);
                    let action = Action::Convert(Command::EditWidth);
                    self.input(action, field.inset(INPUT_PAD, 0.0), line, hint, 13.0, 650);
                    if enabled {
                        self.bind(preset, Action::Convert(Command::Change(Choice::Width)));
                        self.bind(field, action);
                    }
                }
                Row::Actions(items, primary) => {
                    let w = (row.w + 6.0) / items.len() as f32;
                    for (i, (label, cmd)) in items.into_iter().enumerate() {
                        let r = Rect::new(row.x + i as f32 * w, row.y + 4.0, w - 6.0, row.h - 8.0);
                        let bright = primary && i == 0 && enabled;
                        self.scene
                            .panel(r, 9.0, Paint::hex(if bright { PINK } else { c.raised }));
                        let color = if bright {
                            INK
                        } else if enabled {
                            c.text
                        } else {
                            c.muted
                        };
                        self.scene
                            .label(r.inset(4.0, 0.0), label, 13.0, color, 650, Align::Center);
                        if enabled {
                            self.bind(r, Action::Convert(cmd));
                        }
                    }
                }
            }
        }
    }
}
