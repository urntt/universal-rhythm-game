//! The panels of settings over the player (D826): Mixer & sync and View options, with the rows of the web player's
//! panels in the same order. Each row is the settings page's own row, so the two places always agree.

mod skins;

use super::*;
use urg_client::choices::{CHOICES, ViewSection};

const EDGE: f32 = 18.0;
const HEAD: f32 = 52.0;
/// Narrow enough to leave the whole ring of a 1280-pixel-wide window in view (D829).
const WIDTH: f32 = 360.0;
const ROW: f32 = 46.0;
const BUTTON: f32 = 40.0;
/// How much the player behind the panel is darkened: enough to set the panel apart, little enough to watch the notes
/// (D829). The web player's panel backdrop uses the same.
const DIM: f64 = 0.2;
/// The rows shrink this far to fit a short window; past that the panel scrolls.
const MIN_SCALE: f32 = 0.8;

/// What a panel shows, top to bottom.
enum Line {
    Section(ViewSection, &'static str),
    Row(Setting, &'static str, &'static str),
    Latency,
    Skin(skins::Item),
    Hint(&'static str, &'static str),
    Button(Icon, &'static str, &'static str, Action),
}

fn lines(popup: Popup, model: &Model) -> Vec<Line> {
    use Line::*;
    use Setting::*;
    match popup {
        Popup::Mixer => {
            let mut lines = vec![
                Row(Music, "音乐", "Music"),
                Row(NormalizeMusic, "响度归一化", "Normalize music"),
                Row(Hits, "打击音", "Hit sounds"),
                Row(Guide, "正解音", "Timing guide"),
                Row(Nightcore, "Nightcore", "Nightcore"),
                if model.settings.nightcore {
                    Row(Pitch, "常规保调", "Keep pitch (normal)")
                } else {
                    Row(Pitch, "保持音高", "Keep pitch")
                },
                Row(CalibrationTarget, "校正方案", "Calibration"),
                Row(Offset, "画面偏移", "Visual offset"),
            ];
            if model.library.active().is_some() {
                lines.insert(1, Row(ChartMusic, "本谱音乐", "Chart music"));
                lines.push(Row(ChartOffset, "本谱画面", "This chart"));
            }
            lines.extend([
                Latency,
                Hint(
                    "画面偏晚时调大偏移。切换方案不更改声音输出。",
                    "Increase the offset if notes appear late. Profiles leave audio routing unchanged.",
                ),
                Button(
                    Icon::Pulse,
                    "音画校准",
                    "Timing calibration",
                    Action::Page(Page::Calibration),
                ),
                Hint(
                    "分组音量以打击音为准，100% 保持原音量。",
                    "Hit groups follow Hit sounds. 100% keeps the original level.",
                ),
            ]);
            lines.extend(
                CHOICES
                    .hit_groups
                    .iter()
                    .map(|item| Row(HitLevel(item.id), &item.zh, &item.en)),
            );
            lines
        }
        Popup::Skins => skins::rows(model),
        Popup::View => {
            let mut rows = Vec::new();
            for (id, title) in model.sections() {
                if let crate::model::SettingsSection::View(section) = id {
                    rows.push(Section(section, title));
                    view_lines(model, section, &mut rows);
                }
            }
            rows
        }
    }
}

/// Full settings shows the same controls, with both playfields and without player-only tools.
pub(super) fn view_settings(model: &Model, section: ViewSection) -> Vec<(Setting, &'static str)> {
    let mut rows = Vec::new();
    view_lines(model, section, &mut rows);
    rows.into_iter()
        .filter_map(|line| match line {
            Line::Row(key, zh, en) if key != Setting::Zoom => Some((key, model.t(zh, en))),
            _ => None,
        })
        .collect()
}

fn view_lines(model: &Model, section: ViewSection, rows: &mut Vec<Line>) {
    use Line::*;
    use Setting::*;
    match section {
        ViewSection::Playback => rows.extend([
            Row(Zoom, "缩放时间轴", "Zoom timeline"),
            Button(Icon::Pulse, "游玩皮肤", "Play skins", Action::Popup(Popup::Skins)),
            Row(Auto, "自动演示", "Auto play"),
            Row(RingSpeed, "圆环流速", "Ring speed"),
            Row(TouchSpeed, "Touch 速度", "Touch speed"),
            Row(NoteSpeed, "下落流速", "Falling speed"),
            Row(AppearRate, "圆环音符出现速度", "Ring note growth"),
            Row(SlideFadeMs, "Slide 淡入偏移", "Slide fade offset"),
        ]),
        ViewSection::Display => {
            rows.extend([
                Row(Hud, "判定和分数", "Judgment and score"),
                Row(Trails, "触摸轨迹", "Touch trails"),
                Row(Effects, "打击特效", "Hit effects"),
                Row(ScreenEffects, "屏幕特效", "Screen effects"),
                Row(Video, "背景视频", "Background video"),
            ]);
            if model.library.active().is_some() {
                rows.push(Row(SkipVideo, "仅此谱面关闭视频", "Skip video for this chart"));
            }
            rows.extend([
                Row(Brightness, "背景亮度", "Background"),
                Row(CoverBlur, "曲绘模糊", "Artwork blur"),
                Row(Wave, "音乐波形", "Waveform"),
                Row(Density, "音符密度", "Note density"),
                Row(Hide, "播放时隐藏控件", "Hide controls during playback"),
                Row(InputMarkers, "实际触点", "Input markers"),
                Row(DoublePause, "双击暂停", "Double-tap to pause"),
            ]);
        }
        ViewSection::Ring => rows.extend([
            Row(RingFlicks, "Flick → 圆环", "Flick → Ring"),
            Row(RingDrags, "Drag → 圆环", "Drag → Ring"),
            Row(RingLanes, "圆环落点", "Ring keys"),
            Row(RingMirror, "圆环镜像", "Ring mirror"),
            Row(RingRotation, "圆环旋转", "Ring rotation"),
            Row(SlideSpacing, "连锁 Slide 箭头", "Chained Slide arrows"),
        ]),
        ViewSection::Mods => rows.extend([
            Row(AllBreak, "全 Break", "All Break"),
            Row(AllEx, "全 EX", "All EX"),
            Row(AllTouch, "全 Touch", "All Touch"),
        ]),
        ViewSection::Grades => rows.extend([
            Row(RingGrade, "圆环判定", "Ring judgments"),
            Row(LineGrade, "下落判定", "Falling judgments"),
            Row(PerfectLabel, "最高判定", "Top ring grade"),
            Row(BreakLabel, "Break 判定", "Break judgment"),
            Row(HoldLabel, "圆环长按判定", "Ring hold labels"),
            Row(NoteFilter, "普通筛选", "Key grades"),
            Row(TouchFilter, "Touch 筛选", "Touch grades"),
            Row(SlideFilter, "Slide 筛选", "Slide grades"),
            Row(BreakFilter, "Break 筛选", "Break grades"),
            Row(FastLate, "普通快慢", "Fast / Late"),
            Row(BreakFastLate, "Break 快慢", "Break Fast / Late"),
            Row(LineFilter, "下落筛选", "Falling grades"),
            Row(OuterDistance, "外圈距离", "Key distance"),
            Row(InnerDistance, "内圈距离", "Touch distance"),
        ]),
        ViewSection::Feedback | ViewSection::Contacts => {}
        ViewSection::Falling => {
            rows.extend([
                Row(LineFade, "下落音符淡化", "Falling note fade"),
                Row(LineIndicator, "判定线颜色", "Line color"),
                Row(LineMirror, "下落镜像", "Falling mirror"),
                Row(LineAspect, "下落画布比例", "Falling aspect ratio"),
                Row(BreakFlick, "下落 Break 转 Flick", "Falling Break to Flick"),
            ]);
            rows.push(Row(TouchLine, "Touch 落到判定线", "Touches on the line"));
            rows.push(Row(SlideStyle, "Slide → 下落", "Slide → Falling"));
            match model.slide_flick_setting() {
                Some(PathFlick) => rows.push(Row(PathFlick, "整条转 Flick", "Replace path")),
                Some(DragFlick) => rows.push(Row(DragFlick, "局部转 Flick", "Replace part")),
                _ => {}
            }
            rows.push(Button(Icon::Keys, "快捷键", "Shortcuts", Action::Shortcuts));
        }
    }
    let active = model.song.as_ref().is_some_and(|s| s.player.view().is_ring());
    let mapped = model.song.as_ref().is_some_and(|s| s.player.view().report().is_some());
    let ring_stats = active || (mapped && model.view_settings().line_feedback.follow_ring == Some(true));
    for ring in [true, false] {
        if ring && section == ViewSection::Feedback && (model.page != Page::Player || ring_stats) {
            rows.extend([
                Row(RingPrimary, "圆环主项", "Primary ring stat"),
                Row(RingSecondary, "圆环副项", "Secondary ring stat"),
                Row(RingCenter, "圆环中央", "Center ring stat"),
            ]);
        }
        for option in &CHOICES.feedback {
            if option.section.unwrap_or(ViewSection::Feedback) != section {
                continue;
            }
            if model.page == Page::Player {
                use urg_library::local::Adjustment::{ShowCombo, ShowProgress, ShowScore};
                let field = match option.id {
                    ShowScore | ShowCombo | ShowProgress => ring_stats,
                    _ => active,
                };
                if ring != field || (!ring && option.mapped_lines_only && !mapped) {
                    continue;
                }
            }
            if let Some([zh, en]) = if ring { &option.ring } else { &option.line } {
                rows.push(Row(Feedback { ring, key: option.id }, zh, en));
                if option.id == urg_library::local::Adjustment::SensorOpacity {
                    rows.push(Row(TouchRadius, "圆环触点半径", "Ring contact radius"));
                    rows.push(Row(AreaFeedback, "圆环触区反馈", "Ring touch feedback"));
                }
                if option.id == urg_library::local::Adjustment::SensorMap {
                    rows.push(Row(SensorStyle, "圆环触区样式", "Ring touch area style"));
                }
            }
        }
    }
    if section == ViewSection::Feedback {
        rows.push(Hint(
            "贴图内的粒子无法单独关闭",
            "Particles painted into an image stay visible",
        ));
    }
}

fn height(line: &Line) -> f32 {
    match line {
        Line::Section(..) => 36.0,
        Line::Row(..) => ROW,
        Line::Latency => 28.0,
        Line::Skin(item) => item.height(),
        // Room for two lines, which the hint takes in English at the panel's width.
        Line::Hint(..) => 48.0,
        Line::Button(..) => BUTTON + 8.0,
    }
}

/// Where the left edge of the open panel is in a window of `size`, so the chart can be drawn beside it (D829).
pub(super) fn popup_left(model: &Model, size: [f32; 2]) -> Option<f32> {
    model.popup.filter(|_| model.page == Page::Player)?;
    let width = WIDTH.min(size[0] - 2.0 * EDGE);
    Some(size[0] - width - EDGE)
}

impl Ui {
    /// Draw the open panel over the player and return its card. A click outside the card, its close button or
    /// Esc closes it; the player keeps playing underneath.
    pub(super) fn popup(&mut self, model: &mut Model, size: [f32; 2]) -> Option<Rect> {
        let popup = model.popup.filter(|_| model.page == Page::Player)?;
        let c = self.colors;
        let lines = lines(popup, model);
        let content: f32 = lines.iter().map(height).sum();
        let width = size[0] - EDGE - popup_left(model, size)?;
        // The original toolbar button also dismisses the panel. Keep it clear even when the panel grows,
        // unless doing so would leave less than two rows on a very short display.
        let bottom = self
            .hits
            .iter()
            .find(|hit| hit.action == Action::Popup(popup))
            .map(|hit| hit.area.y - 8.0)
            .filter(|&edge| edge >= EDGE + HEAD + 12.0 + 2.0 * ROW)
            .unwrap_or(size[1] - EDGE)
            .min(size[1] - EDGE);
        let room = bottom - EDGE - HEAD - 12.0;
        let scale = (room / content).clamp(MIN_SCALE, 1.0);
        let card_h = HEAD + (content * scale).min(room) + 12.0;
        // On the right of the window, as the user chose, so the chart stays in view while it is adjusted (D829).
        let card = Rect::new(
            size[0] - width - EDGE,
            ((size[1] - card_h) * 0.5).min(bottom - card_h).max(EDGE),
            width,
            card_h,
        );
        self.hits.push(Hit {
            area: Rect::new(0.0, 0.0, size[0], size[1]),
            action: Action::Popup(popup),
        });
        // A click on the card itself does nothing but close a list that is open on it.
        self.hits.push(Hit {
            area: card,
            action: Action::CloseMenu,
        });
        // Only the panel's own controls take the keyboard focus while it is open.
        self.stops.clear();
        let own = self.hits.len();
        self.scene.words.retain(|label| {
            let overlap = label.bounds.intersection(card);
            overlap.w == 0.0 || overlap.h == 0.0
        });
        for label in &mut self.scene.words {
            label.color = super::shortcuts::dim(label.color);
        }
        self.scene.panel(
            Rect::new(0.0, 0.0, size[0], size[1]),
            0.0,
            Paint::hex(0x000000).fade(DIM),
        );
        self.scene.panel(card, 16.0, Paint::hex(c.raised));
        self.scene.panel(card, 16.0, Paint::hex(c.muted).fade(0.3).stroke(1.0));
        let title = match popup {
            Popup::Mixer => model.t("音量和同步", "Mixer & sync"),
            Popup::View => model.t("预览选项", "View options"),
            Popup::Skins => skins::title(model),
        };
        let mut heading = Rect::new(card.x + 22.0, card.y, card.w - 80.0, HEAD);
        if popup == Popup::View {
            let field = Rect::new(card.right() - 142.0, card.y + 8.0, 86.0, 36.0);
            heading.w = field.x - heading.x - 5.0;
            self.scene.panel(field, 10.0, Paint::hex(c.surface));
            let area = Rect::new(field.x, field.y, field.w - 17.0, field.h);
            self.scene
                .label(area, model.t("跳到", "Jump to"), 14.0, c.text, 650, Align::Center);
            self.scene
                .icon(Icon::Down, field.right() - 15.0, field.cy(), 14.0, c.muted);
            self.bind(field, Action::Sections);
        }
        self.scene.label(heading, title, 17.0, c.text, 800, Align::Left);
        let close = Rect::new(card.right() - 48.0, card.y + 8.0, 36.0, 36.0);
        self.symbol(close, Icon::Clear, c.text, Action::Popup(popup));
        let rule = Rect::new(card.x, card.y + HEAD, card.w, 1.0);
        self.scene.panel(rule, 0.0, Paint::hex(c.muted).fade(0.25));
        // A window too short for the rows at MIN_SCALE scrolls them under the heading.
        let viewport = Rect::new(card.x, card.y + HEAD + 2.0, card.w, card_h - HEAD - 6.0);
        let limit = (HEAD + 8.0 + content * scale - (viewport.bottom() - card.y)).max(0.0);
        self.scroll_limit = limit;
        let jump = match model.section_jump.take() {
            Some(crate::model::SettingsSection::View(section)) if popup == Popup::View => Some(section),
            _ => None,
        };
        if let Some(section) = jump {
            // Row heights depend on the window size, playfield and Slide mapping currently in use.
            let distance: f32 = lines
                .iter()
                .take_while(|line| !matches!(line, Line::Section(id, _) if *id == section))
                .map(height)
                .sum();
            model.popup_scroll = (distance * scale).min(limit);
        }
        let offset = model.popup_scroll.clamp(0.0, limit);
        let mut focus_at = None;
        let rows = self.hits.len();
        self.scene.clip(Some(viewport));
        let mut y = card.y + HEAD + 8.0 - offset;
        let inner = Rect::new(card.x + 12.0, 0.0, card.w - 24.0, 0.0);
        for line in lines {
            let h = height(&line) * scale;
            let r = Rect::new(inner.x, y, inner.w, h - 4.0);
            match line {
                Line::Section(id, title) => {
                    if Some(id) == jump && self.focus.is_some() {
                        focus_at = Some(self.stops.len());
                    }
                    let label = Rect::new(r.x + 8.0, r.y, r.w - 16.0, r.h);
                    self.scene.label(label, title, 14.0, c.accent, 750, Align::Left);
                }
                Line::Row(setting, zh, en) => self.setting(model, setting, model.t(zh, en), r),
                Line::Skin(item) => self.skin_item(model, item, r),
                Line::Latency => {
                    let label = model.t("预计输出延迟", "Estimated output latency");
                    self.scene.label(r, label, 13.0, c.muted, 550, Align::Left);
                    self.scene
                        .label(r, model.live_latency(), 13.0, c.text, 600, Align::Right);
                }
                Line::Hint(zh, en) => {
                    let lines = wrap(model.t(zh, en), r.w - 8.0);
                    let top = r.cy() - lines.len() as f32 * 8.0;
                    for (index, line) in lines.into_iter().take(2).enumerate() {
                        let text = Rect::new(r.x + 4.0, top + index as f32 * 16.0, r.w - 8.0, 16.0);
                        self.scene.name(text, line, 12.0, c.muted, 500, Align::Left);
                    }
                }
                Line::Button(icon, zh, en, action) => {
                    let button = Rect::new(r.x, r.y + 4.0, r.w, (BUTTON * scale).min(r.h));
                    self.scene.panel(button, 10.0, Paint::hex(c.surface));
                    let words = model.t(zh, en);
                    let half = (words.chars().map(wrap_units).sum::<usize>() as f32 * WRAP_UNIT + 26.0) * 0.5;
                    self.scene.icon(icon, button.cx() - half, button.cy(), 15.0, c.text);
                    let label = Rect::new(button.cx() - half + 14.0, button.y, 2.0 * half, button.h);
                    self.scene.label(label, words, 14.0, c.text, 650, Align::Left);
                    self.bind(button, action);
                }
            }
            y += h;
        }
        self.scene.clip(None);
        self.clip_rows(rows, viewport);
        if let Some(index) = focus_at {
            self.focus = self.stops.get(index).map(|&(action, _)| action);
        }
        if limit > 0.0 {
            let total = viewport.h + limit;
            let h = (viewport.h * viewport.h / total).max(12.0);
            let y = viewport.y + offset / limit * (viewport.h - h);
            let bar = Rect::new(card.right() - 6.0, y, 3.0, h);
            self.scene.panel(bar, 1.5, Paint::hex(c.muted).fade(0.65));
        }
        // A focus left on the page underneath goes; one on the panel's own control, a typed note speed or a row
        // scrolled out of view among them, stays.
        if let Some(focus) = self.focus
            && !self.hits[own..].iter().any(|hit| hit.action == focus)
            && !self.stops.iter().any(|&(action, _)| action == focus)
        {
            self.focus = None;
        }
        Some(card)
    }

