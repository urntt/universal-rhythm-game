//! Local library and preference controls.

use urg_audio::speed::Pitch as PitchMode;

use super::*;
use crate::model::OFFSET_LIMIT_MS;
use crate::{Language as LanguageCode, Sample};

impl Ui {
    pub(super) fn library(&mut self, model: &Model, area: Rect) {
        let c = self.colors;
        let wide = area.w >= 760.0;
        let tiny = area.h < 390.0;
        let margin = if wide { 40.0 } else { 18.0 };
        let width = (area.w - 2.0 * margin).min(if wide { 1060.0 } else { 510.0 });
        let x = area.cx() - width * 0.5;
        let mut y = area.y + if tiny { 4.0 } else { (area.h * 0.115).clamp(22.0, 96.0) };
        if !tiny {
            let heading = Rect::new(x, y, width, 42.0);
            self.scene.label(
                heading,
                model.t("本地曲库", "Local library"),
                29.0,
                c.text,
                800,
                Align::Left,
            );
            y = heading.bottom() + 6.0;
            let prompt = model.t(
                "拖入谱包，或选择内置曲目开始预览。",
                "Drop a chart here or choose a built-in song.",
            );
            self.scene
                .label(Rect::new(x, y, width, 23.0), prompt, 14.0, c.muted, 500, Align::Left);
            y += if wide { 34.0 } else { 26.0 };
        }
        let remaining = area.bottom() - y - if tiny { 8.0 } else { 16.0 };
        let stacked = !wide && remaining >= 420.0;
        let h = remaining.min(if wide {
            400.0
        } else if stacked {
            590.0
        } else {
            300.0
        });
        let card = Rect::new(x, y, width, h);
        self.scene.panel(card, 22.0, Paint::hex(c.surface));
        self.scene.panel(card, 22.0, Paint::hex(c.muted).fade(0.14).stroke(1.0));
        let pad = if wide { 26.0 } else { 14.0 };
        let mut left = x + pad;
        let mut top = y + pad;
        if wide || stacked {
            let span = if wide {
                (h - 2.0 * pad).min(width * 0.37)
            } else {
                (h - 266.0).min(width - 2.0 * pad)
            };
            let cover_x = if wide { left } else { card.cx() - span * 0.5 };
            let cover_y = if wide { card.cy() - span * 0.5 } else { top };
            let art = Rect::new(cover_x, cover_y, span, span);
            self.scene.picture(&model.sample_cover, art, 14.0, 1.0);
            if wide {
                left = art.right() + (width * 0.045).min(50.0);
            } else {
                top = art.bottom() + 14.0;
            }
        }
        let w = card.right() - pad - left;
        let room = card.bottom() - pad - top;
        let row_h = ((room - 72.0) * 0.5).clamp(46.0, 82.0);
        let label_h = if room >= 255.0 { 64.0 } else { 46.0 };
        top += ((room - label_h - 2.0 * row_h - 26.0) * 0.5).max(0.0);
        let song = Rect::new(left, top, w, label_h);
        let brand = model.t("官方曲目", "BUILT IN");
        self.scene
            .label(song, "Unary", if wide { 38.0 } else { 27.0 }, c.text, 800, Align::Left);
        let author = Rect::new(left + if wide { 131.0 } else { 94.0 }, top + 2.0, 64.0, label_h);
        self.scene.label(author, "urntt", 16.0, c.muted, 500, Align::Left);
        self.scene.label(song, brand, 11.0, c.accent, 750, Align::Right);
        top = song.bottom() + if room >= 255.0 { 12.0 } else { 6.0 };
        let choices = [
            (
                Sample::Adx,
                Icon::Ring,
                PINK,
                model.t("圆环式", "Ring"),
                "ADX   /   Re:Master 14",
            ),
            (
                Sample::Pez,
                Icon::Lines,
                MINT,
                model.t("下落式", "Falling"),
                "PEZ   /   IN Lv.14",
            ),
        ];
        for (which, icon, color, label, info) in choices {
            let r = Rect::new(left, top, w, row_h);
            self.scene.panel(r, 12.0, Paint::hex(c.raised));
            let cx = left + if wide { 36.0 } else { 26.0 };
            let size = if row_h < 60.0 { 15.0 } else { 19.0 };
            self.scene.disc(cx, r.cy(), size, Paint::hex(color));
            self.scene.icon(icon, cx, r.cy(), 19.0, INK);
            let name = Rect::new(cx + size + 13.0, r.cy() - 23.0, w - 95.0, 25.0);
            self.scene.label(name, label, 16.0, c.text, 700, Align::Left);
            self.scene.label(
                Rect {
                    y: r.cy(),
                    h: 21.0,
                    ..name
                },
                info,
                12.0,
                c.muted,
                500,
                Align::Left,
            );
            self.scene.icon(Icon::Right, r.right() - 24.0, r.cy(), 19.0, c.text);
            self.bind(r, Action::Sample(which));
            top = r.bottom() + 10.0;
        }
    }

