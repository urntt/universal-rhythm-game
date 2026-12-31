//! Writing Phira binary charts from a judgment line chart, the reverse of the reader in the crate root.
//!
//! The writer builds the same animations Phira builds when it reads an RPE chart, then encodes them. Times become
//! milliseconds through the chart's tempo map. An event that spans a BPM change is cut there, and each piece keeps
//! the matching part of the curve as a clamped easing, so its values follow the beats exactly. The speed becomes the
//! height notes have travelled: linear stretches of speed become the quadratic curves Phira itself generates, and
//! curved speed changes are cut into linear pieces. Event layers stay layers, since PBC animations add up like RPE
//! layers. What PBC cannot hold is reported once per kind.

use std::collections::BTreeMap;

use urg_core::{Diagnostic, Location, Rational, TempoMap};
use urg_urc::animation::{Track, ease};
use urg_urc::line::{
    ControlPoint, Easing, EasingCurve, Event, EventLayer, EventValue, JudgeLine, LineNote, LineNoteKind, LineSide,
    UiElement,
};
use urg_urc::{Chart, FormatError};

use crate::decode::{self, Anim, Controls, Keyframe, LineKind, NoteKind, Object, Settings, Tween};
use crate::{ALPHA, CURVES, FORMAT_ID, HALF_HEIGHT, HALF_WIDTH, SPEED_RATIO, encode};

/// Phira's line length scale for charts in RPE units, written for URC charts at [`DEFAULT_LINE_LENGTH`].
///
/// [`DEFAULT_LINE_LENGTH`]: urg_urc::line::DEFAULT_LINE_LENGTH
pub(crate) const RPE_LINE_LENGTH: f32 = 4000.0 / 1350.0 / 6.0;

/// Canvas units per unit of Phira's line length scale: the line reaches six half screen widths to each side, or six
/// half screen heights where the chart measures lines against the screen's height, and the RPE canvas is 1350 × 900.
pub(crate) fn scale_to_length(line_reference_y_axis: bool) -> f64 {
    6.0 * if line_reference_y_axis {
        urg_urc::line::DEFAULT_CANVAS_HEIGHT
    } else {
        urg_urc::line::DEFAULT_CANVAS_WIDTH
    }
}

/// How many linear pieces a curve becomes when PBC cannot follow it.
const PIECES: u32 = 16;

/// Speeds closer than this are equal, as in Phira.
const SPEED_EPSILON: f64 = 1e-5;

/// Phira's tween numbers.
const HOLD: Tween = Tween::Static(0);
const LINEAR: Tween = Tween::Static(2);
const QUAD_IN: u8 = 6;
const QUAD_OUT: u8 = 7;

/// How long after the last event or note Phira keeps the speed going, in milliseconds.
const TAIL: u32 = 1000;

/// Counts of content that PBC cannot hold, reported once each after writing.
#[derive(Default)]
struct Losses {
    counts: BTreeMap<&'static str, (usize, Option<u64>)>,
}

impl Losses {
    fn add(&mut self, code: &'static str, object: Option<u64>) {
        let entry = self.counts.entry(code).or_insert((0, object));
        entry.0 += 1;
    }
}

fn loss_message(code: &str, count: usize) -> String {
    match code {
        "pbc.export.time_rounded" => {
            format!(
                "{count} time(s) were rounded to milliseconds or single-precision hold ends; \
                 write RPE to keep them exact"
            )
        }
        "pbc.export.time_range" => format!(
            "{count} time(s) fell outside the millisecond range. Note starts, animation keys and height samples \
             are limited to 0 through {} ms. Hold ends use separate seconds and cannot precede their starts",
            u32::MAX
        ),
        "pbc.export.easing" => format!(
            "{count} curved event(s) cross a BPM change or use a cut Bézier curve, which PBC cannot hold, so each \
             became {PIECES} linear pieces"
        ),
        "pbc.export.speed_curve" => format!(
            "{count} curved speed change(s) became {PIECES} linear pieces, since PBC follows linear speed changes \
             only"
        ),
        "pbc.export.skew" => format!("{count} line(s) lost their skew control curve, which PBC does not have"),
        "pbc.export.gif" => format!("{count} line(s) lost the GIF texture events, which PBC does not have"),
        "pbc.export.text" => format!("{count} line(s) have both an image and text; PBC lines have one, the image"),
        "pbc.export.paint" => format!(
            "{count} line(s) have a brush and an image, which never paints in Phira; PBC lines have one kind, so \
             the brush was left out"
        ),
        "pbc.export.paint_text" => format!(
            "{count} line(s) paint and have text, which Phira never shows on a painting line; PBC lines have one \
             kind, so the text was left out"
        ),
        "pbc.export.line_looks" => format!("{count} line(s) lost their name, BPM factor or extensions"),
        "pbc.export.note_looks" => {
            format!("{count} note(s) lost their judgment width, hit sound, tints or extensions")
        }
        _ => format!("{count} item(s) could not be written"),
    }
}

