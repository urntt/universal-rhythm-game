//! Endpoint-specific adjustments use the same mouse, touch and keyboard path as playback settings.

use urg_audio::devices::{MAX_VOICES, OUTPUT_PAIRS};
use urg_client::audio::OutputKey;
use urg_client::choices::CHOICES;

use super::*;
use crate::outputs::{Control, RecentStream, latency_text};
use crate::profile::devices::{Buffer, Tuning};

impl Ui {
    pub(super) fn device_tuning(&mut self, model: &mut Model, area: Rect, key: OutputKey) -> Option<Rect> {
        let c = self.colors;
        let width = (area.w - 32.0).min(620.0);
        let left = area.cx() - width * 0.5;
        let recent = model.outputs.reading(key);
        let before = model.outputs.before_retry(key);
        let show_sources = before.is_some() || recent.is_some_and(|s| s.underruns.total() > 0);
        let lines = recent.map_or(0, |stream| {
            3 + 2 * u8::from(before.is_some())
                + u8::from(show_sources)
                + u8::from(before.is_some_and(|s| s.last_underrun_callback_gap.is_some()))
                + u8::from(stream.last_underrun_callback_gap.is_some())
                + u8::from(stream.last_underrun_queue.is_some())
                + u8::from(stream.mixer_padding_frames > 0)
        });
        // Keep the focused picker and up to ten lines together at 320 x 280.
        // Reclaim the whitespace around the hint before shrinking the readout.
        let compact = lines > 7 && area.h < 270.0;
        let top = area.y + ((area.h - 525.0) * 0.28).clamp(if compact { 3.0 } else { 5.0 }, 100.0);
        let back = Rect::new(left, top, 40.0, 40.0);
        self.scene.panel(back, 10.0, Paint::hex(c.raised));
        self.symbol(back, Icon::Left, c.text, Action::Page(Page::Outputs));
        let endpoint = model.outputs.find(key);
        let name = match endpoint {
            None => model.t("离线设备", "Disconnected output"),
            Some(d) if d.name.is_empty() => model.t("未命名设备", "Unnamed output"),
            Some(d) => &d.name,
        };
        let value = model.profile.tuning(Some(key));
        let reset = Rect::new(left + width - 74.0, top, 74.0, 40.0);
        let active = value != Tuning::default() || endpoint.is_none();
        self.scene.panel(reset, 10.0, Paint::hex(c.raised));
        self.scene.label(
            reset,
            model.t("重置", "Reset"),
            14.0,
            if active { c.text } else { c.muted },
            650,
            Align::Center,
        );
        if active {
            self.bind(reset, Action::ResetTuning);
        }
        let end = if endpoint.is_some() {
            let testing = model.testing_output();
            let action = if testing {
                Action::StopOutputTest
            } else {
                Action::TestOutput(key)
            };
            if matches!(self.focus, Some(Action::TestOutput(_) | Action::StopOutputTest)) {
                self.focus = Some(action);
            }
            let small = width < 380.0;
            let w = if small { 64.0 } else { 104.0 };
            let button = Rect::new(reset.x - 7.0 - w, top, w, 40.0);
            let title = if testing {
                model.t("停止", "Stop")
            } else if small {
                model.t("试音", "Test")
            } else {
                model.t("试音", "Test sound")
            };
            self.scene.panel(button, 10.0, Paint::hex(c.accent).fade(0.12));
            self.scene.label(button, title, 14.0, c.accent, 650, Align::Center);
            self.bind(button, action);
            button.x
        } else {
            reset.x
        };
        let heading = Rect::new(left + 50.0, top, end - left - 60.0, 40.0);
        self.scene.name(heading, name, 17.0, c.text, 700, Align::Left);

        let intro = if endpoint.is_none() {
            model.t("仅可重置，请连接设备后调整", "Reset only. Reconnect to edit.")
        } else if cfg!(target_os = "macos") {
            model.t("更改音频参数可能影响其他应用", "Format changes may affect other apps.")
        } else if model.profile.safe_mode() || model.profile.root().is_none() {
            model.t("仅本次有效，下次播放时生效", "Session only. Applies on next play.")
        } else {
            model.t("仅此设备，下次播放时生效", "For this device on the next play.")
        };
        let hint = if compact {
            Rect::new(left, top + 40.0, width, 16.0)
        } else {
            Rect::new(left, top + 41.0, width, 24.0)
        };
        self.scene.label(hint, intro, 13.0, c.muted, 500, Align::Left);
        let start = hint.bottom() + if compact { 3.0 } else { 2.0 };
        let gap = if compact { 4.0 } else { 7.0 };
        let min_row = 41.0 + gap;
        let channels = endpoint
            .and_then(|_| model.outputs.probe.menu(key))
            .map_or(0, |menu| usize::from(menu.channels));
        let mut controls = vec![Control::Audio, Control::Hits];
        if channels >= 2 {
            controls.push(Control::Mono);
        }
        controls.extend((0..channels.div_ceil(2).min(OUTPUT_PAIRS)).map(Control::Pair));
        controls.extend([Control::Voices, Control::Rate, Control::Buffer]);
        let available = area.bottom() - start;
        let (line_height, footer) = if lines == 0 {
            (0.0, 0.0)
        } else {
            let padding = if compact { 1.0 } else { 7.0 };
            let lines = f32::from(lines);
            let line = ((available - min_row - padding) / lines).clamp(if compact { 12.5 } else { 14.0 }, 19.0);
            (line, lines * line + padding)
        };
        let row = ((available - footer) / controls.len() as f32).clamp(min_row, 88.0);
        let height = row * controls.len() as f32 + footer;
        self.scroll_limit = (height - available).max(0.0);
        // Even if the picker itself already fits, reveal its readback when tabbing to it.
        model.settings_scroll = if recent.is_some() && self.focus == Some(Action::Tune(Control::Buffer)) {
            self.scroll_limit
        } else {
            model.settings_scroll.clamp(0.0, self.scroll_limit)
        };
        let origin = start - model.settings_scroll;
        let limit = CHOICES.offset_limit_ms;
        for (index, control) in controls.into_iter().enumerate() {
            let r = Rect::new(left, origin + row * index as f32, width, row - gap);
            let enabled = control.adjustable(value, &model.outputs, key);
            if r.y < start - 0.1 || r.bottom() > area.bottom() - 3.0 {
                if enabled {
                    self.offscreen(Action::Tune(control), r, start, area.bottom() - 3.0);
                }
                continue;
            }
            let pair_label;
            let (label, hint, amount) = match control {
                Control::Mono => {
                    self.mono_switch(model, r, value.channels.mono);
                    continue;
                }
                Control::Pair(pair) => {
                    let label = model.t("声道", "Ch.");
                    let first = pair * 2 + 1;
                    let odd = first == channels;
                    pair_label = if odd {
                        format!("{label} {first}")
                    } else {
                        format!("{label} {first}–{}", first + 1)
                    };
                    let hint = if odd {
                        model.t(
                            "单声道输出左右平均值",
                            "Unpaired output plays the average of left and right",
                        )
                    } else {
                        model.t("按设备输出编号调整", "By device channel number")
                    };
                    (pair_label.as_str(), hint, i32::from(value.channels.pairs[pair]))
                }
                Control::Rate | Control::Buffer => {
                    self.stream_option(model, r, control, value, enabled);
                    continue;
                }
                Control::Audio => (
                    model.t("声音延迟", "Audio delay"),
                    model.t("正值让画面推后", "Positive delays the picture"),
                    value.audio_ms,
                ),
                Control::Hits => (
                    model.t("打击音延迟", "Hit delay"),
                    model.t("正值让打击音提前", "Positive starts hits earlier"),
                    value.hitsound_ms,
                ),
                Control::Voices => (
                    model.t("发声数", "Voices"),
                    model.t("同时播放的提示音上限", "Simultaneous cue limit"),
                    i32::from(value.voices),
                ),
            };
            let (text, fraction) = if matches!(control, Control::Pair(_)) {
                (format!("{amount}%"), amount as f32 / 100.0)
            } else if control == Control::Voices {
                (amount.to_string(), (amount - 1) as f32 / f32::from(MAX_VOICES - 1))
            } else {
                (format!("{amount:+} ms"), (amount + limit) as f32 / (2 * limit) as f32)
            };
            let accent = if endpoint.is_some() { c.accent } else { c.muted };
            self.scene.panel(r, 11.0, Paint::hex(c.surface));
            let tall = r.h >= 68.0;
            let title = Rect::new(left + 13.0, r.y, r.w - 104.0, if tall { 29.0 } else { r.h });
            let amount = Rect::new(r.right() - 86.0, title.y, 73.0, title.h);
            self.scene.label(title, label, 14.0, c.text, 650, Align::Left);
            self.scene.label(amount, text, 13.0, c.text, 600, Align::Right);
            let slider = if tall {
                let detail = Rect::new(title.x, title.bottom() - 3.0, width - 26.0, 18.0);
                self.scene.label(detail, hint, 12.0, c.muted, 500, Align::Left);
                Rect::new(left + 17.0, r.bottom() - 37.0, width - 34.0, 34.0)
            } else {
                Rect::new(left + 109.0, r.y, width - 197.0, r.h)
            };
            let x = slider.x + fraction * slider.w;
            let y = slider.cy();
            self.scene
                .line((slider.x, y), (slider.right(), y), 4.0, Paint::hex(c.raised));
            self.scene.line((slider.x, y), (x, y), 4.0, Paint::hex(accent));
            self.scene.disc(x, y, 6.0, Paint::hex(accent));
            if enabled {
                self.bind(slider, Action::Tune(control));
            }
        }
        let summary = Rect::new(left, origin + height - footer, width, footer);
        let readings = if let Some(recent) = recent
            && summary.bottom() <= area.bottom() + 0.1
        {
            let mut bounds = Rect {
                h: line_height,
                ..summary
            };
            let mut label = |text: String, weight| {
                self.scene.label(bounds, text, 12.0, c.muted, weight, Align::Left);
                bounds.y += line_height;
            };
            let period = |stream: RecentStream| {
                let frames = stream.frames.map_or_else(|| "—".to_owned(), |n| n.to_string());
                let buffer = model.buffer_request(stream.format);
                let observed = model.t("最近回调", "Last callback");
                format!("{buffer}  ·  {observed} {frames}")
            };
            let count = |stream: RecentStream| model.count(stream.underruns.total(), "次欠载", "underrun", "underruns");
            let interval = |gap| {
                let title = model.t("回调至上次欠载通知", "Callback to last underrun report");
                format!("{title} {}", latency_text(Some(gap)))
            };
            let line = if let Some(first) = before {
                let title = model.t("重试前", "Before retry");
                let rate = first.format.sample_rate;
                label(format!("{title}  ·  {rate} Hz  ·  {}", count(first)), 600);
                label(period(first), 500);
                if let Some(gap) = first.last_underrun_callback_gap {
                    label(interval(gap), 500);
                }
                model.t("重试后", "After retry")
            } else if recent.is_test {
                model.t("上次试音", "Last test")
            } else {
                model.t("上次播放", "Last playback")
            };
            let rate = recent.format.sample_rate;
            let recovery = if recent.recovered {
                model.t("  ·  启动已恢复", "  ·  Startup recovered")
            } else {
                ""
            };
            label(format!("{line}  ·  {rate} Hz{recovery}"), 600);
            label(period(recent), 500);
            let delay = model.t("预计输出延迟", "Output latency");
            let estimate = latency_text(recent.latency);
            label(format!("{delay} {estimate}  ·  {}", count(recent)), 500);
            if show_sources {
                let source = |current: u64, prior: Option<u64>| match prior {
                    Some(first) => format!("{first} → {current}"),
                    None => current.to_string(),
                };
                let mix = source(recent.underruns.mixer, before.map(|stream| stream.underruns.mixer));
                let backend = source(recent.underruns.backend, before.map(|stream| stream.underruns.backend));
                let title = model.t("欠载", "Underruns");
                let mixer = model.t("混音", "Mix");
                let device = model.t("设备", "Device");
                label(format!("{title}  ·  {mixer} {mix}  ·  {device} {backend}"), 500);
            }
            if let Some(queued) = recent.last_underrun_queue {
                let title = model.t("上次设备欠载", "Last device underrun");
                let waiting = model.count(queued, "帧排队", "queued frame", "queued frames");
                label(format!("{title}  ·  {waiting}"), 500);
            }
            if let Some(gap) = recent.last_underrun_callback_gap {
                label(interval(gap), 500);
            }
            let missing = recent.mixer_padding_frames;
            if missing > 0 {
                let title = model.t("混音缺口", "Mix shortfall");
                let frames = model.count(missing, "帧", "frame", "frames");
                let ms = missing as f64 * 1000.0 / f64::from(rate);
                let duration = if ms < 0.1 {
                    "<0.1 ms".to_owned()
                } else {
                    format!("{ms:.1} ms")
                };
                label(format!("{title}  ·  {frames}  ·  {duration}"), 500);
            }
            Some(summary)
        } else {
            None
        };
        if self.scroll_limit > 0.0 {
            let thumb = (available * available / height).max(12.0);
            let y = start + model.settings_scroll / self.scroll_limit * (available - thumb);
            self.scene
                .panel(Rect::new(left + width + 5.0, y, 4.0, thumb), 2.0, Paint::hex(c.muted));
        }
        readings
    }

