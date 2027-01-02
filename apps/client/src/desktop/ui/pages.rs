//! Desktop preference controls.

use urg_audio::speed::Pitch as PitchMode;

use super::*;
use crate::Language as LanguageCode;
use crate::model::Speed;
use urg_client::choices::{CHOICES, OutputGroup};

impl Ui {
    pub(super) fn settings(&mut self, model: &mut Model, area: Rect) -> Rect {
        use Setting::*;
        let c = self.colors;
        let wide = area.w >= 900.0;
        let width = (area.w - if wide { 84.0 } else { 32.0 }).min(if wide { 1120.0 } else { 680.0 });
        let left = area.cx() - width * 0.5;
        let y = area.y + if area.h < 400.0 { 4.0 } else { 22.0 };
        // Keep the shortcut buttons on a separate line when a short notice
        // (e.g. the safe mode reminder) would otherwise cover them.
        let narrow = width < 580.0;
        let tools_y = if narrow { y + 43.0 } else { y + 2.0 };
        let heading = Rect::new(left, y, if narrow { width } else { width - 270.0 }, 42.0);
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
        let logs = Rect::new(left + width - 264.0, tools_y, 72.0, 38.0);
        self.scene.panel(logs, 10.0, Paint::hex(c.raised));
        self.scene
            .label(logs, model.t("日志", "Logs"), 14.0, c.text, 650, Align::Center);
        self.bind(logs, Action::Page(Page::Diagnostics));
        let calibration = Rect::new(left + width - 184.0, tools_y, 96.0, 38.0);
        self.scene.panel(calibration, 10.0, Paint::hex(c.raised));
        self.scene.label(
            calibration,
            model.t("音画校准", "Calibrate"),
            14.0,
            c.text,
            650,
            Align::Center,
        );
        self.bind(calibration, Action::Page(Page::Calibration));
        let backup = Rect::new(left + width - 80.0, tools_y, 80.0, 38.0);
        self.scene.panel(backup, 10.0, Paint::hex(c.raised));
        self.scene
            .label(backup, model.t("备份", "Backups"), 14.0, c.text, 650, Align::Center);
        self.bind(backup, Action::Page(Page::Backups));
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
        if width >= 660.0 {
            let mut status = model.sound_status();
            if let Some(song) = &model.song
                && width >= 880.0
            {
                status = format!("{}   ·   {status}", song.level());
            }
            self.scene.label(
                Rect::new(left + 226.0, y, width - 502.0, 42.0),
                status,
                12.0,
                c.muted,
                500,
                Align::Right,
            );
        }
        let top = tools_y + 51.0;
        let available = area.bottom() - top - 14.0;
        let mut params = vec![
            (Language, model.t("语言", "Language")),
            (Theme, model.t("主题", "Theme")),
            (Auto, model.t("自动演示", "Auto play")),
            (RingSpeed, model.t("圆环流速", "Ring speed")),
            (TouchSpeed, model.t("Touch 速度", "Touch speed")),
            (NoteSpeed, model.t("下落流速", "Falling speed")),
            (Pitch, model.t("保持音高", "Keep pitch")),
            (Music, model.t("音乐", "Music")),
            (Hits, model.t("打击音", "Hit sounds")),
            (Guide, model.t("正解音", "Timing guide")),
            (OutputDevice, model.t("输出设备", "Output device")),
            (CalibrationTarget, model.t("校正方案", "Calibration")),
            (Offset, model.t("画面偏移", "Visual offset")),
            (ChartOffset, model.t("本谱画面", "This chart")),
            (MusicLoading, model.t("音乐加载", "Music loading")),
            (MusicCache, model.t("缓存上限", "Cache limit")),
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
            (Effects, model.t("打击特效", "Hit effects")),
            (ScreenEffects, model.t("屏幕特效", "Screen effects")),
            (Trails, model.t("触摸轨迹", "Touch trails")),
            (Hud, model.t("判定和分数", "Judgment and score")),
            (Video, model.t("背景视频", "Background video")),
            (Brightness, model.t("背景亮度", "Background")),
            (Wave, model.t("音乐波形", "Waveform")),
            (Density, model.t("音符密度", "Note density")),
            (Hide, model.t("播放时隐藏控件", "Hide controls during playback")),
            (ReduceMotion, model.t("减少界面动效", "Reduce interface motion")),
            (RingFlicks, model.menu_title(Action::Adjust(RingFlicks))),
            (RingDrags, model.menu_title(Action::Adjust(RingDrags))),
            (RingLanes, model.menu_title(Action::Adjust(RingLanes))),
            (RingRotation, model.menu_title(Action::Adjust(RingRotation))),
            (RingMirror, model.menu_title(Action::Adjust(RingMirror))),
            (AllBreak, model.t("全 Break", "All Break")),
            (AllEx, model.t("全 EX", "All EX")),
            (AllTouch, model.t("全 Touch", "All Touch")),
            (BreakFlick, model.t("下落 Break 转 Flick", "Falling Break to Flick")),
            (RingGrade, model.menu_title(Action::Adjust(RingGrade))),
            (LineGrade, model.menu_title(Action::Adjust(LineGrade))),
            (PerfectLabel, model.menu_title(Action::Adjust(PerfectLabel))),
            (BreakLabel, model.menu_title(Action::Adjust(BreakLabel))),
            (HoldLabel, model.menu_title(Action::Adjust(HoldLabel))),
            (NoteFilter, model.menu_title(Action::Adjust(NoteFilter))),
            (TouchFilter, model.menu_title(Action::Adjust(TouchFilter))),
            (SlideFilter, model.menu_title(Action::Adjust(SlideFilter))),
            (BreakFilter, model.menu_title(Action::Adjust(BreakFilter))),
            (FastLate, model.menu_title(Action::Adjust(FastLate))),
            (BreakFastLate, model.menu_title(Action::Adjust(BreakFastLate))),
            (LineFilter, model.menu_title(Action::Adjust(LineFilter))),
            (LineFade, model.menu_title(Action::Adjust(LineFade))),
            (LineMirror, model.menu_title(Action::Adjust(LineMirror))),
            (OuterDistance, model.t("外圈距离", "Key distance")),
            (InnerDistance, model.t("内圈距离", "Touch distance")),
        ];
        for ring in [true, false] {
            for option in &CHOICES.feedback {
                let [zh, en] = if ring { &option.ring } else { &option.line };
                params.push((Feedback { ring, key: option.id }, model.t(zh, en)));
            }
        }
        params.push((TouchLine, model.t("Touch 落到判定线", "Touches on the line")));
        params.push((SlideStyle, model.menu_title(Action::Adjust(SlideStyle))));
        if let Some(key) = model.slide_flick_setting() {
            params.push((key, model.menu_title(Action::Adjust(key))));
        }
        if model.library.active().is_none() {
            params.retain(|(setting, _)| *setting != ChartOffset);
        }
        // Allow 360 pixels per column, the width of the same controls in a quick panel.
        let columns = if width >= 1120.0 {
            3
        } else if wide {
            2
        } else {
            1
        };
        let controls = params.len() + usize::from(model.song.is_some());
        let rows = controls.div_ceil(columns);
        let h = (available / rows as f32).clamp(if wide { 40.0 } else { 44.0 }, 70.0);
        self.scroll_limit = (h * rows as f32 - available).max(0.0);
        model.settings_scroll = model.settings_scroll.clamp(0.0, self.scroll_limit);
        // Changing column count can leave just the cache control visible at the top. Keep its
        // loading policy beside it when focus moves to either half of this pair, including on resize.
        if matches!(self.focus, Some(Action::Adjust(MusicLoading | MusicCache)))
            && let Some(index) = params.iter().position(|(key, _)| *key == MusicLoading)
            && index % rows + 1 < rows
            && 2.0 * h <= available
        {
            let start = (index % rows) as f32 * h;
            model.settings_scroll = model.settings_scroll.clamp(start + 2.0 * h - available, start);
        }
        let w = (width + 20.0) / columns as f32 - 20.0;
        for index in 0..controls {
            let x = left + (index / rows) as f32 * (w + 20.0);
            let yy = top + (index % rows) as f32 * h - model.settings_scroll;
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
                } else if setting == Offset && model.settings.outputs.current().is_some() {
                    self.offscreen(Action::ResetOutputOffset, r, top, area.bottom() - 6.0);
                }
            }
        }
        if self.scroll_limit > 0.0 {
            let height = (available * available / (h * rows as f32)).max(14.0);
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
        let chart_ms = self
            .chart_drag
            .map_or_else(|| model.library.chart_offset(), crate::model::offset_at);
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
            NoteSpeed | RingSpeed | TouchSpeed => {
                let which = match key {
                    RingSpeed => Speed::Ring,
                    TouchSpeed => Speed::Touch,
                    _ => Speed::Lines,
                };
                let value = model.shown_speed(which);
                (which.label(value), Some(share(which.stepper(), value)))
            }
            Pitch => toggle(s.controls.pitch == PitchMode::Keep),
            Music => number(s.controls.music),
            Hits => number(s.controls.hits),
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
            Brightness => number((s.brightness / 100.0) as f32),
            OuterDistance => number(f32::from(model.view_settings().outer_distance) / 100.0),
            InnerDistance => number(f32::from(model.view_settings().inner_distance) / 100.0),
            Feedback { ring, key } => {
                use urg_library::local::Adjustment;

                let view = model.view_settings();
                let settings = if ring { view.ring_feedback } else { view.line_feedback };
                let percent = settings.get(key).unwrap_or(100);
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
                        format!("{percent}%"),
                        Some(f32::from(percent - min) / f32::from(max - min)),
                    )
                }
            }
            Wave => toggle(s.wave),
            Density => toggle(s.density),
            RingFlicks | RingDrags | RingLanes | RingMirror | RingRotation | SlideStyle | PathFlick | DragFlick
            | RingGrade | LineGrade | PerfectLabel | BreakLabel | HoldLabel | NoteFilter | TouchFilter
            | SlideFilter | BreakFilter | FastLate | BreakFastLate | LineFilter | LineFade | LineMirror => {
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
            ReduceMotion => toggle(s.reduce_motion),
            Zoom => (format!("{}×", model.zoom), None),
        };
        let switch = match key {
            Auto => Some(s.auto),
            Pitch => Some(s.controls.pitch == PitchMode::Keep),
            Compatibility => Some(s.compatibility),
            Monitor => Some(s.monitor),
            Effects => Some(s.layers.effects),
            ScreenEffects => Some(s.screen_effects_enabled()),
            Trails => Some(s.layers.contacts),
            Hud => Some(s.hud),
            Video => Some(s.video),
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
                Some(settings.get(key).unwrap_or(100) != 0)
            }
            Hide => Some(s.hide),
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
            if key == ChartOffset || output && s.outputs.current().is_some() {
                let reset = Rect::new(r.right() - 38.0, r.y, 36.0, r.h);
                let action = if key == ChartOffset {
                    Action::ResetChartOffset
                } else {
                    Action::ResetOutputOffset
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
            let track = if on { Paint::hex(c.accent) } else { Paint::hex(c.raised) };
            self.scene.panel(knob, 12.0, track);
            if !on {
                self.scene.panel(knob, 12.0, Paint::hex(c.muted).fade(0.45).stroke(1.0));
            }
            let progress = self.feedback.switch(key, on);
            let x = knob.x + 12.0 + (knob.w - 24.0) * progress;
            self.scene
                .disc(x, knob.cy(), 9.0, Paint::hex(if on { WHITE } else { c.muted }));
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