/// Resolve the two time representations once, before computing the last speed key
/// and note heights. The head is integer milliseconds, the hold tail is f32 seconds.
#[derive(Clone, Copy)]
struct NoteTime {
    start: u32,
    end: u32,
    end_time: f32,
}

/// Turns beats into Phira's milliseconds.
struct Clock<'a> {
    tempo: &'a TempoMap,
    losses: Losses,
    /// The object the times belong to, for the report.
    object: Option<u64>,
    /// If exact tempo conversion failed, do not encode the partially built chart.
    overflow: Option<Rational>,
}

impl Clock<'_> {
    fn seconds(&mut self, beat: Rational) -> Rational {
        self.tempo.seconds_at(beat).unwrap_or_else(|_| {
            // The beat number alone is not a usable approximation for seconds.
            self.overflow.get_or_insert(beat);
            Rational::ZERO
        })
    }

    /// Milliseconds at `beat`, rounded like Phira rounds its times.
    fn ms(&mut self, beat: Rational) -> u32 {
        let seconds = self.seconds(beat);
        self.milliseconds(seconds, false)
    }

    fn milliseconds(&mut self, seconds: Rational, was_rounded: bool) -> u32 {
        let exact = seconds.checked_mul(Rational::from_integer(1000)).ok();
        if was_rounded || !exact.is_some_and(Rational::is_integer) {
            self.losses.add("pbc.export.time_rounded", self.object);
        }
        match exact {
            Some(ms) if ms.is_integer() => self.whole(ms.numer()),
            Some(ms) => self.whole(ms.round_to(1).map_or(ms.floor(), Rational::numer)),
            None => self.seconds_ms(seconds.to_f64()),
        }
    }

    fn note_time(&mut self, note: &LineNote) -> Result<NoteTime, FormatError> {
        self.object = Some(note.id.0);
        let start = self.ms(note.beat);
        if note.kind != LineNoteKind::Hold {
            return Ok(NoteTime {
                start,
                end: start,
                end_time: 0.0,
            });
        }
        let head = crate::seconds(start)?;
        let tail = self.seconds(note.end_beat);
        let mut end_time = single(tail.max(head).to_f64());
        let mut stored = crate::hold_seconds(end_time)?;
        if stored < head {
            // At very late times adjacent floats can be several milliseconds apart.
            // Choose the first one that is not before the encoded millisecond head.
            end_time = end_time.next_up();
            stored = crate::hold_seconds(end_time)?;
        }
        if tail.is_negative() {
            self.losses.add("pbc.export.time_range", self.object);
        }
        let end = self
            .milliseconds(stored, !tail.is_negative() && stored != tail)
            .max(start);
        Ok(NoteTime { start, end, end_time })
    }

    fn whole(&mut self, ms: i128) -> u32 {
        u32::try_from(ms).unwrap_or_else(|_| {
            self.losses.add("pbc.export.time_range", self.object);
            if ms < 0 { 0 } else { u32::MAX }
        })
    }

    fn seconds_ms(&mut self, seconds: f64) -> u32 {
        let ms = (seconds * 1000.0).round();
        if !(0.0..=f64::from(u32::MAX)).contains(&ms) {
            self.losses.add("pbc.export.time_range", self.object);
        }
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "clamped to the u32 range"
        )]
        let ms = ms.clamp(0.0, f64::from(u32::MAX)) as u32;
        ms
    }
}

/// Phira's number for a curve.
fn curve_id(curve: EasingCurve) -> u8 {
    CURVES
        .iter()
        .position(|candidate| *candidate == curve)
        .and_then(|index| u8::try_from(index + 2).ok())
        .unwrap_or(2)
}

/// The value of an easing curve, for curves without a Bézier.
fn curve_value(curve: EasingCurve, x: f64) -> f64 {
    ease(curve, x)
}

/// The part of an event between two progress values, with how the value moves through it.
#[derive(Debug, Clone, PartialEq)]
struct Piece {
    start: Rational,
    end: Rational,
    from: f64,
    to: f64,
    tween: Tween,
}