    fn mono_switch(&mut self, model: &Model, r: Rect, on: bool) {
        let c = self.colors;
        self.scene.panel(r, 11.0, Paint::hex(c.surface));
        let title = Rect::new(r.x + 13.0, r.y, r.w - 90.0, if r.h >= 62.0 { 34.0 } else { r.h });
        self.scene.label(
            title,
            model.t("强制单声道", "Force mono"),
            14.0,
            c.text,
            650,
            Align::Left,
        );
        if r.h >= 62.0 {
            let detail = Rect::new(title.x, title.bottom(), title.w, 20.0);
            let hint = model.t("左右声道合并后输出", "Average left and right");
            self.scene.label(detail, hint, 12.0, c.muted, 500, Align::Left);
        }
        let knob = Rect::new(r.right() - 58.0, r.cy() - 12.0, 44.0, 24.0);
        let action = Action::Tune(Control::Mono);
        self.switch_knob(knob, action, on);
        self.bind(r, action);
    }

    fn stream_option(&mut self, model: &Model, r: Rect, control: Control, value: Tuning, enabled: bool) {
        let Page::Device(key) = model.page else { return };
        let c = self.colors;
        let probe = &model.outputs.probe;
        let menu = probe.menu(key);
        let rate = control == Control::Rate;
        let label = if rate {
            model.t("采样率", "Sample rate")
        } else {
            model.t("缓冲帧数", "Buffer frames")
        };
        let default = model.t("自动", "Auto");
        let (mut text, unavailable) = match (rate, value.sample_rate, value.buffer) {
            (true, Some(hz), _) => (format!("{hz} Hz"), menu.is_some_and(|m| !m.offers(hz))),
            (false, hz, Some(Buffer::Fixed(n))) => (n.to_string(), menu.is_some_and(|m| !m.buffers(hz).contains(&n))),
            (false, hz, Some(Buffer::LowLatency)) => {
                let preset = model.t("低延迟", "Low latency");
                match menu.and_then(|m| m.low_latency(hz)) {
                    Some(frames) => (format!("{preset} · {frames}"), false),
                    None => (preset.to_owned(), menu.is_some()),
                }
            }
            _ if probe.busy() => (model.t("查询中", "Checking…").to_owned(), false),
            _ if probe.failed => (model.t("查询失败", "Probe failed").to_owned(), false),
            _ if rate && menu.is_some() => (format!("{default} · {} Hz", menu.map_or(0, |m| m.default_rate)), false),
            _ => (default.to_owned(), false),
        };
        if unavailable {
            text.push_str(" *");
        }
        let color = if enabled { c.accent } else { c.muted };
        self.scene.panel(r, 11.0, Paint::hex(c.surface));
        let title = Rect::new(r.x + 13.0, r.y, 100.0, if r.h >= 62.0 { 35.0 } else { r.h });
        let amount = Rect::new(title.right(), title.y, r.w - 145.0, title.h);
        self.scene.label(title, label, 14.0, c.text, 650, Align::Left);
        self.scene.label(amount, text, 13.0, color, 600, Align::Right);
        if r.h >= 62.0 {
            let hint = if probe.failed {
                model.t("请返回设备列表后刷新", "Go back and refresh the output list")
            } else if unavailable {
                model.t("当前无此选项，点击改为自动", "Option missing. Choose to reset to Auto.")
            } else if rate {
                model.t("自动跟随设备默认值", "Auto follows the device default")
            } else if value.buffer == Some(Buffer::LowLatency) {
                model.t(
                    "请求较小缓冲，实际回调可能不同",
                    "Short request. Callback sizes may vary.",
                )
            } else {
                model.t("实际回调的帧数可能不同", "Callback sizes may vary")
            };
            let detail = Rect::new(title.x, title.bottom(), r.w - 26.0, 21.0);
            self.scene.label(detail, hint, 12.0, c.muted, 500, Align::Left);
        }
        if enabled {
            self.scene
                .icon(Icon::Right, r.right() - 16.0, title.cy(), 13.0, c.muted);
            self.bind(r, Action::Tune(control));
        }
    }
}
