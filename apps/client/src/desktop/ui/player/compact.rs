//! Small previews keep the playfield, its labels and its touch targets separate.

use urg_client::Sample;

use super::*;

const GRADE_WIDTH: f32 = 96.0;

#[derive(Clone, Copy)]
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
        carried: &[Carried],
    ) {
        let carry = |element| carried.iter().copied().find(|part: &Carried| part.element == element);
        let Layout {
            track,
            score,
            combo,
            status,
            ..
        } = layout;
        let ring = song.player.view().field() == PlayfieldKind::Ring;
        if !self.media_notice(model, song, track) {
            let mut title = track;
            let name = carry(UiElement::Name);
            if track.w >= 122.0 && song.has_cover_slot() {
                // Phira's song name is text alone, so a carried one leaves the cover out (D808).
                if name.is_none() {
                    self.cover(song, Rect::new(track.x, track.y, 36.0, 36.0));
                }
                title.x += 42.0;
                title.w -= 42.0;
            }
            // The favorite button closes the title's row, and the name stops short of it (D823).
            title.w -= 26.0;
            let heading = Rect { h: 20.0, ..title };
            let byline = Rect::new(title.x, title.y + 20.0, title.w, 16.0);
            if !self.quiet {
                self.heart(model, title.right() + 2.0, heading.cy(), 24.0);
            }
            let artist = &song.player.source().document().metadata.artist;
            if let Some(part) = name {
                let pivot = (title.x, heading.cy());
                self.carried_text(part, pivot, 0.0, pivot, song.title(), (15.0, WHITE, 800, 1.0));
                self.carried_text(
                    part,
                    (title.x, byline.cy()),
                    0.0,
                    pivot,
                    artist,
                    (11.0, MUTED, 500, 1.0),
                );
            } else {
                self.scene.name(heading, song.title(), 15.0, WHITE, 800, Align::Left);
                self.scene.name(byline, artist, 11.0, MUTED, 500, Align::Left);
            }
        }
        let feedback = self.scene.stage.grade_style.feedback;
        let hud = result.filter(|_| model.settings.hud);
        if let Some(state) = hud.filter(|_| feedback.shows_result()) {
            let ScoreText {
                heading,
                value,
                secondary,
                ink,
                detail_ink,
            } = score_text(model, state, self.scene.stage.grade_style);
            // Reserve the same two rows even beside a compact ring or a carried score.
            let caption_ink = if secondary.is_some() { detail_ink } else { MUTED };
            let heading = secondary.as_deref().unwrap_or(&heading);
            let caption = Rect { h: 13.0, ..score };
            let points = Rect::new(score.x, score.y + 13.0, score.w, score.h - 13.0);
            let size = (score.w / 6.0).min(18.0);
            if let Some(part) = carry(UiElement::Score) {
                // Phira turns and scales the score about its top right corner.
                let pivot = (points.right(), caption.y);
                self.carried_text(
                    part,
                    (caption.right(), caption.cy()),
                    1.0,
                    pivot,
                    heading,
                    (10.0, caption_ink, 700, 1.0),
                );
                self.carried_text(
                    part,
                    (points.right(), points.cy()),
                    1.0,
                    pivot,
                    &value,
                    (size, ink, 800, 1.0),
                );
            } else {
                self.scene.label(caption, heading, 10.0, caption_ink, 700, Align::Right);
                self.scene.label(points, value, size, ink, 800, Align::Right);
            }
        }
        if let Some(state) = hud {
            let style = self.scene.stage.grade_style;
            let show_count = style.center_ready(state) && feedback.show_combo.unwrap_or(true);
            if show_count || self.scene.stage.combo_grade.is_some() {
                let align = if combo.x > layout.game.cx() {
                    Align::Right
                } else {
                    Align::Center
                };
                let height = if show_count { 46.0 } else { 16.0 };
                let show_grade = combo.h >= height && combo.w >= GRADE_WIDTH;
                let y = combo.cy() - if show_grade { 23.0 } else { 15.0 };
                let grade = self.scene.stage.combo_grade.as_ref().filter(|_| show_grade);
                let (value, caption) = center_text(model, state, style);
                let rows = [
                    (
                        carry(UiElement::ComboNumber),
                        Rect::new(combo.x, y, combo.w, 18.0),
                        value,
                        (16.0, WHITE, 800, 1.0),
                    ),
                    (
                        carry(UiElement::Combo),
                        Rect::new(combo.x, y + 18.0, combo.w, 12.0),
                        caption,
                        (9.0, MUTED, 700, 1.0),
                    ),
                ];
                let grade = grade.map(|grade| {
                    let row_y = if show_count { y + 30.0 } else { combo.cy() - 8.0 };
                    let row = Rect::new(combo.x, row_y, combo.w, 16.0);
                    (
                        carry(UiElement::Combo),
                        row,
                        grade.text.clone(),
                        (9.0 * grade.scale as f32, 0xffdd84, 800, grade.opacity as f32),
                    )
                });
                let grade = grade.filter(|&(part, row, _, (size, _, _, opacity))| {
                    let (at, anchor) = match align {
                        Align::Right => ((row.right(), row.cy()), 1.0),
                        _ => ((row.cx(), row.cy()), 0.5),
                    };
                    !self.scene.combo_image(at, anchor, size, opacity, part, false)
                });
                for (part, row, text, style) in rows.into_iter().filter(|_| show_count).chain(grade) {
                    match part {
                        Some(part) => {
                            let (at, anchor) = match align {
                                Align::Right => ((row.right(), row.cy()), 1.0),
                                _ => ((row.cx(), row.cy()), 0.5),
                            };
                            self.carried_text(part, at, anchor, at, &text, style);
                        }
                        None => self.scene.faded_label(row, text, style, align),
                    }
                }
            }
        }

        // A global effect covers the title, score and combo drawn so far (D807).
        if let Some((area, (time, passes, programs))) = global {
            self.scene.screen_effects(area, time, passes, programs, true);
        }
        if !self.quiet {
            self.compact_controls(model, song, sample, layout, ring);
        }
        if model.settings.monitor {
            let wide = status.w >= FRAME_SUMMARY_WIDTH;
            let h = if wide { 40.0 } else { 18.0 };
            self.frame_stats(model, Rect::new(status.x, status.bottom() - h, status.w, h), playing);
        }
    }

    /// The difficulty, view and fullscreen buttons and the status line, which playback hides a moment in (D831).
    fn compact_controls(&mut self, model: &Model, song: &Song, sample: Sample, layout: Layout, ring: bool) {
        let Layout {
            status,
            difficulty,
            fields,
            full,
            ..
        } = layout;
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
    }
}