/// The progress of `event` at `beat`, from 0 at its start to 1 at its end.
fn progress(event: &Event, beat: Rational) -> f64 {
    beat.checked_sub(event.start)
        .and_then(|elapsed| {
            event
                .end
                .checked_sub(event.start)
                .and_then(|length| elapsed.checked_div(length))
        })
        .map_or(1.0, Rational::to_f64)
}

/// The tween that follows `easing` between progress `a` and `b`, or `None` when PBC cannot hold that part.
fn part_tween(easing: &Easing, a: f64, b: f64) -> Option<Tween> {
    if let Some(points) = easing.bezier {
        #[expect(clippy::cast_possible_truncation, reason = "PBC stores single precision")]
        let points = points.map(|point| point as f32);
        let whole = easing
            .range
            .is_none_or(|[low, high]| (high - low).abs() <= f64::EPSILON);
        return (whole && a <= 0.0 && b >= 1.0).then_some(Tween::Bezier(points));
    }
    if easing.curve == EasingCurve::Linear {
        return Some(LINEAR);
    }
    let (low, high) = match easing.range {
        Some([low, high]) if (high - low).abs() > f64::EPSILON => {
            if (curve_value(easing.curve, high) - curve_value(easing.curve, low)).abs() <= f64::EPSILON {
                // URC reads a curve that does not move over its range as linear.
                return Some(LINEAR);
            }
            (low, high)
        }
        _ => (0.0, 1.0),
    };
    let (left, right) = (low + (high - low) * a, low + (high - low) * b);
    if (curve_value(easing.curve, right) - curve_value(easing.curve, left)).abs() <= 1e-9 {
        // Phira divides by the change of the curve over its range, which must not be zero.
        return None;
    }
    let id = curve_id(easing.curve);
    if left.abs() <= 1e-9 && (right - 1.0).abs() <= 1e-9 {
        Some(Tween::Static(id))
    } else {
        #[expect(clippy::cast_possible_truncation, reason = "PBC stores single precision")]
        Some(Tween::Clamped(id, [left as f32, right as f32]))
    }
}

/// Numeric events cut into pieces that PBC can hold, each inside one event's active stretch and one BPM.
struct Pieces {
    pieces: Vec<Piece>,
    /// The value before the first event starts: the first event's start value, as URC reads it.
    initial: Option<f64>,
}

/// Cuts numeric events into [`Pieces`]. `linear_only` forces every curve into linear pieces, as speeds need.
fn pieces(
    events: &[Event],
    changes: &[Rational],
    linear_only: bool,
    losses: &mut Losses,
    object: Option<u64>,
) -> Pieces {
    let track = Track::new(events);
    let sorted = track.events();
    let mut pieces = Vec::new();
    for (index, &(event, from, to)) in sorted.iter().enumerate() {
        let end = event.end.max(event.start);
        // A later event that starts before this one ends takes over, as URC reads it.
        let cut = sorted
            .get(index + 1)
            .map_or(end, |(next, _, _)| next.start.min(end))
            .max(event.start);
        let value = |p: f64| from + (to - from) * event.easing.apply(p);
        if cut <= event.start && end > event.start {
            // Another event starts at the same beat and decides the value.
            continue;
        }
        if end == event.start {
            // The value jumps from `from` to `to` at the start.
            pieces.push(Piece {
                start: event.start,
                end: event.start,
                from,
                to,
                tween: HOLD,
            });
            continue;
        }
        let mut bounds = vec![event.start];
        bounds.extend(
            changes
                .iter()
                .copied()
                .filter(|beat| *beat > event.start && *beat < cut),
        );
        bounds.push(cut);
        let mut approximated = false;
        for pair in bounds.windows(2) {
            let [start, stop] = [pair[0], pair[1]];
            if stop <= start {
                continue;
            }
            let (a, b) = (progress(event, start), progress(event, stop));
            let tween = if linear_only && !is_linear(&event.easing) {
                None
            } else {
                part_tween(&event.easing, a, b)
            };
            if let Some(tween) = tween {
                pieces.push(Piece {
                    start,
                    end: stop,
                    from: value(a),
                    to: value(b),
                    tween,
                });
                continue;
            }
            approximated = true;
            let length = stop.checked_sub(start).unwrap_or(Rational::ZERO);
            let mut previous = start;
            for step in 1..=PIECES {
                let next = if step == PIECES {
                    stop
                } else {
                    Rational::new(i128::from(step), i128::from(PIECES))
                        .and_then(|fraction| length.checked_mul(fraction))
                        .and_then(|offset| start.checked_add(offset))
                        .unwrap_or(stop)
                };
                pieces.push(Piece {
                    start: previous,
                    end: next,
                    from: value(progress(event, previous)),
                    to: value(progress(event, next)),
                    tween: LINEAR,
                });
                previous = next;
            }
        }
        if approximated {
            losses.add(
                if linear_only {
                    "pbc.export.speed_curve"
                } else {
                    "pbc.export.easing"
                },
                object,
            );
        }
    }
    Pieces {
        pieces,
        initial: sorted.first().map(|(_, from, _)| *from),
    }
}

