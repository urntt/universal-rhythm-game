//! Reading and writing Phira's binary charts (PBC).
//!
//! A PBC file is the chart that the Phira player stores after it has read an RPE, PEC or official Phigros chart: a
//! compact binary dump of its own judgment lines, in seconds and screen units. It has no header and no version. This
//! crate reads it into a URC chart with a judgment line playfield in RPE units, at 60 BPM so that a beat is a second,
//! so it converts and writes like an RPE chart. The meaning of every byte follows Phira's reader for this format; only
//! its behavior is used, not its code. Writing turns a judgment line chart back into Phira's units, the way Phira
//! reads an RPE chart, and reports what PBC cannot hold. `docs/compatibility/pbc.md` lists what is supported.
//!
//! # Examples
//!
//! ```
//! use urg_format_pbc::Pbc;
//! use urg_urc::ChartFormat;
//!
//! // An offset of 0 seconds, no lines and the default settings.
//! let bytes = [0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0x80, 0x3f];
//! assert!(Pbc.detect(&bytes));
//! let imported = Pbc.import(&bytes)?;
//! assert!(imported.document.charts[0].lines.as_ref().expect("a line playfield").lines.is_empty());
//! # Ok::<(), urg_urc::FormatError>(())
//! ```

mod decode;
mod encode;
#[cfg(test)]
mod tests;
mod write;

use std::collections::{BTreeMap, BTreeSet};

use serde_json::{Map, Value};
use urg_core::{Diagnostic, Location, Rational, TempoChange, TempoMap};
use urg_urc::line::{
    ControlPoint, Easing, EasingCurve, Event, EventLayer, EventValue, JudgeLine, LineControls, LineNote, LineNoteKind,
    LinePlayfield, LineSide, UiElement,
};
use urg_urc::{
    Chart, ChartFormat, Document, ExportOptions, ExportOutput, Extensions, FormatError, IdAllocator, ImportOutput,
    ObjectId, SourceMap, Timing,
};

use decode::{Anim, Keyframe, LineKind, NoteKind, Tween};

/// The format ID.
pub const FORMAT_ID: &str = "pbc";

/// The version of the data this crate keeps in the `pbc` extension namespace.
pub const EXTENSION_VERSION: u32 = 1;

/// The key under the `pbc` extension namespace that says whether a negative line opacity is read as PhiEditor's
/// codes, Phira's `pe_alpha_extension` setting: Phira turns it on for every PEC chart.
pub const ALPHA_CODES_KEY: &str = "peAlphaExtension";

/// Whether the chart asks for a negative line opacity to be read as PhiEditor's codes (D314): its `pbc` extension
/// has [`ALPHA_CODES_KEY`] on, as a PBC chart with Phira's setting on, or a PEC chart that uses the codes, has it.
pub fn has_alpha_codes(chart: &Chart) -> bool {
    chart
        .extensions
        .object(FORMAT_ID)
        .and_then(|data| data.get(ALPHA_CODES_KEY))
        .and_then(Value::as_bool)
        .unwrap_or(false)
}

/// Marks the chart as asking for a negative line opacity to be read as PhiEditor's codes, keeping the rest of its
/// `pbc` extension (D314).
pub fn mark_alpha_codes(chart: &mut Chart) {
    let mut data = chart.extensions.object(FORMAT_ID).cloned().unwrap_or_default();
    data.insert(ALPHA_CODES_KEY.into(), Value::Bool(true));
    chart.extensions.insert_object(FORMAT_ID, EXTENSION_VERSION, data);
}

/// The key of the `pbc` extension that is on when a Hold below a covering line is hidden only while all of it is
/// below the line, Phira's "hold partial cover" setting (D318).
pub const PARTIAL_HOLD_COVER_KEY: &str = "holdPartialCover";

/// The key of the `pbc` extension that is on when the chart's line length is measured against the screen's height,
/// Phira's "line reference y axis" setting, which its official charts use (D333). URG draws on a 1350 × 900 canvas,
/// so the setting only changes how the length is written as Phira's scale.
pub const LINE_REFERENCE_KEY: &str = "lineReferenceYAxis";

/// Whether the chart's own setting hides a Hold below a covering line only while all of it is below the line (D318):
/// its `pbc` extension has [`PARTIAL_HOLD_COVER_KEY`] on, as a PBC chart with Phira's setting on has it. Phira takes
/// the setting from a package's information file instead when there is one.
pub fn has_partial_hold_cover(chart: &Chart) -> bool {
    chart
        .extensions
        .object(FORMAT_ID)
        .and_then(|data| data.get(PARTIAL_HOLD_COVER_KEY))
        .and_then(Value::as_bool)
        .unwrap_or(false)
}

