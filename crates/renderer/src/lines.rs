//! What a judgment-line chart draws at a moment of the song (D293).
//!
//! [`LineScene`] follows how Phira draws judgment lines and their notes (checked against `prpr/src/core/note.rs` and
//! `prpr/src/core/line.rs` of `TeamFlos/phira`, GPL-3.0; only the behavior is followed, no code is used):
//!
//! - A line is drawn at its pose ([`Poser::pose`]) with its look ([`look`]). Lines are listed by their `z_order`.
//!   Missing opacity events sum to zero, as in Phira's RPE loader. A line that carries a part of the
//!   game screen ([`attach_ui`](JudgeLine::attach_ui), D330) is left out with its notes, as Phira leaves it out.
//! - A note is drawn above its line, or mirrored below it, by the distance the line scrolls between now and the
//!   note's beat ([`Scroll`]), times the note's speed and the line's `y` control, plus its `y_offset` times its speed.
//!   The line's control curves are read at the distance the line scrolls to the note plus its `y_offset`. Along the
//!   line, a note other than a Hold is at its `position_x` times the `position_x` control and the line's incline
//!   factor, 1 − sin(incline) × its height above the line ÷ 360. Its width is [`NOTE_WIDTH`] of the canvas width
//!   times its `size` and the `size` control.
//! - Its opacity is its `alpha`, from `visible_time` seconds before its time on, times the `alpha` control. On a
//!   line that covers what is below it (`is_cover`), a note that has not reached the line yet is hidden while it is
//!   below the line (a Hold, in a scene made [`LineScene::with_partial_hold_cover`], only once its end is below the
//!   line too, as Phira draws it with the chart's "hold partial cover" setting, D318), and a Tap, Drag or Flick
//!   not yet played fades out over [`FADE_OUT`] seconds after its time; a
//!   fake one disappears at its time.
//! - A Tap, Drag or Flick that was played is not drawn. A Hold is drawn until its end: its body from its head, or
//!   from the line once its time has passed, to its end, and its head only before its time. A Hold that was missed
//!   is drawn at half its opacity.
//! - The notes of a line whose opacity is below 0 are not drawn. A scene made [`LineScene::with_alpha_codes`] reads
//!   a negative opacity as PhiEditor's codes, as Phira reads them for PEC charts and PBC charts that ask for it
//!   (D314): with `w` the whole part of minus the opacity in PEC units (URC's divided by 255), 1 hides the notes,
//!   2 draws them as on a covering line, 100 to 999 draws each note only from (`w` − 100) ÷ 10 beats before its
//!   beat, and any other value draws them as usual.
//! - A note that shares its time with another note, on any line and fake or not, is marked [`DrawnNote::is_each`],
//!   which Phira draws with its highlighted image when its "double hint" setting is on (D316).
//! - A note's [`tint`](LineNote::tint) multiplies its image and its [`hit_effect_tint`](LineNote::hit_effect_tint)
//!   colors its hit effects in place of the judgment's color, as Phira draws RPE's `tint` and `tintHitEffects`
//!   (D332).
//! - Notes are listed in the order they are drawn: Holds, then Drags, then Taps, then Flicks, each by their line's
//!   `z_order`.
//! - A hit leaves an effect where it was made, as Phira's hit effects ([`LineScene::effects`], D839): a Tap, Drag
//!   or Flick hit Perfect or Good leaves one at the point of its line under it, at its `position_x`, when it was
//!   judged. A Hold repeats every [`HOLD_EFFECT_INTERVAL`] divided by music speed in song seconds and ends with
//!   a release. An effect stays where it was left, turned as its line was (half a turn more for a note from below),
//!   for [`HIT_EFFECT_DURATION`] real seconds.
//! - Beyond Phira, a scene made [`LineScene::with_offset_targets`] marks where a Tap, Drag or Flick with a
//!   `y_offset` is judged ([`DrawnNote::target`], D793) and leaves its hit effect there rather than on the line.
//!
//! - A line's animated GIF texture plays as Phira plays RPE `gifEvents` ([`DrawnLine::gif`], D329): with GIF
//!   events, at its own speed from the start, looping, until an event starts, as the event says during it, and on
//!   from the event's `to` after it; without them it shows its first frame.
//!
//! Times are song seconds. Before the first point of a control curve its first value holds, and after the last its
//! last value; between two points the value eases by the first one's curve. The `skew` control is not drawn, as in
//! Phira.

use std::collections::HashMap;
use std::sync::Arc;

mod holds;
mod paint;

pub use holds::{EffectClock, EffectPhase};
use paint::Painting;
pub use paint::{PAINT_RATE, PAINT_SCREEN_WIDTH, PaintDot};

use urg_core::Rational;
use urg_playback::Timeline;
use urg_urc::Chart;
use urg_urc::ObjectId;
use urg_urc::animation::{LineLook, LinePose, Poser, ease, look};
use urg_urc::line::{
    ControlPoint, Easing, EventValue, JudgeLine, LineNote, LineNoteKind, LinePlayfield, LineSide, NOTE_WIDTH, UiElement,
};
use urg_urc::scroll::Scroll;

use crate::Visuals;

/// How far from its line a note starts its approach for the veils of [`Visuals`], as a share of the canvas height:
/// URG's own choice, so that on a line across the middle of the screen a note is at the start of its approach as
/// it comes into view.
pub const VEIL_REACH: f64 = 0.5;

/// How many seconds after its time a note on a covering line that was not played yet takes to fade out.
pub const FADE_OUT: f64 = 0.16;

/// How far below a covering line, as a share of half the canvas width, a note that has not reached the line yet may
/// be and still be drawn: Phira's 0.001.
const COVER_SLACK: f64 = 0.001;

/// How many real seconds a hit effect lasts: the length of Phira's default resource pack's effect.
pub const HIT_EFFECT_DURATION: f64 = 0.5;

/// Phira's base Hold particle interval. Divide by playback speed for the interval in song seconds.
pub const HOLD_EFFECT_INTERVAL: f64 = 0.15;