fn is_linear(easing: &Easing) -> bool {
    easing.curve == EasingCurve::Linear && easing.bezier.is_none()
}

#[expect(clippy::cast_possible_truncation, reason = "PBC stores single precision")]
fn single(value: f64) -> f32 {
    value as f32
}

/// One keyframe holding `value`.
fn constant(value: f32) -> Vec<Keyframe<f32>> {
    vec![Keyframe {
        time: 0,
        value,
        tween: HOLD,
    }]
}

/// A segment that adds nothing.
fn zero() -> Vec<Keyframe<f32>> {
    constant(0.0)
}

fn fixed(value: f32) -> Anim<f32> {
    vec![Some(constant(value))]
}

/// Keyframes for pieces, as Phira builds them from RPE events: one where each piece starts and one where it ends.
/// Before the first piece the value holds its start, as URC reads it.
fn keyframes(pieces: &Pieces, factor: f64, clock: &mut Clock<'_>) -> Vec<Keyframe<f32>> {
    let (initial, pieces) = (pieces.initial, &pieces.pieces);
    let mut keyframes = Vec::new();
    for (index, piece) in pieces.iter().enumerate() {
        let start = clock.ms(piece.start);
        let end = clock.ms(piece.end);
        if index == 0 && start > 0 {
            keyframes.push(Keyframe {
                time: 0,
                value: single(initial.unwrap_or(piece.from) * factor),
                tween: HOLD,
            });
        }
        keyframes.push(Keyframe {
            time: start,
            value: single(piece.from * factor),
            tween: piece.tween,
        });
        // The next piece's start replaces an end with the same time and value.
        let to = single(piece.to * factor);
        let joined = pieces
            .get(index + 1)
            .is_some_and(|next| clock.ms(next.start) == end && single(next.from * factor) == to);
        if !joined {
            keyframes.push(Keyframe {
                time: end,
                value: to,
                tween: HOLD,
            });
        }
    }
    keyframes
}

/// The tween for a whole event, for values that are not cut into pieces.
fn whole_tween(easing: &Easing) -> Tween {
    part_tween(easing, 0.0, 1.0).unwrap_or(LINEAR)
}

/// Keyframes for colors and texts, one per event start and end.
fn value_keyframes<T: Clone>(
    events: &[Event],
    value: impl Fn(&EventValue) -> Option<T>,
    clock: &mut Clock<'_>,
) -> Vec<Keyframe<T>> {
    let mut sorted: Vec<_> = events
        .iter()
        .filter_map(|event| Some((event, value(&event.from)?, value(&event.to)?)))
        .collect();
    sorted.sort_by_key(|(event, _, _)| event.start);
    let mut keyframes = Vec::new();
    let mut last = 0;
    for (index, (event, from, to)) in sorted.iter().enumerate() {
        let start = clock.ms(event.start).max(last);
        let end = clock.ms(event.end).max(start);
        if index == 0 && start > 0 {
            keyframes.push(Keyframe {
                time: 0,
                value: from.clone(),
                tween: HOLD,
            });
        }
        keyframes.push(Keyframe {
            time: start,
            value: from.clone(),
            tween: whole_tween(&event.easing),
        });
        keyframes.push(Keyframe {
            time: end,
            value: to.clone(),
            tween: HOLD,
        });
        last = end;
    }
    keyframes
}

/// One animation from a property's event list in every layer: a segment per layer up to the last one with events.
/// Empty layers in between add 0, since Phira cannot add an empty segment.
fn layered(
    layers: &[EventLayer],
    get: fn(&EventLayer) -> &Vec<Event>,
    factor: f64,
    changes: &[Rational],
    clock: &mut Clock<'_>,
) -> Anim<f32> {
    let last = layers.iter().rposition(|layer| !get(layer).is_empty());
    let Some(last) = last else {
        return fixed(0.0);
    };
    layers[..=last]
        .iter()
        .map(|layer| {
            let pieces = pieces(get(layer), changes, false, &mut clock.losses, clock.object);
            let keyframes = keyframes(&pieces, factor, clock);
            Some(if keyframes.is_empty() { zero() } else { keyframes })
        })
        .collect()
}

