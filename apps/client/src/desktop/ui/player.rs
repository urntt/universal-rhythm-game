//! Chart stage, local file identity and the automatic performance overlay.

mod compact;

use urg_client::attach::Carried;
use urg_client::hud::{self, Guide, HudLayout, Part};
use urg_client::performance::GRAPH_SAMPLES;
use urg_client::screen::Pass;
use urg_client::screen::custom::Program;
use urg_gameplay::demo::{State, Value};
use urg_urc::PlayfieldKind;
use urg_urc::line::UiElement;

use super::*;
use crate::Field;
use crate::gpu::GraphicsMemory;
use crate::model::{FrameAudio, StageTime};
use crate::outputs::latency_text;
use crate::song::Song;

pub(super) fn buffer_rows(model: &Model, audio: FrameAudio) -> [(&'static str, String); 2] {
    let period = audio.callback.map_or_else(
        || model.t("— 帧", "— frames").to_owned(),
        |n| model.count(n, "帧", "frame", "frames"),
    );
    let queued = audio.queued_ms.map_or_else(|| "—".to_owned(), |n| format!("{n:.1} ms"));
    [
        (model.t("回调", "Callback"), period),
        (model.t("预混队列", "Mix queue"), queued),
    ]
}

pub(super) fn storage(bytes: u64) -> String {
    const KIB: u64 = 1024;
    const MIB: u64 = KIB * 1024;
    const GIB: u64 = MIB * 1024;
    if bytes < KIB {
        format!("{bytes} B")
    } else if bytes < MIB {
        format!("{:.1} KiB", bytes as f64 / KIB as f64)
    } else if bytes < GIB {
        format!("{:.2} MiB", bytes as f64 / MIB as f64)
    } else {
        format!("{:.2} GiB", bytes as f64 / GIB as f64)
    }
}

const REGULAR_HEIGHT: f32 = 290.0;
const FRAME_SUMMARY_WIDTH: f32 = 246.0;
const FIELD_ICON_WIDTH: f32 = 38.0;
const FIELD_HEIGHT: f32 = 32.0;
const FIELD_PADDING: f32 = 3.0;

struct ScoreText {
    heading: String,
    value: String,
    secondary: Option<String>,
    ink: u32,
    detail_ink: u32,
}

fn score_text(model: &Model, state: State, style: urg_client::grades::GradeStyle) -> ScoreText {
    let [primary, secondary] = style.scores(state);
    let colors = style.score_colors(state);
    let caption = |item: &urg_client::hud::Reading| model.t(item.zh, item.en).to_ascii_uppercase();
    if !style.feedback.show_score.unwrap_or(true) {
        return ScoreText {
            heading: caption(&secondary),
            value: secondary.text(),
            secondary: None,
            ink: colors.map_or(WHITE, |pair| pair[1]),
            detail_ink: MUTED,
        };
    }
    let [ink, detail_ink] = colors.unwrap_or([WHITE, MUTED]);
    let detail = style
        .feedback
        .show_progress
        .unwrap_or(false)
        .then(|| format!("{} {}", caption(&secondary), secondary.text()));
    ScoreText {
        heading: caption(&primary),
        value: primary.text(),
        secondary: detail,
        ink,
        detail_ink,
    }
}

fn center_text(model: &Model, state: State, style: urg_client::grades::GradeStyle) -> (String, String) {
    let item = style.center(state);
    (item.text(), model.t(item.zh, item.en).to_ascii_uppercase())
}

/// A frame's screen effects: chart time, the passes and the desktop text of each package shader (D796, D802).
pub(super) type Effects = (f32, Vec<Pass>, Vec<Option<String>>);

/// How opaque the combo under the notes is (D807): faded enough to read the notes over it, and readable alone.
const COMBO_OPACITY: f32 = 0.62;

/// Where the combo is drawn among the stage's layers (D809).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Place {
    /// On the ring's disc, under the notes.
    Floor,
    /// Under the whole stage, for a falling view approximated from a ring chart.
    Under,
    /// Over the lines and notes, for a chart shown as written, as Phira draws it.
    Over,
}

/// How far the HUD keeps from the stage's edges, and the size of the cover beside the title.
const HUD_PAD: f32 = 24.0;
const COVER_SIZE: f32 = 54.0;

/// How far above the stage's bottom the status line sits, clear of the falling view's default line.
fn status_inset(r: Rect) -> f32 {
    (r.h * 0.08).clamp(14.0, 34.0)
}

/// The fullscreen button and, beside it, the button that opens the layout editor (D819).
fn corner_buttons(r: Rect) -> (Rect, Rect) {
    let full = Rect::new(
        r.right() - HUD_PAD - 32.0,
        r.bottom() - status_inset(r).max(23.0) - 18.0,
        36.0,
        36.0,
    );
    (full, Rect::new(full.x - 66.0, full.y + 3.0, 58.0, 30.0))
}

/// Where the title, difficulty, score and status are laid out on the stage `r` before the user moves them, by
/// [`Part`]. The combo's entry is a placeholder, as it is laid out on the chart (D819).
fn hud_defaults(model: &Model, song: &Song, r: Rect, ring: bool) -> [Rect; Part::ALL.len()] {
    let left = r.x + HUD_PAD;
    let top = r.y + HUD_PAD;
    let cover_room = if song.has_cover_slot() { COVER_SIZE + 12.0 } else { 0.0 };
    let title_width = (r.cx() - left - cover_room - 5.0).min(270.0);
    // As wide as the title or artist is likely drawn, so a part docked to a side takes no more than it needs.
    let artist = &song.player.source().document().metadata.artist;
    let words = (rough_width(song.title(), 23.0) + 6.0 + HEART).max(rough_width(artist, 14.0));
    let title = Rect::new(
        left,
        top,
        cover_room + words.clamp(96.0, title_width.max(96.0)),
        COVER_SIZE,
    );
    let difficulty = Rect::new(left, top + COVER_SIZE + 16.0, 196.0, 44.0 + FIELD_HEIGHT);
    // The score is drawn from the right, so its part is as wide as its widest value.
    let widest = if ring { "101.0000%" } else { "1000000" };
    let score_width = (r.w * 0.45).min(265.0).min(rough_width(widest, 34.0) + 12.0);
    let score = Rect::new(r.right() - HUD_PAD - score_width, top - 2.0, score_width, 60.0);
    // The status line takes the row up to the layout button while the monitor's readings share it.
    let room = corner_buttons(r).1.x - 8.0 - left;
    let width = if model.settings.monitor { room } else { room.min(310.0) };
    let status = Rect::new(left, r.bottom() - status_inset(r) - 12.0, width, 24.0);
    [title, difficulty, score, Rect::default(), status]
}

