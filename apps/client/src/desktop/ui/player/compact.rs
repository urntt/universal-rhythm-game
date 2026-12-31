//! Small previews keep the playfield, its labels and its touch targets separate.

use urg_client::Sample;

use super::*;

const GRADE_WIDTH: f32 = 96.0;

pub(super) struct Layout {
    pub game: Rect,
    track: Rect,
    score: Rect,
    combo: Rect,
    status: Rect,
    difficulty: Rect,
    fields: Rect,
    full: Rect,
}

impl Layout {
    pub fn new(r: Rect, wide_monitor: bool) -> Self {
        const STATUS: f32 = 76.0;
        const FIELDS: f32 = 2.0 * FIELD_ICON_WIDTH;
        const FULL: f32 = 36.0;
        const FOOTER: f32 = 64.0;
        const GAP: f32 = 8.0;
        let (left, top, right, bottom) = (r.x + GAP, r.y + 4.0, r.right() - GAP, r.bottom() - 4.0);
        let tall = r.h >= r.w + 168.0;
        let grade = r.h >= REGULAR_HEIGHT;
        let header = if grade { 64.0 } else { 46.0 } + if tall { 40.0 } else { 0.0 };
        // Use the arrangement that leaves the larger square clear for the ring.
        // Keep the two-line frame monitor on wide but shallow windows.
        let min_width = if wide_monitor {
            FRAME_SUMMARY_WIDTH
        } else if grade {
            GRADE_WIDTH
        } else {
            STATUS
        };
        let margin = GAP + 6.0;
        let column = min_width + margin;
        if wide_monitor || r.w - 2.0 * column >= r.h - header - FOOTER {
            let side = ((r.w - r.h) * 0.5).clamp(column, FRAME_SUMMARY_WIDTH + margin);
            // Only the left column needs the full monitor width. Borrow
            // unused space on the right before reducing the ring diameter.
            let right_side = (r.w - side - (bottom - top)).max(GRADE_WIDTH + margin).min(side);
            let w = side - margin;
            let hud = right_side - margin;
            let full = Rect::new(right - FULL, bottom - FULL, FULL, FULL);
            let fields = Rect::new(right - FIELDS, full.y - 6.0 - FIELD_HEIGHT, FIELDS, FIELD_HEIGHT);
            Self {
                game: Rect::new(r.x + side, top, r.w - side - right_side, bottom - top),
                track: Rect::new(left, top, w, 36.0),
                score: Rect::new(right - hud, top, hud, 32.0),
                combo: Rect::new(right - hud, top + 33.0, hud, fields.y - top - 37.0),
                status: Rect::new(left, bottom - 60.0, w, 58.0),
                difficulty: Rect::new(left, top + 41.0, w.min(194.0), 30.0),
                fields,
                full,
            }
        } else {
            let center = (r.w * 0.28).clamp(GRADE_WIDTH, 144.0);
            let w = (right - left - if tall { 0.0 } else { center }) / 2.0 - 4.0;
            let cy = bottom - 28.0;
            let full = Rect::new(right - FULL, cy - FULL / 2.0, FULL, FULL);
            let fields = Rect::new(full.x - GAP - FIELDS, cy - FIELD_HEIGHT / 2.0, FIELDS, FIELD_HEIGHT);
            let status = Rect::new(left, cy - 27.0, STATUS, 54.0);
            let x = status.right() + GAP;
            Self {
                game: Rect::new(r.x + 4.0, r.y + header, r.w - 8.0, r.h - header - FOOTER),
                track: Rect::new(left, top, w, 36.0),
                score: Rect::new(right - w, top, w, 36.0),
                combo: Rect::new(
                    r.cx() - center / 2.0,
                    top + if tall { 40.0 } else { 0.0 },
                    center,
                    if grade { 54.0 } else { 36.0 },
                ),
                status,
                difficulty: Rect::new(x, fields.y, (fields.x - x - GAP).min(194.0), fields.h),
                fields,
                full,
            }
        }
    }
}