pub use crate::Played;

/// The judgment lines of a chart, ready to say what is drawn at each moment.
///
/// It keeps its own copy of the lines, so it can be kept apart from the chart, such as by a web page (D296).
#[derive(Debug, Clone)]
pub struct LineScene {
    playfield: Arc<LinePlayfield>,
    poser: Poser,
    timeline: Arc<Timeline>,
    lines: Arc<[SceneLine]>,
    line_length: f64,
    // Only painting lines cache positions. The other prepared data can be shared across viewports.
    paintings: Arc<HashMap<usize, Painting>>,
    /// Line indices by `z_order`, keeping chart order for equal ones.
    order: Arc<[usize]>,
    visuals: Visuals,
    has_alpha_codes: bool,
    has_partial_hold_cover: bool,
    has_uniform_note_scale: bool,
    has_offset_targets: bool,
    /// Each note's line and place in it, by its ID.
    places: Arc<HashMap<ObjectId, (usize, usize)>>,
}

#[derive(Debug, Clone)]
struct SceneLine {
    scroll: Scroll,
    notes: Vec<SceneNote>,
    /// The GIF events, for a line that has them.
    gif: Option<Vec<GifSpan>>,
}

#[derive(Debug, Clone, Copy)]
struct SceneNote {
    /// The note's place in its line's notes.
    index: usize,
    /// The note's beat.
    beat: f64,
    /// Whether another note is at the same time.
    is_each: bool,
    time: f64,
    end_time: f64,
    /// The distance the line has scrolled at the note's beat, and at its end.
    distance: f64,
    end_distance: f64,
}

/// What is drawn at one moment.
#[derive(Debug, Clone, PartialEq)]
pub struct Frame {
    /// The lines, by `z_order`, without those that carry a part of the game screen.
    pub lines: Vec<DrawnLine>,
    /// The notes, in the order they are drawn.
    pub notes: Vec<DrawnNote>,
}

/// A part of the game screen carried by a line (D330, D808), as Phira draws it: moved by the line's position from
/// the middle of the canvas, turned by its rotation, scaled by its scale, faded by its opacity and tinted by its color.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AttachedUi {
    /// The part of the game screen.
    pub element: UiElement,
    /// The carrying line's place in the chart's lines.
    pub line: usize,
    /// The line's position and rotation, in canvas units from the middle of the canvas with `y` up.
    pub pose: LinePose,
    /// The line's horizontal and vertical scale.
    pub scale: [f64; 2],
    /// The line's opacity from 0 to 1. A line without opacity events has none, so the element is hidden.
    pub opacity: f64,
    /// The line's color, or white for a line without color events.
    pub color: [u8; 3],
}

/// A judgment line as it is drawn.
#[derive(Debug, Clone, PartialEq)]
pub struct DrawnLine {
    /// The line's place in the chart's lines.
    pub line: usize,
    /// Where it is and how it is turned.
    pub pose: LinePose,
    /// Its opacity, color, scale, text and incline.
    pub look: LineLook,
    /// The line's [`LineLook::opacity`] in the range 0 to 1, or 0 if hidden by a visual mod.
    pub opacity: f64,
    /// How long the line is drawn without a texture, end to end in canvas units before [`LineLook::scale_x`]: the
    /// playfield's [`LinePlayfield::line_length`] (D333).
    pub length: f64,
    /// Where an animated GIF texture of the line is in its animation, or `None` for a line without GIF events,
    /// whose texture shows its first frame (D329).
    pub gif: Option<GifClock>,
    /// For a line that paints (D815), the dots on its picture, oldest first, which are drawn in place of the line.
    /// `None` for a line that does not paint.
    pub paint: Option<Vec<PaintDot>>,
}

/// Where a line's animated GIF texture is in its animation (D329), as Phira plays RPE `gifEvents`: at its own
/// speed, looping, outside the events, carrying on from the last event's `to`, and as an event says during it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum GifClock {
    /// Playing at its own speed, `elapsed` seconds after it was `from` of the way through.
    Playing {
        /// How far through it was, 0 at the first frame's start and 1 at the last frame's end.
        from: f64,
        /// The seconds since then.
        elapsed: f64,
    },
    /// Held by an event this far through.
    At(f64),
}

impl GifClock {
    /// How far through an animation `length` seconds long it is, 0 at its first frame's start and 1 at its last
    /// frame's end; values past 1 or below 0 are left for the frame lookup to wrap, as Phira does.
    #[must_use]
    pub fn progress(self, length: f64) -> f64 {
        match self {
            Self::Playing { from, elapsed } if length > 0.0 => from + elapsed / length,
            Self::Playing { from, .. } => from,
            Self::At(progress) => progress,
        }
    }
}

/// One GIF event of a line, timed in seconds.
#[derive(Debug, Clone)]
struct GifSpan {
    start: f64,
    end: f64,
    from: f64,
    to: f64,
    easing: Easing,
    beats: f64,
}

/// The GIF events of `line` in seconds, sorted by start, or `None` for a line without them. Events whose values
/// are not numbers are left out.
fn gif_spans(line: &JudgeLine, timeline: &Timeline) -> Option<Vec<GifSpan>> {
    let events = line.extended.gif.as_ref()?;
    let mut spans: Vec<GifSpan> = events
        .iter()
        .filter_map(|event| match (&event.from, &event.to) {
            (EventValue::Number(from), EventValue::Number(to)) => Some(GifSpan {
                start: timeline.seconds_at(event.start),
                end: timeline.seconds_at(event.end),
                from: *from,
                to: *to,
                easing: event.easing.clone(),
                beats: event.end.to_f64() - event.start.to_f64(),
            }),
            _ => None,
        })
        .collect();
    spans.sort_by(|a, b| a.start.total_cmp(&b.start));
    Some(spans)
}