/// Phira plays every binary chart at this tempo, so a beat is a second.
const BPM: i64 = 60;

/// Phira measures positions in half screens; URC uses the RPE canvas.
const HALF_WIDTH: f64 = urg_urc::line::DEFAULT_CANVAS_WIDTH / 2.0;
const HALF_HEIGHT: f64 = urg_urc::line::DEFAULT_CANVAS_HEIGHT / 2.0;

/// Phira opacity goes from 0 to 1, URC opacity from 0 to 255.
const ALPHA: f64 = 255.0;

/// Phira turns an RPE speed into height per second by this factor: `10 / 45` divided by its height ratio.
const SPEED_RATIO: f64 = 10.0 / 45.0 / 0.831_75;

/// How long before its time a note shows when nothing says otherwise, as in RPE.
const ALWAYS_VISIBLE: f64 = 999_999.0;

/// A single-precision number has about this many significant decimal digits.
const F32_DIGITS: usize = 7;

/// Speeds are differences of heights, which lose at least a digit, and more the higher the notes have travelled.
const SPEED_DIGITS: usize = 6;

/// Phira's numbered curves 2 to 32, in order. 0 holds the start value and 1 jumps to the end value.
const CURVES: [EasingCurve; 31] = [
    EasingCurve::Linear,
    EasingCurve::SineIn,
    EasingCurve::SineOut,
    EasingCurve::SineInOut,
    EasingCurve::QuadIn,
    EasingCurve::QuadOut,
    EasingCurve::QuadInOut,
    EasingCurve::CubicIn,
    EasingCurve::CubicOut,
    EasingCurve::CubicInOut,
    EasingCurve::QuartIn,
    EasingCurve::QuartOut,
    EasingCurve::QuartInOut,
    EasingCurve::QuintIn,
    EasingCurve::QuintOut,
    EasingCurve::QuintInOut,
    EasingCurve::ExpoIn,
    EasingCurve::ExpoOut,
    EasingCurve::ExpoInOut,
    EasingCurve::CircIn,
    EasingCurve::CircOut,
    EasingCurve::CircInOut,
    EasingCurve::BackIn,
    EasingCurve::BackOut,
    EasingCurve::BackInOut,
    EasingCurve::ElasticIn,
    EasingCurve::ElasticOut,
    EasingCurve::ElasticInOut,
    EasingCurve::BounceIn,
    EasingCurve::BounceOut,
    EasingCurve::BounceInOut,
];

/// The curve numbers of a quadratic ease in and out, whose slope changes at a steady rate.
const QUAD_IN: u8 = 6;
const QUAD_OUT: u8 = 7;

/// The Phira binary chart reader.
#[derive(Debug, Clone, Copy, Default)]
pub struct Pbc;

/// How a value moves from one keyframe to the next.
enum Shape {
    /// It stays at the first value.
    Hold,
    /// It jumps to the second value at once.
    Jump,
    /// It moves along a curve.
    Ease(Easing),
}

fn at(path: &str) -> Location {
    Location::Path(path.to_owned())
}

fn overflow(what: &str) -> impl Fn(urg_core::RationalError) -> FormatError + '_ {
    move |error| FormatError::Overflow(format!("{what}: {error}"))
}

fn seconds(milliseconds: u32) -> Result<Rational, FormatError> {
    Rational::new(i128::from(milliseconds), 1000).map_err(overflow("time"))
}

/// Hold ends are stored directly as f32 seconds. Their shortest decimal round-trips
/// the stored value, whereas seven significant digits can erase a short hold.
fn hold_seconds(value: f32) -> Result<Rational, FormatError> {
    Rational::parse_decimal(&value.to_string()).map_err(overflow("hold end"))
}

/// Rounds to `digits` significant digits, which drops the noise that single precision adds to a decimal.
fn rounded(value: f64, digits: usize) -> f64 {
    if value == 0.0 || !value.is_finite() {
        return 0.0;
    }
    format!("{value:.*e}", digits - 1).parse().unwrap_or(value)
}

/// How far a single-precision number may be from the value it was rounded from: half the gap to the next one.
fn f32_error(value: f32) -> f64 {
    let magnitude = value.abs();
    if !magnitude.is_finite() {
        return 0.0;
    }
    (f64::from(f32::from_bits(magnitude.to_bits() + 1)) - f64::from(magnitude)) / 2.0
}

