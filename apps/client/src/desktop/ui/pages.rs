//! Desktop preference controls.

use urg_audio::speed::Pitch as PitchMode;

use super::*;
use crate::Language as LanguageCode;
use crate::model::{SettingsSection, Speed};
use urg_client::choices::{CHOICES, OutputGroup};

struct SettingsBlock {
    id: SettingsSection,
    title: &'static str,
    start: f32,
    params: Vec<(Setting, &'static str)>,
}

impl SettingsBlock {
    fn new(model: &Model, id: SettingsSection, title: &'static str, start: f32) -> Self {
        use Setting::*;
        let mut params = match id {
            SettingsSection::General => vec![
                (Language, model.t("语言", "Language")),
                (Theme, model.t("主题", "Theme")),
                (ReduceMotion, model.t("减少界面动效", "Reduce interface motion")),
            ],
            SettingsSection::Audio => vec![
                (Nightcore, "Nightcore"),
                (
                    Pitch,
                    if model.settings.nightcore {
                        model.t("常规保调", "Keep pitch (normal)")
                    } else {
                        model.t("保持音高", "Keep pitch")
                    },
                ),
                (Music, model.t("音乐", "Music")),
                (ChartMusic, model.t("本谱音乐", "Chart music")),
                (NormalizeMusic, model.t("响度归一化", "Normalize music")),
                (Hits, model.t("打击音", "Hit sounds")),
                (Guide, model.t("正解音", "Timing guide")),
                (OutputDevice, model.t("输出设备", "Output device")),
                (CalibrationTarget, model.t("校正方案", "Calibration")),
                (Offset, model.t("画面偏移", "Visual offset")),
                (ChartOffset, model.t("本谱画面", "This chart")),
                (MusicLoading, model.t("音乐加载", "Music loading")),
                (MusicCache, model.t("缓存上限", "Cache limit")),
            ],
            SettingsSection::Graphics => vec![
                (FrameRate, model.t("帧率上限", "Frame limit")),
                (Vsync, model.t("垂直同步", "VSync")),
                (
                    Renderer,
                    if model.profile.live_renderer() {
                        model.t("渲染后端", "Renderer")
                    } else {
                        model.t("启动后端", "Renderer")
                    },
                ),
                (Compatibility, model.t("兼容模式", "Compatibility")),
                (Monitor, model.t("性能监视器", "Performance")),
            ],
            SettingsSection::View(section) => popup::view_settings(model, section),
            SettingsSection::Skins => Vec::new(),
        };
        if id == SettingsSection::Audio {
            params.extend(
                CHOICES
                    .hit_groups
                    .iter()
                    .map(|item| (HitLevel(item.id), model.t(&item.zh, &item.en))),
            );
        }
        if model.library.active().is_none() {
            params.retain(|(setting, _)| !matches!(setting, ChartOffset | ChartMusic));
        }
        Self {
            id,
            title,
            start,
            params,
        }
    }
}

impl Ui {
    pub(super) fn settings(&mut self, model: &mut Model, area: Rect) -> Rect {
        use Setting::*;
        let c = self.colors;
        let wide = area.w >= 900.0;
        let width = (area.w - if wide { 84.0 } else { 32.0 }).min(if wide { 1240.0 } else { 800.0 });
        let left = area.cx() - width * 0.5;
        let y = area.y + if area.h < 400.0 { 4.0 } else { 22.0 };
        let sections = model.sections();
        // A fixed index fits beside two 360 px columns. Fall back to the header list when the index
        // would itself need scrolling. Keep every shortcut out of the area reserved for notices.
        let sidebar = width >= 940.0 && area.bottom() - y - 67.0 >= 38.0 * sections.len() as f32;
        let compact = width < 366.0;
        let widths = if compact {
            [60.0, 56.0, 82.0, 72.0]
        } else {
            [90.0, 72.0, 96.0, 80.0]
        };
        let gap = if compact { 6.0 } else { 8.0 };
        let links = [
            (
                Action::Sections,
                model.t("跳到", if compact { "Jump" } else { "Jump to" }),
            ),
            (Action::Page(Page::Diagnostics), model.t("日志", "Logs")),
            (Action::Page(Page::Calibration), model.t("音画校准", "Calibrate")),
            (Action::Page(Page::Backups), model.t("备份", "Backups")),
        ];
        let first = usize::from(sidebar);
        let tools = widths[first..].iter().sum::<f32>() + (3 - first) as f32 * gap;
        let narrow = width < tools + 320.0;
        let tools_y = if narrow { y + 43.0 } else { y + 2.0 };
        let heading = Rect::new(left, y, if narrow { width } else { width - tools - gap }, 42.0);
        self.scene.label(
            Rect {
                w: heading.w.min(115.0),
                ..heading
            },
            if model.profile.safe_mode() {
                model.t("安全模式", "Safe mode")
            } else {
                model.t("设置", "Settings")
            },
            if width < 320.0 || model.profile.safe_mode() {
                19.0
            } else {
                24.0
            },
            c.text,
            800,
            Align::Left,
        );
        let mut x = left + width - tools;
        for i in first..links.len() {
            let (action, label) = links[i];
            let field = Rect::new(x, tools_y, widths[i], 38.0);
            self.scene.panel(field, 10.0, Paint::hex(c.raised));
            let mut text = field;
            if action == Action::Sections {
                text.w -= 16.0;
                self.scene
                    .icon(Icon::Down, field.right() - 12.0, field.cy(), 13.0, c.muted);
            }
            self.scene.label(
                text,
                label,
                if compact { 13.0 } else { 14.0 },
                c.text,
                650,
                Align::Center,
            );
            self.bind(field, action);
            x += widths[i] + gap;
        }
        {
            let status = model.profile.status(model.settings.language);
            self.scene.label(
                Rect::new(left + 115.0, y + 2.0, 110.0, 42.0),
                status,
                12.0,
                if model.profile.issue().is_some() {
                    c.accent
                } else {
                    c.muted
                },
                550,
                Align::Left,
            );
        }
        if heading.w >= 380.0 {
            let mut status = model.sound_status();
            if let Some(song) = &model.song
                && width >= 880.0
            {
                status = format!("{}   ·   {status}", song.level());
            }
            self.scene.label(
                Rect::new(left + 226.0, y, heading.w - 232.0, 42.0),
                status,
                12.0,
                c.muted,
                500,
                Align::Right,
            );
        }
        let top = tools_y + 51.0;
        let available = area.bottom() - top - 14.0;
        let inset = if sidebar { 206.0 } else { 0.0 };
        let content = width - inset;
        let columns = if content >= 1120.0 {
            3
        } else if content >= 738.0 {
            2
        } else {
            1
        };
        let w = (content + 18.0) / columns as f32 - 18.0;
        let tight = available < 155.0;
        let h = if tight { 44.0 } else { 52.0 };
        let title_h = if tight { 22.0 } else { 36.0 };
        let mut length = 0.0;
        let mut blocks = Vec::new();
        for (id, title) in sections {
            let block = SettingsBlock::new(model, id, title, length);
            let rows = block.params.len().max(1).div_ceil(columns);
            length += title_h + h * rows as f32 + 12.0;
            blocks.push(block);
        }
        self.scroll_limit = (length - available - 12.0).max(0.0);
        let jump = model.section_jump.take();
        let previous = self.settings_anchor.filter(|&(_, at)| at == model.settings_scroll);
        let target = jump.or(previous.map(|(id, _)| id));
        let anchor = blocks.iter().find(|b| Some(b.id) == target);
        if let Some(block) = anchor {
            model.settings_scroll = block.start;
            if jump.is_some() && self.focus.is_some() {
                self.focus = Some(
                    block
                        .params
                        .first()
                        .map_or(Action::Popup(Popup::Skins), |&(key, _)| Action::Adjust(key)),
                );
            }
        }
        model.settings_scroll = model.settings_scroll.clamp(0.0, self.scroll_limit);
        self.settings_anchor = anchor.map(|b| (b.id, model.settings_scroll));
        // Keep cache size and music loading together when keyboard focus or a resize moves either row.
        if matches!(self.focus, Some(Action::Adjust(MusicLoading | MusicCache)))
            && let Some(audio) = blocks.iter().find(|b| b.id == SettingsSection::Audio)
            && let Some(index) = audio.params.iter().position(|(key, _)| *key == MusicLoading)
        {
            let first = audio.start + title_h + (index / columns) as f32 * h;
            let end = audio.start + title_h + ((index + 1) / columns + 1) as f32 * h;
            if end - first <= available {
                model.settings_scroll = model.settings_scroll.clamp(end - available, first);
            }
        }
        if sidebar {
            let active = if anchor.is_some() {
                anchor
            } else if model.settings_scroll >= self.scroll_limit {
                blocks.last()
            } else {
                blocks
                    .iter()
                    .rev()
                    .find(|block| block.start <= model.settings_scroll + 1.0)
            };
            let step = (available / blocks.len() as f32).min(45.0);
            for (index, block) in blocks.iter().enumerate() {
                let r = Rect::new(left, top + step * index as f32, inset - 24.0, step - 3.0);
                let current = active.is_some_and(|b| b.id == block.id);
                if current {
                    self.scene.panel(r, 11.0, Paint::hex(c.accent).fade(0.12));
                }
                let text = Rect::new(r.x + 13.0, r.y, r.w - 20.0, r.h);
                let color = if current { c.accent } else { c.text };
                self.scene.label(
                    text,
                    block.title,
                    14.0,
                    color,
                    if current { 700 } else { 550 },
                    Align::Left,
                );
                self.bind(r, Action::JumpTo(block.id));
            }
        }
        for block in &blocks {
            let start = top + block.start - model.settings_scroll;
            let label = Rect::new(left + inset, start, content, title_h);
            if label.y >= top - 0.1 && label.bottom() <= area.bottom() - 6.0 {
                self.scene.label(
                    label,
                    block.title,
                    if tight { 14.0 } else { 16.0 },
                    c.accent,
                    750,
                    Align::Left,
                );
            }
            let params = &block.params;
            for index in 0..params.len().max(1) {
                let x = left + inset + (index % columns) as f32 * (w + 18.0);
                let yy = start + title_h + (index / columns) as f32 * h;
                let r = Rect::new(x, yy, w, (h - 6.0).max(36.0));
                let visible = r.y >= top - 0.1 && r.bottom() <= area.bottom() - 6.0;
                let Some(&(setting, title)) = params.get(index) else {
                    let action = Action::Popup(Popup::Skins);
                    if visible {
                        self.scene.panel(r, 10.0, Paint::hex(c.raised));
                        self.scene
                            .label(r, model.t("游玩皮肤", "Play skins"), 14.0, c.text, 650, Align::Center);
                        self.bind(r, action);
                    } else {
                        self.offscreen(action, r, top, area.bottom() - 6.0);
                    }
                    continue;
                };
                if visible {
                    self.setting(model, setting, title, r);
                } else {
                    self.offscreen(Action::Adjust(setting), r, top, area.bottom() - 6.0);
                    if model.local_scope(setting).is_some() {
                        self.offscreen(Action::Scope(setting), r, top, area.bottom() - 6.0);
                    }
                    if setting == ChartOffset {
                        self.offscreen(Action::ResetChartOffset, r, top, area.bottom() - 6.0);
                    } else if setting == ChartMusic {
                        self.offscreen(Action::ResetChartMusic, r, top, area.bottom() - 6.0);
                    } else if setting == Offset && model.settings.outputs.current().is_some() {
                        self.offscreen(Action::ResetOutputOffset, r, top, area.bottom() - 6.0);
                    }
                }
            }
        }
        if self.scroll_limit > 0.0 {
            let height = (available * available / (available + self.scroll_limit)).max(14.0);
            let thumb = top + model.settings_scroll / self.scroll_limit * (available - height);
            self.scene.panel(
                Rect::new(left + width + 6.0, thumb, 4.0, height),
                2.0,
                Paint::hex(c.muted).fade(0.6),
            );
        }
        heading
    }