/// Where a texture with GIF events `spans` is in its animation at `at` seconds: from the start, the texture plays
/// at its own speed until an event starts, follows the event to its end, and plays on from the event's `to`.
fn gif_clock(spans: &[GifSpan], at: f64) -> GifClock {
    let (mut since, mut from) = (0.0, 0.0);
    for span in spans {
        if at < span.start {
            break;
        }
        if at <= span.end {
            let length = span.end - span.start;
            let share = if length > 0.0 { (at - span.start) / length } else { 1.0 };
            let eased = span.easing.apply_over(share, span.beats);
            return GifClock::At(span.from + (span.to - span.from) * eased);
        }
        (since, from) = (span.end, span.to);
    }
    GifClock::Playing {
        from,
        elapsed: at - since,
    }
}

/// A note as it is drawn.
#[derive(Debug, Clone, PartialEq)]
pub struct DrawnNote {
    /// The note's line, as a place in the chart's lines.
    pub line: usize,
    /// The onset in song seconds, shared by all visible parts of a Hold.
    pub onset: f64,
    /// The note's ID.
    pub id: ObjectId,
    /// The kind of note.
    pub kind: LineNoteKind,
    /// How far along the line from its center the note's center is, in canvas units.
    pub along: f64,
    /// How far above the line the note's center is, in canvas units, negative below it; for a Hold, the bottom of
    /// its body.
    pub above: f64,
    /// Where the note's center, or the bottom of a Hold's body, is on the canvas.
    pub x: f64,
    /// See [`DrawnNote::x`].
    pub y: f64,
    /// The line's rotation in degrees, clockwise, which turns the note's image.
    pub rotation: f64,
    /// Whether the note comes from below the line, which mirrors its image across the line.
    pub is_mirrored: bool,
    /// The width in canvas units.
    pub width: f64,
    /// How tall the note's image is drawn, as a multiple of a size-1 note's height (D335). Phira widens a note by
    /// its size and size control but keeps its height, so this is 1 unless the scene scales notes uniformly, as a
    /// Phira package with `noteUniformScale` does; the note size of the visual mods scales both.
    pub height_scale: f64,
    /// The opacity from 0 to 1.
    pub opacity: f64,
    /// The rest of a Hold.
    pub hold: Option<HoldShape>,
    /// Whether another note, on any line, is at the same time, as Phira marks notes it highlights (D316).
    pub is_each: bool,
    /// The color the note is multiplied by, as red, green and blue ([`LineNote::tint`], D332).
    pub tint: Option<[u8; 3]>,
    /// For a real Tap, Drag or Flick with a `y_offset`, in a scene made [`LineScene::with_offset_targets`]: where on
    /// the canvas it is judged, at its `y_offset` times its speed from the line (D793), and how far above the
    /// line that is, negative below it, as [`DrawnNote::above`] gives the note's own height.
    pub target: Option<OffsetTarget>,
}

/// Where a note judged away from its line is judged ([`DrawnNote::target`]).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct OffsetTarget {
    /// The place on the canvas.
    pub x: f64,
    /// See [`OffsetTarget::x`].
    pub y: f64,
    /// How far above the line it is, in canvas units, negative below it.
    pub above: f64,
}

/// A note hit in play, for [`LineScene::effects`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Hit {
    /// The note's ID.
    pub note: ObjectId,
    /// Whether it was hit Perfect rather than Good. Notes hit Bad, or missed, leave no effect and are left out.
    pub is_perfect: bool,
    /// The song time at which a Tap, Drag or Flick was judged, or a Hold pressed.
    pub from: f64,
    /// The song time at which a Hold stopped being held, [`f64::INFINITY`] while it still is. Other notes ignore
    /// it.
    pub to: f64,
}

/// A hit effect as it is drawn.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DrawnEffect {
    /// Which part of the note generated this effect.
    pub phase: EffectPhase,
    /// The line of the note that left it, as a place in the chart's lines.
    pub line: usize,
    /// The ID of the note that left it.
    pub id: ObjectId,
    /// Where it is on the canvas.
    pub x: f64,
    /// See [`DrawnEffect::x`].
    pub y: f64,
    /// How it is turned in degrees, clockwise, for a skin whose effects turn with their line.
    pub rotation: f64,
    /// Whether it was left by a Perfect rather than a Good, which Phira draws in another color.
    pub is_perfect: bool,
    /// The color the note gives its hit effects in place of the judgment's, as red, green and blue
    /// ([`LineNote::hit_effect_tint`], D332).
    pub tint: Option<[u8; 3]>,
    /// How far through its life it is, from 0 as it is left to just below 1.
    pub progress: f64,
}

/// The body of a Hold as it is drawn.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HoldShape {
    /// How far above the line the end of the body is, in canvas units, negative below it, as
    /// [`DrawnNote::above`] gives the bottom.
    pub top: f64,
    /// Where the end of the body is on the canvas.
    pub top_x: f64,
    /// See [`HoldShape::top_x`].
    pub top_y: f64,
    /// Whether the head is drawn: only before the Hold's time.
    pub has_head: bool,
}

