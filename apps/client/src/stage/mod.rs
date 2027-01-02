//! Shared, seekable drawing commands for the desktop and browser players.

mod count;
mod effects;
mod grades;

/// Bound the number of text overlays. Chart-authored line text takes priority over grade labels.
pub const LABEL_LIMIT: usize = 64;
mod lanes;
mod lines;
mod ring;
mod sensors;
mod slides;
mod sprites;

use std::sync::Arc;

use urg_gameplay::demo::State;
use urg_renderer::batch::{Batch, Paint, Point};
use urg_renderer::lines::{EffectClock, EffectPhase};

pub use self::count::NoteCounter;
use crate::{Picture, Player, Scene};

const WHITE: Paint = Paint::hex(0xfffaff);
const DARK: Paint = Paint::hex(0x121326);
const PINK: Paint = Paint::hex(0xff508f);
const MINT: Paint = Paint::hex(0x56ffda);
const SKY: Paint = Paint::hex(0x66d8ff);
const GOLD: Paint = Paint::hex(0xffdc63);
const ORANGE: Paint = Paint::hex(0xff754e);
const VIOLET: Paint = Paint::hex(0xb298ff);
/// A mine, in both views: gray, with nothing else to tell it apart, as the user chose (D828).
const MINE: Paint = Paint::rgb(urg_converter::MINE_TINT);
/// The corners of a Touch Hold, clockwise from the top, so its four sides tell it from a Touch (D806).
const HOLD_CORNERS: [Paint; 4] = [PINK, GOLD, MINT, VIOLET];
const TOUCH_BORDER_WIDTH: f64 = 3.66;
// The MajdataPlay border is 2.4 world units across. Preserve the contact offsets of its
// TouchDrop and TouchHoldDrop at the size of the URG progress ring, even on helper lines.
const MAJ_TOUCH_UNIT: f64 = TOUCH_BORDER_WIDTH / 2.4;
const TRACE_SAMPLES: usize = 9;
const TRAIL_SECONDS: f64 = 0.12;

/// How far through its flash a Break is at `seconds`, from 0 to 1: the positive half of a wave of 12.5 radians a
/// second, so it flashes for a quarter second in every half, as MajdataPlay's Break material does (D818).
pub fn break_shine(seconds: f64) -> f64 {
    (seconds * 12.5).sin().max(0.0)
}

/// Optional layers in the chart area.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Layers {
    /// Show flashes, ripples and particles following a hit.
    pub effects: bool,
    /// Show simulated contacts, with a short history sampled in real time.
    pub contacts: bool,
}

impl Default for Layers {
    fn default() -> Self {
        Self {
            effects: true,
            contacts: true,
        }
    }
}

/// The RGB fallback for a plain line under the default automatic demonstration.
pub const LINE_COLOR: [u8; 3] = {
    let color = crate::skins::Skin::DEFAULT_COLORS[0].color;
    [color.r, color.g, color.b]
};

/// Text placed by a line event. The host shapes the string with its available fonts.
#[derive(Debug, Clone, PartialEq)]
pub struct Label {
    /// Text content, never markup.
    pub text: String,
    /// Center position in pixels from the top left.
    pub center: Point,
    /// Clockwise degrees.
    pub angle: f64,
    /// Signed horizontal and vertical scales.
    pub scale: [f64; 2],
    /// Unscaled font size in pixels.
    pub size: f64,
    /// sRGB channels.
    pub color: [u8; 3],
    /// Opacity from zero to one.
    pub opacity: f64,
}

/// Reusable per-frame output. Background media, transport controls and HUD are separate from the chart.
#[derive(Debug, Clone, Default)]
pub struct Stage {
    /// The prepared play skin. Replacing it is independent of the transport and the effect clock.
    pub skin: Option<Arc<crate::skins::Skin>>,
    /// The package's own judgment-line atlas, shared across playback positions.
    pub chart_sheet: Option<Arc<image::RgbaImage>>,
    skin_frame: u32,
    /// Device-independent shape instances in draw order.
    pub batch: Batch,
    /// Leading instances that remain fixed across song positions for the same stage and viewport.
    /// Hosts may cache these separately without changing the order of the complete batch.
    pub fixed_instances: usize,
    /// Symmetric horizontal and vertical margins in stage pixels. Clip chart layers to the remaining area.
    pub inset: [f64; 2],
    /// Text events on judgment lines.
    pub labels: Vec<Label>,
    /// Effective display settings, independent of the score and hit effects.
    pub grade_style: crate::grades::GradeStyle,
    /// Grade attached to the host's combo, if that presentation was selected.
    pub combo_grade: Option<crate::grades::ComboGrade>,
    /// Number of line text events preceding the overlaid grade labels.
    pub line_labels: usize,
    live: Option<(Arc<()>, EffectClock)>,
}

