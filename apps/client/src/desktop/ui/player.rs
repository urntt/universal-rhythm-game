//! Chart stage, local file identity and the automatic performance overlay.

use urg_gameplay::demo::Value;
use urg_urc::PlayfieldKind;

use super::*;
use crate::Field;

impl Ui {
    pub(super) fn player(&mut self, model: &mut Model, area: Rect) {
        let Some(song) = model.song.as_ref() else { return };
        let audible = model.audible();
        let sampled = song
            .player
            .sample(audible, None, f64::from(model.visual_offset_ms()) / 1000.0);
        let movie = model.movie_frame(sampled.visual, song.player.is_playing(audible));
        let Some(song) = model.song.as_ref() else { return };
        let settings = &model.settings;
        let player = &song.player;
        let narrow = area.w < 720.0;
        let compact = area.h < 290.0;
        let r = area.inset(if narrow { 6.0 } else { 18.0 }, 0.0);
        let pad = if narrow { 12.0 } else { 24.0 };
        let x = r.x + pad;
        let top = r.y + if compact { 8.0 } else { pad };
        let radius = if narrow { 12.0 } else { 18.0 };
        let ring = player.view().field() == PlayfieldKind::Ring;
        self.scene.panel(r, radius, Paint::hex(0x141526));
        if settings.brightness > 0.0
            && let Some(background) = movie.as_ref().or(song.cover.as_ref())
        {
            self.scene
                .picture(background, r, radius, (settings.brightness / 100.0) as f32);
        }
        self.scene.panel(r, radius, Paint::hex(0x100f21).fade(0.52));
        self.scene.panel(r, radius, Paint::hex(WHITE).fade(0.10).stroke(1.0));
        let portrait = narrow && r.h >= r.w + 138.0;
        let game = if portrait {
            Rect::new(r.x, r.y + 92.0, r.w, r.h - 138.0)
        } else {
            r
        };
        let result = self.scene.stage.draw(
            player,
            sampled.visual,
            [f64::from(game.w), f64::from(game.h)],
            settings.active_layers(),
        );
        self.scene.game(game);

        let cover_size = if narrow || compact { 36.0 } else { 54.0 };
        let mut text_x = x;
        if song.has_cover_slot() {
            let art = Rect::new(x, top, cover_size, cover_size);
            if let Some(cover) = &song.cover {
                self.scene.picture(cover, art, 9.0, 1.0);
            } else {
                self.scene.panel(art, 9.0, Paint::hex(INK));
                self.scene.icon(Icon::Pulse, art.cx(), art.cy(), art.w * 0.56, MUTED);
            }
            text_x = art.right() + 12.0;
        }
        let title = Rect::new(
            text_x,
            top - 3.0,
            (r.cx() - text_x - 5.0).min(270.0),
            cover_size * 0.6 + 3.0,
        );
        let small = narrow || compact;
        self.scene.label(
            title,
            song.title(),
            if small { 16.0 } else { 23.0 },
            WHITE,
            800,
            Align::Left,
        );
        self.scene.label(
            Rect::new(text_x, title.bottom(), title.w, cover_size * 0.46),
            &player.source().document().metadata.artist,
            if small { 11.0 } else { 14.0 },
            MUTED,
            500,
            Align::Left,
        );

        if !compact || r.w >= 560.0 {
            let y = top + cover_size + if small { 8.0 } else { 16.0 };
            let level = song.level();
            let w = (level.chars().count() as f32 * 8.4 + 46.0)
                .clamp(102.0, 194.0)
                .min(r.w * 0.52);
            let badge = Rect::new(x, y, w, if small { 29.0 } else { 34.0 });
            let multiple = player.source().document().charts.len() > 1;
            self.scene.panel(badge, 9.0, Paint::hex(0x20182c).fade(0.92));
            self.scene.panel(badge, 9.0, Paint::hex(PINK).fade(0.52).stroke(1.0));
            let label = Rect::new(
                badge.x + 10.0,
                badge.y,
                badge.w - if multiple { 34.0 } else { 20.0 },
                badge.h,
            );
            self.scene.label(
                label,
                level,
                if small { 12.0 } else { 13.0 },
                0xffafd2,
                700,
                Align::Center,
            );
            if multiple {
                self.scene
                    .icon(Icon::Down, badge.right() - 16.0, badge.cy(), 14.0, PINK);
                self.bind(badge, Action::Difficulty);
            }
            let width = if small { 38.0 } else { 98.0 };
            let short = small && badge.right() + width * 2.0 + 14.0 < r.right() - pad;
            let bx = if short { r.right() - pad - width * 2.0 } else { x };
            let by = if short { y } else { badge.bottom() + 10.0 };
            if by + 32.0 < r.bottom() - 25.0 {
                let pane = Rect::new(bx - 3.0, by - 3.0, width * 2.0 + 6.0, 38.0);
                self.scene.panel(pane, 11.0, Paint::hex(0x0c0c18).fade(0.8));
                for (i, (field, icon, name)) in [
                    (Field::Ring, Icon::Ring, model.t("圆环", "Ring")),
                    (Field::Lines, Icon::Lines, model.t("下落", "Falling")),
                ]
                .into_iter()
                .enumerate()
                {
                    let active = (field == Field::Ring) == ring;
                    let color = if active { INK } else { MUTED };
                    let cell = Rect::new(bx + width * i as f32, by, width, 32.0);
                    if active {
                        self.scene.panel(cell, 8.0, Paint::hex(WHITE));
                    }
                    self.scene.icon(icon, cell.x + 19.0, cell.cy(), 17.0, color);
                    if !small {
                        self.scene.label(
                            Rect::new(cell.x + 33.0, by, width - 38.0, 32.0),
                            name,
                            13.0,
                            color,
                            700,
                            Align::Center,
                        );
                    }
                    self.bind(cell, Action::Switch(field));
                }
            }
        }

        if let Some(state) = result.filter(|_| settings.hud) {
            let score_width = (r.w * 0.45).min(265.0);
            let side = r.right() - pad - score_width;
            let heading = if ring {
                model.t("达成率", "ACHIEVEMENT")
            } else {
                model.t("分数", "SCORE")
            };
            let score = match state.score {
                Value::Achievement(value) => format!("{value:.4}%"),
                Value::Points(value) => format!("{value:07}"),
            };
            self.scene.label(
                Rect::new(side, top - 2.0, score_width, 16.0),
                heading,
                11.0,
                MUTED,
                700,
                Align::Right,
            );
            let points = Rect::new(side, top + 12.0, score_width, if small { 26.0 } else { 46.0 });
            self.scene
                .label(points, score, if small { 20.0 } else { 34.0 }, WHITE, 800, Align::Right);
            if state.combo > 0 {
                // Keep the middle clear for crossing slides and simultaneous notes when the frame allows it.
                let aside = !small && r.w >= r.h + 388.0;
                let font = if aside {
                    39.0
                } else {
                    (game.w.min(game.h) * 0.06).clamp(17.0, 33.0)
                };
                let center = if aside {
                    points.bottom() + 58.0
                } else if portrait {
                    game.y + 12.0
                } else if ring {
                    game.cy()
                } else {
                    game.y + game.h * 0.155
                };
                let mid = if aside {
                    r.right() - pad - 200.0
                } else {
                    game.cx() - 100.0
                };
                let align = if aside { Align::Right } else { Align::Center };
                self.scene.label(
                    Rect::new(mid, center - font * 0.73, 200.0, font * 1.32),
                    state.combo.to_string(),
                    font,
                    WHITE,
                    800,
                    align,
                );
                self.scene.label(
                    Rect::new(mid, center + font * 0.48, 200.0, 17.0),
                    "C O M B O",
                    if small { 9.0 } else { 12.0 },
                    MUTED,
                    700,
                    align,
                );
                let recent = state
                    .last
                    .is_some_and(|hit| sampled.visual - hit.at < 0.42 * settings.rate);
                if recent && !compact {
                    let grade = if ring { "CRITICAL PERFECT" } else { "PERFECT" };
                    self.scene.label(
                        Rect::new(mid, center + font * 0.48 + 18.0, 200.0, 20.0),
                        grade,
                        if narrow { 10.0 } else { 12.0 },
                        0xffdd84,
                        800,
                        align,
                    );
                }
            }
        }

        let y = r.bottom() - if compact { 23.0 } else { 34.0 };
        let mut left = x;
        if settings.auto {
            self.scene.icon(Icon::Pulse, left + 9.0, y, 17.0, MINT);
            self.scene.label(
                Rect::new(left + 25.0, y - 12.0, 48.0, 24.0),
                "AUTO",
                12.0,
                MINT,
                800,
                Align::Left,
            );
            left += 76.0;
        }
        let at = player.timeline().locate(sampled.at);
        let bpm = player.timeline().bpm_at(sampled.at).to_f64();
        self.scene.label(
            Rect::new(left, y - 12.0, 87.0, 24.0),
            format!("{bpm:.1} BPM"),
            12.0,
            WHITE,
            600,
            Align::Left,
        );
        left += 88.0;
        if player.view().report().is_some() {
            self.scene.label(
                Rect::new(left, y - 12.0, 120.0, 24.0),
                model.t("近似映射", "Approximate"),
                12.0,
                0xffdb83,
                700,
                Align::Left,
            );
        } else if !small {
            let pos = format!(
                "{} {}  ·  {}",
                model.t("小节", "Bar"),
                at.measure.saturating_add(1),
                (at.beat_in_measure as i32).saturating_add(1)
            );
            self.scene.label(
                Rect::new(left, y - 12.0, 158.0, 24.0),
                pos,
                12.0,
                MUTED,
                500,
                Align::Left,
            );
        }
        let full = Rect::new(r.right() - pad - 32.0, y - 18.0, 36.0, 36.0);
        if settings.monitor && !narrow {
            let info = format!("{}  ·  {}", model.backend, model.monitor);
            self.scene.label(
                Rect::new(full.x - 280.0, y - 12.0, 260.0, 24.0),
                info,
                12.0,
                MINT,
                600,
                Align::Right,
            );
        }
        self.symbol(full, Icon::Full, WHITE, Action::Fullscreen);
    }
}