    pub(super) fn scope_button(&mut self, model: &Model, key: Setting, local: bool, area: Rect) {
        let c = self.colors;
        let name = if local {
            model.t("仅此谱面", "This chart")
        } else {
            model.t("跟随全局", "Global")
        };
        let color = if local { c.accent } else { c.muted };
        let pill = area.inset(0.0, ((area.h - 20.0) * 0.5).max(0.0));
        self.scene.panel(pill, 8.0, Paint::hex(color).fade(0.12));
        self.scene.label(area, name, 11.0, color, 650, Align::Center);
        self.bind(area, Action::Scope(key));
    }

    pub(super) fn switch_knob(&mut self, knob: Rect, action: Action, on: bool) {
        let c = self.colors;
        let track = if on { Paint::hex(c.accent) } else { Paint::hex(c.raised) };
        self.scene.panel(knob, 12.0, track);
        if !on {
            self.scene.panel(knob, 12.0, Paint::hex(c.muted).fade(0.45).stroke(1.0));
        }
        let progress = self.feedback.switch(action, on);
        let x = knob.x + 12.0 + (knob.w - 24.0) * progress;
        self.scene
            .disc(x, knob.cy(), 9.0, Paint::hex(if on { WHITE } else { c.muted }));
    }

    pub(super) fn setting(&mut self, model: &Model, key: Setting, name: &str, r: Rect) {
        use Setting::*;
        let c = self.colors;
        let s = &model.settings;
        let number = |v: f32| (format!("{:.0}%", v * 100.0), Some(v));
        let share = |stepper: urg_client::choices::Stepper, value: f64| {
            ((value - stepper.min) / (stepper.max - stepper.min)).clamp(0.0, 1.0) as f32
        };
        let toggle = |v: bool| {
            (
                if v { model.t("开", "On") } else { model.t("关", "Off") }.to_string(),
                None,
            )
        };
        let layer = |enabled: bool| {
            if enabled && s.compatibility {
                (model.t("开 · 已暂停", "On · paused").to_owned(), None)
            } else {
                toggle(enabled)
            }
        };
        let preview = |key| self.chart_drag.filter(|(setting, _)| *setting == key).map(|(_, f)| f);
        let chart_ms = preview(ChartOffset).map_or_else(|| model.library.chart_offset(), crate::model::offset_at);
        let chart_music = preview(ChartMusic).map_or_else(|| model.chart_music(), crate::model::music_offset_at);
        let mut duration_label = None;
        let (value, slider) = match key {
            Language => (
                if s.language == LanguageCode::Chinese {
                    "简体中文"
                } else {
                    "English"
                }
                .to_owned(),
                None,
            ),
            Theme => (
                if s.light {
                    model.t("浅色", "Light")
                } else {
                    model.t("深色", "Dark")
                }
                .to_owned(),
                None,
            ),
            Auto => toggle(s.auto),
            NoteSpeed | RingSpeed | TouchSpeed | AppearRate | SlideFadeMs => {
                let which = match key {
                    RingSpeed => Speed::Ring,
                    TouchSpeed => Speed::Touch,
                    AppearRate => Speed::Growth,
                    SlideFadeMs => Speed::SlideFade,
                    _ => Speed::Lines,
                };
                let value = model.shown_speed(which);
                (which.label(value), Some(share(which.stepper(), value)))
            }
            Nightcore => toggle(s.nightcore),
            Pitch => toggle(s.controls.pitch == PitchMode::Keep),
            Music => number(s.controls.music),
            NormalizeMusic => toggle(model.normalizes_music()),
            ChartMusic => (
                format!("{chart_music:+}%"),
                Some((f32::from(chart_music) + 100.0) / 200.0),
            ),
            Hits => number(s.controls.hits),
            HitLevel(group) => {
                let level = model.view_settings().hit_levels.get(group).unwrap_or(100);
                (
                    format!("{level}%"),
                    Some(f32::from(level) / f32::from(urg_library::local::HitLevels::MAX)),
                )
            }
            Guide => number(s.controls.guide),
            OutputDevice => (model.output_label().to_owned(), None),
            MusicLoading => (model.loading_label().to_owned(), None),
            MusicCache => (format!("{} MiB", s.music_loading.cache_mib), None),
            CalibrationTarget => (model.output_group_name().to_owned(), None),
            Offset | ChartOffset => {
                let ms = if key == Offset { s.output_offset_ms() } else { chart_ms };
                let limit = CHOICES.offset_limit_ms;
                (format!("{ms:+} ms"), Some((ms + limit) as f32 / (2 * limit) as f32))
            }
            FrameRate if s.fps == 0 => (model.t("不限", "Unlimited").to_owned(), None),
            FrameRate => (format!("{} FPS", s.fps), None),
            Vsync => (model.sync_label(), None),
            Renderer => {
                let label = s.renderer.label(s.language);
                let value = match model.graphics.current() {
                    Some(api) if !model.backend.is_empty() && api != s.renderer => {
                        format!("{label} → {}", api.label(s.language))
                    }
                    _ => label.to_owned(),
                };
                (value, None)
            }
            Compatibility => toggle(s.compatibility),
            Monitor => toggle(s.monitor),
            Effects => layer(s.layers.effects),
            ScreenEffects => layer(s.screen_effects_enabled()),
            Trails => layer(s.layers.contacts),
            Hud => toggle(s.hud),
            Video => layer(s.video),
            SkipVideo => toggle(model.library.overrides().skip_video.unwrap_or(false)),
            Brightness => number((model.view_settings().brightness / 100.0) as f32),
            OuterDistance => number(f32::from(model.view_settings().outer_distance) / 100.0),
            InnerDistance => number(f32::from(model.view_settings().inner_distance) / 100.0),
            Feedback { ring, key } => {
                use urg_library::local::Adjustment;

                let view = model.view_settings();
                let settings = if ring { view.ring_feedback } else { view.line_feedback };
                let percent = settings.get(key).unwrap_or(key.initial());
                if key.is_switch() {
                    toggle(percent != 0)
                } else {
                    let (min, max) = key.range();
                    let duration = match key {
                        Adjustment::GradeDuration => Some(urg_client::grades::LABEL_SECONDS),
                        Adjustment::HitDuration
                            if model.song.as_ref().is_some_and(|s| s.player.view().is_ring() == ring) =>
                        {
                            Some(urg_client::stage::Stage::original_impact(
                                model.skins.ready().as_deref(),
                                ring,
                            ))
                        }
                        _ => None,
                    };
                    duration_label = duration.map(|seconds| {
                        let millis = (seconds * settings.factor(key) * 1000.0).round() as u32;
                        format!("{millis} ms")
                    });
                    (
                        format!("{}%", f32::from(percent) / f32::from(key.units_per_percent())),
                        Some(f32::from(percent - min) / f32::from(max - min)),
                    )
                }
            }
            Wave => toggle(s.wave),
            Density => toggle(s.density),
            RingFlicks | RingDrags | RingLanes | RingMirror | RingRotation | SlideSpacing | SlideStyle | PathFlick
            | DragFlick | RingGrade | LineGrade | PerfectLabel | BreakLabel | HoldLabel | NoteFilter | TouchFilter
            | SlideFilter | BreakFilter | FastLate | BreakFastLate | LineFilter | RingPrimary | RingSecondary
            | RingCenter | LineFade | LineIndicator | LineMirror | LineAspect | CoverBlur | TouchRadius
            | AreaFeedback | SensorStyle => {
                let selected = model
                    .menu_choices(Action::Adjust(key))
                    .and_then(|(names, index)| names.into_iter().nth(index?));
                (selected.unwrap_or_default(), None)
            }
            TouchLine => toggle(model.view_settings().touch_line),
            BreakFlick => toggle(model.view_settings().break_flick),
            AllBreak => toggle(model.view_settings().all_break),
            AllEx => toggle(model.view_settings().all_ex),
            AllTouch => toggle(model.view_settings().all_touch),
            Hide => toggle(s.hide),
            InputMarkers => toggle(s.input_markers),
            DoublePause => toggle(s.double_pause),
            ReduceMotion => toggle(s.reduce_motion),
            Zoom => (format!("{}×", model.zoom), None),
        };
        let switch = match key {
            Auto => Some(s.auto),
            Nightcore => Some(s.nightcore),
            Pitch => Some(s.controls.pitch == PitchMode::Keep),
            NormalizeMusic => Some(model.normalizes_music()),
            Compatibility => Some(s.compatibility),
            Monitor => Some(s.monitor),
            Effects => Some(s.layers.effects),
            ScreenEffects => Some(s.screen_effects_enabled()),
            Trails => Some(s.layers.contacts),
            Hud => Some(s.hud),
            Video => Some(s.video),
            SkipVideo => Some(model.library.overrides().skip_video.unwrap_or(false)),
            Wave => Some(s.wave),
            Density => Some(s.density),
            TouchLine => Some(model.view_settings().touch_line),
            BreakFlick => Some(model.view_settings().break_flick),
            AllBreak => Some(model.view_settings().all_break),
            AllEx => Some(model.view_settings().all_ex),
            AllTouch => Some(model.view_settings().all_touch),
            Feedback { ring, key } if key.is_switch() => {
                let view = model.view_settings();
                let settings = if ring { view.ring_feedback } else { view.line_feedback };
                Some(settings.get(key).unwrap_or(key.initial()) != 0)
            }
            Hide => Some(s.hide),
            InputMarkers => Some(s.input_markers),
            DoublePause => Some(s.double_pause),
            ReduceMotion => Some(s.reduce_motion),
            _ => None,
        };
        self.scene.panel(r, 10.0, Paint::hex(c.surface));
        // A switch takes little room, so its name can run up to it rather than stop where a slider would start.
        let title_width = if slider.is_none() && switch.is_some() {
            (r.w - 14.0 - 70.0).max(115.0)
        } else {
            115.0
        };
        let title = Rect::new(r.x + 14.0, r.y, title_width, r.h);
        let output = key == Offset && s.outputs.group != OutputGroup::Global;
        let detail = if key == MusicLoading {
            model.loading_status()
        } else if key == MusicCache {
            model
                .song
                .as_ref()
                .and_then(|song| song.audio.as_ref()?.decoded_bytes())
                .map(|bytes| format!("{} ≈{}", model.t("整曲", "Full"), super::player::storage(bytes as u64)))
        } else if key == ChartMusic {
            let level = model.music_volume(chart_music);
            Some(format!("{} {:.0}%", model.t("合计", "Total"), level * 100.0))
        } else if key == ChartOffset {
            Some(format!(
                "{} {:+} ms",
                model.t("合计", "Total"),
                model.visual_for_chart(chart_ms)
            ))
        } else if output {
            Some(if s.outputs.current().is_some() {
                model.t("独立校正", "Override").to_owned()
            } else {
                model.t("沿用全局", "From global").to_owned()
            })
        } else {
            None
        };
        let resettable = detail.is_some();
        let scope = model.local_scope(key);
        if scope.is_some() {
            self.scene
                .label(Rect { h: r.h * 0.5, ..title }, name, 13.0, c.text, 550, Align::Left);
        } else if let Some(detail) = detail {
            self.scene
                .label(Rect { h: r.h * 0.5, ..title }, name, 14.0, c.text, 550, Align::Left);
            self.scene.label(
                Rect {
                    y: r.cy(),
                    h: r.h * 0.5,
                    ..title
                },
                detail,
                11.0,
                c.muted,
                500,
                Align::Left,
            );
        } else {
            self.scene.label(title, name, 14.0, c.text, 550, Align::Left);
        }
        let action = Action::Adjust(key);
        if let Some(progress) = slider {
            let left = if resettable && r.w < 340.0 { 109.0 } else { 126.0 };
            let right = if resettable { 110.0 } else { 82.0 };
            let rect = Rect::new(r.x + left, r.y, r.w - left - right, r.h);
            let label = Rect::new(rect.right() + 6.0, r.y, 62.0, r.h);
            // A note speed's value can also be typed (D813).
            let speed = match key {
                RingSpeed => Some(Speed::Ring),
                TouchSpeed => Some(Speed::Touch),
                AppearRate => Some(Speed::Growth),
                SlideFadeMs => Some(Speed::SlideFade),
                NoteSpeed => Some(Speed::Lines),
                _ => None,
            };
            match (speed, &model.speed_edit) {
                (Some(which), Some(edit)) if edit.which == which && !edit.popup => {
                    let field = Rect::new(label.x, r.cy() - 13.0, label.w, 26.0);
                    self.scene.panel(field, 6.0, Paint::hex(c.raised));
                    let line = edit.editor.display(&edit.text, 8);
                    let left = if which == Speed::Lines {
                        let mark = Rect::new(field.x + 5.0, field.y, 10.0, field.h);
                        self.scene.label(mark, "×", 13.0, c.muted, 500, Align::Left);
                        16.0
                    } else {
                        6.0
                    };
                    let typed = Rect::new(field.x + left, field.y, field.w - left - 4.0, field.h);
                    self.input(Action::EditSpeed(which), typed, line, "", 13.0, 500);
                    self.bind(field, Action::EditSpeed(which));
                }
                (Some(which), _) => {
                    self.scene.label(label, value, 13.0, c.text, 500, Align::Right);
                    self.bind(label, Action::EditSpeed(which));
                }
                _ => {
                    if let Some(duration) = duration_label {
                        let half = Rect {
                            h: label.h * 0.5,
                            ..label
                        };
                        self.scene.label(half, value, 13.0, c.text, 500, Align::Right);
                        self.scene.label(
                            Rect { y: label.cy(), ..half },
                            duration,
                            11.0,
                            c.muted,
                            500,
                            Align::Right,
                        );
                    } else {
                        self.scene.label(label, value, 13.0, c.text, 500, Align::Right);
                    }
                }
            }
            let x = rect.x + rect.w * progress;
            self.scene
                .line((rect.x, r.cy()), (rect.right(), r.cy()), 4.0, Paint::hex(c.raised));
            self.scene
                .line((rect.x, r.cy()), (x, r.cy()), 4.0, Paint::hex(c.accent));
            self.scene.disc(x, r.cy(), 6.0, Paint::hex(c.accent));
            self.bind(rect, action);
            if matches!(key, ChartMusic | ChartOffset) || output && s.outputs.current().is_some() {
                let reset = Rect::new(r.right() - 38.0, r.y, 36.0, r.h);
                let action = match key {
                    ChartMusic => Action::ResetChartMusic,
                    ChartOffset => Action::ResetChartOffset,
                    _ => Action::ResetOutputOffset,
                };
                self.symbol(reset, Icon::Clear, c.muted, action);
            }
        } else if let Some(on) = switch {
            // A setting that is on or off is a switch (D794). A layer the compatibility mode pauses says so.
            let knob = Rect::new(r.right() - 58.0, r.cy() - 12.0, 44.0, 24.0);
            if on && s.compatibility && matches!(key, Effects | ScreenEffects | Trails | Video) {
                let note = Rect::new(r.x + 124.0, r.y, knob.x - r.x - 134.0, r.h);
                self.scene
                    .name(note, model.t("已暂停", "Paused"), 12.0, c.muted, 550, Align::Right);
            }
            if on
                && key == NormalizeMusic
                && let Some(song) = &model.song
            {
                use crate::song::MusicLevel;
                let note = Rect::new(r.x + 112.0, r.y, knob.x - r.x - 122.0, r.h);
                let state = match song.music_level() {
                    MusicLevel::Analyzing => model.t("测量中", "Measuring").to_owned(),
                    MusicLevel::Unavailable => model.t("沿用原音量", "Original").to_owned(),
                    MusicLevel::OnPause => model.t("暂停后应用", "On pause").to_owned(),
                    MusicLevel::Ready(level) => {
                        let raw = crate::model::adjusted_music(s.controls.music, chart_music);
                        let db = if raw > 0.0 {
                            20.0 * (model.music_volume(chart_music) / raw).log10()
                        } else {
                            0.0
                        };
                        if note.w < 125.0 {
                            format!("{db:+.1} dB")
                        } else {
                            format!("{:.1} LUFS  {db:+.1} dB", level.integrated_lufs())
                        }
                    }
                };
                self.scene.name(note, state, 12.0, c.muted, 550, Align::Right);
            }
            self.switch_knob(knob, action, on);
            let area = if scope.is_some() {
                Rect::new(r.x + 112.0, r.y, r.w - 112.0, r.h)
            } else {
                r
            };
            self.bind(area, action);
        } else {
            let value_box = if scope.is_some() || matches!(key, OutputDevice | MusicLoading | MusicCache) {
                Rect::new(r.x + 124.0, r.y, r.w - 159.0, r.h)
            } else {
                r.inset(35.0, 0.0)
            };
            self.scene.name(value_box, value, 14.0, c.accent, 650, Align::Right);
            // The output device opens a page of its own; the others open a list.
            let icon = if key == OutputDevice { Icon::Right } else { Icon::Down };
            self.scene.icon(icon, r.right() - 18.0, r.cy(), 13.0, c.muted);
            self.bind(
                if scope.is_some() {
                    Rect::new(r.x + 112.0, r.y, r.w - 112.0, r.h)
                } else {
                    r
                },
                action,
            );
        }
        if let Some(local) = scope {
            self.scope_button(model, key, local, Rect::new(title.x, r.cy(), 88.0, r.h * 0.5));
        }
    }
}
