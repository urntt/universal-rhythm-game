//! Timeline and playback controls.

use super::*;
use crate::Language;
use crate::model::Speed;

// A column can span many density buckets, or only part of one when
// zoomed in. Take the busiest bucket touching the half-open time range.
fn column_density(counts: &[u32], bucket: f64, start: f64, end: f64, error: f64) -> u32 {
    if counts.is_empty() {
        return 0;
    }
    // The boundary near time zero can result from subtracting two much larger times.
    let index = |time: f64| {
        let value = time / bucket;
        let nearest = value.round();
        if (value - nearest).abs() <= error / bucket {
            nearest
        } else {
            value
        }
    };
    let first = index(start).floor().max(0.0) as usize;
    let last = (index(end).ceil().max(0.0) as usize).min(counts.len());
    counts
        .get(first..last)
        .and_then(|part| part.iter().max())
        .copied()
        .unwrap_or(0)
}

// Skip a crowded cluster in one search. Recompute the visible subset after zooming,
// without changing the measure grid used by keyboard stepping.
fn visible_ticks(mut times: &[f64], start: f64, end: f64, width: f32, spacing: f64) -> impl Iterator<Item = f64> + '_ {
    let gap = (end - start) * (spacing / f64::from(width.max(1.0))).max(1.0 / 1024.0);
    times = &times[times.partition_point(|&at| at < start)..];
    std::iter::from_fn(move || {
        let &at = times.first()?;
        if at >= end {
            return None;
        }
        let next = at + gap;
        times = &times[times.partition_point(|&time| time <= at || time < next)..];
        Some(at)
    })
}

fn time(seconds: f64) -> String {
    let mark = if seconds < 0.0 { "−" } else { "" };
    let cs = (seconds.abs() * 100.0).round() as u64;
    format!("{mark}{}:{:02}.{:02}", cs / 6000, cs / 100 % 60, cs % 100)
}