impl LineScene {
    /// The scene of the judgment lines of `chart`, or `None` when it has none.
    #[must_use]
    pub fn new(chart: &Chart) -> Option<Self> {
        let playfield = chart.lines.as_ref()?;
        let timeline = Timeline::from_timing(&chart.timing);
        let poser = Poser::new(playfield);
        let mut paintings = HashMap::new();
        let mut lines: Vec<SceneLine> = playfield
            .lines
            .iter()
            .enumerate()
            .map(|(line_index, line)| {
                let scroll = Scroll::new(&line.layers, &chart.timing.tempo);
                let notes = line
                    .notes
                    .iter()
                    .enumerate()
                    .map(|(index, note)| SceneNote {
                        index,
                        beat: note.beat.to_f64(),
                        is_each: false,
                        time: timeline.seconds_at(note.beat),
                        end_time: timeline.seconds_at(note.end_beat),
                        distance: scroll.distance(note.beat),
                        end_distance: scroll.distance(note.end_beat),
                    })
                    .collect();
                if let Some(painting) = Painting::new(playfield, &poser, &timeline, line_index) {
                    paintings.insert(line_index, painting);
                }
                SceneLine {
                    scroll,
                    notes,
                    gif: gif_spans(line, &timeline),
                }
            })
            .collect();
        mark_each(&mut lines);
        let places = playfield
            .lines
            .iter()
            .enumerate()
            .flat_map(|(line, judge_line)| {
                judge_line
                    .notes
                    .iter()
                    .enumerate()
                    .map(move |(index, note)| (note.id, (line, index)))
            })
            .collect();
        // Phira draws a line that carries a part of the game screen as that part, not as a line with notes.
        let mut order: Vec<usize> = (0..playfield.lines.len())
            .filter(|&index| playfield.lines[index].attach_ui.is_none())
            .collect();
        order.sort_by_key(|&index| playfield.lines[index].z_order);
        Some(Self {
            poser,
            playfield: Arc::new(playfield.clone()),
            line_length: playfield.line_length,
            paintings: Arc::new(paintings),
            timeline: Arc::new(timeline),
            lines: lines.into(),
            order: order.into(),
            visuals: Visuals::default(),
            has_alpha_codes: false,
            has_partial_hold_cover: false,
            has_uniform_note_scale: false,
            has_offset_targets: false,
            places: Arc::new(places),
        })
    }

    /// The same scene, drawn with the visual mods `visuals` (D312): a note is veiled along its approach, which runs
    /// from [`VEIL_REACH`] of the canvas height away from its line to the line (a Hold by its bottom), its width
    /// follows the note size, and lines are drawn with no opacity when the mods hide them, so a backend still has
    /// their poses.
    #[must_use]
    pub fn with_visuals(mut self, visuals: Visuals) -> Self {
        self.visuals = visuals;
        self
    }

    /// The same scene, reading a line's negative opacity as PhiEditor's codes when `has_alpha_codes` (D314), as the
    /// module describes them: the host turns them on for a PEC chart, or a PBC chart that asks for them, as Phira
    /// does.
    #[must_use]
    pub fn with_alpha_codes(mut self, has_alpha_codes: bool) -> Self {
        self.has_alpha_codes = has_alpha_codes;
        self
    }

    /// Whether the scene reads a line's negative opacity as PhiEditor's codes.
    #[must_use]
    pub fn has_alpha_codes(&self) -> bool {
        self.has_alpha_codes
    }

    /// The same scene, hiding a Hold that comes from below a covering line only while all of it is below the line
    /// when `is_partial` (D318), as Phira does for a chart whose "hold partial cover" setting is on; otherwise it is
    /// hidden while its head is below the line, as other notes are.
    #[must_use]
    pub fn with_partial_hold_cover(mut self, is_partial: bool) -> Self {
        self.has_partial_hold_cover = is_partial;
        self
    }

    /// The same scene, scaling a note's height by its size and size control as well as its width when `is_uniform`
    /// (D335), as Phira does for a package whose `noteUniformScale` is on; otherwise only the width follows them.
    #[must_use]
    pub fn with_uniform_note_scale(mut self, is_uniform: bool) -> Self {
        self.has_uniform_note_scale = is_uniform;
        self
    }

    /// The same scene, giving each Tap, Drag or Flick judged away from its line a [`DrawnNote::target`] when
    /// `has_targets` (D793). The player turns this on for a layout converted from a ring chart, whose Touches
    /// hover above their lanes (`convert.touch_to_line_note`), so a note that vanishes in mid-air shows where it
    /// was judged. Phira draws no such mark, so a chart opened as written keeps it off.
    #[must_use]
    pub fn with_offset_targets(mut self, has_targets: bool) -> Self {
        self.has_offset_targets = has_targets;
        self
    }

    /// The same scene, drawing lines without a texture `length` canvas units long before their `scale_x` instead of
    /// the playfield's [`LinePlayfield::line_length`] (D334), as Phira does for a package whose information file
    /// scales every line. A length that is not a finite number leaves the playfield's.
    #[must_use]
    pub fn with_line_length(mut self, length: f64) -> Self {
        if length.is_finite() {
            self.line_length = length;
        }
        self
    }

    /// Whether a Hold below a covering line is hidden only while all of it is below the line.
    #[must_use]
    pub fn has_partial_hold_cover(&self) -> bool {
        self.has_partial_hold_cover
    }

    /// Fit a width-to-height ratio as in Phira. Keep horizontal units, rotations and sprite proportions.
    /// Scale vertical translations and approach distances in local axes before applying rotation.
    /// The factor is calculated from the original canvas, including after a previous resize.
    /// Invalid ratios preserve the current projection.
    ///
    /// Clones share the chart, scroll curves and indexes. Retain the result across frames because a
    /// resize must resample any painted lines to preserve the spacing of their brush marks.
    #[must_use]
    pub fn with_aspect_ratio(mut self, ratio: f64) -> Self {
        let height = self.playfield.canvas_width / ratio;
        let vertical = height / self.playfield.canvas_height;
        if !vertical.is_finite() || vertical <= 0.0 || vertical == self.poser.vertical_scale() {
            return self;
        }
        self.poser = self.poser.with_vertical_scale(vertical);
        if !self.paintings.is_empty() {
            self.paintings = Arc::new(
                self.paintings
                    .keys()
                    .filter_map(|&index| {
                        let paint = Painting::new(&self.playfield, &self.poser, &self.timeline, index)?;
                        Some((index, paint))
                    })
                    .collect(),
            );
        }
        self
    }

    /// The width and height of the canvas the lines are placed on, in canvas units.
    #[must_use]
    pub fn canvas_size(&self) -> (f64, f64) {
        (
            self.playfield.canvas_width,
            self.playfield.canvas_height * self.poser.vertical_scale(),
        )
    }

    /// Integrated line scroll at a song timestamp in canvas units, before player and individual
    /// note multipliers. Two samples give the same approach distance a note uses, even across a
    /// tempo or line speed change. Returns `None` for an unknown line.
    pub fn scroll_distance(&self, line: usize, seconds: f64) -> Option<f64> {
        Some(
            self.poser.vertical_scale()
                * self
                    .lines
                    .get(line)?
                    .scroll
                    .distance_f64(self.timeline.beat_at(seconds)),
        )
    }