/// A speed rounded to at most [`SPEED_DIGITS`] significant digits, and to a decimal place at least twice as coarse
/// as `error`, how far the heights it came from may be off. Otherwise the noise in the heights shows as a speed of
/// 8.99999 where 9 was written, and writing that back gives other heights, so the file changes each time it is
/// saved (D384).
fn speed_rounded(value: f64, error: f64) -> f64 {
    let value = rounded(value, SPEED_DIGITS);
    if value == 0.0 || !(error > 0.0 && error.is_finite()) {
        return value;
    }
    // The cast is exact: the number of places is a whole number, and at most a few hundred for the least error.
    let places = (-(2.0 * error).log10().ceil()).max(0.0) as usize;
    format!("{value:.places$}").parse().unwrap_or(value)
}

/// The value of the first keyframe, and whether the animation holds only that value.
fn constant(anim: &Anim<f32>) -> (Option<f32>, bool) {
    let active = active(anim);
    match active.first() {
        None => (None, true),
        Some((_, keyframes)) => (Some(keyframes[0].value), active.len() == 1 && keyframes.len() == 1),
    }
}

/// The segments that Phira adds up: none when the first segment is empty, as Phira then uses its default.
fn active<T>(anim: &Anim<T>) -> Vec<(usize, &[Keyframe<T>])> {
    if anim.first().is_none_or(Option::is_none) {
        return Vec::new();
    }
    anim.iter()
        .enumerate()
        .filter_map(|(index, segment)| segment.as_deref().map(|keyframes| (index, keyframes)))
        .collect()
}

struct Converter {
    diagnostics: Vec<Diagnostic>,
    /// Warnings already given, so a long chart reports each problem once per line.
    reported: BTreeSet<(&'static str, String)>,
}

impl Converter {
    fn warn(&mut self, code: &'static str, message: &str, path: &str) {
        if self.reported.insert((code, path.to_owned())) {
            self.diagnostics.push(Diagnostic::warning(code, message).at(at(path)));
        }
    }

    fn finite(&mut self, value: f32, path: &str) -> f32 {
        if !value.is_finite() {
            self.warn("pbc.invalid_number", "a number is not finite; 0 is used instead", path);
            return 0.0;
        }
        value
    }

    /// Converts a number to URC units.
    fn number(&mut self, value: f32, factor: f64, path: &str) -> f64 {
        rounded(f64::from(self.finite(value, path)) * factor, F32_DIGITS)
    }

    fn shape(&mut self, tween: Tween, path: &str) -> Shape {
        let curve = |converter: &mut Self, id: u8| {
            CURVES.get(usize::from(id).wrapping_sub(2)).copied().unwrap_or_else(|| {
                converter.warn(
                    "pbc.unknown_easing",
                    "an easing number is unknown; it is read as linear",
                    path,
                );
                EasingCurve::Linear
            })
        };
        match tween {
            Tween::Static(0) | Tween::Clamped(0, _) => Shape::Hold,
            Tween::Static(1) | Tween::Clamped(1, _) => Shape::Jump,
            Tween::Static(id) => Shape::Ease(Easing {
                curve: curve(self, id),
                range: None,
                bezier: None,
                expression: None,
            }),
            Tween::Clamped(id, [left, right]) => {
                let range = [self.number(left, 1.0, path), self.number(right, 1.0, path)];
                Shape::Ease(Easing {
                    curve: curve(self, id),
                    range: (range != [0.0, 1.0]).then_some(range),
                    bezier: None,
                    expression: None,
                })
            }
            Tween::Bezier(points) => Shape::Ease(Easing {
                curve: EasingCurve::Linear,
                range: None,
                bezier: Some(points.map(|point| self.number(point, 1.0, path))),
                expression: None,
            }),
        }
    }

