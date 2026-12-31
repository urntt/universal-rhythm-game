//! What a line paints with its brush (D815), as Phira draws RPE `paintEvents` (checked against
//! `prpr/src/core/line.rs` of `TeamFlos/phira`, GPL-3.0; only the behavior is followed, no code is used).
//!
//! Phira paints once a frame onto a picture of the whole screen that it keeps between frames. URG paints the same
//! strokes 60 times a chart second instead, from the last wipe up to the moment drawn, so a seek, a pause or a
//! different frame rate shows the same picture. The brush's dot at the moment drawn is added on top.

use urg_core::Rational;
use urg_playback::Timeline;
use urg_urc::animation::{LinePose, Poser, look, number_at};
use urg_urc::line::LinePlayfield;

/// How many times a chart second the strokes are rebuilt.
pub const PAINT_RATE: f64 = 60.0;

/// The canvas width at which a brush size is that many canvas units across: Phira sizes the brush in pixels of
/// the screen, so URG takes a screen 1920 pixels wide.
pub const PAINT_SCREEN_WIDTH: f64 = 1920.0;

/// The longest stretch of song that the strokes are kept for, in seconds. Later moments repeat the last sample.
const LONGEST: f64 = 20.0 * 60.0;

/// A filled dot that a line's brush left, in canvas units from the middle of the canvas with `y` up.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PaintDot {
    /// The horizontal position of the dot's center.
    pub x: f64,
    /// The vertical position of the dot's center.
    pub y: f64,
    /// Half the dot's width and height, which differ when the line is scaled unevenly.
    pub radius: [f64; 2],
    /// The line's rotation in degrees, clockwise, which turns an uneven dot.
    pub rotation: f64,
    /// The line's color, or white for a line without color events.
    pub color: [u8; 3],
    /// From 0 to 1. Dots left on the same place one over another add up as Phira's picture does.
    pub opacity: f64,
}

/// A run of samples that left the same dot, or wiped the picture when `dot` is `None`.
#[derive(Debug, Clone, PartialEq)]
struct Run {
    /// The first and last sample, counted in [`PAINT_RATE`] steps from the song's start.
    first: i64,
    last: i64,
    dot: Option<PaintDot>,
}

/// The strokes of one line, ready to be shown at any moment.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Painting {
    runs: Vec<Run>,
    /// For each run, the last run up to it that wiped the picture.
    wiped: Vec<Option<usize>>,
}

/// The brush size of a line with paint events `events` at `beat`: below 0 before the first event when it starts
/// after the song's first beat, as Phira reads them, and 0 for an empty list.
fn size(events: &[urg_urc::line::Event], beat: Rational) -> f64 {
    let Some(first) = events.iter().min_by_key(|event| event.start) else {
        return 0.0;
    };
    if beat < first.start && first.start > Rational::ZERO {
        return -1.0;
    }
    number_at(events, beat).unwrap_or(0.0)
}

/// The dot that `line`, at index `index` of `playfield`, leaves at `beat`, or `None` when its brush is off.
fn dot(playfield: &LinePlayfield, poser: &Poser, index: usize, beat: Rational) -> Option<PaintDot> {
    let line = &playfield.lines[index];
    let size = size(line.extended.paint.as_deref()?, beat);
    if size <= 0.0 || !size.is_finite() {
        return None;
    }
    let LinePose { x, y, rotation } = poser.pose(index, beat);
    let look = look(line, beat);
    // The brush takes 2.55 times the line's opacity, so it is solid from an opacity of 100 of 255 up.
    let opacity = (look.alpha / 255.0 * 2.55).clamp(0.0, 1.0);
    let radius = size * playfield.canvas_width / PAINT_SCREEN_WIDTH;
    let dot = PaintDot {
        x,
        y,
        radius: [radius * look.scale_x.abs(), radius * look.scale_y.abs()],
        rotation,
        color: look.color.unwrap_or([255; 3]),
        opacity,
    };
    let finite = [dot.x, dot.y, dot.radius[0], dot.radius[1], dot.rotation]
        .iter()
        .all(|v| v.is_finite());
    (finite && opacity > 0.0).then_some(dot)
}

impl Painting {
    /// The strokes of the line at `index`, or `None` for a line that does not paint: one with a texture, as in
    /// Phira, or without paint events.
    pub(super) fn new(playfield: &LinePlayfield, poser: &Poser, timeline: &Timeline, index: usize) -> Option<Self> {
        let line = &playfield.lines[index];
        let events = line.extended.paint.as_deref()?;
        if line.texture.is_some() {
            return None;
        }
        let Some(start) = events.iter().map(|event| event.start).min() else {
            return Some(Self {
                runs: Vec::new(),
                wiped: Vec::new(),
            });
        };
        let first = (timeline.seconds_at(start).min(0.0) * PAINT_RATE).floor() as i64;
        let end = horizon(playfield, timeline).min(timeline.seconds_at(start).max(0.0) + LONGEST);
        let last = (end * PAINT_RATE).ceil() as i64 + 1;
        let mut runs: Vec<Run> = Vec::new();
        for step in first..=last.max(first) {
            let beat = Rational::from_f64_decimal(timeline.beat_at(step as f64 / PAINT_RATE)).unwrap_or(Rational::ZERO);
            let dot = dot(playfield, poser, index, beat);
            match runs.last_mut() {
                Some(run) if run.dot == dot => run.last = step,
                _ => runs.push(Run {
                    first: step,
                    last: step,
                    dot,
                }),
            }
        }
        let mut wiped = Vec::with_capacity(runs.len());
        let mut latest = None;
        for (i, run) in runs.iter().enumerate() {
            if run.dot.is_none() {
                latest = Some(i);
            }
            wiped.push(latest);
        }
        Some(Self { runs, wiped })
    }

    /// The dots shown at `at` seconds, oldest first, when the line at `index` of `playfield` paints with these
    /// strokes. The last run carries on past the end.
    pub(super) fn dots(
        &self,
        playfield: &LinePlayfield,
        poser: &Poser,
        index: usize,
        at: f64,
        beat: Rational,
    ) -> Vec<PaintDot> {
        // A brush that is off now has just wiped the picture.
        let Some(live) = dot(playfield, poser, index, beat) else {
            return Vec::new();
        };
        let steps = at * PAINT_RATE;
        let now = steps.floor() as i64;
        let on_step = (steps - steps.floor()).abs() < 1e-9;
        let Some(current) = self.runs.partition_point(|run| run.first <= now).checked_sub(1) else {
            return vec![live];
        };
        let from = self.wiped[current].map_or(0, |wipe| wipe + 1);
        let mut dots: Vec<PaintDot> = self.runs[from..=current]
            .iter()
            .filter_map(|run| {
                let mut dot = run.dot?;
                let count = (run.last.min(now) - run.first + 1).max(1);
                // Dots laid over one another at the same place: 1 − (1 − a)^n.
                dot.opacity = 1.0 - (1.0 - dot.opacity).powi(count.min(i64::from(i32::MAX)) as i32);
                Some(dot)
            })
            .collect();
        if !on_step {
            dots.push(live);
        }
        dots
    }
}

/// The last moment, in seconds, that anything of `playfield` changes: the end of its last event or note.
fn horizon(playfield: &LinePlayfield, timeline: &Timeline) -> f64 {
    let ends = playfield.lines.iter().flat_map(|line| {
        line.events()
            .map(|event| event.end)
            .chain(line.notes.iter().map(|note| note.end_beat))
    });
    ends.max().map_or(0.0, |beat| timeline.seconds_at(beat)) + 1.0
}