    /// The visual mods the scene is drawn with.
    #[must_use]
    pub fn visuals(&self) -> &Visuals {
        &self.visuals
    }

    /// The IDs of the chart's lines, in the chart's order, as [`DrawnLine::line`] and [`DrawnNote::line`] count them.
    pub fn line_ids(&self) -> impl Iterator<Item = ObjectId> + '_ {
        self.playfield.lines.iter().map(|line| line.id)
    }

    /// Notes and their cross-line simultaneous flags, including decorative notes.
    /// A skin preview must classify notes exactly as the renderer will draw them.
    pub fn note_appearances(&self) -> impl Iterator<Item = (&LineNote, bool)> {
        self.lines.iter().zip(&self.playfield.lines).flat_map(|(scene, line)| {
            scene
                .notes
                .iter()
                .map(move |note| (&line.notes[note.index], note.is_each))
        })
    }

    /// The input target of a real note in canvas coordinates, including the judgment line's rotation.
    /// This follows the line's judgment motion, which may differ from how it is drawn.
    #[must_use]
    pub fn contact(&self, id: ObjectId, at: f64) -> Option<(LineNoteKind, LinePose)> {
        let &(line, index) = self.places.get(&id)?;
        let note = &self.playfield.lines[line].notes[index];
        if note.is_fake || !at.is_finite() {
            return None;
        }
        let beat = Rational::from_f64_decimal(self.timeline.beat_at(at)).ok()?;
        let pose = self.poser.judge_pose(line, beat);
        let (x, y) = pose.point_along(note.position_x);
        [x, y, pose.rotation].iter().all(|n| n.is_finite()).then_some((
            note.kind,
            LinePose {
                x,
                y,
                rotation: pose.rotation,
            },
        ))
    }

    /// Where line `index` of the chart is and how it looks at song time `at`, whether it is drawn or not, or `None`
    /// for a line the chart does not have or one placed by numbers that are not finite.
    #[must_use]
    pub fn line_state(&self, index: usize, at: f64) -> Option<(LinePose, LineLook)> {
        let line = self.playfield.lines.get(index)?;
        let beat = Rational::from_f64_decimal(self.timeline.beat_at(at)).unwrap_or(Rational::ZERO);
        let pose = self.poser.pose(index, beat);
        let look = look(line, beat);
        [pose.x, pose.y, pose.rotation, look.scale_x, look.scale_y]
            .iter()
            .all(|n| n.is_finite())
            .then_some((pose, look))
    }

    /// The parts of the game screen that lines carry at song time `at` (D808), one for each part, from the last
    /// line that carries it, as Phira keeps the last. A part whose line has a position, rotation or look that is not a
    /// finite number at `at` is left out.
    #[must_use]
    pub fn attached_ui(&self, at: f64) -> Vec<AttachedUi> {
        let beat = Rational::from_f64_decimal(self.timeline.beat_at(at)).unwrap_or(Rational::ZERO);
        let mut parts: Vec<AttachedUi> = Vec::new();
        for (index, line) in self.playfield.lines.iter().enumerate() {
            let Some(element) = line.attach_ui else { continue };
            let pose = self.poser.pose(index, beat);
            let look = look(line, beat);
            let numbers = [pose.x, pose.y, pose.rotation, look.scale_x, look.scale_y, look.alpha];
            if !numbers.iter().all(|n| n.is_finite()) {
                parts.retain(|part| part.element != element);
                continue;
            }
            let part = AttachedUi {
                element,
                line: index,
                pose,
                scale: [look.scale_x, look.scale_y],
                opacity: look.opacity(),
                color: look.color.unwrap_or([255; 3]),
            };
            match parts.iter_mut().find(|part| part.element == element) {
                Some(slot) => *slot = part,
                None => parts.push(part),
            }
        }
        parts
    }

    /// What is drawn at song time `at` while each note has been played as `played` says. A line whose position,
    /// rotation or look is not a finite number at `at`, as events too large for a number make it, is left out with
    /// its notes, and so is a note or a hit effect placed or sized by such a number (D341).
    pub fn frame(&self, at: f64, played: impl Fn(ObjectId) -> Played) -> Frame {
        self.frame_with(at, None, |line, note| played(line.notes[note.index].id))
    }

    /// Auto play hits each real note at its time and holds it to its end. Fake notes follow the line's cover rules.
    #[must_use]
    pub fn auto_frame(&self, at: f64) -> Frame {
        self.preview(at, true, None)
    }

    /// Sample a preview on the chart canvas. Discard distant notes before sorting, retaining a margin for
    /// rotated caps and every Hold whose body may intersect the canvas. Use [`Self::frame`] for an unbounded view.
    #[must_use]
    pub fn preview_frame(&self, at: f64, settings: crate::Preview) -> Frame {
        self.preview(at, settings.is_auto, Some(settings.speed()))
    }

    fn preview(&self, at: f64, is_auto: bool, scroll: Option<f64>) -> Frame {
        self.frame_with(at, scroll, |line, note| {
            if is_auto && note.time <= at && !line.notes[note.index].is_fake {
                Played::Hit
            } else {
                Played::Waiting
            }
        })
    }

    /// Hit effects reconstructed at song time `at` from explicit hits at a steady music `rate`.
    /// Invalid times and unknown IDs are ignored. A stop alone does not imply a successful release.
    #[must_use]
    pub fn effects(&self, at: f64, rate: f64, hits: &[Hit]) -> Vec<DrawnEffect> {
        let mut effects = Vec::new();
        if !(rate.is_finite() && rate > 0.0 && at.is_finite()) {
            return effects;
        }
        for hit in hits {
            if !hit.from.is_finite() || hit.to.is_nan() {
                continue;
            }
            let Some(&(line, index)) = self.places.get(&hit.note) else {
                continue;
            };
            let note = &self.playfield.lines[line].notes[index];
            let mut draw = |phase, time: f64| {
                if phase != EffectPhase::Release {
                    let age = (at - time) / rate;
                    self.push_effect(
                        &mut effects,
                        line,
                        note,
                        time,
                        age / HIT_EFFECT_DURATION,
                        phase,
                        hit.is_perfect,
                    );
                }
            };
            if note.kind == LineNoteKind::Hold {
                holds::reconstruct(hit.from, hit.to, at, rate, HIT_EFFECT_DURATION, draw);
            } else {
                draw(EffectPhase::Hit, hit.from);
            }
        }
        effects
    }

    /// Auto-play effects reconstructed at an arbitrary song position assuming a steady music speed.
    #[must_use]
    pub fn auto_effects(&self, at: f64, rate: f64) -> Vec<DrawnEffect> {
        self.auto_effects_with_clock(at, rate, &mut EffectClock::default())
    }

    /// Advance the active view's effects by one display update. Hold particles stay at their actual
    /// emission points. The first frame and backward jumps reconstruct the destination directly.
    /// Call [`EffectClock::reset`] on forward seeks and when replacing the scene.
    #[must_use]
    pub fn auto_effects_with_clock(&self, at: f64, rate: f64, clock: &mut EffectClock) -> Vec<DrawnEffect> {
        let mut effects = Vec::new();
        if !(rate.is_finite() && rate > 0.0 && at.is_finite()) {
            return effects;
        }
        let previous = clock.begin(at, rate);
        let duration = clock.duration();
        let life = duration * rate;
        let since = previous.unwrap_or_else(|| at - clock.retained() * rate);
        for (line, scene) in self.lines.iter().enumerate() {
            let notes = &self.playfield.lines[line].notes;
            for timed in &scene.notes {
                let note = &notes[timed.index];
                if note.is_fake || timed.time > at {
                    continue;
                }
                if note.kind == LineNoteKind::Hold {
                    if since < timed.end_time {
                        clock.update(note.id, timed.time, timed.end_time, previous, at, rate);
                    }
                } else if at - timed.time < life {
                    let age = (at - timed.time) / rate;
                    self.push_effect(
                        &mut effects,
                        line,
                        note,
                        timed.time,
                        age / duration,
                        EffectPhase::Hit,
                        true,
                    );
                }
            }
        }
        for particle in clock.visible() {
            if let Some(&(line, index)) = self.places.get(&particle.id) {
                let note = &self.playfield.lines[line].notes[index];
                self.push_effect(
                    &mut effects,
                    line,
                    note,
                    particle.at,
                    particle.age / duration,
                    particle.phase,
                    true,
                );
            }
        }
        effects
    }

    #[allow(clippy::too_many_arguments)]
    fn push_effect(
        &self,
        effects: &mut Vec<DrawnEffect>,
        line: usize,
        note: &LineNote,
        left: f64,
        progress: f64,
        phase: EffectPhase,
        is_perfect: bool,
    ) {
        if !(0.0..1.0).contains(&progress) {
            return;
        }
        let Some(pose) = self.impact_at(line, note, left) else {
            return;
        };
        effects.push(DrawnEffect {
            line,
            id: note.id,
            x: pose.x,
            y: pose.y,
            rotation: pose.rotation,
            is_perfect,
            phase,
            tint: note.hit_effect_tint,
            progress,
        });
    }

    /// The effect and text anchor when an individual note is judged. Unlike a simulated
    /// finger this follows the visible pose, including explicitly enabled target offsets.
    pub fn impact(&self, id: ObjectId, at: f64) -> Option<LinePose> {
        let &(line, index) = self.places.get(&id)?;
        let note = &self.playfield.lines[line].notes[index];
        if note.is_fake || !at.is_finite() {
            return None;
        }
        self.impact_at(line, note, at)
    }

    fn impact_at(&self, line: usize, note: &LineNote, left: f64) -> Option<LinePose> {
        let beat = Rational::from_f64_decimal(self.timeline.beat_at(left)).ok()?;
        let pose = self.poser.pose(line, beat);
        let sign = if note.side == LineSide::Below { -1.0 } else { 1.0 };
        // Where a mark shows a note judged away from its line, its effect is left there too (D793).
        let height = if self.has_offset_targets && note.kind != LineNoteKind::Hold {
            sign * note.y_offset * note.speed * self.poser.vertical_scale()
        } else {
            0.0
        };
        let (x, y) = pose.point(note.position_x, height);
        let turn = if note.side == LineSide::Below { 180.0 } else { 0.0 };
        [x, y, pose.rotation]
            .iter()
            .all(|value| value.is_finite())
            .then_some(LinePose {
                x,
                y,
                rotation: pose.rotation + turn,
            })
    }

    fn frame_with(&self, at: f64, scroll: Option<f64>, played: impl Fn(&JudgeLine, &SceneNote) -> Played) -> Frame {
        let beat = self.timeline.beat_at(at);
        let rational = Rational::from_f64_decimal(beat).unwrap_or(Rational::ZERO);
        let mut lines = Vec::with_capacity(self.order.len());
        let mut notes = Vec::new();
        for (depth, &index) in self.order.iter().enumerate() {
            let line = &self.playfield.lines[index];
            let pose = self.poser.pose(index, rational);
            let look = look(line, rational);
            // A line whose events reach past what a number holds has no place on the canvas, so neither it nor
            // its notes are drawn.
            if !is_drawable(pose, &look, self.line_length) {
                continue;
            }
            let code = alpha_code(look.alpha, self.has_alpha_codes);
            if code != AlphaCode::Hidden {
                let scene = &self.lines[index];
                let scrolled = scene.scroll.distance_f64(beat);
                let context = NoteContext {
                    at,
                    line,
                    line_index: index,
                    pose,
                    incline: look.incline.to_radians().sin(),
                    scrolled,
                    scroll_rate: scroll.unwrap_or(1.0),
                    width: self.playfield.canvas_width,
                    vertical: self.poser.vertical_scale(),
                    covers: line.is_cover || code == AlphaCode::Covering,
                    has_partial_hold_cover: self.has_partial_hold_cover,
                    has_uniform_note_scale: self.has_uniform_note_scale,
                    has_offset_targets: self.has_offset_targets,
                };
                let reach = VEIL_REACH * self.canvas_size().1;
                notes.extend(scene.notes.iter().filter_map(|note| {
                    if let AlphaCode::AppearsWithin(beats) = code
                        && note.beat - beats > beat
                    {
                        return None;
                    }
                    let mut drawn = context.draw(note, played(line, note))?;
                    if !self.visuals.veils.is_empty() && reach > 0.0 {
                        let approach = 1.0 - drawn.above.abs() / reach;
                        drawn.opacity *= self.visuals.opacity(approach);
                    }
                    drawn.width = self.visuals.size(drawn.width);
                    drawn.height_scale = self.visuals.size(drawn.height_scale);
                    if scroll.is_some() && !drawn.intersects(self.canvas_size()) {
                        return None;
                    }
                    (drawn.opacity > 0.0 && drawn.is_finite()).then_some((depth, drawn))
                }));
            }
            let opacity = if self.visuals.hides_lines { 0.0 } else { look.opacity() };
            lines.push(DrawnLine {
                line: index,
                pose,
                look,
                opacity,
                length: self.line_length,
                gif: self.lines[index].gif.as_deref().map(|spans| gif_clock(spans, at)),
                paint: self
                    .paintings
                    .get(&index)
                    .map(|painting| painting.dots((&self.playfield, &self.poser, &self.timeline, index), at, rational)),
            });
        }
        // A stable sort keeps line order, then note order, within each kind.
        notes.sort_by_key(|(depth, note)| (kind_order(note.kind), *depth));
        Frame {
            lines,
            notes: notes.into_iter().map(|(_, note)| note).collect(),
        }
    }
}