    /// Turns keyframes into events. `held` is the value before the first keyframe, which needs no event of its own
    /// as long as the first event starts from it: URC gives the first event's start value before it begins.
    fn events<T>(
        &mut self,
        keyframes: &[Keyframe<T>],
        mut held: Option<EventValue>,
        value: impl Fn(&mut Self, &T) -> EventValue,
        path: &str,
    ) -> Result<Vec<Event>, FormatError> {
        let mut events = Vec::new();
        // A steady stretch at the start, left out unless the first event starts from another value.
        let mut leading: Option<(u32, u32, EventValue)> = None;
        let push = |events: &mut Vec<Event>,
                    leading: &mut Option<(u32, u32, EventValue)>,
                    start: u32,
                    end: u32,
                    from: EventValue,
                    to: EventValue,
                    easing: Easing| {
            if events.is_empty()
                && let Some((lead_start, lead_end, lead)) = leading.take()
                && lead != from
            {
                events.push(Event {
                    start: seconds(lead_start)?,
                    end: seconds(lead_end)?,
                    from: lead.clone(),
                    to: lead,
                    easing: Easing::LINEAR,
                    extensions: Extensions::new(),
                });
            }
            events.push(Event {
                start: seconds(start)?,
                end: seconds(end)?,
                from,
                to,
                easing,
                extensions: Extensions::new(),
            });
            Ok::<_, FormatError>(())
        };
        let mut pushed = false;
        for (index, keyframe) in keyframes.iter().enumerate() {
            let from = value(self, &keyframe.value);
            let Some(next) = keyframes.get(index + 1) else {
                // After the last keyframe its value stays.
                if held.as_ref() != Some(&from) || leading.as_ref().is_some_and(|(_, _, lead)| *lead != from) {
                    push(
                        &mut events,
                        &mut leading,
                        keyframe.time,
                        keyframe.time,
                        from.clone(),
                        from,
                        Easing::LINEAR,
                    )?;
                }
                break;
            };
            if next.time <= keyframe.time {
                continue;
            }
            let to = value(self, &next.value);
            let (from, to, easing) = match self.shape(keyframe.tween, path) {
                Shape::Hold => (from.clone(), from, Easing::LINEAR),
                Shape::Jump => (to.clone(), to, Easing::LINEAR),
                Shape::Ease(easing) => (from, to, easing),
            };
            if from == to {
                // URC holds the first event's start value before it, so a steady stretch at the start can go.
                if !pushed && leading.as_ref().is_none_or(|(_, _, lead)| *lead == from) {
                    let start = leading.as_ref().map_or(keyframe.time, |(start, _, _)| *start);
                    leading = Some((start, next.time, from));
                    continue;
                }
                if pushed && held.as_ref() == Some(&from) {
                    continue;
                }
            }
            held = Some(to.clone());
            pushed = true;
            push(&mut events, &mut leading, keyframe.time, next.time, from, to, easing)?;
        }
        Ok(events)
    }

    fn numbers(
        &mut self,
        keyframes: &[Keyframe<f32>],
        default: f64,
        factor: f64,
        path: &str,
    ) -> Result<Vec<Event>, FormatError> {
        self.events(
            keyframes,
            Some(EventValue::Number(default)),
            |converter, value| EventValue::Number(converter.number(*value, factor, path)),
            path,
        )
    }