// Equality compares the visible frame, including the split used by the GPU cache. Two hosts can
// arrive at exactly that frame with different playback histories.
impl PartialEq for Stage {
    fn eq(&self, other: &Self) -> bool {
        self.fixed_instances == other.fixed_instances
            && self.inset == other.inset
            && self.batch == other.batch
            && self.chart_sheet == other.chart_sheet
            && self.labels == other.labels
            && self.combo_grade == other.combo_grade
            && self.line_labels == other.line_labels
            && self.skin.as_ref().and_then(|s| s.pixels()) == other.skin.as_ref().and_then(|s| s.pixels())
    }
}

#[derive(Debug, Clone, Copy)]
struct Space {
    center: Point,
    scale: f64,
}

impl Space {
    fn place(self, x: f64, y: f64) -> Point {
        self.center.offset(x * self.scale, -y * self.scale)
    }
}

impl Stage {
    /// Discard the last frame while retaining storage for its shapes and labels.
    pub fn clear(&mut self) {
        self.batch.clear();
        self.chart_sheet = None;
        self.fixed_instances = 0;
        self.inset = [0.0; 2];
        self.labels.clear();
        self.combo_grade = None;
        self.line_labels = 0;
    }

    /// Prepare a frame at `seconds` and return the HUD result, if auto play is enabled.
    /// Seeks reconstruct trails from the chart. During playback, Hold particles follow actual display updates.
    pub fn draw(&mut self, player: &Player, seconds: f64, size: [f64; 2], layers: Layers) -> Option<State> {
        self.draw_with_notes(player, seconds, size, layers, None)
    }