impl Ui {
    pub(super) fn controls(&mut self, model: &mut Model, area: Rect, at: f64, playing: bool) {
        if at < model.timeline[0] || at > model.timeline[1] {
            model.center(at);
        }
        let Some(song) = model.song.as_ref() else { return };
        let c = self.colors;
        let small = area.w < COMPACT;
        let short = area.h < 100.0;
        let inset = if small { 14.0 } else { 30.0 };
        let label_w = if small { 60.0 } else { 80.0 };
        let h = if short { 28.0 } else { 42.0 };
        let first = Rect::new(inset, area.y + if short { 5.0 } else { 12.0 }, label_w, h);
        let last = Rect {
            x: area.w - inset - label_w,
            ..first
        };
        let font = if small { 11.0 } else { 13.0 };
        self.scene.label(first, time(at), font, c.text, 650, Align::Left);
        self.scene
            .label(last, time(song.player.end()), font, c.muted, 600, Align::Right);
        let mut left = first.right();
        if !self.seeking {
            self.resume_label = model.resume_position();
        }
        if let Some(position) = self.resume_label {
            let clock = time(position);
            let clock = clock.strip_suffix(".00").unwrap_or(&clock);
            let label = match model.settings.language {
                Language::Chinese => format!("从 {clock} 续播"),
                Language::English => format!("Resume {clock}"),
            };
            let width = if small { 108.0 } else { 134.0 };
            let button = Rect::new(left, first.cy() - 14.0, width, 28.0);
            self.scene.panel(button, 14.0, Paint::hex(PINK));
            self.scene.label(button, label, font, INK, 700, Align::Center);
            self.bind(button, Action::Resume);
            left = button.right() + 8.0;
        }
        let wave = Rect::new(left, first.y, last.x - left, h);
        self.wave(model, wave, at);
        self.bind(wave, Action::Seek);

        let cy = wave.bottom() + if short { 24.0 } else { 34.0 };
        let mid = area.cx();
        let icon = if playing { Icon::Pause } else { Icon::Play };
        let radius = if short { 19.0 } else { 23.0 };
        self.scene.disc(mid, cy, radius, Paint::hex(PINK));
        self.scene.icon(icon, mid, cy, 21.0, INK);
        self.bind(
            Rect::new(mid - radius, cy - radius, radius * 2.0, radius * 2.0),
            Action::Toggle,
        );
        // The step unit sits beside the step buttons it sets, and zoom joins the other tools on the right, as on
        // the web player (D798). Narrow windows keep the unit on the second row.
        // On the right, as on the web player: volume, view options, zoom, then the list of shortcuts (D823, D826).
        let zoom_offset = if small {
            100.0
        } else {
            area.right() - inset - 80.0 - mid
        };
        for (offset, icon, action) in [
            (-100.0, Icon::Start, Action::Start),
            (-54.0, Icon::Left, Action::Step(-1)),
            (54.0, Icon::Right, Action::Step(1)),
            (zoom_offset, Icon::Zoom, Action::Zoom),
        ] {
            self.symbol(
                Rect::new(mid + offset - 18.0, cy - 18.0, 36.0, 36.0),
                icon,
                c.text,
                action,
            );
        }
        let row = if small && !short { cy + 52.0 } else { cy };
        let loop_on = song.pending_loop.is_some() || song.player.transport().loop_range().is_some();
        let has_marks = !song.player.bookmarks().list().is_empty();
        if !short || area.w >= 480.0 {
            let x = if small && !short { mid - 152.0 } else { inset };
            let w = if small { 74.0 } else { 92.0 };
            let r = Rect::new(x, row - 17.0, w, 34.0);
            self.scene.panel(r, 9.0, Paint::hex(c.surface));
            self.scene.panel(r, 9.0, Paint::hex(c.muted).fade(0.22).stroke(1.0));
            // Nightcore can add a third decimal. On compact layouts keep the full number and the menu arrow.
            let compact_rate = small && model.settings.nightcore;
            if !compact_rate {
                self.scene.icon(Icon::Speed, r.x + 16.0, r.cy(), 17.0, c.muted);
            }
            // A chevron shows that the button opens a list (D794).
            self.scene.icon(Icon::Down, r.right() - 13.0, r.cy(), 12.0, c.muted);
            let left = if compact_rate { 6.0 } else { 26.0 };
            let text = Rect::new(r.x + left, r.y, w - left - 20.0, r.h);
            // The list opens with the rate ready to type, which may fall between the listed ones (D814).
            match model.speed_edit.as_ref().filter(|edit| edit.which == Speed::Rate) {
                Some(edit) => {
                    let field = Rect::new(r.x + 25.0, r.y + 5.0, w - 44.0, r.h - 10.0);
                    self.scene.panel(field, 6.0, Paint::hex(c.raised));
                    self.scene.panel(r, 9.0, Paint::hex(c.accent).fade(0.9).stroke(1.0));
                    let line = edit.editor.display(&edit.text, 8);
                    self.input(
                        Action::EditSpeed(Speed::Rate),
                        field.inset(4.0, 0.0),
                        line,
                        "",
                        13.0,
                        600,
                    );
                }
                None => self.scene.label(
                    text,
                    crate::model::rate_label(model.settings.playback_rate()),
                    if model.settings.nightcore { 12.0 } else { 14.0 },
                    if model.settings.nightcore { c.accent } else { c.text },
                    600,
                    Align::Center,
                ),
            }
            self.bind(r, Action::Speed);
            if !small || !short {
                // The note speed opens a slider above its button, and its value can be typed (D813): the ring's
                // tap speed on the ring, the falling view's multiplier otherwise, each kept on its own.
                let which = model.view_speed();
                let (sw, gap) = if small { (80.0, 5.0) } else { (96.0, 7.0) };
                let r = Rect::new(x + w + gap, row - 17.0, sw, 34.0);
                let editing = model
                    .speed_edit
                    .as_ref()
                    .filter(|edit| edit.which == which && edit.popup);
                self.scene.panel(r, 9.0, Paint::hex(c.surface));
                let outline = if editing.is_some() { c.accent } else { c.muted };
                let fade = if editing.is_some() { 0.9 } else { 0.22 };
                self.scene.panel(r, 9.0, Paint::hex(outline).fade(fade).stroke(1.0));
                let icon = if which == Speed::Ring { Icon::Ring } else { Icon::Lines };
                let lead = if small { 13.0 } else { 16.0 };
                // A small button gives its icon's room to the typed value.
                if !(small && editing.is_some()) {
                    self.scene.icon(icon, r.x + lead, r.cy(), 15.0, c.muted);
                }
                let text = Rect::new(r.x + lead * 2.0 - 2.0, r.y, sw - lead * 2.0 - 6.0, r.h);
                match editing {
                    Some(edit) => {
                        let field = if small {
                            r.inset(5.0, 5.0)
                        } else {
                            Rect::new(r.x + lead * 2.0 - 4.0, r.y + 5.0, sw - lead * 2.0 - 2.0, r.h - 10.0)
                        };
                        self.scene.panel(field, 6.0, Paint::hex(c.raised));
                        let line = edit.editor.display(&edit.text, 8);
                        let action = Action::EditSpeed(which);
                        // The multiplier keeps its times sign in front of the typed digits.
                        let left = if which == Speed::Lines {
                            let mark = Rect::new(field.x + 5.0, field.y, 10.0, field.h);
                            self.scene.label(mark, "×", 13.0, c.muted, 600, Align::Left);
                            16.0
                        } else {
                            6.0
                        };
                        let typed = Rect::new(field.x + left, field.y, field.w - left - 4.0, field.h);
                        self.input(action, typed, line, "", 13.0, 600);
                        self.bind(field, action);
                        self.speed_popup(model, which, r, area);
                    }
                    None => {
                        let value = which.label(model.speed(which));
                        self.scene.label(text, value, 13.0, c.text, 600, Align::Center);
                        self.bind(r, Action::SpeedPopup);
                    }
                }
                let x = r.right() + gap;
                for (i, (icon, active, action)) in [
                    (Icon::Loop, loop_on, Action::Loop),
                    (Icon::Bookmark, has_marks, Action::Mark),
                ]
                .into_iter()
                .enumerate()
                {
                    let r = Rect::new(x + i as f32 * 40.0, row - 18.0, 36.0, 36.0);
                    self.symbol(r, icon, if active { c.accent } else { c.muted }, action);
                }
            }
        }
        let unit = model.unit_names();
        if !small || !short {
            let r = if small {
                Rect::new(
                    mid + 91.0,
                    row - 17.0,
                    72.0_f32.min(area.right() - 6.0 - mid - 91.0),
                    34.0,
                )
            } else {
                Rect::new(mid + 82.0, cy - 17.0, 86.0, 34.0)
            };
            self.scene.panel(r, 9.0, Paint::hex(c.surface));
            let text = Rect { w: r.w - 18.0, ..r };
            self.scene.label(
                text,
                format!("1 {}", unit[model.settings.unit]),
                13.0,
                c.text,
                600,
                Align::Center,
            );
            self.scene.icon(Icon::Down, r.right() - 13.0, r.cy(), 12.0, c.muted);
            self.bind(r, Action::Unit);
        }
        // The mixer and the view options open over the player, as on the web (D826).
        let open = |popup| if model.popup == Some(popup) { PINK } else { c.text };
        if small {
            // Volume comes before the view options, as in the full layout; the narrowest keeps only volume.
            let both = area.w >= 480.0;
            if area.w >= 430.0 {
                let x = area.right() - inset - if both { 80.0 } else { 36.0 };
                let r = Rect::new(x, cy - 18.0, 36.0, 36.0);
                self.symbol(r, Icon::Sound, open(Popup::Mixer), Action::Popup(Popup::Mixer));
            }
            if both {
                let r = Rect::new(area.right() - inset - 36.0, cy - 18.0, 36.0, 36.0);
                self.symbol(r, Icon::Sliders, open(Popup::View), Action::Popup(Popup::View));
            }
        } else {
            let keys = Rect::new(area.right() - inset - 36.0, cy - 18.0, 36.0, 36.0);
            let color = if model.shortcuts { PINK } else { c.text };
            self.symbol(keys, Icon::Keys, color, Action::Shortcuts);
            let view = Rect::new(area.right() - inset - 160.0, cy - 18.0, 36.0, 36.0);
            self.symbol(view, Icon::Sliders, open(Popup::View), Action::Popup(Popup::View));
            let sound = Rect::new(area.right() - inset - 222.0, cy - 18.0, 36.0, 36.0);
            self.symbol(sound, Icon::Sound, open(Popup::Mixer), Action::Popup(Popup::Mixer));
        }
    }