    /// Keep the rows scrolled out of `viewport` from taking a click there, and let Tab scroll them into view.
    fn clip_rows(&mut self, from: usize, viewport: Rect) {
        let mut shifts = Vec::new();
        for hit in &mut self.hits[from..] {
            let shown = hit.area.intersection(viewport);
            if shown.h < hit.area.h {
                let shift = if hit.area.y < viewport.y {
                    hit.area.y - viewport.y - 3.0
                } else {
                    hit.area.bottom() - viewport.bottom() + 3.0
                };
                shifts.push((hit.action, shift));
            }
            hit.area = shown;
        }
        let mut rows = self.hits.split_off(from);
        rows.retain(|hit| hit.area.w > 0.0 && hit.area.h > 0.0);
        self.hits.extend(rows);
        for (action, shift) in shifts {
            if let Some(stop) = self.stops.iter_mut().find(|(item, _)| *item == action) {
                stop.1 = shift;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Field, Options};
    use clap::Parser;
    use urg_library::local::Adjustment;

    #[test]
    fn ring_contacts_have_a_jump_target_only_when_there_are_controls() -> anyhow::Result<()> {
        use crate::model::SettingsSection;

        let options = Options::try_parse_from(["urg-player", "--demo", "adx", "--temporary"])?;
        let mut model = Model::new(&options)?;
        let jump = SettingsSection::View(ViewSection::Contacts);
        let available = |model: &Model| model.sections().iter().any(|(id, _)| *id == jump);
        assert!(available(&model));
        let controls = view_settings(&model, ViewSection::Contacts);
        assert!(controls.iter().any(|(key, _)| *key == Setting::SensorStyle));
        assert!(controls.iter().any(|(key, _)| *key == Setting::TouchRadius));
        model.apply(Action::Switch(Field::Lines), false, None)?;
        model.wait_for_layout();
        assert!(!available(&model));
        assert!(view_settings(&model, ViewSection::Contacts).is_empty());
        model.page = Page::Settings;
        assert!(available(&model));
        assert_eq!(view_settings(&model, ViewSection::Contacts), controls);
        Ok(())
    }

    #[test]
    fn only_a_mapped_line_preview_offers_lane_controls_on_the_player() -> anyhow::Result<()> {
        let controls = |model: &Model| {
            view_settings(model, ViewSection::Display)
                .into_iter()
                .filter_map(|(item, _)| match item {
                    Setting::Feedback {
                        ring: false,
                        key: key @ (Adjustment::LaneDividers | Adjustment::LaneHighlight | Adjustment::FollowRing),
                    } => Some(key),
                    _ => None,
                })
                .collect::<Vec<_>>()
        };
        for demo in ["adx", "pez"] {
            let options = Options::try_parse_from(["urg-player", "--demo", demo, "--temporary"])?;
            let mut model = Model::new(&options)?;
            assert!(controls(&model).is_empty());
            model.apply(Action::Switch(Field::Lines), false, None)?;
            model.wait_for_layout();
            assert_eq!(controls(&model).len(), if demo == "adx" { 3 } else { 0 });
            let stats = |model: &Model| {
                view_settings(model, ViewSection::Feedback)
                    .into_iter()
                    .filter_map(|(item, _)| match item {
                        Setting::Feedback {
                            ring,
                            key: Adjustment::ShowScore,
                        } => Some(ring),
                        _ => None,
                    })
                    .collect::<Vec<_>>()
            };
            assert_eq!(stats(&model), [false]);
            model.settings.line_feedback.follow_ring = Some(true);
            assert_eq!(stats(&model), [demo == "adx"]);
            model.page = Page::Settings;
            assert_eq!(stats(&model), [true, false]);
            assert_eq!(
                controls(&model),
                [
                    Adjustment::LaneDividers,
                    Adjustment::LaneHighlight,
                    Adjustment::FollowRing
                ]
            );
        }
        Ok(())
    }
}
