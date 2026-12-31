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

/// The widest gap between two dots of a stroke, as a part of the brush's radius. A line that moves farther between
/// two samples gets dots in between, so a fast stroke reads as a line and not as beads, whatever the frame rate.
const GAP: f64 = 0.5;

/// The most dots put between two samples, and in all of one line's strokes.
const MAX_FILL: usize = 32;
const MAX_FILL_DOTS: usize = 200_000;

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
    /// The dots between the sample before `first` and this run's dot, shown with it.
    fill: Vec<PaintDot>,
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

/// The dots that the brush leaves between `from` and `to` seconds, both left out, when it moved `before` to `after`
/// farther apart than [`GAP`] of its radius.
fn fill(
    (playfield, poser, timeline, index): (&LinePlayfield, &Poser, &Timeline, usize),
    (from, before): (f64, &PaintDot),
    (to, after): (f64, &PaintDot),
) -> Vec<PaintDot> {
    let reach = before.radius[0]
        .min(before.radius[1])
        .min(after.radius[0])
        .min(after.radius[1])
        * GAP;
    let distance = (after.x - before.x).hypot(after.y - before.y);
    if !(reach > 0.0 && distance > reach) {
        return Vec::new();
    }
    let count = ((distance / reach).ceil() as usize).min(MAX_FILL + 1);
    (1..count)
        .filter_map(|k| {
            let seconds = from + (to - from) * k as f64 / count as f64;
            let beat = Rational::from_f64_decimal(timeline.beat_at(seconds)).ok()?;
            dot(playfield, poser, index, beat)
        })
        .collect()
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
        // A brush that starts long before the song paints no more than the longest stretch before it, so that a
        // chart can't make the scene sample without end.
        let first = (timeline.seconds_at(start).clamp(-LONGEST, 0.0) * PAINT_RATE).floor() as i64;
        let end = horizon(playfield, timeline).min(timeline.seconds_at(start).max(0.0) + LONGEST);
        let last = (end * PAINT_RATE).ceil() as i64 + 1;
        let mut runs: Vec<Run> = Vec::new();
        let mut filled = 0;
        for step in first..=last.max(first) {
            let at = step as f64 / PAINT_RATE;
            let beat = Rational::from_f64_decimal(timeline.beat_at(at)).unwrap_or(Rational::ZERO);
            let dot = dot(playfield, poser, index, beat);
            match runs.last_mut() {
                Some(run) if run.dot == dot => run.last = step,
                previous => {
                    let mut between = Vec::new();
                    if let (Some(before), Some(after)) = (previous.and_then(|run| run.dot.as_ref()), dot.as_ref())
                        && filled < MAX_FILL_DOTS
                    {
                        let line = (playfield, poser, timeline, index);
                        between = fill(line, (at - 1.0 / PAINT_RATE, before), (at, after));
                        filled += between.len();
                    }
                    runs.push(Run {
                        first: step,
                        last: step,
                        dot,
                        fill: between,
                    });
                }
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
        (playfield, poser, timeline, index): (&LinePlayfield, &Poser, &Timeline, usize),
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
        let mut dots = Vec::new();
        for (offset, run) in self.runs[from..=current].iter().enumerate() {
            // The dots leading up to the first run after a wipe come from before it.
            if offset > 0 {
                dots.extend_from_slice(&run.fill);
            }
            if let Some(mut dot) = run.dot {
                let count = (run.last.min(now) - run.first + 1).max(1);
                // Dots laid over one another at the same place: 1 − (1 − a)^n.
                dot.opacity = 1.0 - (1.0 - dot.opacity).powi(count.min(i64::from(i32::MAX)) as i32);
                dots.push(dot);
            }
        }
        if !on_step {
            if let Some(last) = self.runs[current].dot.as_ref() {
                let line = (playfield, poser, timeline, index);
                dots.extend(fill(line, (now as f64 / PAINT_RATE, last), (at, &live)));
            }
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