impl Ui {
    // The pending global effect is drawn in the middle of this layout, after its title, score and combo.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn compact_preview(
        &mut self,
        model: &Model,
        song: &Song,
        sample: Sample,
        result: Option<State>,
        layout: Layout,
        playing: bool,
        global: Option<(Rect, super::Effects)>,
    ) {
        let Layout {
            track,
            score,
            combo,
            status,
            difficulty,
            fields,
            full,
            ..
        } = layout;
        let ring = song.player.view().field() == PlayfieldKind::Ring;
        if !self.media_notice(model, song, track) {
            let mut title = track;
            if track.w >= 122.0 && song.has_cover_slot() {
                self.cover(song, Rect::new(track.x, track.y, 36.0, 36.0));
                title.x += 42.0;
                title.w -= 42.0;
            }
            self.scene
                .name(Rect { h: 20.0, ..title }, song.title(), 15.0, WHITE, 800, Align::Left);
            self.scene.name(
                Rect::new(title.x, title.y + 20.0, title.w, 16.0),
                &song.player.source().document().metadata.artist,
                11.0,
                MUTED,
                500,
                Align::Left,
            );
        }
        if let Some(state) = result.filter(|_| model.settings.hud) {
            let (heading, value) = score_text(model, state.score);
            let points = Rect::new(score.x, score.y + 13.0, score.w, score.h - 13.0);
            self.scene
                .label(Rect { h: 13.0, ..score }, heading, 10.0, MUTED, 700, Align::Right);
            self.scene
                .label(points, value, (score.w / 6.0).min(18.0), WHITE, 800, Align::Right);
            if state.combo > 0 {
                let align = if combo.x > layout.game.cx() {
                    Align::Right
                } else {
                    Align::Center
                };
                let show_grade = combo.h >= 46.0 && combo.w >= GRADE_WIDTH;
                let y = combo.cy() - if show_grade { 23.0 } else { 15.0 };
                self.scene.label(
                    Rect::new(combo.x, y, combo.w, 18.0),
                    state.combo.to_string(),
                    16.0,
                    WHITE,
                    800,
                    align,
                );
                self.scene.label(
                    Rect::new(combo.x, y + 18.0, combo.w, 12.0),
                    "COMBO",
                    9.0,
                    MUTED,
                    700,
                    align,
                );
                if show_grade && let Some(grade) = recent_grade(state, ring, sample.visual, model.settings.rate) {
                    self.scene.label(
                        Rect::new(combo.x, y + 30.0, combo.w, 16.0),
                        grade,
                        9.0,
                        0xffdd84,
                        800,
                        align,
                    );
                }
            }
        }

        // A global effect covers the title, score and combo drawn so far (D807).
        if let Some((area, (time, passes, programs))) = global {
            self.scene.screen_effects(area, time, passes, programs, true);
        }
        self.level_badge(song, Self::level_label(model, song), difficulty, true);
        self.field_buttons(model, ring, fields);
        self.symbol(full, Icon::Full, WHITE, Action::Fullscreen);
        let wide = status.w >= FRAME_SUMMARY_WIDTH;
        let mut line = Rect { h: 18.0, ..status };
        if model.settings.auto {
            self.scene.icon(Icon::Pulse, line.x + 8.0, line.cy(), 15.0, MINT);
            self.scene.label(
                Rect::new(line.x + 20.0, line.y, 50.0, 18.0),
                "AUTO",
                11.0,
                MINT,
                800,
                Align::Left,
            );
            if wide {
                line.x += 76.0;
                line.w -= 76.0;
            } else {
                line.y += line.h;
            }
        }
        if song.player.view().report().is_some() {
            self.scene.label(
                line,
                model.t("近似映射", "Approximate"),
                11.0,
                0xffdb83,
                700,
                Align::Left,
            );
        } else {
            let bpm = song.player.timeline().bpm_at(sample.at).to_f64();
            self.scene
                .label(line, super::tempo_text(bpm), 11.0, WHITE, 600, Align::Left);
        }
        if model.settings.monitor {
            let h = if wide { 40.0 } else { line.h };
            self.frame_stats(model, Rect::new(status.x, status.bottom() - h, status.w, h), playing);
        }
    }
}