    /// Draw the same frame, optionally measuring the distinct notes that contribute shapes.
    /// Only supply a counter for frames being sampled by the performance monitor.
    pub fn draw_with_notes(
        &mut self,
        player: &Player,
        seconds: f64,
        size: [f64; 2],
        layers: Layers,
        mut counter: Option<&mut NoteCounter>,
    ) -> Option<State> {
        self.clear();
        self.chart_sheet = player.view().line_textures().pixels().cloned();
        if let Some(notes) = &mut counter {
            notes.clear();
        }
        if !size.iter().all(|n| n.is_finite() && *n > 0.0) || !seconds.is_finite() {
            return None;
        }
        self.skin_frame = sprites::frame_at(seconds);
        if self
            .live
            .as_ref()
            .is_some_and(|(run, _)| !Arc::ptr_eq(run, &player.effect_run))
        {
            self.live = None;
        }
        if player.is_auto() && player.transport().is_playing() && matches!(player.view().scene(), Scene::Lines(_)) {
            self.live.get_or_insert_with(|| {
                let max = f64::from(urg_library::local::Adjustment::HitDuration.range().1) / 100.0;
                let history = EffectClock::with_history(crate::skins::MAX_IMPACT_SECONDS * max);
                (player.effect_run.clone(), history)
            });
        }
        let duration = self.impact_duration(false);
        let mut fresh = EffectClock::default();
        let clock = self.live.as_mut().map_or(&mut fresh, |(_, clock)| clock);
        clock.set_duration(duration);
        let projected = player.view().lines_with_aspect(size, self.grade_style.line_aspect);
        let frame = player.view().frame(
            seconds,
            player.transport().rate(),
            player.preview,
            self.grade_style.ring_motion(),
            Some(clock),
            projected.as_deref(),
        );
        let center = Point(size[0] * 0.5, size[1] * 0.5);
        let screen = size[0].min(size[1]);
        let line_tint = self.line_tint(player.is_auto());
        match (player.view().scene(), frame.picture) {
            (
                Scene::Ring { scene, fingers },
                Picture::Ring {
                    notes,
                    gestures,
                    fingers: current,
                },
            ) => {
                let space = Space {
                    center,
                    scale: screen * 0.402,
                };
                self.disc(space);
                let sensors = self.grade_style.feedback.sensor_map == Some(true);
                if sensors {
                    self.touch_boundaries(space);
                }
                self.fixed_instances = self.batch.instances();
                if sensors {
                    self.touch_highlights(space, &current);
                }
                if layers.effects && frame.demo.is_some() {
                    self.area_feedback(space, player, fingers, seconds);
                }
                if let (Some(gestures), Some(scene)) = (gestures, player.view().gestures.lines.as_deref()) {
                    let (width, height) = scene.canvas_size();
                    let line_space = Space {
                        center,
                        scale: (size[0] / width).min(size[1] / height),
                    };
                    for line in gestures.field.lines {
                        self.judgment_line(line_space, line, player.view().line_textures(), line_tint);
                    }
                    for note in &gestures.field.notes {
                        let first = self.batch.instances();
                        self.falling_note(line_space, note, note.is_each, false, width);
                        if let Some(counter) = &mut counter {
                            counter.observe(note.id, &self.batch, first, size);
                        }
                        if self.batch.is_truncated() {
                            break;
                        }
                    }
                    if layers.effects {
                        for effect in gestures.effects {
                            let paint = effect.tint.map_or(GOLD, Paint::rgb);
                            self.falling_burst(
                                line_space.place(effect.x, effect.y),
                                width * line_space.scale * 0.064,
                                &effect,
                                paint,
                            );
                        }
                    }
                    if layers.contacts && frame.demo.is_some() {
                        self.line_contacts(line_space, player, seconds, scene);
                    }
                }
                if layers.effects && frame.demo.is_some() {
                    // Fireworks bloom under the notes, so the notes after them stay readable (D795).
                    for firework in scene.auto_fireworks(seconds, player.transport().rate()) {
                        let center = space.place(firework.point.x, firework.point.y);
                        self.firework(center, space.scale, firework.progress);
                    }
                }
                // Notes on one beat are joined under the notes, as MajdataPlay joins them (D811).
                if self.grade_style.feedback.highlights_multi() {
                    for line in &notes.each_lines {
                        self.each_line(space, line);
                    }
                }
                // Every Break flashes together, about twice a second of real time, as in MajdataPlay (D818).
                let shine = break_shine(seconds / player.transport().rate().max(f64::MIN_POSITIVE));
                for note in &notes.notes {
                    let first = self.batch.instances();
                    if let Some(action) = player.view().ring_gesture(note.id) {
                        let each = self.grade_style.feedback.highlights_multi()
                            && player.view().gestures.simultaneous.contains(&note.id);
                        self.ring_gesture(space, note, action.kind, each);
                    } else {
                        self.ring_note(space, scene, note, shine);
                    }
                    if let Some(counter) = &mut counter {
                        counter.observe(note.id, &self.batch, first, size);
                    }
                    if self.batch.is_truncated() {
                        break;
                    }
                }
                for stack in &notes.touch_stacks {
                    self.touch_stack(space, stack);
                }
                if frame.demo.is_some() {
                    self.ring_contacts(space, player, seconds, fingers, layers);
                    self.contact_radii(space, &current);
                }
            }
            (Scene::Lines(scene), Picture::Lines { mut field, effects }) => {
                let scene = projected.as_deref().unwrap_or(scene);
                let (width, height) = scene.canvas_size();
                let space = Space {
                    center,
                    scale: (size[0] / width).min(size[1] / height),
                };
                let view = player.view();
                if view.clips_lines(self.grade_style.line_aspect) {
                    // Keep a fitted canvas inside the stage. Long lines, text, and textures can all
                    // exceed the nominal width even when the note centers stay on the canvas.
                    self.inset = std::array::from_fn(|i| {
                        let gap = size[i] - [width, height][i] * space.scale;
                        if gap >= 1.0 { gap / 2.0 } else { 0.0 }
                    });
                    if let Some(notes) = &mut counter {
                        notes.inset = self.inset;
                    }
                }
                let axes = self.grade_style.line_mirror.axes();
                if view.report().is_some() {
                    self.lanes(space, player, seconds, scene);
                }
                if layers.effects && frame.demo.is_some() {
                    for burst in view.line_fireworks(seconds, player.transport().rate()) {
                        let center = space.place(burst.point.x, burst.point.y);
                        self.firework(center, space.scale * height * 0.402, burst.progress);
                    }
                }
                // Where each line is, for the converging Touches whose pieces land on them (D806).
                let poses: std::collections::HashMap<_, _> =
                    field.lines.iter().map(|line| (line.line, line.pose)).collect();
                for line in field.lines {
                    self.judgment_line(space, line, view.line_textures(), line_tint);
                }
                if view.slides.is_some() {
                    self.slide_paths(space, player, seconds, scene, layers, counter.as_deref_mut());
                }
                // Converged Touches go over the hit effects, so a held one stays readable under its repeated flashes.
                let mut touches = Vec::new();
                for note in &mut field.notes {
                    if view.slides.as_ref().is_some_and(|slides| slides.hides(note.id)) {
                        continue;
                    }
                    note.opacity *= lines::visibility(self.grade_style.line_fade, note.onset - seconds);
                    if note.opacity <= 0.0 {
                        continue;
                    }
                    if let Some(piece) = view.touch_piece(note.id) {
                        touches.push((note, piece));
                        continue;
                    }
                    let first = self.batch.instances();
                    let is_each = view.is_each(note.id).unwrap_or(note.is_each);
                    self.falling_note(space, note, is_each, view.is_ex(note.id), width);
                    if view
                        .slides
                        .as_ref()
                        .is_some_and(|slides| slides.stars.contains(&note.id))
                    {
                        let center = space.place(note.x, note.y);
                        let radius = space.scale * 22.0 * self.line_size_factor();
                        self.batch.star(center, radius, note.rotation, DARK.fade(note.opacity));
                        self.batch
                            .star(center, radius * 0.72, note.rotation, WHITE.fade(note.opacity));
                    }
                    if let Some(counter) = &mut counter {
                        counter.observe(note.id, &self.batch, first, size);
                    }
                    if self.batch.is_truncated() {
                        break;
                    }
                }
                self.batch.mirror(0, size, axes);
                if axes != [false; 2] {
                    for label in &mut self.labels {
                        label.center = label.center.mirrored(size, axes);
                        if axes[0] != axes[1] {
                            label.angle = -label.angle;
                        }
                        for (scale, mirrored) in label.scale.iter_mut().zip(axes) {
                            if mirrored {
                                *scale = -*scale;
                            }
                        }
                    }
                }
                if layers.effects {
                    for effect in effects {
                        if view
                            .slides
                            .as_ref()
                            .is_some_and(|slides| slides.ring.is_some() && slides.hides(effect.id))
                        {
                            continue;
                        }
                        let paint = effect.tint.map_or(GOLD, Paint::rgb);
                        // A converged Touch is hit in the middle of its corners, not where its judged piece lands.
                        let (x, y) = match view.touch_piece(effect.id) {
                            Some(piece) => {
                                // A held Touch flashes once as it is reached, not every moment it is held, so its
                                // ring stays visible.
                                if matches!(effect.phase, EffectPhase::Pulse | EffectPhase::Release) {
                                    continue;
                                }
                                let ((dx, dy), half) = (piece.side.outward(), urg_converter::touch_square_half());
                                (effect.x - dx * half, effect.y - dy * half)
                            }
                            None => (
                                effect.x,
                                view.slides
                                    .as_ref()
                                    .map_or(effect.y, |s| s.effect_y(effect.id, effect.y)),
                            ),
                        };
                        // Phira reflects the impact position but preserves the particle animation.
                        let position = space.place(x, y).mirrored(size, axes);
                        self.falling_burst(position, width * space.scale * 0.064, &effect, paint);
                    }
                }
                let front = self.batch.instances();
                for (note, piece) in touches {
                    let first = self.batch.instances();
                    self.touch_piece(space, note, piece, poses.get(&note.line), seconds);
                    if let Some(counter) = &mut counter {
                        counter.observe(note.id, &self.batch, first, size);
                    }
                    if self.batch.is_truncated() {
                        break;
                    }
                }
                if layers.contacts && frame.demo.is_some() {
                    self.line_contacts(space, player, seconds, scene);
                }
                self.batch.mirror(front, size, axes);
                self.line_numbers(&poses, space, size, axes);
            }
            // Both values are produced from one immutable view above.
            _ => unreachable!("frame and scene must use the same layout"),
        }
        self.line_labels = self.labels.len();
        if frame.demo.is_some() {
            self.grades(player, seconds, size, projected.as_deref());
        }
        if let Some(counter) = counter {
            counter.finish();
        }
        if frame.demo.is_some() && self.grade_style.feedback.follow_ring == Some(true) {
            return player.view().source_readings(seconds).or(frame.demo);
        }
        frame.demo
    }