/// A property that does not stack, or `default` when it has no events.
fn unlayered(
    events: &[Event],
    factor: f64,
    default: Anim<f32>,
    changes: &[Rational],
    clock: &mut Clock<'_>,
) -> Anim<f32> {
    let pieces = pieces(events, changes, false, &mut clock.losses, clock.object);
    let keyframes = keyframes(&pieces, factor, clock);
    if keyframes.is_empty() {
        default
    } else {
        vec![Some(keyframes)]
    }
}

/// The tween Phira gives a stretch whose speed changes linearly from `start` to `end`.
fn speed_tween(start: f64, end: f64) -> Tween {
    if (start - end).abs() < SPEED_EPSILON {
        LINEAR
    } else if start.abs() > end.abs() {
        Tween::Clamped(QUAD_OUT, [0.0, single(1.0 - end / start)])
    } else {
        Tween::Clamped(QUAD_IN, [single(start / end), 1.0])
    }
}

/// Height keyframes under construction: the height notes have travelled grows by speed times time.
struct Heights {
    keyframes: Vec<Keyframe<f32>>,
    height: f64,
}

impl Heights {
    /// Adds a stretch from `start` to `stop` at a mean `speed`, moving along `tween`, as Phira's RPE reader does.
    fn push(&mut self, start: u32, stop: u32, tween: Tween, speed: f64) {
        if stop <= start {
            return;
        }
        let value = single(self.height);
        match self.keyframes.last_mut() {
            Some(last) if last.time == start => {
                last.value = value;
                last.tween = tween;
            }
            _ => self.keyframes.push(Keyframe {
                time: start,
                value,
                tween,
            }),
        }
        self.height += speed * f64::from(stop - start) / 1000.0;
    }
}

/// Builds a height animation from one layer's speed events, as Phira does for RPE charts. `end` is where the last
/// speed stops.
fn heights(events: &[Event], changes: &[Rational], end: u32, clock: &mut Clock<'_>) -> Vec<Keyframe<f32>> {
    let Pieces { pieces, initial } = pieces(events, changes, true, &mut clock.losses, clock.object);
    let Some(initial) = initial.filter(|_| !pieces.is_empty()) else {
        return zero();
    };
    let mut heights = Heights {
        keyframes: vec![Keyframe {
            time: 0,
            value: 0.0,
            tween: LINEAR,
        }],
        height: 0.0,
    };
    let mut cursor = 0;
    // URC holds the first speed before the first event.
    let mut last_speed = initial * SPEED_RATIO;
    for piece in &pieces {
        let start = clock.ms(piece.start).max(cursor);
        let stop = clock.ms(piece.end).max(start);
        let (from, to) = (piece.from * SPEED_RATIO, piece.to * SPEED_RATIO);
        heights.push(cursor, start, LINEAR, last_speed);
        if from * to < 0.0 {
            // Phira's quadratic curves cannot cross zero, so the stretch is cut where the speed is 0.
            let ratio = from / (from - to);
            #[expect(
                clippy::cast_possible_truncation,
                clippy::cast_sign_loss,
                reason = "between start and stop"
            )]
            let middle = start + (f64::from(stop - start) * ratio).round() as u32;
            heights.push(start, middle, speed_tween(from, 0.0), from / 2.0);
            heights.push(middle, stop, speed_tween(0.0, to), to / 2.0);
        } else {
            heights.push(start, stop, speed_tween(from, to), f64::midpoint(from, to));
        }
        cursor = stop;
        last_speed = to;
    }
    if last_speed.abs() >= SPEED_EPSILON {
        heights.push(cursor, end.max(cursor), LINEAR, last_speed);
        cursor = end.max(cursor);
    }
    let mut keyframes = heights.keyframes;
    if keyframes.last().is_some_and(|last| last.time != cursor) {
        keyframes.push(Keyframe {
            time: cursor,
            value: single(heights.height),
            tween: HOLD,
        });
    }
    keyframes
}

/// The value of a tween at progress `x`.
fn tween_value(tween: Tween, x: f64) -> f64 {
    let curve = |id: u8| match id {
        0 => None,
        1 => Some(EasingCurve::Linear),
        id => CURVES.get(usize::from(id) - 2).copied(),
    };
    match tween {
        Tween::Static(0) | Tween::Clamped(0, _) => 0.0,
        Tween::Static(1) | Tween::Clamped(1, _) => 1.0,
        Tween::Static(id) => curve(id).map_or(x, |curve| ease(curve, x)),
        Tween::Clamped(id, [left, right]) => Easing {
            curve: curve(id).unwrap_or(EasingCurve::Linear),
            range: Some([f64::from(left), f64::from(right)]),
            bezier: None,
            expression: None,
        }
        .apply(x),
        Tween::Bezier(points) => Easing {
            curve: EasingCurve::Linear,
            range: None,
            bezier: Some(points.map(f64::from)),
            expression: None,
        }
        .apply(x),
    }
}

