//! Device-independent beat markers and trial controls. The sound trial has no visual timing cues.

use super::*;
use crate::calibrate::{Command, Frame, Mode};
use urg_client::calibration::{Statistics, pattern};

impl Ui {
    pub(super) fn calibration(&mut self, model: &mut Model, area: Rect) {
        let c = self.colors;
        let width = (area.w - 32.0).min(800.0);
        let left = area.cx() - width * 0.5;
        let top = area.y + ((area.h - 415.0) * 0.22).clamp(4.0, 64.0);
        let bottom = (area.bottom() - 9.0).min(top + 534.0);
        let back = Rect::new(left, top, 36.0, 36.0);
        self.scene.panel(back, 10.0, Paint::hex(c.raised));
        self.symbol(back, Icon::Left, c.text, Action::Page(Page::Settings));
        self.scene.label(
            Rect::new(left + 46.0, top, width - 125.0, 36.0),
            if width < 430.0 {
                format!("{} · {}", model.t("校准", "Sync"), model.output_group_name())
            } else {
                format!(
                    "{}   ·   {}",
                    model.t("音画校准", "AV calibration"),
                    model.output_group_name()
                )
            },
            if width < 385.0 { 17.0 } else { 23.0 },
            c.text,
            800,
            Align::Left,
        );
        let tempo = Rect::new(left + width - 75.0, top, 75.0, 36.0);
        self.scene.panel(tempo, 9.0, Paint::hex(c.accent).fade(0.12));
        let pattern = pattern();
        let label = if model.calibration.active() {
            format!("{:.0} BPM", 60.0 / pattern.period)
        } else {
            self.bind(tempo, Action::Page(Page::Sync));
            model.t("同步自检", "Sync test").to_owned()
        };
        self.scene.label(tempo, label, 12.0, c.accent, 700, Align::Center);
        let content = Rect::new(left, top + 44.0, width, bottom - top - 44.0);
        if let Some(frame) = model.calibration.frame(model.clock()) {
            self.active_trial(model, frame, content);
            return;
        }
        let result = model.calibration.result();
        let suggested = result.suggested_ms;
        let current = model.settings.output_offset_ms();
        let compact = area.h < 400.0;
        let intro = if compact { 0.0 } else { 74.0 };
        if !compact {
            let prompt = model.t(
                "用同一根手指跟着节拍点击或按空格。先听声音，再看圆点经过中线。",
                "Use the same finger to tap or press Space. Follow the sound, then the dots crossing the center.",
            );
            for (i, line) in wrap(prompt, width).into_iter().enumerate() {
                self.scene.label(
                    Rect::new(left, content.y + i as f32 * 19.0, width, 19.0),
                    line,
                    14.0,
                    c.muted,
                    500,
                    Align::Left,
                );
            }
        }
        let gap = if width < 400.0 { 8.0 } else { 16.0 };
        let w = (width - gap) * 0.5;
        let h = (content.h - intro - if compact { 74.0 } else { 126.0 }).clamp(84.0, 208.0);
        let y = content.y + intro;
        for (i, stats) in [result.sound, result.sight].into_iter().enumerate() {
            let card = Rect::new(left + i as f32 * (w + gap), y, w, h);
            self.trial_card(model, card, i, stats);
        }
        let row = y + h;
        let controls = Rect::new(left, (bottom - 44.0).min(row + 108.0), width, 44.0);
        let checking = model.calibration.checking();
        let prompt = if checking {
            model
                .t("正在核对输出，Esc 取消", "Checking output. Esc cancels.")
                .to_owned()
        } else if result.unsteady {
            model
                .t("偏差波动较大，建议重测", "Large variation. Try again.")
                .to_owned()
        } else if suggested.is_some() {
            model.t("先试听，再决定是否采用", "Preview before applying.").to_owned()
        } else if model.settings.language == crate::Language::Chinese {
            format!("每轮至少跟准 {} 拍", pattern.required)
        } else {
            format!("Match at least {} beats per trial.", pattern.required)
        };
        let lines = controls.y - row;
        let r = Rect::new(left, row, width, lines);
        if lines > 60.0 {
            self.scene.label(
                Rect::new(left, row + 4.0, width, lines / 2.0),
                model.t("偏差和波动均为估计值", "Offset and spread are estimates."),
                13.0,
                c.muted,
                500,
                Align::Center,
            );
        }
        let status = if lines > 60.0 {
            Rect::new(left, row + lines * 0.5 - 5.0, width, lines * 0.5)
        } else {
            r
        };
        self.scene.label(
            status,
            prompt,
            13.0,
            if result.unsteady { c.accent } else { c.text },
            600,
            Align::Center,
        );
        let buttons = [
            (Command::Current, model.t("试听当前", "Play current"), Some(current)),
            (Command::Suggested, model.t("试听建议", "Play estimate"), suggested),
            (Command::Apply, model.t("采用建议", "Apply"), suggested),
        ];
        let w = (width - gap * 2.0) / 3.0;
        for (i, (cmd, label, value)) in buttons.into_iter().enumerate() {
            let r = Rect::new(left + (w + gap) * i as f32, controls.y, w, controls.h);
            let active = value.is_some() && !(checking && cmd == Command::Apply);
            let primary = cmd == Command::Apply && active;
            let text = if primary {
                INK
            } else if active {
                c.text
            } else {
                c.muted
            };
            self.scene
                .panel(r, 10.0, Paint::hex(if primary { PINK } else { c.raised }));
            if cmd == Command::Apply {
                self.scene.label(r, label, 14.0, text, 700, Align::Center);
            } else {
                let value = value.map_or_else(|| "—".to_owned(), |ms| format!("{ms:+} ms"));
                self.scene
                    .label(Rect { h: 20.0, ..r }, label, 12.0, c.muted, 500, Align::Center);
                self.scene.label(
                    Rect {
                        y: r.y + 18.0,
                        h: 24.0,
                        ..r
                    },
                    value,
                    14.0,
                    text,
                    700,
                    Align::Center,
                );
                if active && w >= 135.0 {
                    self.scene.icon(Icon::Play, r.x + 20.0, r.cy(), 16.0, c.accent);
                }
            }
            if active {
                self.bind(r, Action::Calibrate(cmd));
            }
        }
    }