    /// One corner of a Touch (D806): two arms from `apex` back toward the Touch at 45 degrees on each side of the
    /// direction `angle` it faces, clockwise from up. Four of them meet as a diamond at the Touch's time.
    /// An EACH Touch passes a gold `edge` in place of the dark outline.
    fn touch_corner(
        &mut self,
        apex: Point,
        angle: f64,
        size: f64,
        [color, edge]: [Paint; 2],
        opacity: f64,
        sprite: Option<(sprites::Stamp, f64)>,
    ) {
        if let Some((sprite, turn)) = sprite {
            let (inset, width) = if sprite.is_majdata() {
                (1.0 - 0.226 * MAJ_TOUCH_UNIT, 1.12 * MAJ_TOUCH_UNIT)
            } else {
                (0.22, 1.55)
            };
            let center = apex.turned(angle, 0.0, size * inset);
            sprite.draw(&mut self.batch, center, [size * width; 2], turn, opacity);
            return;
        }
        let reach = size * 0.72 * std::f64::consts::FRAC_1_SQRT_2;
        let width = size * 0.34;
        let ends = [-1.0, 1.0].map(|side| apex.turned(angle, side * reach, reach));
        for (scale, paint) in [
            (1.9, DARK.fade(opacity)),
            (1.45, edge),
            (1.0, color),
            (0.32, WHITE.fade(opacity)),
        ] {
            for end in ends {
                self.batch.line(apex, end, width * scale, paint);
            }
        }
    }