/// The value of a chained animation at `time`, as Phira computes it.
fn anim_value(anim: &Anim<f32>, time: u32) -> f64 {
    anim.iter()
        .flatten()
        .map(|keyframes| {
            let index = keyframes
                .partition_point(|keyframe| keyframe.time <= time)
                .saturating_sub(1);
            let current = &keyframes[index];
            match keyframes.get(index + 1) {
                Some(next) if next.time > current.time && time >= current.time => {
                    let x = f64::from(time - current.time) / f64::from(next.time - current.time);
                    let (from, to) = (f64::from(current.value), f64::from(next.value));
                    from + (to - from) * tween_value(current.tween, x)
                }
                _ => f64::from(current.value),
            }
        })
        .sum()
}

fn note(note: &LineNote, timing: NoteTime, height: &Anim<f32>, clock: &mut Clock<'_>) -> decode::Note {
    clock.object = Some(note.id.0);
    if note.judge_area != 1.0
        || note.hitsound.is_some()
        || note.tint.is_some()
        || note.hit_effect_tint.is_some()
        || !note.extensions.is_empty()
    {
        clock.losses.add("pbc.export.note_looks", clock.object);
    }
    let time = timing.start;
    let seconds = clock.seconds(note.beat).to_f64();
    let alpha = note.alpha.min(ALPHA) / ALPHA;
    let alpha = if note.visible_time >= seconds {
        if note.alpha >= ALPHA {
            vec![None]
        } else {
            fixed(single(alpha))
        }
    } else {
        let shown = clock.seconds_ms(seconds - note.visible_time).min(time);
        vec![Some(vec![
            Keyframe {
                time: 0,
                value: 0.0,
                tween: HOLD,
            },
            Keyframe {
                time: shown,
                value: single(alpha),
                tween: HOLD,
            },
        ])]
    };
    let kind = match note.kind {
        LineNoteKind::Tap => NoteKind::Tap,
        LineNoteKind::Flick => NoteKind::Flick,
        LineNoteKind::Drag => NoteKind::Drag,
        LineNoteKind::Hold => NoteKind::Hold {
            end_time: timing.end_time,
            end_height: single(anim_value(height, timing.end)),
        },
    };
    decode::Note {
        object: Object {
            alpha,
            scale_x: fixed(single(note.size)),
            scale_y: fixed(single(note.size)),
            rotation: vec![None],
            x: fixed(single(note.position_x / HALF_WIDTH)),
            // Phira moves a note away from the line by its offset times its speed.
            y: fixed(single(note.y_offset * note.speed / HALF_HEIGHT)),
        },
        kind,
        time,
        height: single(anim_value(height, time)),
        speed: single(note.speed),
        above: note.side == LineSide::Above,
        fake: note.is_fake,
    }
}

/// A note control curve: each point's curve leads to the next point.
fn controls(points: &[ControlPoint], clock: &mut Clock<'_>) -> Anim<f32> {
    if points.is_empty() {
        return vec![None];
    }
    let mut last = 0;
    let keyframes = points
        .iter()
        .enumerate()
        .map(|(index, point)| {
            let time = clock.seconds_ms(point.distance).max(last);
            last = time;
            Keyframe {
                time,
                value: single(point.value),
                tween: if index + 1 == points.len() {
                    HOLD
                } else {
                    Tween::Static(curve_id(point.curve))
                },
            }
        })
        .collect();
    vec![Some(keyframes)]
}

/// The last moment, in milliseconds, that any line's notes or motion reach, as Phira measures it for the speed.
fn last_time(lines: &[JudgeLine], times: &[Vec<NoteTime>], clock: &mut Clock<'_>) -> u32 {
    let mut last = times.iter().flatten().map(|time| time.end).max().unwrap_or(0);
    for line in lines {
        clock.object = Some(line.id.0);
        let motion = line.layers.iter().flat_map(|layer| {
            layer
                .alpha
                .iter()
                .chain(&layer.move_x)
                .chain(&layer.move_y)
                .chain(&layer.rotate)
        });
        let extended = &line.extended;
        for event in motion
            .chain(&extended.scale_x)
            .chain(&extended.scale_y)
            .chain(&extended.text)
        {
            last = last.max(clock.ms(event.end));
        }
    }
    last.saturating_add(TAIL)
}