    fn trial_card(&mut self, model: &Model, r: Rect, index: usize, stats: Option<Statistics>) {
        let c = self.colors;
        let listen = index == 0;
        let (cmd, icon, title) = if listen {
            (Command::Listen, Icon::Sound, model.t("听节拍", "Listen"))
        } else {
            (Command::Watch, Icon::Pulse, model.t("看过线", "Watch"))
        };
        let color = if listen {
            c.accent
        } else if model.settings.light {
            0x087361
        } else {
            MINT
        };
        self.scene.panel(r, 15.0, Paint::hex(c.surface));
        let extended = r.h >= 146.0;
        if extended {
            self.scene.disc(r.cx(), r.y + 37.0, 24.0, Paint::hex(color).fade(0.12));
            self.scene.icon(icon, r.cx(), r.y + 37.0, 24.0, color);
        }
        let size = if extended { 19.0 } else { 15.0 };
        let y = if extended { r.y + 66.0 } else { r.y + 5.0 };
        self.scene.label(
            Rect::new(r.x, y, r.w, 25.0),
            format!("0{}   {title}", index + 1),
            size,
            color,
            750,
            Align::Center,
        );
        let plan = pattern();
        let valid = stats.map_or(0, |s| s.count);
        let played = model.calibration.attempted[index];
        let status = if let Some(stats) = stats {
            format!("{:+} ± {} ms", stats.median_ms, stats.spread_ms)
        } else if played {
            model.t("未匹配，请重试", "No matches. Retry.").to_owned()
        } else {
            model.t("点此开始", "Tap to start").to_owned()
        };
        let space = r.bottom() - y - 25.0;
        let mut rect = Rect::new(r.x, y + 25.0, r.w, (space - 21.0).min(42.0));
        self.scene.label(rect, status, 13.0, c.text, 600, Align::Center);
        let count = if played {
            format!(
                "{} / {} {}",
                valid,
                plan.beats.len() - plan.warmup,
                model.t("拍", "beats")
            )
        } else {
            format!(
                "{} {} · {} {}",
                plan.beats.len(),
                model.t("拍", "beats"),
                plan.warmup,
                model.t("拍热身", "warmup")
            )
        };
        rect.y = rect.bottom() - 3.0;
        rect.h = 19.0;
        self.scene.label(rect, count, 11.0, c.muted, 500, Align::Center);
        if space > 78.0 {
            let count = plan.beats.len() - plan.warmup;
            let slot = (r.w - 36.0) / count as f32;
            for i in 0..count {
                let bar = Rect::new(r.x + 20.0 + slot * i as f32, r.bottom() - 19.0, slot - 4.0, 5.0);
                self.scene
                    .panel(bar, 2.5, Paint::hex(if i < valid { color } else { c.raised }));
            }
        }
        self.bind(r, Action::Calibrate(cmd));
    }
}