    fn touch_point(&mut self, center: Point, size: f64, edge: Paint, opacity: f64, image: Option<sprites::Stamp>) {
        if let Some(image) = image {
            let width = if image.is_majdata() {
                0.43 * MAJ_TOUCH_UNIT
            } else {
                0.52
            };
            image.draw(&mut self.batch, center, [size * width; 2], 0.0, opacity);
        } else {
            self.batch.circle(center, size * 0.2, edge);
            self.batch.circle(center, size * 0.14, WHITE.fade(opacity));
        }
    }

    /// A whole Touch (D806): four corners `size` from `center` at `spread` 0, farther apart by `spread` times
    /// `size`, and a dot in the middle. `colors` gives each corner's color, clockwise from the top, and `edge` their
    /// outline. A Touch Hold
    /// passes `hold`, how much of it has been held, which fills a ring around it.
    #[allow(clippy::too_many_arguments)]
    fn touch(
        &mut self,
        center: Point,
        size: f64,
        spread: f64,
        colors: [Paint; 4],
        edge: Paint,
        hold: Option<f64>,
        opacity: f64,
        images: sprites::Touch,
    ) {
        if let Some(progress) = hold {
            let radius = size * 1.7;
            if let Some(border) = images.border {
                border.draw(&mut self.batch, center, [size * TOUCH_BORDER_WIDTH; 2], 0.0, opacity);
            } else {
                self.batch
                    .circle(center, radius, DARK.fade(0.6 * opacity).stroke(size * 0.26));
            }
            self.batch.arc(
                center,
                radius,
                [-90.0, progress.clamp(0.0, 1.0) * 360.0],
                size * 0.2,
                GOLD.fade(opacity),
            );
        }
        for (index, color) in colors.into_iter().enumerate() {
            let angle = index as f64 * 90.0;
            let apex = center.turned(angle, 0.0, -size * (1.0 + spread));
            self.touch_corner(apex, angle, size, [color, edge], opacity, images.corner(index, angle));
        }
        self.touch_point(center, size, edge, opacity, images.point);
    }

    fn contact(&mut self, center: Point, radius: f64, fraction: f64) {
        let color = MINT.fade(fraction);
        if fraction == 1.0 {
            self.batch.circle(center, radius * 2.4, color.fade(0.55).glow());
            self.batch
                .circle(center, radius, WHITE.fade(0.93).stroke((radius * 0.14).max(1.0)));
            self.batch.circle(center, radius * 0.24, WHITE);
        } else {
            self.batch.circle(center, radius * 0.46 * fraction, color.fade(0.4));
        }
    }
}