fn line(
    line: &JudgeLine,
    times: &[NoteTime],
    lines: &[JudgeLine],
    changes: &[Rational],
    end: u32,
    clock: &mut Clock<'_>,
) -> decode::Line {
    clock.object = Some(line.id.0);
    let has_other_extensions = line.extensions.0.keys().any(|key| key != FORMAT_ID);
    if !line.name.is_empty() || line.bpm_factor != 1.0 || has_other_extensions {
        clock.losses.add("pbc.export.line_looks", clock.object);
    }
    if !line.controls.skew.is_empty() {
        clock.losses.add("pbc.export.skew", clock.object);
    }
    if line.extended.gif.is_some() {
        // Phira's binary charts refuse a GIF texture that plays (D329).
        clock.losses.add("pbc.export.gif", clock.object);
    }
    let layers = &line.layers;
    let speed_layers = layers.iter().rposition(|layer| !layer.speed.is_empty());
    let height: Anim<f32> = match speed_layers {
        None => vec![None],
        Some(last) => layers[..=last]
            .iter()
            .map(|layer| Some(heights(&layer.speed, changes, end, clock)))
            .collect(),
    };
    let scale_unit = if line.texture.is_some() { 1.0 / HALF_WIDTH } else { 1.0 };
    let extended = &line.extended;
    let kind = match (&line.texture, &extended.paint) {
        (Some(texture), _) => {
            if !extended.text.is_empty() {
                clock.losses.add("pbc.export.text", clock.object);
            }
            if extended.paint.is_some() {
                clock.losses.add("pbc.export.paint", clock.object);
            }
            LineKind::Texture(texture.clone())
        }
        // Phira paints with a line that has paint events and no texture, whatever its text says (D815).
        (None, Some(paint)) => {
            if !extended.text.is_empty() {
                clock.losses.add("pbc.export.paint_text", clock.object);
            }
            LineKind::Paint(unlayered(paint, 1.0, vec![None], changes, clock))
        }
        (None, None) if !extended.text.is_empty() => LineKind::Text(vec![Some(value_keyframes(
            &extended.text,
            |value| match value {
                EventValue::Text(text) => Some(text.clone()),
                _ => None,
            },
            clock,
        ))]),
        (None, None) => LineKind::Normal,
    };
    let color = value_keyframes(
        &extended.color,
        |value| match value {
            EventValue::Color([red, green, blue]) => Some([*red, *green, *blue, 255]),
            _ => None,
        },
        clock,
    );
    let object = Object {
        alpha: layered(layers, |layer| &layer.alpha, 1.0 / ALPHA, changes, clock),
        scale_x: unlayered(&extended.scale_x, scale_unit, fixed(single(scale_unit)), changes, clock),
        scale_y: unlayered(&extended.scale_y, scale_unit, fixed(single(scale_unit)), changes, clock),
        rotation: layered(layers, |layer| &layer.rotate, -1.0, changes, clock),
        x: layered(layers, |layer| &layer.move_x, 1.0 / HALF_WIDTH, changes, clock),
        y: layered(layers, |layer| &layer.move_y, 1.0 / HALF_HEIGHT, changes, clock),
    };
    let mut notes: Vec<_> = line
        .notes
        .iter()
        .zip(times)
        .map(|(note, time)| self::note(note, *time, &height, clock))
        .collect();
    notes.sort_by_key(|note| note.time);
    clock.object = Some(line.id.0);
    let attach_ui = line
        .attach_ui
        .and_then(|element| UiElement::ALL.iter().position(|known| *known == element))
        .and_then(|index| u8::try_from(index + 1).ok())
        .unwrap_or(0);
    decode::Line {
        object,
        kind,
        height,
        notes,
        color: if color.is_empty() {
            vec![None]
        } else {
            vec![Some(color)]
        },
        parent: line
            .parent
            .and_then(|parent| lines.iter().position(|candidate| candidate.id == parent))
            .and_then(|index| u64::try_from(index).ok()),
        show_below: !line.is_cover,
        rotate_with_parent: line.rotate_with_parent,
        attach_ui,
        controls: Controls {
            alpha: controls(&line.controls.alpha, clock),
            size: controls(&line.controls.size, clock),
            position: controls(&line.controls.position_x, clock),
            y: controls(&line.controls.y, clock),
        },
        incline: unlayered(&extended.incline, 1.0, vec![None], changes, clock),
        z_index: line.z_order,
    }
}

