//! Desktop-only output picker. Display names never participate in identity or persistence.

use super::*;
use urg_client::audio::OutputKey;

impl Ui {
    pub(super) fn outputs(&mut self, model: &mut Model, area: Rect) {
        let c = self.colors;
        let width = (area.w - 32.0).min(720.0);
        let left = area.cx() - width * 0.5;
        let head = area.y + ((area.h - 430.0) * 0.15).clamp(6.0, 48.0);
        let back = Rect::new(left, head, 38.0, 38.0);
        self.scene.panel(back, 10.0, Paint::hex(c.raised));
        self.symbol(back, Icon::Left, c.text, Action::Page(Page::Settings));
        self.scene.label(
            Rect::new(left + 50.0, head, width - 146.0, 38.0),
            model.t("输出设备", "Audio output"),
            if width < 390.0 { 17.0 } else { 23.0 },
            c.text,
            800,
            Align::Left,
        );
        let refresh = Rect::new(left + width - 84.0, head, 84.0, 38.0);
        let busy = model.outputs.busy();
        let button = if busy {
            model.t("查找中", "Looking…")
        } else {
            model.t("刷新", "Refresh")
        };
        self.scene.panel(refresh, 10.0, Paint::hex(c.raised));
        self.scene.label(
            refresh,
            button,
            14.0,
            if busy { c.muted } else { c.text },
            650,
            Align::Center,
        );
        if !busy {
            self.bind(refresh, Action::RefreshOutputs);
        }

        let preferred = model.settings.preferred_output;
        let devices = &model.outputs.devices;
        let offline = model.outputs.scanned && preferred.is_some_and(|key| model.outputs.find(key).is_none());
        let hint = if model.outputs.failed {
            model.t("读取设备失败，请刷新", "Could not list outputs. Refresh to retry.")
        } else if model.outputs.scanned && devices.is_empty() {
            model.t("没有可用输出，请连接设备后刷新", "Connect an output and refresh.")
        } else if offline {
            model.t(
                "指定设备已离线，播放时暂用其他输出",
                "Offline. Playback will use another output.",
            )
        } else {
            model.t("只更改 URG 的输出，播放时生效", "Only affects URG. Applies on play.")
        };
        self.scene.label(
            Rect::new(left, head + 42.0, width, 28.0),
            hint,
            13.0,
            c.muted,
            500,
            Align::Left,
        );

        let top = head + 76.0;
        let bottom = area.bottom() - 8.0;
        let row = if area.h < 360.0 { 50.0 } else { 62.0 };
        let count = 1 + devices.iter().filter(|device| device.key.is_some()).count();
        let content = count as f32 * row - 6.0;
        self.scroll_limit = (content - (bottom - top)).max(0.0);
        model.outputs.scroll = model.outputs.scroll.clamp(0.0, self.scroll_limit);
        let system = devices.iter().find(|d| d.is_default).map_or("", |d| d.name.as_str());
        let fallback = model.t("未命名设备", "Unnamed output");
        let choices = std::iter::once((None, model.t("跟随系统", "Follow system"), system)).chain(
            devices.iter().filter_map(|device| {
                let key = device.key?;
                let name = if device.name.is_empty() { fallback } else { &device.name };
                let kind = if device.is_default {
                    model.t("当前系统默认设备", "Current system default")
                } else {
                    model.t("指定此设备", "Use this device")
                };
                Some((Some(key), name, kind))
            }),
        );
        for (index, (key, name, detail)) in choices.enumerate() {
            let rect = Rect::new(left, top + index as f32 * row - model.outputs.scroll, width, row - 6.0);
            if rect.y < top - 0.1 || rect.bottom() > bottom + 0.1 {
                self.offscreen(Action::SelectOutput(key), rect, top, bottom);
            } else {
                self.output_row(rect, key, name, detail, key == preferred);
            }
        }
        if self.scroll_limit > 0.0 {
            let height = ((bottom - top).powi(2) / content).max(12.0);
            let y = top + (bottom - top - height) * model.outputs.scroll / self.scroll_limit;
            self.scene
                .panel(Rect::new(left + width + 5.0, y, 4.0, height), 2.0, Paint::hex(c.muted));
        }
    }

    fn output_row(&mut self, r: Rect, key: Option<OutputKey>, name: &str, detail: &str, selected: bool) {
        let c = self.colors;
        self.scene.panel(r, 11.0, Paint::hex(c.surface));
        if selected {
            self.scene.panel(r, 11.0, Paint::hex(c.accent).fade(0.10));
        }
        let color = if selected { c.accent } else { c.muted };
        self.scene.icon(Icon::Sound, r.x + 24.0, r.cy(), 19.0, color);
        let label = Rect::new(r.x + 46.0, r.y + 2.0, r.w - 90.0, r.h * 0.53);
        self.scene.name(label, name, 15.0, c.text, 650, Align::Left);
        self.scene.name(
            Rect::new(label.x, label.bottom() - 2.0, label.w, r.h * 0.4),
            detail,
            12.0,
            c.muted,
            500,
            Align::Left,
        );
        self.scene
            .disc(r.right() - 23.0, r.cy(), 8.0, Paint::hex(color).stroke(1.5));
        if selected {
            self.scene.disc(r.right() - 23.0, r.cy(), 4.0, Paint::hex(color));
        }
        self.bind(r, Action::SelectOutput(key));
    }
}