    /// The first segment of an animation that URC does not stack.
    fn single<'a, T>(&mut self, anim: &'a Anim<T>, path: &str) -> Option<&'a [Keyframe<T>]> {
        let active = active(anim);
        if active.len() > 1 {
            self.warn(
                "pbc.extra_layers",
                "an animation that does not stack has more than one layer; only the first is kept",
                path,
            );
        }
        active.first().map(|(_, keyframes)| *keyframes)
    }

    /// Speed events from the height a line's notes have travelled, which is the integral of the speed.
    fn speeds(&mut self, keyframes: &[Keyframe<f32>], path: &str) -> Result<Vec<Event>, FormatError> {
        let mut events = Vec::new();
        for pair in keyframes.windows(2) {
            let [start, end] = pair else { continue };
            let height = f64::from(end.value) - f64::from(start.value);
            if !height.is_finite() {
                self.warn("pbc.invalid_number", "a number is not finite; 0 is used instead", path);
                continue;
            }
            if end.time <= start.time {
                if height != 0.0 {
                    self.warn(
                        "pbc.height_jump",
                        "the notes jump closer to the line, which speed cannot do",
                        path,
                    );
                }
                continue;
            }
            let mean = height / (f64::from(end.time - start.time) / 1000.0);
            // The speed is the mean times the slope of the easing, which changes at a steady rate for the quadratic
            // curves Phira uses for speed changes.
            let slopes = match start.tween {
                Tween::Static(2) => Some((1.0, 1.0)),
                Tween::Static(0 | 1) | Tween::Clamped(0 | 1, _) => {
                    if height != 0.0 {
                        self.warn(
                            "pbc.height_jump",
                            "the notes jump closer to the line, which speed cannot do",
                            path,
                        );
                    }
                    Some((0.0, 0.0))
                }
                Tween::Static(QUAD_IN) => Some((0.0, 2.0)),
                Tween::Static(QUAD_OUT) => Some((2.0, 0.0)),
                Tween::Clamped(QUAD_IN, [a, b]) => {
                    let (a, b) = (f64::from(a), f64::from(b));
                    let total = a + b;
                    if total == 0.0 {
                        None
                    } else {
                        Some((2.0 * a / total, 2.0 * b / total))
                    }
                }
                Tween::Clamped(QUAD_OUT, [a, b]) => {
                    let (a, b) = (f64::from(a), f64::from(b));
                    let total = 2.0 - a - b;
                    if total == 0.0 {
                        None
                    } else {
                        Some((2.0 * (1.0 - a) / total, 2.0 * (1.0 - b) / total))
                    }
                }
                _ => None,
            };
            let (from, to) = slopes.unwrap_or_else(|| {
                self.warn(
                    "pbc.approximate_speed",
                    "a speed change follows a curve that speed events cannot follow; its mean speed is used",
                    path,
                );
                (1.0, 1.0)
            });
            let seconds_long = f64::from(end.time - start.time) / 1000.0;
            let error = (f32_error(start.value) + f32_error(end.value)) / seconds_long / SPEED_RATIO;
            let speed = |slope: f64| EventValue::Number(speed_rounded(mean * slope / SPEED_RATIO, error * slope));
            events.push(Event {
                start: seconds(start.time)?,
                end: seconds(end.time)?,
                from: speed(from),
                to: speed(to),
                easing: Easing::LINEAR,
                extensions: Extensions::new(),
            });
        }
        // After the last keyframe the height stays, so the notes stop.
        if let (Some(last), Some(event)) = (keyframes.last(), events.last())
            && event.to != EventValue::Number(0.0)
        {
            let end = seconds(last.time)?;
            events.push(Event {
                start: end,
                end,
                from: EventValue::Number(0.0),
                to: EventValue::Number(0.0),
                easing: Easing::LINEAR,
                extensions: Extensions::new(),
            });
        }
        Ok(events)
    }

    fn controls(&mut self, anim: &Anim<f32>, path: &str) -> Vec<ControlPoint> {
        let Some(keyframes) = self.single(anim, path) else {
            return Vec::new();
        };
        let last = keyframes.len() - 1;
        keyframes
            .iter()
            .enumerate()
            .map(|(index, keyframe)| {
                let curve = match self.shape(keyframe.tween, path) {
                    Shape::Ease(Easing {
                        curve,
                        range: None,
                        bezier: None,
                        expression: None,
                    }) => curve,
                    // The last point's curve is never used.
                    _ if index == last => EasingCurve::Linear,
                    _ => {
                        self.warn(
                            "pbc.approximate_control",
                            "a note control curve has an easing that RPE controls cannot hold; it is read as linear",
                            path,
                        );
                        EasingCurve::Linear
                    }
                };
                ControlPoint {
                    distance: f64::from(keyframe.time) / 1000.0,
                    value: self.number(keyframe.value, 1.0, path),
                    curve,
                }
            })
            .collect()
    }

    fn note(&mut self, note: &decode::Note, path: &str) -> Result<LineNote, FormatError> {
        let object = &note.object;
        let (x, x_constant) = constant(&object.x);
        let (y, y_constant) = constant(&object.y);
        let (size, size_constant) = constant(&object.scale_x);
        let (height, height_constant) = constant(&object.scale_y);
        let (rotation, rotation_constant) = constant(&object.rotation);
        let beat = seconds(note.time)?;
        let alpha = active(&object.alpha);
        let (alpha, visible_time, alpha_animated) = match alpha.as_slice() {
            [] => (ALPHA, ALWAYS_VISIBLE, false),
            [(_, [only])] => (self.number(only.value, ALPHA, path), ALWAYS_VISIBLE, false),
            // Phira shows a note `visibleTime` seconds early by turning it from invisible to visible then.
            [(_, [hidden, shown])]
                if hidden.value == 0.0 && hidden.tween == Tween::Static(0) && shown.time <= note.time =>
            {
                let visible_time = f64::from(note.time - shown.time) / 1000.0;
                (self.number(shown.value, ALPHA, path), visible_time, false)
            }
            [.., (_, keyframes)] => {
                let last = keyframes.last().map_or(1.0, |keyframe| keyframe.value);
                (self.number(last, ALPHA, path), ALWAYS_VISIBLE, true)
            }
        };
        let size = size.unwrap_or(1.0);
        if alpha_animated
            || !(x_constant && y_constant && size_constant && height_constant && rotation_constant)
            || height.unwrap_or(1.0) != size
            || rotation.unwrap_or(0.0) != 0.0
        {
            self.warn(
                "pbc.note_animation",
                "a note moves, turns or stretches on its own, which URC notes cannot do; its first values are kept",
                path,
            );
        }
        let speed = self.number(note.speed, 1.0, path);
        // Phira moves a note away from the line by its offset times its speed.
        let y_offset = self.number(y.unwrap_or(0.0), HALF_HEIGHT, path);
        let y_offset = if speed == 0.0 {
            y_offset
        } else {
            rounded(y_offset / speed, F32_DIGITS)
        };
        let (kind, end_beat) = match note.kind {
            NoteKind::Tap => (LineNoteKind::Tap, beat),
            NoteKind::Flick => (LineNoteKind::Flick, beat),
            NoteKind::Drag => (LineNoteKind::Drag, beat),
            NoteKind::Hold { end_time, .. } => {
                let end = hold_seconds(self.finite(end_time, path))?;
                if end < beat {
                    self.warn(
                        "pbc.reversed_hold",
                        "a hold ends before it starts; it is read as ending at once",
                        path,
                    );
                }
                (LineNoteKind::Hold, end.max(beat))
            }
        };
        Ok(LineNote {
            tint: None,
            hit_effect_tint: None,
            id: ObjectId(0),
            kind,
            beat,
            end_beat,
            position_x: self.number(x.unwrap_or(0.0), HALF_WIDTH, path),
            side: if note.above { LineSide::Above } else { LineSide::Below },
            is_fake: note.fake,
            speed,
            size: self.number(size, 1.0, path),
            judge_area: 1.0,
            y_offset,
            visible_time,
            alpha,
            hitsound: None,
            extensions: Extensions::new(),
        })
    }

    fn line(&mut self, line: &decode::Line, path: &str, ids: &[ObjectId]) -> Result<JudgeLine, FormatError> {
        let object = &line.object;
        // A layer with no keyframes in any animation adds nothing, so only the layers that have some are kept, in
        // their order. A file can hold many empty segments, and each layer is looked at every frame.
        let used: BTreeSet<usize> = [&object.alpha, &object.rotation, &object.x, &object.y, &line.height]
            .iter()
            .flat_map(|anim| active(anim).into_iter().map(|(index, _)| index))
            .chain([0])
            .collect();
        let slots: BTreeMap<usize, usize> = used.iter().enumerate().map(|(slot, &index)| (index, slot)).collect();
        let slot = |index: usize| slots[&index];
        let mut layers = vec![EventLayer::default(); used.len()];
        for (index, keyframes) in active(&object.alpha) {
            layers[slot(index)].alpha = self.numbers(keyframes, 0.0, ALPHA, path)?;
        }
        if active(&object.alpha).is_empty() {
            // Phira draws a line without opacity keyframes fully opaque; RPE and URC would hide it.
            layers[0].alpha = self.numbers(
                &[Keyframe {
                    time: 0,
                    value: 1.0,
                    tween: Tween::Static(0),
                }],
                0.0,
                ALPHA,
                path,
            )?;
        }
        for (index, keyframes) in active(&object.rotation) {
            layers[slot(index)].rotate = self.numbers(keyframes, 0.0, -1.0, path)?;
        }
        for (index, keyframes) in active(&object.x) {
            layers[slot(index)].move_x = self.numbers(keyframes, 0.0, HALF_WIDTH, path)?;
        }
        for (index, keyframes) in active(&object.y) {
            layers[slot(index)].move_y = self.numbers(keyframes, 0.0, HALF_HEIGHT, path)?;
        }
        for (index, keyframes) in active(&line.height) {
            layers[slot(index)].speed = self.speeds(keyframes, path)?;
        }

        let mut extended = urg_urc::line::ExtendedEvents::default();
        // Phira scales an image line by `2 / 1350` for every RPE unit, and a plain line by 1.
        let scale_unit = if matches!(line.kind, LineKind::Texture(_)) {
            1.0 / HALF_WIDTH
        } else {
            1.0
        };
        for (anim, events) in [
            (&object.scale_x, &mut extended.scale_x),
            (&object.scale_y, &mut extended.scale_y),
        ] {
            let default = [Keyframe {
                time: 0,
                value: 1.0,
                tween: Tween::Static(0),
            }];
            let keyframes = self.single(anim, path).unwrap_or(&default);
            *events = self.numbers(keyframes, 1.0, 1.0 / scale_unit, path)?;
        }
        if let Some(keyframes) = self.single(&line.color, path) {
            extended.color = self.events(
                keyframes,
                Some(EventValue::Color([255; 3])),
                |_, [red, green, blue, _]| EventValue::Color([*red, *green, *blue]),
                path,
            )?;
        }
        if let Some(keyframes) = self.single(&line.incline, path) {
            extended.incline = self.numbers(keyframes, 0.0, 1.0, path)?;
        }
        let texture = match &line.kind {
            LineKind::Normal => None,
            LineKind::Texture(texture) => Some(texture.clone()),
            LineKind::Text(text) => {
                if let Some(keyframes) = self.single(text, path) {
                    extended.text = self.events(keyframes, None, |_, text| EventValue::Text(text.clone()), path)?;
                }
                None
            }
            LineKind::Paint(size) => {
                // A line paints whenever it is of this kind, as Phira reads it (D815). Before its first keyframe the
                // brush is off.
                let keyframes = self.single(size, path).unwrap_or_default();
                extended.paint = Some(self.numbers(keyframes, -1.0, 1.0, path)?);
                None
            }
        };

        let controls = &line.controls;
        let controls = LineControls {
            alpha: self.controls(&controls.alpha, path),
            position_x: self.controls(&controls.position, path),
            size: self.controls(&controls.size, path),
            y: self.controls(&controls.y, path),
            skew: Vec::new(),
        };

        let parent = match line.parent {
            None => None,
            Some(index) => {
                let parent = usize::try_from(index).ok().and_then(|index| ids.get(index)).copied();
                if parent.is_none() {
                    self.warn(
                        "pbc.invalid_parent",
                        "the parent line does not exist; it is ignored",
                        path,
                    );
                }
                parent
            }
        };
        let attach_ui = match line.attach_ui {
            0 => None,
            number => {
                let element = UiElement::ALL.get(usize::from(number) - 1).copied();
                if element.is_none() {
                    self.warn(
                        "pbc.unknown_ui",
                        "the line carries an unknown interface element; it is ignored",
                        path,
                    );
                }
                element
            }
        };

        let mut notes = Vec::with_capacity(line.notes.len());
        for (index, note) in line.notes.iter().enumerate() {
            notes.push(self.note(note, &format!("{path}.notes[{index}]"))?);
        }
        // The sort is stable, so notes at the same time keep their order, as the IDs given in `import` expect.
        notes.sort_by_key(|note| note.beat);
        Ok(JudgeLine {
            id: ObjectId(0),
            name: String::new(),
            texture,
            parent,
            rotate_with_parent: line.rotate_with_parent,
            offset_axes: Default::default(),
            attach_ui,
            z_order: line.z_index,
            is_cover: !line.show_below,
            bpm_factor: 1.0,
            layers,
            judge_layers: None,
            extended,
            controls,
            notes,
            extensions: Extensions::new(),
        })
    }
}