/// The chart settings from the `pbc` extension, with Phira's values for RPE charts where it says nothing.
fn settings(chart: &Chart) -> Settings {
    let data = chart.extensions.object(FORMAT_ID);
    let flag = |key: &str| data.and_then(|data| data.get(key)).and_then(serde_json::Value::as_bool);
    let line_reference_y_axis = flag(crate::LINE_REFERENCE_KEY).unwrap_or(false);
    Settings {
        pe_alpha_extension: flag(crate::ALPHA_CODES_KEY).unwrap_or(false),
        hold_partial_cover: flag(crate::PARTIAL_HOLD_COVER_KEY).unwrap_or(false),
        line_reference_y_axis,
        line_length_scale: chart
            .lines
            .as_ref()
            .filter(|playfield| line_reference_y_axis || !playfield.has_line_length(urg_urc::line::DEFAULT_LINE_LENGTH))
            .map_or(RPE_LINE_LENGTH, |playfield| {
                single(playfield.line_length / scale_to_length(line_reference_y_axis))
            }),
    }
}

/// Writes one chart as a Phira binary chart.
pub(crate) fn write_chart(chart: &Chart) -> Result<(Vec<u8>, Vec<Diagnostic>), FormatError> {
    let Some(playfield) = &chart.lines else {
        return Err(FormatError::NothingToExport(format!(
            "chart `{}` has no judgment line playfield",
            chart.id
        )));
    };
    let tempo = &chart.timing.tempo;
    let changes: Vec<Rational> = tempo.changes().iter().skip(1).map(|change| change.beat).collect();
    let mut clock = Clock {
        tempo,
        losses: Losses::default(),
        object: None,
        overflow: None,
    };
    let times = playfield
        .lines
        .iter()
        .map(|line| {
            line.notes
                .iter()
                .map(|note| clock.note_time(note))
                .collect::<Result<Vec<_>, _>>()
        })
        .collect::<Result<Vec<_>, _>>()?;
    let end = last_time(&playfield.lines, &times, &mut clock);
    let lines = playfield
        .lines
        .iter()
        .zip(times)
        .map(|(judge_line, times)| line(judge_line, &times, &playfield.lines, &changes, end, &mut clock))
        .collect();
    if let Some(beat) = clock.overflow {
        return Err(FormatError::Overflow(format!(
            "cannot convert beat {beat} to seconds with the chart's tempo map"
        )));
    }
    let raw = decode::Chart {
        offset: single(chart.timing.offset.to_f64()),
        lines,
        settings: settings(chart),
        trailing: 0,
    };
    let bytes = encode::chart(&raw).map_err(|error| FormatError::Overflow(error.0))?;
    let diagnostics = clock
        .losses
        .counts
        .into_iter()
        .map(|(code, (count, object))| {
            let diagnostic = Diagnostic::warning(code, loss_message(code, count));
            match object {
                Some(object) => diagnostic.at(Location::Object {
                    chart: chart.id.clone(),
                    object,
                }),
                None => diagnostic,
            }
        })
        .collect();
    Ok((bytes, diagnostics))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tweens_are_evaluated_as_phira_does() {
        assert_eq!(tween_value(HOLD, 0.5), 0.0);
        assert_eq!(tween_value(Tween::Static(1), 0.5), 1.0);
        assert_eq!(tween_value(Tween::Clamped(0, [0.0, 1.0]), 0.5), 0.0);
        assert_eq!(tween_value(LINEAR, 0.25), 0.25);
        assert!((tween_value(Tween::Static(QUAD_IN), 0.5) - 0.25).abs() < 1e-12);
        // The second half of quadIn rises from 0.25 to 1, so its midpoint is (0.5625 - 0.25) / 0.75 of the way.
        let clamped = tween_value(Tween::Clamped(QUAD_IN, [0.5, 1.0]), 0.5);
        assert!((clamped - 0.3125 / 0.75).abs() < 1e-6, "{clamped}");
        let straight = tween_value(Tween::Bezier([0.25, 0.25, 0.75, 0.75]), 0.5);
        assert!((straight - 0.5).abs() < 1e-6, "{straight}");
    }

    #[test]
    fn chained_animations_add_up() {
        let anim = vec![
            Some(vec![
                Keyframe {
                    time: 0,
                    value: 0.0,
                    tween: LINEAR,
                },
                Keyframe {
                    time: 1000,
                    value: 2.0,
                    tween: HOLD,
                },
            ]),
            None,
            Some(constant(1.0)),
        ];
        assert_eq!(anim_value(&anim, 500), 2.0);
        assert_eq!(anim_value(&anim, 2000), 3.0);
    }
}