/// Whether a line posed as `pose`, looking as `look` and `length` long can be drawn: every number of them is finite,
/// and so is the length it is drawn at once scaled.
fn is_drawable(pose: LinePose, look: &LineLook, length: f64) -> bool {
    let scaled = length * look.scale_x;
    [
        pose.x,
        pose.y,
        pose.rotation,
        look.alpha,
        look.scale_x,
        look.scale_y,
        look.incline,
        scaled,
    ]
    .iter()
    .all(|value| value.is_finite())
}

impl DrawnNote {
    fn intersects(&self, (width, height): (f64, f64)) -> bool {
        // Bound both ends in world space. A time window would drop stopped or reversing notes,
        // and rejecting both ends individually would miss long Holds spanning the entire screen.
        let margin = self.width.abs() + NOTE_WIDTH * width * self.height_scale.abs();
        let right = width * 0.5 + margin;
        let top = height * 0.5 + margin;
        let (x, y) = self
            .hold
            .as_ref()
            .map_or((self.x, self.y), |hold| (hold.top_x, hold.top_y));
        self.x.min(x) <= right && self.x.max(x) >= -right && self.y.min(y) <= top && self.y.max(y) >= -top
    }

    /// Whether every number that places and sizes the note is finite, so that it can be drawn.
    fn is_finite(&self) -> bool {
        let hold = self.hold.map_or([0.0; 3], |hold| [hold.top, hold.top_x, hold.top_y]);
        let target = self
            .target
            .map_or([0.0; 3], |target| [target.x, target.y, target.above]);
        [
            self.along,
            self.above,
            self.x,
            self.y,
            self.rotation,
            self.width,
            self.height_scale,
            self.opacity,
        ]
        .iter()
        .chain(&hold)
        .chain(&target)
        .all(|value| value.is_finite())
    }
}