impl ChartFormat for Pbc {
    fn id(&self) -> &'static str {
        FORMAT_ID
    }

    fn name(&self) -> &'static str {
        "Phira binary chart (PBC)"
    }

    fn file_extensions(&self) -> &'static [&'static str] {
        &["pbc"]
    }

    /// The format has no header, so this reads the whole file and accepts it only when it ends where the chart ends.
    fn detect(&self, bytes: &[u8]) -> bool {
        decode::chart(bytes).is_ok_and(|chart| chart.trailing == 0)
    }

    fn import(&self, bytes: &[u8]) -> Result<ImportOutput, FormatError> {
        let raw = decode::chart(bytes).map_err(|error| FormatError::Unreadable {
            message: format!("{} (at byte {})", error.message, error.offset),
            location: None,
        })?;
        let mut converter = Converter {
            diagnostics: Vec::new(),
            reported: BTreeSet::new(),
        };
        if raw.trailing > 0 {
            converter.diagnostics.push(Diagnostic::warning(
                "pbc.trailing_data",
                format!("{} bytes after the end of the chart are ignored", raw.trailing),
            ));
        }

        let tempo = TempoMap::new(vec![TempoChange {
            beat: Rational::ZERO,
            bpm: Rational::from_integer(BPM),
        }])
        .map_err(|error| FormatError::Unreadable {
            message: format!("invalid tempo: {error}"),
            location: None,
        })?;
        let offset = converter.number(raw.offset, 1.0, "offset");
        let offset = Rational::from_f64_decimal(offset).map_err(overflow("offset"))?;
        let mut chart = Chart::new("chart", Rational::from_integer(BPM));
        chart.timing = Timing {
            offset,
            tempo,
            meters: Vec::new(),
        };

        let mut ids = IdAllocator::new();
        let mut source_map = SourceMap::new();
        let line_ids: Vec<_> = raw.lines.iter().map(|_| ids.allocate()).collect::<Result<_, _>>()?;
        let mut lines = Vec::with_capacity(raw.lines.len());
        for (index, line) in raw.lines.iter().enumerate() {
            let path = format!("lines[{index}]");
            let mut judge_line = converter.line(line, &path, &line_ids)?;
            judge_line.id = line_ids[index];
            source_map.insert(chart.id.clone(), judge_line.id.0, at(&path));
            lines.push(judge_line);
        }
        // Note IDs come after every line ID, in the order of the lines and of the notes' times.
        for (index, line) in lines.iter_mut().enumerate() {
            let mut order: Vec<_> = raw.lines[index]
                .notes
                .iter()
                .enumerate()
                .map(|(note, raw)| (raw.time, note))
                .collect();
            order.sort();
            for (judge_note, (_, note)) in line.notes.iter_mut().zip(order) {
                judge_note.id = ids.allocate()?;
                source_map.insert(
                    chart.id.clone(),
                    judge_note.id.0,
                    at(&format!("lines[{index}].notes[{note}]")),
                );
            }
        }
        let settings = &raw.settings;
        let factor = write::scale_to_length(settings.line_reference_y_axis);
        let length = converter.number(settings.line_length_scale, factor, "settings");
        chart.lines = Some(LinePlayfield {
            lines,
            // Phira keeps an RPE chart's own length as the single-precision scale it writes, so that scale reads
            // back as exactly RPE's length (D333).
            line_length: if settings.line_length_scale == write::RPE_LINE_LENGTH && !settings.line_reference_y_axis {
                urg_urc::line::DEFAULT_LINE_LENGTH
            } else {
                length
            },
            ..LinePlayfield::default()
        });

        let mut data = Map::new();
        for (key, value, default) in [
            (ALPHA_CODES_KEY, settings.pe_alpha_extension, false),
            (PARTIAL_HOLD_COVER_KEY, settings.hold_partial_cover, false),
            (LINE_REFERENCE_KEY, settings.line_reference_y_axis, false),
        ] {
            if value != default {
                data.insert(key.into(), Value::from(value));
            }
        }
        chart.extensions.insert_object(FORMAT_ID, EXTENSION_VERSION, data);

        let mut document = Document::new();
        document.charts.push(chart);
        urg_format_rpe::declare_hitsounds(&mut document);
        urg_format_rpe::declare_textures(&mut document);
        Ok(ImportOutput {
            document,
            diagnostics: converter.diagnostics,
            source_map,
        })
    }

    fn export(&self, document: &Document, options: &ExportOptions) -> Result<ExportOutput, FormatError> {
        let chart = match &options.chart {
            Some(id) => document
                .chart(id)
                .ok_or_else(|| FormatError::UnknownChart(id.clone()))?,
            None => document
                .charts
                .iter()
                .find(|chart| chart.lines.is_some())
                .ok_or_else(|| {
                    FormatError::NothingToExport("no chart has a judgment line playfield; convert it first".into())
                })?,
        };
        let reactive = urg_urc::animation::reactive_events(chart);
        let judge_motion = urg_urc::animation::judge_motion_lines(chart);
        let screen_offset = urg_urc::animation::screen_offset_lines(chart);
        let (prepared, intro) =
            urg_urc::animation::line_intro(chart, FORMAT_ID, urg_urc::animation::IntroPolicy::NonnegativeEvents)?;
        let (chart, baked) = urg_urc::animation::bake_expressions(&prepared, urg_urc::animation::BAKE_STEPS_PER_BEAT);
        let (bytes, mut diagnostics) = write::write_chart(&chart)?;
        diagnostics.extend(urg_urc::noise::left_out(&chart, "pbc", "PBC"));
        diagnostics.extend(intro);
        if baked > 0 {
            diagnostics.push(urg_urc::animation::expression_loss("pbc", "PBC", baked));
        }
        if reactive > 0 {
            diagnostics.push(urg_urc::animation::reactive_loss("pbc", "PBC", reactive));
        }
        if screen_offset > 0 {
            diagnostics.push(urg_urc::animation::screen_offset_loss("pbc", "PBC", screen_offset));
        }
        if judge_motion > 0 {
            diagnostics.push(urg_urc::animation::judge_motion_loss("pbc", "PBC", judge_motion));
        }
        diagnostics.extend(urg_urc::meter::loss("pbc", "PBC", &chart));
        Ok(ExportOutput { bytes, diagnostics })
    }
}