/// The side of the favorite button beside the title (D823).
const HEART: f32 = 30.0;

/// The room between the chart and an open panel beside it (D829).
const PANEL_GAP: f32 = 12.0;
/// The narrowest chart worth drawing beside an open panel (D829).
const MIN_BESIDE_PANEL: f32 = 220.0;

impl Ui {
    /// The button that adds the open song to the favorites or takes it out, at `x` from its left and `cy`, filled
    /// in the accent color while the song is a favorite.
    fn heart(&mut self, model: &Model, x: f32, cy: f32, side: f32) {
        let r = Rect::new(x, cy - side * 0.5, side, side);
        let favorite = model.library.favorite();
        if favorite {
            self.scene.panel(r, side * 0.3, Paint::hex(PINK).fade(0.22));
        }
        self.symbol(r, Icon::Heart, if favorite { PINK } else { WHITE }, Action::Favorite);
    }
}

/// About how wide `text` is drawn at `size` pixels in the interface's bold face, erring wide: full-width characters
/// take the size and others two thirds of it.
fn rough_width(text: &str, size: f32) -> f32 {
    let wide = |c: char| c as u32 >= 0x1100 && !matches!(c as u32, 0x2000..=0x206f);
    text.chars().map(|c| if wide(c) { size } else { size * 0.66 }).sum()
}

fn to_box(area: Rect) -> hud::Box {
    hud::Box::new(area.x.into(), area.y.into(), area.w.into(), area.h.into())
}

/// The chart's own drawing area on `game`, for parts to snap to: the ring's square, or a falling chart's canvas.
fn chart_canvas(player: &urg_client::Player, game: Rect) -> Rect {
    let (width, height) = match player.view().scene() {
        urg_client::Scene::Lines(scene) => {
            let (w, h) = scene.canvas_size();
            (w as f32, h as f32)
        }
        urg_client::Scene::Ring { .. } => (1.0, 1.0),
    };
    let scale = (game.w / width).min(game.h / height);
    let (w, h) = (width * scale, height * scale);
    Rect::new(game.cx() - w / 2.0, game.cy() - h / 2.0, w, h)
}

/// Where the combo is laid out on `game`, as [`Ui::combo`] draws it with its caption and judgment (D819).
fn combo_box(ring: bool, game: Rect) -> Rect {
    let font = if ring {
        (game.w.min(game.h) * 0.075).clamp(17.0, 40.0)
    } else {
        (game.h * 0.05).clamp(17.0, 30.0)
    };
    let center = if ring { game.cy() } else { game.y + game.h * 0.14 };
    let (top, bottom) = (center - font * 0.62, center + font * 0.48 + 36.0);
    let w = (font * 3.0).max(130.0);
    Rect::new(game.cx() - w / 2.0, top, w, bottom - top)
}

impl Ui {
    pub fn can_mark_inputs(model: &Model) -> bool {
        model.settings.input_markers
            && model.page == Page::Player
            && model.song.is_some()
            && !model.editing_layout
            && model.menu.is_none()
            && model.popup.is_none()
            && !model.shortcuts
    }

    /// Phira's touch debug draws a radius of 0.04 in a field two units wide.
    /// Use the physical contact position, unaffected by chart or skin transforms.
    pub(super) fn draw_input_markers(&mut self, model: &Model) {
        if self.input_markers.is_empty() {
            return;
        }
        let Some(area) = self.scene.stage_area().filter(|_| Self::can_mark_inputs(model)) else {
            self.input_markers.clear();
            return;
        };
        let radius = (area.w * 0.02).clamp(11.0, 24.0);
        self.scene.clip(Some(area));
        for &[x, y] in self.input_markers.values() {
            if area.contains([x, y]) {
                self.scene.disc(x, y, radius, Paint::hex(0xff505d).fade(0.4));
                self.scene.disc(x, y, radius, Paint::hex(WHITE).fade(0.92).stroke(1.5));
                self.scene.disc(x, y, 2.5, Paint::hex(WHITE));
            }
        }
        self.scene.clip(None);
    }

    pub(super) fn player(&mut self, model: &mut Model, area: Rect, footer: Rect) {
        let Some(song) = model.song.as_ref() else { return };
        let audible = model.audible();
        let sampled = song
            .player
            .sample(audible, None, f64::from(model.visual_offset_ms()) / 1000.0);
        let playing = song.player.is_playing(audible);
        let image = model.sample_draw.then(|| StageTime {
            clipped: sampled.visual_clipped,
            visual: sampled.visual,
            laps: song.player.transport().position(audible).laps,
        });
        // Fetching a movie frame or drawing a dense chart can cross a loop boundary.
        // Keep the uncorrected timeline and corrected visuals on the same observation.
        self.playfield(model, area, sampled, playing, image);
        // While playback hides the controls, the stage keeps its title, score, combo and frame readings (D831).
        if !self.quiet {
            self.controls(model, footer, sampled.at, playing);
        }
    }

