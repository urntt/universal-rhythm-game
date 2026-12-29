//! Read the last monitored playback segment without starting an audio device.

use super::*;
use urg_playback::sync_check::MIN_DRIFT_SPAN;

impl Ui {
    pub(super) fn sync_review(&mut self, model: &mut Model, area: Rect) {
        let c = self.colors;
        let width = (area.w - 32.0).min(580.0);
        let left = area.cx() - width * 0.5;
        let top = area.y + ((area.h - 480.0) * 0.25).clamp(5.0, 80.0);
        let back = Rect::new(left, top, 38.0, 38.0);
        self.scene.panel(back, 10.0, Paint::hex(c.raised));
        self.symbol(back, Icon::Left, c.text, Action::Page(Page::Calibration));
        let badge = if model.sync_report.is_some() {
            let tag = Rect::new(left + width - 80.0, top + 5.0, 80.0, 28.0);
            self.scene.panel(tag, 9.0, Paint::hex(c.muted).fade(0.12));
            self.scene
                .label(tag, model.t("估计值", "Estimate"), 12.0, c.muted, 650, Align::Center);
            tag.w + 6.0
        } else {
            0.0
        };
        self.scene.label(
            Rect::new(left + 50.0, top, width - 50.0 - badge, 38.0),
            model.t("播放同步自检", "Playback sync"),
            20.0,
            c.text,
            800,
            Align::Left,
        );
        let bottom = area.bottom() - 8.0;
        let viewport = Rect::new(left, top + 48.0, width, (bottom - top - 99.0).max(0.0));
        let mut rows = Vec::new();
        let mut hints = Vec::new();
        let mut buttons = Vec::new();
        if let Some(report) = model.sync_report {
            rows.push((
                model.t("画面提前量中位数", "Median lead"),
                format!("{:+.1} ms", report.median_lead_ms),
            ));
            rows.push((
                model.t("每分钟变化", "Change per min"),
                report
                    .drift_ms_per_minute
                    .map_or_else(|| "—".into(), |value| format!("{value:+.2} ms")),
            ));
            rows.push((
                model.t("最小提前量", "Minimum lead"),
                format!("{:+.1} ms", report.min_lead_ms),
            ));
            rows.push((
                model.t("最大提前量", "Maximum lead"),
                format!("{:+.1} ms", report.max_lead_ms),
            ));
            rows.push((
                model.t("标准差", "Std. deviation"),
                format!("{:.1} ms", report.jitter_ms),
            ));
            rows.push((
                model.t("本机时长与样本数", "Host time / samples"),
                format!("{:.3} s   ·   {}", report.span_seconds, report.count),
            ));
            rows.push((
                model.t("倍速与画面偏移", "Speed / offset"),
                format!("{}×   ·   {:+} ms", report.rate, report.offset_ms),
            ));
            if let Some(span) = model.sync_history.delivery_span() {
                rows.push((model.t("音频时长", "Audio elapsed"), format!("{span:.3} s")));
                rows.push((
                    model.t("时长差（音频 - 本机）", "Audio minus host"),
                    format!("{:+.1} ms", (span - report.span_seconds) * 1_000.0),
                ));
                hints.push(
                    model
                        .t(
                            "时长差小于 0 表示同一段内音频时钟记录的时间比本机少。差值不含画面偏移。",
                            "Below zero, audio advanced less than the host clock. The difference excludes the offset.",
                        )
                        .to_owned(),
                );
            }
            if let Some(audio) = model.sync_audio {
                rows.push((model.t("采样率", "Sample rate"), format!("{} Hz", audio.rate)));
                rows.extend(player::buffer_rows(model, audio));
                rows.push((
                    model.t("预计输出延迟", "Output latency"),
                    crate::outputs::latency_text(audio.latency),
                ));
                hints.push(
                    model
                        .t(
                            "设备读数来自最后一对有效样本。音频读数仅在本机显示。",
                            "Device readings use the last valid sample. Audio readings stay out of the export.",
                        )
                        .to_owned(),
                );
            }
            hints.push(
                model
                    .t(
                        "正值表示画面提前。读数包含画面偏移。",
                        "Positive lead means the picture is ahead. Includes the offset.",
                    )
                    .to_owned(),
            );
            hints.push(model.t(
                "对照画面提交与音乐位置，实际显示和出声时间需另测。",
                "Compares frame submission with music position. Display and speaker delays need separate tests."
            ).to_owned());
            if report.drift_ms_per_minute.is_none() {
                hints.push(format!(
                    "{} {MIN_DRIFT_SPAN} s",
                    model.t("计算变化至少需要", "Minimum span for a trend")
                ));
            }
            buttons.push((Action::ClearSync, model.t("清除", "Clear")));
            buttons.push((Action::CopySync, model.t("复制", "Copy")));
            buttons.push((Action::ExportSync, model.t("导出", "Export")));
        } else {
            hints.push(
                model
                    .t(
                        "还没有同步数据。请开启性能监视器，播放有声谱面。",
                        "No sync readings yet. Enable the monitor and play a chart with music.",
                    )
                    .to_owned(),
            );
            hints.push(format!(
                "{} {MIN_DRIFT_SPAN} s{}",
                model.t("连续播放超过", "Play for over"),
                model.t(
                    "，暂停后回到这里查看变化。",
                    " without seeking. Pause and return here to see the trend."
                )
            ));
            if !model.settings.monitor {
                buttons.push((Action::EnableMonitor, model.t("开启性能监视器", "Enable monitor")));
            } else if model.song.is_some() {
                buttons.push((Action::Page(Page::Player), model.t("返回播放器", "Back to player")));
            } else {
                buttons.push((Action::Page(Page::Library), model.t("打开曲库", "Open library")));
            }
        }
        hints.push(
            model
                .t(
                    "仅在本机暂存，重新定位后再次采样会重新统计。关闭监视器可清除。",
                    "Kept in memory. Seeking starts a new segment. Turning off the monitor clears the readings.",
                )
                .to_owned(),
        );
        let lines: Vec<_> = hints.iter().flat_map(|text| wrap(text, width - 16.0)).collect();
        let row = 40.0;
        let height = rows.len() as f32 * row + lines.len() as f32 * 21.0 + 12.0;
        self.scroll_limit = (height - viewport.h).max(0.0);
        model.settings_scroll = model.settings_scroll.clamp(0.0, self.scroll_limit);
        let mut y = viewport.y - model.settings_scroll;
        self.scene.clip(Some(viewport));
        for (index, (label, value)) in rows.into_iter().enumerate() {
            let line = Rect::new(left, y, width, row - 2.0);
            let (bg, fg) = if index == 0 {
                (Paint::hex(c.accent).fade(0.12), c.accent)
            } else {
                (Paint::hex(c.surface), c.text)
            };
            self.scene.panel(line, 9.0, bg);
            let half = (width - 24.0) * 0.5;
            let label_area = Rect::new(left + 10.0, y, half, line.h);
            let value_area = Rect::new(left + width - 10.0 - half, y, half, line.h);
            self.scene.label(label_area, label, 13.0, fg, 550, Align::Left);
            self.scene.label(value_area, value, 14.0, fg, 700, Align::Right);
            y += row;
        }
        y += 6.0;
        for line in lines {
            self.scene.label(
                Rect::new(left + 8.0, y, width - 16.0, 21.0),
                line,
                13.0,
                c.muted,
                500,
                Align::Left,
            );
            y += 21.0;
        }
        self.scene.clip(None);
        if self.scroll_limit > 0.0 {
            let thumb = (viewport.h * viewport.h / height).max(12.0);
            let top = viewport.y + model.settings_scroll / self.scroll_limit * (viewport.h - thumb);
            self.scene.panel(
                Rect::new(viewport.right() + 5.0, top, 4.0, thumb),
                2.0,
                Paint::hex(c.muted).fade(0.7),
            );
        }

        let count = buttons.len();
        let slot = (width + 8.0) / count as f32;
        let y = (viewport.y + height + 8.0).min(bottom - 40.0);
        for (index, (action, label)) in buttons.into_iter().enumerate() {
            let button = Rect::new(left + index as f32 * slot, y, slot - 8.0, 40.0);
            let primary = index + 1 == count;
            self.scene
                .panel(button, 10.0, Paint::hex(if primary { c.accent } else { c.raised }));
            self.scene.label(
                button,
                label,
                14.0,
                if primary { c.bg } else { c.text },
                700,
                Align::Center,
            );
            self.bind(button, action);
        }
    }
}