    fn wave(&mut self, model: &Model, r: Rect, at: f64) {
        let Some(song) = &model.song else { return };
        let c = self.colors;
        let [a, b] = model.timeline;
        let span = (b - a).max(f64::EPSILON);
        let x = |time: f64| r.x + r.w * ((time - a) / span).clamp(0.0, 1.0) as f32;
        let count = ((r.w / 2.0).floor() as usize).clamp(1, 4096);
        let width = r.w / count as f32;
        let peaks = song
            .waveform
            .as_ref()
            .filter(|_| model.settings.wave)
            .map(|w| w.columns(a, b, count));
        let counts = if model.settings.density {
            song.density.as_slice()
        } else {
            &[]
        };
        let high = counts.iter().copied().max().unwrap_or(1).max(1) as f32;
        let error = 4.0 * f64::EPSILON * a.abs().max(b.abs());
        let time = |i: usize| a + span * i as f64 / count as f64;
        let h = r.h * 0.5 - 3.0;
        let cursor = x(at);
        let middle = r.cy();
        let measure = Paint::hex(c.muted).fade(0.34);
        for time in visible_ticks(&song.measures, a, b, r.w, 6.0) {
            let xx = x(time);
            self.scene.line((xx, r.y + 3.0), (xx, r.bottom() - 3.0), 1.0, measure);
        }
        self.scene
            .line((r.x, middle), (r.right(), middle), 1.0, Paint::hex(c.muted).fade(0.4));
        for i in 0..count {
            let xx = r.x + (i as f32 + 0.5) * width;
            let played = xx <= cursor;
            let color = Paint::hex(if played { c.accent } else { c.muted });
            let density = column_density(counts, song.bucket, time(i), time(i + 1), error) as f32 / high;
            if density > 0.0 {
                self.scene.line(
                    (xx, middle + h * density),
                    (xx, middle - h * density),
                    width * 0.88,
                    color.fade(0.46),
                );
            }
            if let Some(peaks) = &peaks {
                let amount = h * (peaks[i].rms * 2.0).sqrt().min(1.0);
                let paint = color.fade(if played { 1.0 } else { 0.64 });
                self.scene
                    .line((xx, middle - amount), (xx, middle + amount), width * 0.76, paint);
            }
        }
        let range = song.player.transport().loop_range();
        if let Some(range) = range {
            let left = x(range.start());
            let right = x(range.end());
            self.scene.panel(
                Rect::new(left, r.y, right - left, r.h),
                2.0,
                Paint::hex(c.accent).fade(0.17),
            );
        }
        // Anchor tempo changes at the bottom, opposite the bookmark and loop handles.
        let tempo = Paint::hex(if model.settings.light { 0x924600 } else { 0xffbe62 });
        for time in visible_ticks(&song.tempo_changes, a, b, r.w, 8.0) {
            let xx = x(time);
            self.scene
                .panel(Rect::new(xx - 1.0, r.bottom() - 8.0, 2.0, 8.0), 0.0, tempo);
            self.scene
                .panel(Rect::new(xx - 3.0, r.bottom() - 2.0, 6.0, 2.0), 0.0, tempo);
        }
        for mark in song.player.bookmarks().in_range(a, b) {
            let xx = x(mark.position);
            let color = Paint::hex(if model.settings.light { 0x08796b } else { MINT });
            self.scene.line((xx, r.y + 2.0), (xx, r.bottom() - 1.0), 1.6, color);
            self.scene.disc(xx, r.y + 2.0, 3.0, color);
        }
        for time in [range.map(|p| p.start()), range.map(|p| p.end()), song.pending_loop]
            .into_iter()
            .flatten()
        {
            if (a..=b).contains(&time) {
                self.scene
                    .line((x(time), r.y), (x(time), r.bottom()), 2.0, Paint::hex(c.accent));
                self.scene.disc(x(time), r.y, 3.4, Paint::hex(c.accent));
            }
        }
        self.scene
            .line((cursor, r.y), (cursor, r.bottom()), 2.0, Paint::hex(c.text));
        self.scene.disc(cursor, r.y + 1.0, 3.6, Paint::hex(c.text));
    }
}