    pub(super) fn settings(&mut self, model: &mut Model, area: Rect) {
        use Setting::*;
        let c = self.colors;
        let wide = area.w >= 900.0;
        let width = (area.w - if wide { 84.0 } else { 32.0 }).min(if wide { 1120.0 } else { 680.0 });
        let left = area.cx() - width * 0.5;
        let y = area.y + if area.h < 400.0 { 4.0 } else { 22.0 };
        self.scene.label(
            Rect::new(left, y, width, 42.0),
            model.t("设置", "Settings"),
            24.0,
            c.text,
            800,
            Align::Left,
        );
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
        if area.w >= 620.0 {
            self.scene.label(
                Rect::new(left, y, width, 42.0),
                model.sound_status(),
                12.0,
                c.muted,
                500,
                Align::Right,
            );
        }
        let top = y + 53.0;
        let available = area.bottom() - top - 14.0;
        let params = [
            (Language, model.t("语言", "Language")),
            (Theme, model.t("外观", "Theme")),
            (Auto, model.t("自动演示", "Auto demo")),
            (Pitch, model.t("保持音高", "Keep pitch")),
            (Music, model.t("音乐", "Music")),
            (Hits, model.t("打击音", "Hit sounds")),
            (Guide, model.t("正解音", "Timing guide")),
            (Offset, model.t("画面偏移", "Visual offset")),
            (FrameRate, model.t("帧率上限", "Frame limit")),
            (Vsync, model.t("垂直同步", "VSync")),
            (Monitor, model.t("性能监视器", "Performance")),
            (Effects, model.t("打击特效", "Hit effects")),
            (Trails, model.t("触点轨迹", "Contacts")),
            (Hud, model.t("演示成绩", "Demo score")),
            (Wave, model.t("波形", "Waveform")),
            (Density, model.t("音符密度", "Note density")),
        ];
        let rows = if wide { params.len() / 2 } else { params.len() };
        let h = (available / rows as f32).clamp(48.0, 70.0);
        self.scroll_limit = (h * rows as f32 - available).max(0.0);
        model.settings_scroll = model.settings_scroll.clamp(0.0, self.scroll_limit);
        let w = if wide { width * 0.5 - 10.0 } else { width };
        for (index, (setting, title)) in params.into_iter().enumerate() {
            let x = left + (index / rows) as f32 * (w + 20.0);
            let yy = top + (index % rows) as f32 * h - model.settings_scroll;
            let r = Rect::new(x, yy, w, h - 6.0);
            if r.y >= top - 0.1 && r.bottom() <= area.bottom() - 6.0 {
                self.setting(model, setting, title, r);
            } else {
                self.offscreen(Action::Adjust(setting), r, top, area.bottom() - 6.0);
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
    }

    fn setting(&mut self, model: &Model, key: Setting, name: &str, r: Rect) {
        use Setting::*;
        let c = self.colors;
        let s = &model.settings;
        let number = |v: f32| (format!("{:.0}%", v * 100.0), Some(v));
        let toggle = |v: bool| {
            (
                if v { model.t("开", "On") } else { model.t("关", "Off") }.to_string(),
                None,
            )
        };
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
            Pitch => toggle(s.controls.pitch == PitchMode::Keep),
            Music => number(s.controls.music),
            Hits => number(s.controls.hits),
            Guide => number(s.controls.guide),
            Offset => (
                format!("{:+} ms", s.offset_ms),
                Some((s.offset_ms + OFFSET_LIMIT_MS) as f32 / (2 * OFFSET_LIMIT_MS) as f32),
            ),
            FrameRate if s.fps == 0 => (model.t("不限", "Unlimited").to_owned(), None),
            FrameRate => (format!("{} FPS", s.fps), None),
            Vsync => toggle(s.vsync),
            Monitor => toggle(s.monitor),
            Effects => toggle(s.layers.effects),
            Trails => toggle(s.layers.contacts),
            Hud => toggle(s.hud),
            Wave => toggle(s.wave),
            Density => toggle(s.density),
        };
        self.scene.panel(r, 10.0, Paint::hex(c.surface));
        let title = Rect::new(r.x + 14.0, r.y, 115.0, r.h);
        self.scene.label(title, name, 14.0, c.text, 550, Align::Left);
        let action = Action::Adjust(key);
        if let Some(progress) = slider {
            let rect = Rect::new(r.x + 126.0, r.y, r.w - 208.0, r.h);
            self.scene
                .label(r.inset(14.0, 0.0), value, 13.0, c.text, 500, Align::Right);
            let x = rect.x + rect.w * progress;
            self.scene
                .line((rect.x, r.cy()), (rect.right(), r.cy()), 4.0, Paint::hex(c.raised));
            self.scene
                .line((rect.x, r.cy()), (x, r.cy()), 4.0, Paint::hex(c.accent));
            self.scene.disc(x, r.cy(), 6.0, Paint::hex(c.accent));
            self.bind(rect, action);
        } else {
            self.scene
                .label(r.inset(35.0, 0.0), value, 14.0, c.accent, 650, Align::Right);
            self.scene.icon(Icon::Down, r.right() - 18.0, r.cy(), 13.0, c.muted);
            self.bind(r, action);
        }
    }
}