/// The layer a kind of note is drawn in, lowest first.
fn kind_order(kind: LineNoteKind) -> u8 {
    match kind {
        LineNoteKind::Hold => 0,
        LineNoteKind::Drag => 1,
        LineNoteKind::Tap => 2,
        LineNoteKind::Flick => 3,
    }
}

/// The original cross-line highlights, including decorations, without preparing any line
/// transforms or scroll paths. Useful when just a subset will be drawn (D855).
#[must_use]
pub fn simultaneous_notes(field: &LinePlayfield, timeline: &Timeline) -> std::collections::HashSet<ObjectId> {
    let notes: Vec<_> = field
        .lines
        .iter()
        .flat_map(|line| &line.notes)
        .map(|note| (note.id, timeline.seconds_at(note.beat)))
        .collect();
    let shared = shared_times(notes.iter().map(|&(_, time)| time));
    notes
        .into_iter()
        .filter_map(|(id, time)| shared.binary_search_by(|t| t.total_cmp(&time)).is_ok().then_some(id))
        .collect()
}

/// As in Phira, compare song times exactly since they are computed by the same timeline.
fn shared_times(times: impl Iterator<Item = f64>) -> Vec<f64> {
    let mut times: Vec<f64> = times.collect();
    times.sort_by(f64::total_cmp);
    times
        .windows(2)
        .filter(|pair| pair[0] == pair[1])
        .map(|pair| pair[0])
        .collect()
}

fn mark_each(lines: &mut [SceneLine]) {
    let shared = shared_times(lines.iter().flat_map(|line| line.notes.iter().map(|note| note.time)));
    for note in lines.iter_mut().flat_map(|line| line.notes.iter_mut()) {
        note.is_each = shared.binary_search_by(|time| time.total_cmp(&note.time)).is_ok();
    }
}

/// What a line's opacity says about drawing its notes.
#[derive(Debug, Clone, Copy, PartialEq)]
enum AlphaCode {
    /// The notes are drawn as usual.
    Shown,
    /// The notes are not drawn.
    Hidden,
    /// The notes are drawn as on a covering line.
    Covering,
    /// Each note is drawn only from this many beats before its beat.
    AppearsWithin(f64),
}