impl Ui {
    fn active_trial(&mut self, model: &Model, frame: Frame, area: Rect) {
        let c = self.colors;
        let plan = pattern();
        let target = Rect {
            h: (area.h - 64.0).min(350.0),
            ..area
        };
        let preview = matches!(frame.mode, Mode::Preview(_));
        self.scene.panel(target, 18.0, Paint::hex(c.surface));
        let hint = match frame.mode {
            Mode::Sound => model.t("听到节拍时点击", "Tap to the sound"),
            Mode::Sight => model.t("圆点经过中线时点击", "Tap as dots cross the center"),
            Mode::Preview(_) => model.t("试听，无需点击", "Preview only"),
        };
        let top = Rect {
            y: target.y + 3.0,
            h: 32.0,
            ..target
        };
        self.scene.label(top, hint, 15.0, c.text, 700, Align::Center);
        let mid = target.cy();
        if frame.mode == Mode::Sound {
            self.scene
                .icon(Icon::Sound, target.cx(), mid, target.h.min(220.0) * 0.22, c.accent);
        } else {
            let cx = target.cx();
            let scale = (target.w - 56.0) / 2.6;
            let radius = (target.h * 0.095).clamp(11.0, 22.0);
            let color = if model.settings.light { 0x087361 } else { MINT };
            let marker = Paint::hex(color);
            let base = Paint::hex(c.muted);
            self.scene.line(
                (target.x + 15.0, mid),
                (target.right() - 15.0, mid),
                2.0,
                base.fade(0.32),
            );
            self.scene.line(
                (cx, mid - 2.1 * radius),
                (cx, mid + 2.1 * radius),
                2.0,
                marker.fade(0.65),
            );
            self.scene.disc(cx, mid, radius + 3.0, marker.stroke(2.0));
            for at in plan.beats {
                let relative = ((at - frame.visual) / plan.period) as f32;
                let x = cx + scale * relative;
                if relative.abs() <= 1.3 {
                    let opacity = ((1.3 - relative.abs()) * 2.5).min(1.0);
                    self.scene
                        .disc(x, mid, radius * 0.75, Paint::hex(c.accent).fade(f64::from(opacity)));
                }
            }
        }
        let footer = Rect::new(target.x, target.bottom() - 32.0, target.w, 27.0);
        let status = match frame.mode {
            Mode::Preview(ms) => format!("{ms:+} ms"),
            _ => format!("{}   ·   {}", model.t("空格或点此", "Space or tap here"), frame.taps),
        };
        self.scene.label(footer, status, 13.0, c.muted, 650, Align::Center);
        if !preview {
            self.bind(target, Action::Calibrate(Command::Tap));
        }
        let stop = Rect::new(area.cx() - 83.0, target.bottom() + 14.0, 166.0, 44.0);
        self.scene.panel(stop, 10.0, Paint::hex(c.raised));
        self.scene.label(
            stop,
            model.t("停止   Esc", "Stop   Esc"),
            14.0,
            c.text,
            700,
            Align::Center,
        );
        self.bind(stop, Action::Calibrate(Command::Stop));
    }
}