impl Ui {
    /// The slider of a note speed above its button (D813), kept inside `area`.
    fn speed_popup(&mut self, model: &Model, which: Speed, button: Rect, area: Rect) {
        let c = self.colors;
        let stepper = which.stepper();
        let value = model.shown_speed(which);
        let w = 240.0_f32.min(area.w - 12.0);
        let x = button.x.clamp(area.x + 6.0, (area.right() - w - 6.0).max(area.x + 6.0));
        let scope = which
            .setting()
            .and_then(|key| model.local_scope(key).map(|local| (key, local)));
        let extra = if scope.is_some() { 30.0 } else { 0.0 };
        let pop = Rect::new(x, button.y - 76.0 - extra, w, 68.0 + extra);
        self.scene.panel(pop, 12.0, Paint::hex(c.raised));
        self.scene.panel(pop, 12.0, Paint::hex(c.muted).fade(0.3).stroke(1.0));
        let title = match which {
            Speed::Ring => model.t("圆环流速", "Ring speed"),
            Speed::Touch => model.t("Touch 速度", "Touch speed"),
            Speed::Growth => model.t("圆环音符出现速度", "Ring note growth"),
            Speed::SlideFade => model.t("Slide 淡入偏移", "Slide fade offset"),
            Speed::Lines => model.t("下落流速", "Falling speed"),
            Speed::Rate => model.t("播放速度", "Playback speed"),
        };
        let head = Rect::new(pop.x + 14.0, pop.y + 6.0, pop.w - 28.0, 22.0);
        self.scene.label(head, title, 12.0, c.muted, 600, Align::Left);
        self.scene
            .label(head, which.label(value), 12.0, c.text, 650, Align::Right);
        let track = Rect::new(pop.x + 14.0, pop.y + 30.0, pop.w - 28.0, 18.0);
        let at = track.x + track.w * stepper.share(value) as f32;
        self.scene.line(
            (track.x, track.cy()),
            (track.right(), track.cy()),
            4.0,
            Paint::hex(c.surface),
        );
        self.scene
            .line((track.x, track.cy()), (at, track.cy()), 4.0, Paint::hex(c.accent));
        self.scene.disc(at, track.cy(), 7.0, Paint::hex(c.accent));
        self.bind(track, Action::SlideSpeed(which));
        let ends = Rect::new(track.x, pop.y + 46.0, track.w, 18.0);
        self.scene
            .label(ends, which.label(stepper.min), 11.0, c.muted, 500, Align::Left);
        self.scene
            .label(ends, which.label(stepper.max), 11.0, c.muted, 500, Align::Right);
        if let Some((key, local)) = scope {
            self.scope_button(
                model,
                key,
                local,
                Rect::new(pop.x + 14.0, pop.y + 64.0, pop.w - 28.0, 30.0),
            );
        }
    }
}