/// What the line opacity `alpha`, in URC's units, says about drawing the line's notes, with or without PhiEditor's
/// codes (D314).
fn alpha_code(alpha: f64, has_codes: bool) -> AlphaCode {
    if alpha >= 0.0 {
        return AlphaCode::Shown;
    }
    if !has_codes || alpha.is_nan() {
        return AlphaCode::Hidden;
    }
    // URC keeps PEC's negative opacity times 255.
    let code = (-alpha / 255.0).floor();
    if code == 1.0 {
        AlphaCode::Hidden
    } else if code == 2.0 {
        AlphaCode::Covering
    } else if (100.0..1000.0).contains(&code) {
        AlphaCode::AppearsWithin((code - 100.0) / 10.0)
    } else {
        AlphaCode::Shown
    }
}

struct NoteContext<'a> {
    at: f64,
    line: &'a JudgeLine,
    line_index: usize,
    pose: LinePose,
    /// The sine of the line's incline.
    incline: f64,
    /// The distance the line has scrolled now.
    scrolled: f64,
    scroll_rate: f64,
    width: f64,
    /// Density and incline use authored distances, then the local vertical displacement is projected.
    vertical: f64,
    /// Whether notes are drawn as on a covering line.
    covers: bool,
    /// Whether a Hold is hidden below a covering line only while its end is below it.
    has_partial_hold_cover: bool,
    /// Whether a note's height follows its size and size control, as its width does.
    has_uniform_note_scale: bool,
    /// Whether a note judged away from its line says where.
    has_offset_targets: bool,
}

impl NoteContext<'_> {
    fn draw(&self, scene: &SceneNote, played: Played) -> Option<DrawnNote> {
        let note = &self.line.notes[scene.index];
        let at = self.at;
        let is_hold = note.kind == LineNoteKind::Hold;
        if is_hold {
            if at >= scene.end_time {
                return None;
            }
        } else if matches!(played, Played::Hit | Played::Missed) {
            return None;
        }
        let controls = &self.line.controls;
        let to_note = (scene.distance - self.scrolled) * self.scroll_rate;
        let at_distance = to_note + note.y_offset;
        let speed = note.speed * control(&controls.y, at_distance);
        let base = to_note * speed;
        let covers = self.covers;
        if covers {
            let is_gone = at - FADE_OUT >= scene.time || note.is_fake && at >= scene.time;
            if !is_hold && is_gone {
                return None;
            }
            let below = if is_hold && self.has_partial_hold_cover {
                (scene.end_distance - self.scrolled) * self.scroll_rate * speed
            } else {
                base
            };
            if scene.time > at && below * self.vertical <= -COVER_SLACK * self.width / 2.0 {
                return None;
            }
        }
        let alpha = if at < scene.time - note.visible_time {
            0.0
        } else {
            note.alpha.min(255.0) / 255.0
        };
        let mut opacity = alpha.max(0.0) * control(&controls.alpha, at_distance);
        if is_hold {
            if played == Played::Missed {
                opacity *= 0.5;
            }
        } else if covers {
            opacity *= if note.is_fake && at >= scene.time {
                0.0
            } else {
                (scene.time - at).min(0.0) / FADE_OUT + 1.0
            };
        }
        if opacity <= 0.0 {
            return None;
        }
        let offset = note.y_offset * note.speed;
        let sign = match note.side {
            LineSide::Above => 1.0,
            LineSide::Below => -1.0,
        };
        let mut target = None;
        let (along, above, hold) = if is_hold {
            let bottom = if scene.time <= at { 0.0 } else { base } + offset;
            let top = (scene.end_distance - self.scrolled) * self.scroll_rate * speed + offset;
            let top = top * self.vertical;
            let (top_x, top_y) = self.pose.point(note.position_x, sign * top);
            let hold = HoldShape {
                top: sign * top,
                top_x,
                top_y,
                has_head: at < scene.time,
            };
            (note.position_x, bottom, Some(hold))
        } else {
            let above = base + offset;
            let incline = 1.0 - self.incline * above / 360.0;
            let along = note.position_x * incline * control(&controls.position_x, at_distance);
            // A fake note is never judged, so it has no mark (D806), like the break marker beside a converted Break.
            if self.has_offset_targets && offset != 0.0 && !note.is_fake {
                let rest = 1.0 - self.incline * offset / 360.0;
                let (x, y) = self.pose.point(
                    note.position_x * rest * control(&controls.position_x, note.y_offset),
                    sign * offset * self.vertical,
                );
                target = Some(OffsetTarget {
                    x,
                    y,
                    above: sign * offset * self.vertical,
                });
            }
            (along, above, None)
        };
        let above = above * self.vertical;
        let (x, y) = self.pose.point(along, sign * above);
        let size = note.size * control(&controls.size, at_distance);
        Some(DrawnNote {
            line: self.line_index,
            onset: scene.time,
            id: note.id,
            kind: note.kind,
            along,
            above: sign * above,
            x,
            y,
            rotation: self.pose.rotation,
            is_mirrored: note.side == LineSide::Below,
            width: NOTE_WIDTH * self.width * size,
            height_scale: if self.has_uniform_note_scale { size } else { 1.0 },
            opacity: opacity.min(1.0),
            hold,
            is_each: scene.is_each,
            tint: note.tint,
            target,
        })
    }
}

/// The value of the control curve `points` at `distance`, 1 for an empty curve.
fn control(points: &[ControlPoint], distance: f64) -> f64 {
    let after = points.partition_point(|point| point.distance <= distance);
    match (
        after.checked_sub(1).and_then(|index| points.get(index)),
        points.get(after),
    ) {
        (None, None) => 1.0,
        (None, Some(first)) => first.value,
        (Some(last), None) => last.value,
        (Some(from), Some(to)) => {
            let span = to.distance - from.distance;
            let share = if span > 0.0 {
                (distance - from.distance) / span
            } else {
                1.0
            };
            from.value + (to.value - from.value) * ease(from.curve, share)
        }
    }
}

#[cfg(test)]
mod tests;