    fn playfield(
        &mut self,
        model: &mut Model,
        area: Rect,
        sampled: urg_client::Sample,
        playing: bool,
        image: Option<StageTime>,
    ) {
        let movie = model.movie_frame(sampled.visual, playing);
        let extras = model.extra_frames(sampled.visual, playing);
        let Some(song) = model.song.as_ref() else { return };
        let settings = &model.settings;
        let player = &song.player;
        let narrow = area.w < 720.0;
        let r = area.inset(if narrow { 6.0 } else { 18.0 }, 0.0);
        let radius = if narrow { 12.0 } else { 18.0 };
        let ring = player.view().field() == PlayfieldKind::Ring;
        self.scene.panel(r, radius, Paint::hex(0x141526));
        if settings.brightness > 0.0 {
            let gain = (settings.brightness / 100.0) as f32;
            if let Some(frame) = &movie {
                self.scene.movie_frame(frame, r, radius, gain);
            } else if let Some(cover) = &song.cover {
                self.scene.picture(cover, r, radius, gain);
            }
        }
        let shade = urg_client::Player::background_shade(player.background_dim(), 0.52);
        self.scene.panel(r, radius, Paint::hex(0x100f21).fade(shade));
        self.scene.panel(r, radius, Paint::hex(WHITE).fade(0.10).stroke(1.0));
        let compact = (narrow || r.h < REGULAR_HEIGHT).then(|| compact::Layout::new(r, !narrow && settings.monitor));
        // Each part of the HUD goes where the user moved it, or stays in place, and parts docked to a side of the
        // stage take a strip of it, so the chart is drawn beside them (D819). A small window keeps its own compact
        // layout.
        let layout = settings.hud_layout;
        let editing = model.editing_layout && compact.is_none();
        let view = model.view_settings();
        let style = view.grade_style(ring);
        let mut feedback = style.feedback;
        if !ring && player.view().report().is_some() && feedback.follow_ring == Some(true) {
            feedback.show_score = view.ring_feedback.show_score;
            feedback.show_progress = view.ring_feedback.show_progress;
            feedback.show_combo = view.ring_feedback.show_combo;
        }
        if editing {
            feedback.show_score = Some(true);
            feedback.show_combo = Some(true);
        }
        let show_score = settings.hud && feedback.shows_result();
        let boxes = hud_defaults(model, song, r, ring);
        let game = match &compact {
            Some(compact) => compact.game,
            None => {
                let mut shown = boxes.map(Some);
                shown[Part::Combo as usize] = Some(combo_box(ring, r));
                if !show_score {
                    shown[Part::Score as usize] = None;
                }
                let grade = if ring { view.ring_grade } else { view.line_grade };
                if !settings.hud
                    || (feedback.show_combo == Some(false) && grade != urg_library::local::GradePosition::Combo)
                {
                    shown[Part::Combo as usize] = None;
                }
                let sizes = shown.map(|area| area.map(|area| [f64::from(area.w), f64::from(area.h)]));
                let inner = self.dragged_layout(layout).insets(&sizes, to_box(r)).inside(to_box(r));
                Rect::new(inner.x as f32, inner.y as f32, inner.w as f32, inner.h as f32)
            }
        };
        // An open panel on the right takes its width from the chart, which moves left of it, smaller if it has to,
        // and comes back when the panel closes; the HUD stays where it is (D829). Too little room left keeps it as
        // it was, under the panel.
        let target = match super::popup::popup_left(model, self.scene.size) {
            Some(left) if left - PANEL_GAP < game.right() && left - PANEL_GAP - game.x >= MIN_BESIDE_PANEL => {
                Rect::new(game.x, game.y, left - PANEL_GAP - game.x, game.h)
            }
            _ => game,
        };
        let game = Rect {
            w: self.feedback.game_width(game.w, target.w),
            ..game
        };
        self.scene.stage.skin = model.skins.ready();
        self.scene.stage.grade_style = urg_client::grades::GradeStyle { feedback, ..style };
        // The package's videos go over the background and under the lines (D810), inside the stage.
        if let (Some(videos), urg_client::Scene::Lines(scene)) = (player.view().videos(), player.view().scene()) {
            let clips: Vec<_> = extras
                .iter()
                .map(|frame| frame.as_ref().map(|(_, clip)| *clip))
                .collect();
            let size = [f64::from(game.w), f64::from(game.h)];
            self.scene.clip(Some(r));
            let tint = self.scene.stage.line_tint(player.is_auto());
            for placed in videos.place_with_indicator(scene, sampled.visual, size, &clips, tint) {
                if let Some(Some((image, _))) = extras.get(placed.index) {
                    self.scene.video(image.clone(), (game.x, game.y), placed);
                }
            }
            self.scene.clip(None);
        }
        #[cfg(all(test, target_os = "linux"))]
        {
            self.scene.drawn_visual = Some(sampled.visual);
        }
        let result = self.scene.stage.draw_with_notes(
            player,
            sampled.visual,
            [f64::from(game.w), f64::from(game.h)],
            settings.active_layers(),
            model.sample_draw.then_some(&mut self.scene.notes),
        );
        // Lines of a chart shown as written can carry parts of the HUD (D808).
        let carried = urg_client::attach::carried(player, sampled.visual, [f64::from(game.w), f64::from(game.h)]);
        let carry = |element| carried.iter().copied().find(|part: &Carried| part.element == element);
        // The ring's combo lies on its disc under the notes, and an approximated falling view's under the whole
        // stage, both faded; a chart shown as written draws it over its lines, as Phira does (D809).
        let place = if ring {
            Place::Floor
        } else if player.view().report().is_some() {
            Place::Under
        } else {
            Place::Over
        };
        // While the layout editor is open the combo shows a sample count, so the user sees how large it is (D819).
        let sample = State {
            combo: 123,
            progress: 100.0,
            ring: None,
            score: if ring {
                Value::Achievement(0.0)
            } else {
                Value::Points(0)
            },
            last: None,
        };
        let combo = match result {
            Some(state) if editing && state.combo == 0 => Some(State { combo: 123, ..state }),
            None if editing => Some(sample),
            other => other,
        }
        .filter(|state| {
            compact.is_none()
                && settings.hud
                && ((feedback.show_combo.unwrap_or(true) && self.scene.stage.grade_style.center_ready(*state))
                    || self.scene.stage.combo_grade.is_some())
        });
        let parts = (carry(UiElement::ComboNumber), carry(UiElement::Combo));
        let canvas = chart_canvas(player, game);
        let movable = |ui: &mut Self, part, default| {
            if compact.is_some() {
                (0.0, 0.0)
            } else {
                ui.hud_part(&layout, part, default, r, canvas)
            }
        };
        let combo_shift = movable(self, Part::Combo, combo_box(ring, game));
        if let Some(state) = combo.filter(|_| place != Place::Over) {
            self.combo(model, state, ring, game, parts, (place, combo_shift));
        }
        self.scene.game(game, image);
        // A global effect also covers the song's title, score and combo (D807), so it waits until they are drawn.
        let enabled = !settings.compatibility;
        let frame = player.screen_frame(
            sampled.visual,
            enabled && settings.screen_effects_enabled(),
            enabled && feedback.rainbow.unwrap_or(false),
        );
        let covers_interface = frame.as_ref().is_some_and(|f| f.global);
        let mut effects = frame.map(|frame| {
            let programs = if frame.passes.iter().any(|pass| matches!(pass, Pass::Custom { .. }))
                && let Some(screen) = player.view().screen()
            {
                let text =
                    |(_, program): &(String, Result<Program, _>)| program.as_ref().ok().map(|p| p.desktop.clone());
                screen.programs().iter().map(text).collect()
            } else {
                Vec::new()
            };
            (frame.time, frame.passes, programs)
        });
        if !covers_interface && let Some((time, passes, programs)) = effects.take() {
            self.scene.screen_effects(r, time, passes, programs, false);
        }
        if let Some(state) = combo.filter(|_| place == Place::Over) {
            self.combo(model, state, ring, game, parts, (place, combo_shift));
        }

        if let Some(layout) = compact {
            self.compact_preview(
                model,
                song,
                sampled,
                result,
                layout,
                playing,
                effects.map(|effects| (r, effects)),
                &carried,
            );
            return;
        }

        let pad = HUD_PAD;
        let left_edge = r.x + pad;
        let top_edge = r.y + pad;
        let cover_size = COVER_SIZE;
        let title_box = boxes[Part::Title as usize];
        let cover_room = if song.has_cover_slot() { cover_size + 12.0 } else { 0.0 };
        let title_width = (r.cx() - left_edge - cover_room - 5.0).min(270.0);
        let (dx, dy) = movable(self, Part::Title, title_box);
        let (x, top) = (left_edge + dx, top_edge + dy);
        let notice = Rect::new(x, top, 216.0, cover_size);
        if self.media_notice(model, song, notice) {
            // While the notice covers the title, the favorite button waits beside it.
            if !self.quiet {
                self.heart(model, notice.right() + 6.0, notice.cy(), HEART);
            }
        } else {
            let mut text_x = x;
            let name = carry(UiElement::Name);
            if song.has_cover_slot() {
                let art = Rect::new(x, top, cover_size, cover_size);
                // Phira's song name is text alone, so a carried one leaves the cover out.
                if name.is_none() {
                    self.cover(song, art);
                }
                text_x = art.right() + 12.0;
            }
            let title = Rect::new(text_x, top - 3.0, title_width, cover_size * 0.6 + 3.0);
            let byline = Rect::new(text_x, title.bottom(), title.w, cover_size * 0.46);
            let artist = &player.source().document().metadata.artist;
            if let Some(part) = name {
                let pivot = (text_x, title.cy());
                self.carried_text(
                    part,
                    (text_x, title.cy()),
                    0.0,
                    pivot,
                    song.title(),
                    (23.0, WHITE, 800, 1.0),
                );
                self.carried_text(part, (text_x, byline.cy()), 0.0, pivot, artist, (14.0, MUTED, 500, 1.0));
            } else {
                self.scene.label(title, song.title(), 23.0, WHITE, 800, Align::Left);
                self.scene.label(byline, artist, 14.0, MUTED, 500, Align::Left);
            }
            // Just after the title, as on the web player (D823).
            let words = rough_width(song.title(), 23.0).min(title_width - HEART);
            if !self.quiet {
                self.heart(model, text_x + words + 6.0, title.cy() + 1.0, HEART);
            }
        }
        if let Some(state) = result.filter(|_| show_score) {
            let score_box = boxes[Part::Score as usize];
            let score_width = score_box.w;
            let (dx, dy) = movable(self, Part::Score, score_box);
            let side = score_box.x + dx;
            let top = top_edge + dy;
            let ScoreText {
                heading,
                value: score,
                secondary,
                ink,
                detail_ink,
            } = score_text(model, state, self.scene.stage.grade_style);
            // Drawn from the part's right edge, with room for a value wider than its part.
            let room = (r.w * 0.45).min(265.0);
            let start = side + score_width - room;
            let caption = Rect::new(start, top - 2.0, room, 16.0);
            let (font, height) = if secondary.is_some() {
                (26.0, 31.0)
            } else {
                (34.0, 46.0)
            };
            let points = Rect::new(start, top + 12.0, room, height);
            let extra = Rect::new(start, top + 43.0, room, 15.0);
            if let Some(part) = carry(UiElement::Score) {
                // Phira turns and scales the score about its top right corner.
                let pivot = (points.right(), caption.y);
                self.carried_text(
                    part,
                    (caption.right(), caption.cy()),
                    1.0,
                    pivot,
                    &heading,
                    (11.0, MUTED, 700, 1.0),
                );
                self.carried_text(
                    part,
                    (points.right(), points.cy()),
                    1.0,
                    pivot,
                    &score,
                    (font, ink, 800, 1.0),
                );
                if let Some(value) = secondary {
                    self.carried_text(
                        part,
                        (extra.right(), extra.cy()),
                        1.0,
                        pivot,
                        &value,
                        (12.0, detail_ink, 700, 1.0),
                    );
                }
            } else {
                self.scene.label(caption, heading, 11.0, MUTED, 700, Align::Right);
                self.scene.label(points, score, font, ink, 800, Align::Right);
                if let Some(value) = secondary {
                    self.scene.label(extra, value, 12.0, detail_ink, 700, Align::Right);
                }
            }
        }

        if let Some((time, passes, programs)) = effects.take() {
            self.scene.screen_effects(r, time, passes, programs, true);
        }

        let level = Self::level_label(model, song);
        let width = (level.0.chars().count() as f32 * 8.4 + 46.0).clamp(102.0, 194.0);
        let level_box = boxes[Part::Difficulty as usize];
        let (dx, dy) = movable(self, Part::Difficulty, level_box);
        let x = left_edge + dx;
        let badge = Rect::new(x, level_box.y + dy, width, 34.0);
        let quiet = self.quiet;
        if !quiet {
            self.level_badge(song, level, badge, false);
        }
        let fields = Rect::new(x, badge.bottom() + 10.0, 196.0, FIELD_HEIGHT);
        if settings.monitor && model.monitor.is_some() && r.w >= 900.0 {
            let y = fields.bottom() + FIELD_PADDING + 14.0;
            let room = Rect::new(x, y, 222.0, r.bottom() - 51.0 - y);
            let line = (!ring).then_some(r.bottom() - r.h / 6.0);
            self.frame_details(model, room, line);
        }
        if !quiet {
            self.field_buttons(model, ring, fields);
        }

        // Leave room below the falling view's default line.
        let inset = status_inset(r);
        let (full, edit) = corner_buttons(r);
        let status_box = boxes[Part::Status as usize];
        let (dx, dy) = movable(self, Part::Status, status_box);
        let y = r.bottom() - inset + dy;
        let mut left = left_edge + dx;
        let right = left + status_box.w;
        if settings.auto && !quiet {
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
        let approximate = player.view().report().is_some();
        let reserved = if settings.monitor { 74.0 } else { 0.0 } + if approximate { 88.0 } else { 0.0 };
        if right - left >= 88.0 + reserved && !quiet {
            let bpm = player.timeline().bpm_at(sampled.at).to_f64();
            self.scene.label(
                Rect::new(left, y - 12.0, 87.0, 24.0),
                tempo_text(bpm),
                12.0,
                WHITE,
                600,
                Align::Left,
            );
            left += 88.0;
        }
        if quiet {
        } else if approximate {
            self.scene.label(
                Rect::new(left, y - 12.0, 86.0, 24.0),
                model.t("近似映射", "Approximate"),
                12.0,
                0xffdb83,
                700,
                Align::Left,
            );
            left += 88.0;
        } else if right - left >= 124.0 + reserved {
            let at = player.timeline().locate(sampled.at);
            let pos = format!(
                "{} {}  ·  {}",
                model.t("小节", "Bar"),
                at.measure.saturating_add(1),
                (at.beat_in_measure as i32).saturating_add(1)
            );
            self.scene.label(
                Rect::new(left, y - 12.0, 122.0, 24.0),
                pos,
                12.0,
                MUTED,
                500,
                Align::Left,
            );
            left += 124.0;
        }
        if settings.monitor {
            self.frame_stats(model, Rect::new(left, y - 20.0, right - left, 40.0), playing);
        }
        if !quiet {
            self.symbol(full, Icon::Full, WHITE, Action::Fullscreen);
            self.scene
                .panel(edit, 8.0, Paint::hex(WHITE).fade(if editing { 0.22 } else { 0.08 }));
            self.scene
                .label(edit, model.t("布局", "Layout"), 12.0, WHITE, 650, Align::Center);
            self.bind(edit, Action::EditLayout);
        }
        self.finish_hud(model, (r, canvas), editing);
    }

    /// Where `part`, laid out at `default`, is drawn: where the pointer drags it, snapped to `panel`, `canvas` and
    /// the other parts, where the user left it, or in place. Returns how far it moved (D819).
    fn hud_part(&mut self, layout: &HudLayout, part: Part, default: Rect, panel: Rect, canvas: Rect) -> (f32, f32) {
        let size = [f64::from(default.w), f64::from(default.h)];
        let others: Vec<_> = Part::ALL
            .into_iter()
            .filter(|other| *other != part)
            .filter_map(|other| self.hud_boxes[other as usize].map(to_box))
            .collect();
        let placed = match self.hud_drag.as_mut().filter(|drag| drag.part == part) {
            Some(drag) => {
                let moving = hud::Box::new(
                    f64::from(drag.pointer[0] - drag.grab[0]),
                    f64::from(drag.pointer[1] - drag.grab[1]),
                    size[0],
                    size[1],
                );
                // A part pulled to an edge of the stage docks to that side, and the chart moves out of its way.
                let side = hud::dock_side(drag.pointer.map(f64::from), to_box(panel));
                let snapped = match side {
                    Some(side) => hud::dock(moving, side, &others, to_box(panel), to_box(canvas)),
                    None => hud::snap(moving, &others, to_box(panel), to_box(canvas)),
                };
                drag.placed = Some((snapped.area, to_box(panel)));
                drag.side = side;
                self.hud_guides = snapped.guides;
                snapped.area
            }
            None => layout.place(part, size, to_box(panel)).unwrap_or(to_box(default)),
        };
        let area = Rect::new(placed.x as f32, placed.y as f32, default.w, default.h);
        self.hud_next[part as usize] = Some(area);
        (area.x - default.x, area.y - default.y)
    }

    /// The saved layout with the part being dragged where it would be let go now, so the chart already makes room
    /// for a part pulled to a side (D819).
    fn dragged_layout(&self, mut layout: HudLayout) -> HudLayout {
        if let Some(drag) = self.hud_drag
            && let Some((area, panel)) = drag.placed
        {
            match drag.side {
                Some(side) => layout.dock(drag.part, side, area, panel),
                None => layout.set(drag.part, area, panel),
            }
        }
        layout
    }

    /// Keep where the parts were drawn for the next frame, and in the layout editor outline each one, draw the lines a
    /// dragged part snapped to and offer to put them all back (D819).
    fn finish_hud(&mut self, model: &Model, (panel, canvas): (Rect, Rect), editing: bool) {
        self.hud_boxes = std::mem::take(&mut self.hud_next);
        let guides = std::mem::take(&mut self.hud_guides);
        if !editing {
            return;
        }
        let accent = Paint::hex(0x56ffda);
        // The chart's own area, which a part docked to a side stays out of.
        self.scene.panel(canvas, 4.0, Paint::hex(WHITE).fade(0.35).stroke(1.0));
        for part in Part::ALL {
            let Some(area) = self.hud_boxes[part as usize] else {
                continue;
            };
            let held = self.hud_drag.is_some_and(|drag| drag.part == part);
            self.scene
                .panel(area.inset(-4.0, -4.0), 8.0, accent.fade(if held { 0.16 } else { 0.07 }));
            self.scene
                .panel(area.inset(-4.0, -4.0), 8.0, accent.fade(0.8).stroke(1.5));
            let name = match part {
                Part::Title => model.t("曲名", "Title"),
                Part::Difficulty => model.t("难度", "Difficulty"),
                Part::Score => model.t("分数", "Score"),
                Part::Combo => model.t("连击", "Combo"),
                Part::Status => model.t("状态", "Status"),
            };
            // The part's name sits in a tab just above its outline's top right corner, clear of what the part shows.
            let tag = Rect::new(area.right() - 48.0, area.y - 21.0, 52.0, 16.0);
            self.scene.panel(tag, 5.0, accent.fade(0.85));
            self.scene.label(tag, name, 10.0, 0x101223, 750, Align::Center);
            // Over the part's own buttons, so dragging never presses them.
            self.pointer_target(area.inset(-4.0, -4.0), Action::MovePart(part));
        }
        for guide in guides {
            let (start, end) = match guide {
                Guide::Vertical(x) => ((x as f32, panel.y), (x as f32, panel.bottom())),
                Guide::Horizontal(y) => ((panel.x, y as f32), (panel.right(), y as f32)),
            };
            self.scene.line(start, end, 1.0, accent.fade(0.9));
        }
        let bar = Rect::new(panel.cx() - 110.0, panel.y + 10.0, 220.0, 34.0);
        self.scene.panel(bar, 10.0, Paint::hex(0x1d1f33));
        let reset = Rect::new(bar.x + 6.0, bar.y + 4.0, 118.0, 26.0);
        self.scene.panel(reset, 7.0, Paint::hex(WHITE).fade(0.1));
        self.scene
            .label(reset, model.t("恢复默认", "Reset"), 12.0, WHITE, 650, Align::Center);
        self.bind(reset, Action::ResetLayout);
        let done = Rect::new(reset.right() + 6.0, reset.y, bar.right() - reset.right() - 12.0, 26.0);
        self.scene.panel(done, 7.0, Paint::hex(0xff508f));
        self.scene
            .label(done, model.t("完成", "Done"), 12.0, WHITE, 700, Align::Center);
        self.bind(done, Action::EditLayout);
    }

    fn media_notice(&mut self, model: &Model, song: &Song, area: Rect) -> bool {
        if !model.has_media_notice() {
            return false;
        }
        let language = model.settings.language;
        let labels = song.issues.preview_labels(language);
        if labels.is_empty() {
            return false;
        }
        // Reuse the metadata area so neither the stage nor controls move when the notice expires.
        let lines = if area.h >= 54.0
            && let Some(message) = song.issues.message(language)
        {
            let wrapped = wrap(&message, area.w - 16.0);
            (wrapped.len() <= 3).then_some(wrapped)
        } else {
            None
        };
        let lines = lines.unwrap_or_else(|| labels.into_iter().map(String::from).collect());
        self.hits.push(Hit {
            area,
            action: Action::DismissNotice,
        });
        let accent = 0xffdb83;
        self.scene.panel(area, 7.0, Paint::hex(0x1c1923));
        self.scene.panel(area, 7.0, Paint::hex(accent).fade(0.48).stroke(1.0));
        let height = (area.h / lines.len() as f32).min(19.0);
        let size = (height - 2.0).min(if area.w < 120.0 { 11.0 } else { 13.0 });
        let top = area.cy() - height * lines.len() as f32 / 2.0;
        for (index, line) in lines.into_iter().enumerate() {
            let row = Rect::new(area.x + 3.0, top + index as f32 * height, area.w - 6.0, height);
            self.scene.label(row, line, size, accent, 650, Align::Center);
        }
        true
    }

    fn cover(&mut self, song: &Song, art: Rect) {
        if let Some(cover) = &song.cover {
            self.scene.picture(cover, art, 9.0, 1.0);
        } else {
            self.scene.panel(art, 9.0, Paint::hex(INK));
            self.scene.icon(Icon::Pulse, art.cx(), art.cy(), art.w * 0.56, MUTED);
        }
    }

    /// The demo's combo where each game shows it, in the middle of the ring as MajdataPlay does and above the
    /// falling view as Phira does (D798), under the notes and faded, so the Touches that gather in the middle of
    /// the ring stay readable over it (D807). The web player uses the same places.
    /// The combo at `place`, faded under the notes (D807, D809), each part where the line that carries it puts it
    /// (D808).
    fn combo(
        &mut self,
        model: &Model,
        state: State,
        ring: bool,
        game: Rect,
        (count, word): (Option<Carried>, Option<Carried>),
        (place, (dx, dy)): (Place, (f32, f32)),
    ) {
        let font = if ring {
            (game.w.min(game.h) * 0.075).clamp(17.0, 40.0)
        } else {
            (game.h * 0.05).clamp(17.0, 30.0)
        };
        let center = if ring { game.cy() } else { game.y + game.h * 0.14 } + dy;
        let x = game.cx() + dx;
        // Draw the combo in full over the lines, but always respect the grade's own fade.
        let alpha = if place == Place::Over { 1.0 } else { COMBO_OPACITY };
        let style = self.scene.stage.grade_style;
        let (value, caption) = center_text(model, state, style);
        let digits = value.chars().count().max(6) as f32;
        let number_size = font * 6.0 / digits;
        let caption = if caption == "COMBO" {
            "C O M B O".to_owned()
        } else {
            caption
        };
        let parts = [
            (
                count,
                (x, center - font * 0.07),
                value,
                (number_size, WHITE, 800, alpha),
            ),
            (
                word,
                (x, center + font * 0.48 + 8.5),
                caption,
                (12.0, MUTED, 700, alpha),
            ),
        ];
        let show_count = style.feedback.show_combo.unwrap_or(true) && style.center_ready(state);
        let grade = self.scene.stage.combo_grade.as_ref().map(|grade| {
            let at = (
                x,
                if show_count {
                    center + font * 0.48 + 28.0
                } else {
                    center
                },
            );
            (
                word,
                at,
                grade.text.clone(),
                (12.0 * grade.scale as f32, 0xffdd84, 800, alpha * grade.opacity as f32),
            )
        });
        let grade = grade.filter(|&(part, at, _, (size, _, _, opacity))| {
            !self
                .scene
                .combo_image(at, 0.5, size, opacity, part, place == Place::Floor)
        });
        for (part, at, text, (size, color, weight, opacity)) in parts.into_iter().filter(|_| show_count).chain(grade) {
            if let Some(part) = part {
                self.carried_text(part, at, 0.5, at, &text, (size, color, weight, opacity));
                continue;
            }
            if place != Place::Floor {
                self.scene.caption(at, text, size, color, weight, opacity);
                continue;
            }
            let [_, red, green, blue] = color.to_be_bytes();
            let label = urg_client::stage::Label {
                text,
                center: crate::scene::point(at.0, at.1),
                angle: 0.0,
                scale: [1.0, 1.0],
                size: size.into(),
                color: [red, green, blue],
                opacity: opacity.into(),
            };
            self.scene.floor_caption(label, weight, 0.5);
        }
    }

    /// Draw `text` of a HUD part that a line carries (D808): its point `at`, `anchor` of the way along it, turned
    /// and scaled about `pivot`, then moved, faded and tinted with the line. `style` is its size, color, weight and
    /// opacity.
    fn carried_text(
        &mut self,
        part: Carried,
        at: (f32, f32),
        anchor: f32,
        pivot: (f32, f32),
        text: &str,
        (size, color, weight, opacity): (f32, u32, u16, f32),
    ) {
        if part.opacity <= 0.0 {
            return;
        }
        let pivot = [f64::from(pivot.0), f64::from(pivot.1)];
        let [x, y] = part.place([f64::from(at.0), f64::from(at.1)], pivot, pivot);
        let [_, red, green, blue] = color.to_be_bytes();
        let label = urg_client::stage::Label {
            text: text.to_owned(),
            center: crate::scene::point(x as f32, y as f32),
            angle: part.angle,
            scale: part.scale,
            size: size.into(),
            color: part.tint([red, green, blue]),
            opacity: part.opacity * f64::from(opacity),
        };
        self.scene.styled_caption(label, weight, anchor);
    }

    fn level_label(model: &Model, song: &Song) -> (String, urg_client::hud::Badge) {
        use urg_client::hud::Badge;

        let charts = &song.player.source().document().charts;
        if let Some(index) = model.library.pending_difficulty()
            && let Some(chart) = charts.get(index)
        {
            return (format!("… {}", Song::level_name(chart)), Badge::of(chart, index));
        }
        let color = charts
            .iter()
            .enumerate()
            .find(|(_, chart)| chart.id == song.player.id())
            .map_or(Badge::PLAIN, |(index, chart)| Badge::of(chart, index));
        (song.level(), color)
    }

    fn level_badge(
        &mut self,
        song: &Song,
        (level, colors): (String, urg_client::hud::Badge),
        badge: Rect,
        small: bool,
    ) {
        let colors = if self.scene.stage.grade_style.feedback.difficulty_color.unwrap_or(true) {
            colors
        } else {
            urg_client::hud::Badge::PLAIN
        };
        let multiple = song.player.source().document().charts.len() > 1;
        self.scene.panel(badge, 9.0, Paint::hex(0x20182c).fade(0.94));
        self.scene
            .panel(badge, 9.0, Paint::hex(colors.accent).fade(0.72).stroke(1.0));
        let (pad, arrow) = if badge.w < 100.0 { (4.0, 12.0) } else { (10.0, 16.0) };
        let label = Rect::new(
            badge.x + pad,
            badge.y,
            badge.w - if multiple { pad + arrow + 8.0 } else { 2.0 * pad },
            badge.h,
        );
        self.scene.name(
            label,
            level,
            if small { 12.0 } else { 13.0 },
            colors.ink,
            700,
            Align::Center,
        );
        if multiple {
            self.scene
                .icon(Icon::Down, badge.right() - arrow, badge.cy(), 14.0, colors.ink);
            self.bind(badge, Action::Difficulty);
        }
    }

    fn field_buttons(&mut self, model: &Model, ring: bool, row: Rect) {
        let pane = row.inset(-FIELD_PADDING, -FIELD_PADDING);
        let (bx, by, width) = (row.x, row.y, row.w / 2.0);
        self.scene.panel(pane, 11.0, Paint::hex(0x0c0c18).fade(0.8));
        for (i, (field, icon, name)) in [
            (Field::Ring, Icon::Ring, model.t("圆环", "Ring")),
            (Field::Lines, Icon::Lines, model.t("下落", "Falling")),
        ]
        .into_iter()
        .enumerate()
        {
            let active = (field == Field::Ring) == ring;
            let pending = model.requested_layout() == Some(field);
            let color = if active {
                INK
            } else if pending {
                MINT
            } else {
                MUTED
            };
            let cell = Rect::new(bx + width * i as f32, by, width, row.h);
            if active {
                self.scene.panel(cell, 8.0, Paint::hex(WHITE));
            }
            if pending && width <= FIELD_ICON_WIDTH {
                self.scene.label(cell, "…", 20.0, color, 800, Align::Center);
            } else {
                self.scene
                    .icon(icon, cell.x + FIELD_ICON_WIDTH / 2.0, cell.cy(), 17.0, color);
            }
            if width > FIELD_ICON_WIDTH {
                self.scene.label(
                    Rect::new(cell.x + 33.0, by, width - FIELD_ICON_WIDTH, row.h),
                    if pending { model.t("准备中", "Loading") } else { name },
                    13.0,
                    color,
                    700,
                    Align::Center,
                );
            }
            self.bind(cell, Action::Switch(field));
        }
    }

    fn frame_details(&mut self, model: &Model, room: Rect, line: Option<f32>) {
        const ROW: f32 = 19.0;
        let height = |lines| lines as f32 * ROW + 12.0;
        if height(if model.audio_reading.is_some() { 6 } else { 2 }) > room.h {
            return;
        }
        let mut labels = Vec::with_capacity(10);
        if let Some(audio) = model.audio_reading {
            let [callback, queued] = buffer_rows(model, audio);
            let latency = latency_text(audio.latency);
            let lead = audio
                .lead_ms
                .map_or_else(|| "—".to_owned(), |ms| format!("{ms:+.1} ms"));
            labels.extend([
                (model.t("输出", "Output"), format!("{} Hz   {latency}", audio.rate)),
                callback,
                queued,
                (model.t("混音欠载", "Mix underruns"), audio.underruns.mixer.to_string()),
                (
                    model.t("设备欠载", "Device underruns"),
                    audio.underruns.backend.to_string(),
                ),
                (model.t("画面相对音乐", "Stage vs music"), lead),
            ]);
        }
        if let Some(memory) = model.memory_reading
            && height(labels.len() + 2) <= room.h
        {
            let resident = memory.resident.map_or_else(|| "—".to_owned(), storage);
            let graphics = match memory.graphics {
                GraphicsMemory::Allocated(bytes) => (model.t("图形分配", "Graphics memory"), storage(bytes)),
                GraphicsMemory::Draw(bytes) => (model.t("绘制资源", "Draw resources"), storage(bytes)),
            };
            labels.push((model.t("驻留内存", "Resident memory"), resident));
            labels.push(graphics);
            if let Some(report) = &model.monitor
                && height(labels.len() + 2) <= room.h
            {
                let time = |ms: Option<f64>| match ms {
                    Some(n) if n > 0.0 && n < 0.01 => "<0.01 ms".to_owned(),
                    Some(n) if n.is_finite() && n > 0.0 => format!("{n:.2} ms"),
                    _ => "—".to_owned(),
                };
                labels.push((model.t("界面线程 CPU", "UI thread CPU"), time(report.cpu_ms)));
                labels.push((model.t("GPU 绘制", "GPU pass"), time(model.gpu_ms)));
            }
        }
        if labels.is_empty() {
            return;
        }
        // The default falling line can cross the last two readings in a short window.
        let bottom = line.map_or(room.bottom(), |y| room.bottom().min(y - 8.0));
        let row = ((bottom - room.y - 12.0) / labels.len() as f32).floor().min(ROW);
        let panel = Rect {
            h: row * labels.len() as f32 + 12.0,
            ..room
        };
        self.scene.panel(panel, 8.0, Paint::hex(INK).fade(0.78));
        for (i, (label, text)) in labels.into_iter().enumerate() {
            let top = room.y + 6.0 + i as f32 * row;
            // The first audio value includes both a six-digit sample rate and the delay with its unit.
            let rate = i == 0 && model.audio_reading.is_some();
            let key = Rect::new(room.x + 10.0, top, if rate { 50.0 } else { 108.0 }, row);
            let number = Rect::new(key.right(), top, panel.right() - key.right() - 10.0, row);
            self.scene.label(key, label, 12.0, MUTED, 500, Align::Left);
            self.scene.label(number, text, 12.0, WHITE, 600, Align::Right);
        }
    }

    fn frame_stats(&mut self, model: &Model, space: Rect, playing: bool) {
        const GEOMETRY_WIDTH: f32 = 242.0;
        let mut right = space.right();
        let Some(report) = &model.monitor else {
            let state = if playing {
                "— FPS"
            } else {
                model.t("暂停", "Paused")
            };
            let text = if space.w >= 240.0 {
                format!("{}  ·  {state}", model.backend)
            } else {
                state.to_owned()
            };
            self.scene.label(space, text, 12.0, MINT, 600, Align::Right);
            return;
        };
        let fps = format!("{:.1} FPS", report.fps);
        if space.w < FRAME_SUMMARY_WIDTH {
            self.scene.label(space, fps, 12.0, MINT, 600, Align::Right);
            return;
        }
        if space.w >= 376.0 && space.h >= 40.0 && !report.graph.is_empty() {
            let plot = Rect::new(right - 120.0, space.y + 4.0, 120.0, 32.0);
            self.scene.panel(plot, 2.0, Paint::hex(INK).fade(0.88));
            let step = plot.w / GRAPH_SAMPLES as f32;
            for (i, interval) in report.graph.iter().rev().enumerate() {
                let color = if interval.stutter { PINK } else { MINT };
                let height = plot.h * (interval.ms / report.scale_ms).min(1.0) as f32;
                let x = plot.right() - step * (1 + i) as f32;
                let bar = Rect::new(x, plot.bottom() - height, step * 0.75, height);
                self.scene.panel(bar, 0.0, Paint::hex(color));
            }
            right = plot.x - 10.0;
        }
        let number = |value: Option<f64>| value.map_or_else(|| "—".to_owned(), |n| format!("{n:.1}"));
        let avg = model.t("平均", "Avg");
        let low = number(report.low);
        let top = format!("{fps}   {avg} {:.1}   1% Low {low}", report.average);
        if space.h < 40.0 {
            self.scene.label(space, top, 12.0, MINT, 700, Align::Right);
            return;
        }
        let work = model.t("提交前", "To submit");
        let ms = number(report.work_ms);
        let label = model.t("卡顿", "Stutters");
        let stutters = report.stutters.map_or_else(|| "—".to_owned(), |n| n.to_string());
        let bottom = format!("{work} {ms} ms   {label} {stutters}/{}", report.samples);
        let width = (right - space.x).min(270.0);
        let rect = Rect::new(right - width, space.y, width, 20.0);
        // The ring's bottom ticks pass behind this text in wide windows.
        let draw = model.stage_draw.filter(|_| rect.x - space.x >= GEOMETRY_WIDTH + 12.0);
        if draw.is_some() {
            let x = rect.x - GEOMETRY_WIDTH - 12.0;
            let backdrop = Rect::new(x, space.y, right - x, space.h).inset(-5.0, 0.0);
            self.scene.panel(backdrop, 5.0, Paint::hex(INK).fade(0.78));
        }
        self.scene.label(rect, top, 12.0, MINT, 700, Align::Right);
        let rect = Rect::new(rect.x, rect.bottom(), width, 20.0);
        self.scene.label(rect, bottom, 12.0, WHITE, 500, Align::Right);
        if rect.x - space.x >= 164.0 {
            let area = Rect::new(space.x, space.y, rect.x - 12.0 - space.x, space.h);
            if let Some(draw) = draw {
                let notes = model.t("音符", "Notes");
                let calls = model.t("绘制", "Draws");
                let vertices = model.t("顶点", "Vertices");
                let text = format!(
                    "{notes} {}   {calls} {}   {vertices} {}",
                    draw.notes, draw.calls, draw.vertices
                );
                let row = Rect::new(area.x, area.y, area.w, 20.0);
                self.scene.label(row, &model.backend, 12.0, MUTED, 500, Align::Right);
                let row = Rect::new(area.x, row.bottom(), area.w, 20.0);
                self.scene.label(row, text, 12.0, WHITE, 500, Align::Right);
            } else {
                self.scene.label(area, &model.backend, 12.0, MUTED, 500, Align::Right);
            }
        }
    }
}

/// A tempo as the web player writes it: up to two decimals, without trailing zeros (D803).
pub(super) fn tempo_text(bpm: f64) -> String {
    let text = format!("{bpm:.2}");
    let text = text.trim_end_matches('0').trim_end_matches('.');
    format!("{text} BPM")
}

#[test]
fn tempos_drop_trailing_zeros_like_the_web_player() {
    assert_eq!(tempo_text(102.0), "102 BPM");
    assert_eq!(tempo_text(128.5), "128.5 BPM");
    assert_eq!(tempo_text(141.126), "141.13 BPM");
    assert_eq!(tempo_text(0.004), "0 BPM");
}
