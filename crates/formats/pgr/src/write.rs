//! Writing official Phigros JSON from a judgment line chart, the reverse of the reader in the crate root.
//!
//! Official charts have one event list per property, linear events only, and a constant speed in each speed
//! event. The writer reads the summed layers at every point where any event starts or ends and writes each stretch
//! in between as one linear event, which is exact for linear easing. Curved events are cut into short linear
//! pieces, and gradual speed changes become their average speed; both are reported. Every line gets the chart's
//! first BPM, and times are measured in 1/32 of its beat, so charts with BPM changes keep their timing in seconds.

use std::collections::BTreeMap;

use serde_json::{Map, Value, json};
use urg_core::{Diagnostic, Location, Rational, TempoChange, TempoMap};
use urg_urc::animation::{ExportLine, Track, appearance_lines};
use urg_urc::line::{EasingCurve, Event, EventLayer, JudgeLine, LineNote, LineNoteKind, LineSide};
use urg_urc::{Chart, FormatError};

use crate::{END_TIME, NOTE_X_TO_SCREEN, RPE_HALF_HEIGHT, RPE_HALF_WIDTH, SPEED_TO_RPE, UNITS_PER_BEAT};

/// The start time official charts give the first event, meaning "from the beginning".
const START_TIME: f64 = -999_999.0;
/// How many linear pieces a curved event becomes.
const PIECES: i64 = 16;
/// Digits after the decimal point kept in values, enough to stay within a millionth of an RPE unit.
const VALUE_DECIMALS: i32 = 10;
/// Digits after the decimal point kept in times that are not exact decimals.
const TIME_DECIMALS: i32 = 6;
/// Seconds in one time unit at 1 BPM: 60 / 32.
const SECONDS_PER_UNIT_BPM: f64 = 60.0 / 32.0;

/// One stretch of an animation, written as one official event.
#[derive(Debug, Clone, PartialEq)]
struct Segment {
    start: Rational,
    end: Rational,
    from: Vec<f64>,
    to: Vec<f64>,
}

impl Segment {
    fn is_constant(&self) -> bool {
        self.from == self.to
    }
}

/// The result of sampling one or more properties.
struct Segments {
    segments: Vec<Segment>,
    /// Some event had a curve and was cut into linear pieces.
    approximated: bool,
}

fn is_linear(event: &Event) -> bool {
    event.easing.curve == EasingCurve::Linear && event.easing.bezier.is_none()
}

/// Turns the summed event lists of each property into linear segments covering the whole chart.
///
/// `properties[i]` holds the event lists, one per layer, whose values add up to property `i`, which is 0 where it
/// has no events. A segment in motion must end at each change of tempo.
fn sample(properties: &[Vec<&[Event]>], changes: &[TempoChange]) -> Segments {
    let tracks: Vec<Vec<Track<'_>>> = properties
        .iter()
        .map(|layers| layers.iter().map(|events| Track::new(events)).collect())
        .collect();
    let mut approximated = false;
    let mut breaks: Vec<Rational> = Vec::new();
    let mut motion: Option<(Rational, Rational)> = None;
    for (event, from, to) in tracks.iter().flatten().flat_map(Track::events) {
        breaks.extend([event.start, event.end]);
        if from == to {
            continue;
        }
        let (first, last) = motion.unwrap_or((event.start, event.end));
        motion = Some((first.min(event.start), last.max(event.end)));
        if !is_linear(event) {
            approximated = true;
            let length = event.end.checked_sub(event.start).unwrap_or(Rational::ZERO);
            for piece in 1..PIECES {
                let point = Rational::new(i128::from(piece), i128::from(PIECES))
                    .and_then(|share| length.checked_mul(share))
                    .and_then(|offset| event.start.checked_add(offset));
                if let Ok(point) = point {
                    breaks.push(point);
                }
            }
        }
    }
    // A split helper may move for only a fraction of a second. Do not resample its constant
    // sections at every tempo change in the song, especially for step-only opacity tracks.
    if let Some((first, last)) = motion {
        let begin = changes.partition_point(|change| change.beat <= first);
        let end = changes.partition_point(|change| change.beat < last);
        if begin < end {
            breaks.extend(changes[begin..end].iter().map(|change| change.beat));
        }
    }
    // Official times before 0 read as 0, so the chart starts at 0.
    if breaks.iter().any(|beat| beat.is_negative()) {
        breaks.push(Rational::ZERO);
    }
    breaks.retain(|beat| !beat.is_negative());
    breaks.sort();
    breaks.dedup();
    let values = |beat: Rational, before: bool| -> Vec<f64> {
        tracks
            .iter()
            .map(|layers| layers.iter().filter_map(|track| track.value(beat, before)).sum())
            .collect()
    };
    let mut segments: Vec<Segment> = Vec::new();
    let push = |segments: &mut Vec<Segment>, segment: Segment| {
        if let Some(last) = segments.last_mut()
            && last.is_constant()
            && segment.is_constant()
            && last.to == segment.from
        {
            last.end = segment.end;
            return;
        }
        segments.push(segment);
    };
    let Some(&first) = breaks.first() else {
        let at = values(Rational::ZERO, false);
        segments.push(Segment {
            start: Rational::ZERO,
            end: Rational::ZERO,
            from: at.clone(),
            to: at,
        });
        return Segments { segments, approximated };
    };
    if first.is_positive() {
        let at = values(first, true);
        push(
            &mut segments,
            Segment {
                start: Rational::ZERO,
                end: first,
                from: at.clone(),
                to: at,
            },
        );
    }
    for pair in breaks.windows(2) {
        let (start, end) = (pair[0], pair[1]);
        push(
            &mut segments,
            Segment {
                start,
                end,
                from: values(start, false),
                to: values(end, true),
            },
        );
    }
    let last = breaks[breaks.len() - 1];
    let at = values(last, false);
    push(
        &mut segments,
        Segment {
            start: last,
            end: last,
            from: at.clone(),
            to: at,
        },
    );
    Segments { segments, approximated }
}

fn round(value: f64, decimals: i32) -> f64 {
    let scale = 10f64.powi(decimals);
    let rounded = (value * scale).round() / scale;
    // Avoid writing -0.
    if rounded == 0.0 { 0.0 } else { rounded }
}

/// The offset as the number to write: exact when its shortest decimal reads back as the same value, otherwise
/// rounded to [`TIME_DECIMALS`] digits and reported. An offset such as a third of a second has no exact decimal, and
/// one far below a microsecond can have a shortest decimal with more digits than the reader holds, so writing either
/// unrounded would give a file that reads back as another value or not at all.
fn offset(exact: Rational, losses: &mut Losses) -> f64 {
    let value = exact.to_f64();
    if Rational::from_f64_decimal(value).is_ok_and(|read| read == exact) {
        value
    } else {
        losses.add("pgr.export.offset_rounded", None);
        round(value, TIME_DECIMALS)
    }
}

/// Counts of content that official charts cannot hold, reported once each after writing.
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
        "pgr.export.tempo" => format!(
            "the chart has {count} BPM change(s); official charts have one BPM per line, so times use the first BPM \
             and keep their timing in seconds"
        ),
        "pgr.export.time_rounded" => format!(
            "{count} time(s) are not exact decimals in 1/32 beats and were rounded to {TIME_DECIMALS} digits; write \
             RPE to keep them exact"
        ),
        "pgr.export.offset_rounded" => format!(
            "the offset is not an exact decimal and was rounded to {TIME_DECIMALS} digits of a second; write RPE to \
             keep it exact"
        ),
        "pgr.export.layers" => {
            format!("{count} line(s) have several event layers; official charts have one, so the values were added")
        }
        "pgr.export.easing" => format!(
            "{count} line(s) have curved events; official events are linear, so each curve became {PIECES} linear \
             pieces"
        ),
        "pgr.export.speed_tween" => format!(
            "{count} gradual speed change(s) became steps to the average speed, since official speed events are \
             constant"
        ),
        "pgr.export.parent" => {
            format!("{count} line(s) had a parent line; official lines move on their own, so they no longer follow it")
        }
        "pgr.export.extended" => format!("{count} line(s) lost scale, color, text or incline events"),
        "pgr.export.controls" => format!("{count} line(s) lost their position-based note controls"),
        "pgr.export.line_looks" => {
            format!(
                concat!(
                    "{count} line(s) lost their name, texture, carried screen element, drawing order, cover ",
                    "setting, BPM factor or extensions"
                ),
                count = count
            )
        }
        "pgr.export.line_length" => "the judgment lines have their own length; official lines are always drawn \
                                      at Phira's length for them"
            .into(),
        "pgr.export.fake_notes" => {
            format!("{count} fake note(s) were left out, since official charts have no fake notes")
        }
        "pgr.export.note_looks" => format!(
            "{count} note(s) lost their size, judgment width, height offset, visible time, opacity, hit sound, hold \
             speed, tints or extensions"
        ),
        _ => format!("{count} item(s) could not be written"),
    }
}

/// Turns chart beats into official time units at the first BPM.
struct Clock<'a> {
    tempo: &'a TempoMap,
    bpm: Rational,
    losses: Losses,
    /// The object the times belong to, for the report.
    object: Option<u64>,
    /// The first object, if any, with a time too large for the reader to take back.
    unreadable: Option<Option<u64>>,
}

impl Clock<'_> {
    /// Seconds × BPM / 60 × 32, which is beat × 32 when the BPM never changes.
    fn exact(&self, beat: Rational) -> Option<Rational> {
        self.tempo
            .seconds_at(beat)
            .ok()
            .and_then(|seconds| seconds.checked_mul(self.bpm).ok())
            .and_then(|value| value.checked_mul(Rational::from_integer(UNITS_PER_BEAT)).ok())
            .and_then(|value| value.checked_div(Rational::from_integer(60)).ok())
    }

    /// Writes an exact time, rounding and reporting it when it has no short decimal.
    fn write(&mut self, exact: Option<Rational>, fallback: f64) -> f64 {
        let Some(exact) = exact else {
            self.losses.add("pgr.export.time_rounded", self.object);
            let value = round(fallback, TIME_DECIMALS);
            self.check(value);
            return value;
        };
        let value = exact.to_f64();
        let value = if Rational::from_f64_decimal(value).is_ok_and(|read| read == exact) {
            value
        } else {
            self.losses.add("pgr.export.time_rounded", self.object);
            round(value, TIME_DECIMALS)
        };
        self.check(value);
        value
    }

    /// Notes the current object when the reader could not turn `units` back into beats: a time past about 10^38
    /// units, which only a crafted chart reaches, has no exact decimal that fits the reader's numbers.
    fn check(&mut self, units: f64) {
        let readable = Rational::from_f64_decimal(units)
            .and_then(|units| units.checked_div(Rational::from_integer(UNITS_PER_BEAT)))
            .is_ok();
        if !readable && self.unreadable.is_none() {
            self.unreadable = Some(self.object);
        }
    }

    fn units(&mut self, beat: Rational) -> f64 {
        let exact = self.exact(beat);
        self.write(exact, beat.to_f64() * UNITS_PER_BEAT as f64)
    }

    /// The length from `start` to `end` in time units, computed exactly so that `start + length` reads as `end`.
    fn length(&mut self, start: Rational, end: Rational) -> f64 {
        let exact = self
            .exact(start)
            .zip(self.exact(end))
            .and_then(|(start, end)| end.checked_sub(start).ok());
        let fallback = (end.to_f64() - start.to_f64()) * UNITS_PER_BEAT as f64;
        self.write(exact, fallback).max(0.0)
    }
}

/// Writes the segments as official events, with `fields` turning each segment's values into the event's fields.
fn events(
    segments: &[Segment],
    clock: &mut Clock<'_>,
    from_start: bool,
    mut fields: impl FnMut(&Segment, &mut Map<String, Value>),
) -> Vec<Value> {
    let count = segments.len();
    segments
        .iter()
        .enumerate()
        .map(|(index, segment)| {
            let start = if index == 0 && from_start && segment.is_constant() {
                START_TIME
            } else {
                clock.units(segment.start)
            };
            let end = if index + 1 == count {
                END_TIME
            } else {
                clock.units(segment.end)
            };
            let mut object = Map::new();
            object.insert("startTime".into(), json!(start));
            object.insert("endTime".into(), json!(end));
            fields(segment, &mut object);
            Value::Object(object)
        })
        .collect()
}

fn position_x(x: f64) -> f64 {
    round((x / RPE_HALF_WIDTH + 1.0) / 2.0, VALUE_DECIMALS)
}

fn position_y(y: f64) -> f64 {
    round((y / RPE_HALF_HEIGHT + 1.0) / 2.0, VALUE_DECIMALS)
}

struct SpeedSpan {
    start: f64,
    end: f64,
    value: f64,
    /// Accumulated speed times time units, before conversion to seconds or rounding.
    units_before: f64,
}

impl SpeedSpan {
    fn units_until(&self, time: f64) -> f64 {
        (self.end.min(time) - self.start) * self.value
    }
}

/// Speed in official units over time units, for computing note heights.
struct Speeds {
    spans: Vec<SpeedSpan>,
    is_ordered: bool,
    seconds_per_unit: f64,
}

impl Speeds {
    /// Index the actual encoded speeds and times. Using the original beats or adding rounded
    /// floor positions would let note heights drift from the integral of the written track.
    fn index(events: &mut [Value], bpm: f64) -> Self {
        let mut spans = Vec::with_capacity(events.len());
        let mut is_ordered = true;
        let mut units_before = 0.0;
        let mut previous_end = 0.0;
        for event in events.iter() {
            let field = |key: &str| event.get(key).and_then(Value::as_f64).unwrap_or(0.0);
            let span = SpeedSpan {
                start: field("startTime").max(0.0),
                end: field("endTime"),
                value: field("value"),
                units_before,
            };
            is_ordered &= previous_end <= span.start && span.start <= span.end;
            units_before += span.units_until(span.end);
            previous_end = span.end;
            spans.push(span);
        }
        let speeds = Self {
            spans,
            is_ordered,
            seconds_per_unit: SECONDS_PER_UNIT_BPM / bpm,
        };
        for (event, span) in events.iter_mut().zip(&speeds.spans) {
            let floor = if is_ordered {
                speeds.floor(span.units_before)
            } else {
                speeds.floor_at(span.start)
            };
            event["floorPosition"] = json!(floor);
        }
        speeds
    }

    fn floor(&self, units: f64) -> f64 {
        round(units * self.seconds_per_unit, VALUE_DECIMALS)
    }

    /// The distance covered from time 0 to `time`, as the official `floorPosition`.
    fn floor_at(&self, time: f64) -> f64 {
        if self.is_ordered {
            let count = self.spans.partition_point(|span| span.start < time);
            return self.spans[..count]
                .last()
                .map_or(0.0, |span| self.floor(span.units_before + span.units_until(time)));
        }
        // Very close times can reverse when one is exactly representable and the other is
        // rounded to six decimals. Preserve the file-order sum when the index cannot apply.
        self.floor(
            self.spans
                .iter()
                .filter(|span| span.start < time)
                .map(|span| span.units_until(time))
                .sum(),
        )
    }
}

fn check_line(line: &JudgeLine, losses: &mut Losses) {
    let id = Some(line.id.0);
    if line.layers.iter().filter(|layer| !is_empty(layer)).count() > 1 {
        losses.add("pgr.export.layers", id);
    }
    if line.parent.is_some() {
        losses.add("pgr.export.parent", id);
    }
    let extended = &line.extended;
    if !extended.scale_x.is_empty()
        || !extended.scale_y.is_empty()
        || !extended.color.is_empty()
        || !extended.text.is_empty()
        || !extended.incline.is_empty()
        || extended.gif.is_some()
    {
        losses.add("pgr.export.extended", id);
    }
    if line.controls != Default::default() {
        losses.add("pgr.export.controls", id);
    }
    if !line.name.is_empty()
        || line.texture.is_some()
        || line.attach_ui.is_some()
        || line.z_order != 0
        || !line.is_cover
        || line.bpm_factor != 1.0
        || !line.extensions.is_empty()
    {
        losses.add("pgr.export.line_looks", id);
    }
}

fn is_empty(layer: &EventLayer) -> bool {
    layer.move_x.is_empty()
        && layer.move_y.is_empty()
        && layer.rotate.is_empty()
        && layer.alpha.is_empty()
        && layer.speed.is_empty()
}

fn has_lost_looks(note: &LineNote, has_appearance: bool) -> bool {
    note.size != 1.0
        || note.judge_area != 1.0
        || note.y_offset != 0.0
        || (!has_appearance && note.visible_time < 999_999.0)
        || note.alpha != 255.0
        || note.hitsound.is_some()
        || note.tint.is_some()
        || note.hit_effect_tint.is_some()
        || (note.kind == LineNoteKind::Hold && note.speed != 1.0)
        || !note.extensions.is_empty()
}

fn write_line(prepared: &ExportLine<'_>, clock: &mut Clock<'_>, bpm: f64) -> Value {
    let line = prepared.source;
    check_line(line, &mut clock.losses);
    clock.object = Some(line.id.0);
    let pick = |get: fn(&EventLayer) -> &Vec<Event>| -> Vec<&[Event]> {
        prepared.layers.iter().map(|layer| get(layer).as_slice()).collect()
    };
    let changes = clock.tempo.changes();
    let mut curved = false;

    let moves = sample(&[pick(|layer| &layer.move_x), pick(|layer| &layer.move_y)], changes);
    curved |= moves.approximated;
    let move_events = events(&moves.segments, clock, true, |segment, object| {
        object.insert("start".into(), json!(position_x(segment.from[0])));
        object.insert("end".into(), json!(position_x(segment.to[0])));
        object.insert("start2".into(), json!(position_y(segment.from[1])));
        object.insert("end2".into(), json!(position_y(segment.to[1])));
    });
    let rotates = sample(&[pick(|layer| &layer.rotate)], changes);
    curved |= rotates.approximated;
    // Phira negates RPE angles but not official ones.
    let rotate_events = events(&rotates.segments, clock, true, |segment, object| {
        object.insert("start".into(), json!(round(0.0 - segment.from[0], VALUE_DECIMALS)));
        object.insert("end".into(), json!(round(0.0 - segment.to[0], VALUE_DECIMALS)));
    });
    let alphas = sample(&[pick(|layer| &layer.alpha)], changes);
    curved |= alphas.approximated;
    let alpha_events = events(&alphas.segments, clock, true, |segment, object| {
        object.insert("start".into(), json!(round(segment.from[0] / 255.0, VALUE_DECIMALS)));
        object.insert("end".into(), json!(round(segment.to[0] / 255.0, VALUE_DECIMALS)));
    });
    if curved {
        clock.losses.add("pgr.export.easing", Some(line.id.0));
    }

    let segments = sample(&[pick(|layer| &layer.speed)], changes).segments;
    for segment in &segments {
        if !segment.is_constant() {
            clock.losses.add("pgr.export.speed_tween", Some(line.id.0));
        }
    }
    let mut speed_events = events(&segments, clock, false, |segment, object| {
        // The average speed covers the same distance as a linear change.
        let speed = f64::midpoint(segment.from[0], segment.to[0]) / SPEED_TO_RPE;
        object.insert("value".into(), json!(round(speed, VALUE_DECIMALS)));
    });
    let speeds = Speeds::index(&mut speed_events, bpm);

    let mut notes: Vec<&LineNote> = prepared.notes.iter().collect();
    notes.sort_by_key(|note| note.beat);
    let (mut above, mut below) = (Vec::new(), Vec::new());
    for note in notes {
        clock.object = Some(note.id.0);
        if note.is_fake {
            clock.losses.add("pgr.export.fake_notes", Some(note.id.0));
            continue;
        }
        if has_lost_looks(note, prepared.has_appearance()) {
            clock.losses.add("pgr.export.note_looks", Some(note.id.0));
        }
        let kind = match note.kind {
            LineNoteKind::Tap => 1,
            LineNoteKind::Drag => 2,
            LineNoteKind::Hold => 3,
            LineNoteKind::Flick => 4,
        };
        let time = clock.units(note.beat);
        let hold_time = if note.kind == LineNoteKind::Hold {
            clock.length(note.beat, note.end_beat)
        } else {
            0.0
        };
        // The reader adds the two, and a sum too large for its numbers is as unreadable.
        clock.check(hold_time);
        clock.check(time + hold_time);
        let speed = if note.kind == LineNoteKind::Hold {
            1.0
        } else {
            note.speed
        };
        let written = json!({
            "type": kind,
            "time": time,
            "positionX": round(note.position_x / (NOTE_X_TO_SCREEN * RPE_HALF_WIDTH), VALUE_DECIMALS),
            "holdTime": hold_time,
            "speed": speed,
            "floorPosition": speeds.floor_at(time),
        });
        match note.side {
            LineSide::Above => above.push(written),
            LineSide::Below => below.push(written),
        }
    }
    json!({
        "numOfNotes": above.len() + below.len(),
        "numOfNotesAbove": above.len(),
        "numOfNotesBelow": below.len(),
        "bpm": bpm,
        "speedEvents": speed_events,
        "notesAbove": above,
        "notesBelow": below,
        "judgeLineDisappearEvents": alpha_events,
        "judgeLineMoveEvents": move_events,
        "judgeLineRotateEvents": rotate_events,
    })
}

/// Writes one chart as official Phigros JSON, format version 3.
pub(crate) fn write_chart(chart: &Chart) -> Result<(Vec<u8>, Vec<Diagnostic>), FormatError> {
    let Some(playfield) = &chart.lines else {
        return Err(FormatError::NothingToExport(format!(
            "chart `{}` has no judgment line playfield",
            chart.id
        )));
    };
    let tempo = &chart.timing.tempo;
    let bpm = tempo
        .changes()
        .first()
        .map(|change| change.bpm)
        .ok_or_else(|| FormatError::NothingToExport("the chart has no BPM".into()))?;
    let mut clock = Clock {
        tempo,
        bpm,
        losses: Losses::default(),
        object: None,
        unreadable: None,
    };
    let changes = tempo.changes().len() - 1;
    for _ in 0..changes {
        clock.losses.add("pgr.export.tempo", None);
    }
    if !playfield.has_line_length(crate::LINE_LENGTH) {
        clock.losses.add("pgr.export.line_length", None);
    }
    let bpm_value = bpm.to_f64();
    let (prepared, appearance) = appearance_lines(chart, crate::FORMAT_ID, crate::MAX_LINES, false);
    let lines: Vec<Value> = prepared
        .iter()
        .map(|line| write_line(line, &mut clock, bpm_value))
        .collect();
    let total: u64 = lines
        .iter()
        .filter_map(|line| line.get("numOfNotes").and_then(Value::as_u64))
        .sum();
    if let Some(object) = clock.unreadable {
        let at = object.map_or_else(String::new, |id| format!(" (object {id})"));
        return Err(FormatError::Overflow(format!(
            "a time{at} is too far into the chart for an official chart to hold"
        )));
    }
    let offset = offset(chart.timing.offset, &mut clock.losses);
    let root = json!({
        "formatVersion": 3,
        "offset": offset,
        "numOfNotes": total,
        "judgeLineList": lines,
    });
    let mut bytes = serde_json::to_vec_pretty(&root).map_err(|error| FormatError::Overflow(error.to_string()))?;
    bytes.push(b'\n');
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
        .chain(appearance)
        .collect();
    Ok((bytes, diagnostics))
}

#[cfg(test)]
mod tests {
    use urg_urc::animation::number_at;
    use urg_urc::line::{Easing, EventValue, LinePlayfield};
    use urg_urc::{ChartFormat, Document, ExportOptions, Extensions, ObjectId};

    use super::*;
    use crate::Pgr;

    const SAMPLE: &str = include_str!("../../../../tests/samples/pgr/features/chart.json");

    fn beat(value: i64) -> Rational {
        Rational::from_integer(value)
    }

    fn event(start: i64, end: i64, from: f64, to: f64, curve: EasingCurve) -> Event {
        Event {
            start: beat(start),
            end: beat(end),
            from: EventValue::Number(from),
            to: EventValue::Number(to),
            easing: Easing {
                curve,
                range: None,
                bezier: None,
                expression: None,
            },
            extensions: Extensions::new(),
        }
    }

    fn line(layers: Vec<EventLayer>, notes: Vec<LineNote>) -> JudgeLine {
        JudgeLine {
            attach_ui: None,
            id: ObjectId(1),
            name: String::new(),
            texture: None,
            parent: None,
            rotate_with_parent: false,
            offset_axes: Default::default(),
            z_order: 0,
            is_cover: true,
            bpm_factor: 1.0,
            layers,
            judge_layers: None,
            extended: Default::default(),
            controls: Default::default(),
            notes,
            extensions: Extensions::new(),
        }
    }

    fn note(kind: LineNoteKind, start: i64, end: i64) -> LineNote {
        LineNote {
            tint: None,
            hit_effect_tint: None,
            id: ObjectId(2),
            kind,
            beat: beat(start),
            end_beat: beat(end),
            position_x: 0.0,
            side: LineSide::Above,
            is_fake: false,
            speed: 1.0,
            size: 1.0,
            judge_area: 1.0,
            y_offset: 0.0,
            visible_time: 999_999.0,
            alpha: 255.0,
            hitsound: None,
            extensions: Extensions::new(),
        }
    }

    fn chart(lines: Vec<JudgeLine>) -> Chart {
        let mut chart = Chart::new("chart", beat(120));
        chart.lines = Some(LinePlayfield {
            lines,
            line_length: crate::LINE_LENGTH,
            ..LinePlayfield::default()
        });
        chart
    }

    fn write(chart: &Chart) -> (Value, Vec<String>) {
        let (bytes, diagnostics) = write_chart(chart).expect("the chart writes");
        (
            serde_json::from_slice(&bytes).expect("JSON"),
            diagnostics.into_iter().map(|diagnostic| diagnostic.code).collect(),
        )
    }

    /// The `(startTime, endTime, start, end)` of each event in a list.
    fn spans(line: &Value, key: &str, field: &str) -> Vec<(f64, f64, f64, f64)> {
        line[key]
            .as_array()
            .expect("a list")
            .iter()
            .map(|event| {
                let get = |key: &str| event[key].as_f64().expect("a number");
                let end_field = if field == "start" { "end" } else { field };
                (get("startTime"), get("endTime"), get(field), get(end_field))
            })
            .collect()
    }

    fn summed(line: &JudgeLine, beat: Rational, get: fn(&EventLayer) -> &Vec<Event>) -> f64 {
        line.layers.iter().filter_map(|layer| number_at(get(layer), beat)).sum()
    }

    #[test]
    fn the_sample_reads_back_with_the_same_notes_and_motion() {
        let first = Pgr.import(SAMPLE.as_bytes()).unwrap().document;
        let written = Pgr.export(&first, &ExportOptions::default()).unwrap();
        assert!(written.diagnostics.is_empty(), "{:?}", written.diagnostics);
        let second = Pgr.import(&written.bytes).unwrap();
        assert!(second.diagnostics.is_empty(), "{:?}", second.diagnostics);
        let again = Pgr.export(&second.document, &ExportOptions::default()).unwrap();
        assert_eq!(again.bytes, written.bytes);
        let (a, b) = (&first.charts[0], &second.document.charts[0]);
        assert_eq!(a.timing, b.timing);
        let (a, b) = (&a.lines.as_ref().unwrap().lines, &b.lines.as_ref().unwrap().lines);
        assert_eq!(a.len(), b.len());
        let properties: [fn(&EventLayer) -> &Vec<Event>; 5] = [
            |layer| &layer.move_x,
            |layer| &layer.move_y,
            |layer| &layer.rotate,
            |layer| &layer.alpha,
            |layer| &layer.speed,
        ];
        for (a, b) in a.iter().zip(b) {
            let notes = |line: &JudgeLine| -> Vec<LineNote> {
                line.notes
                    .iter()
                    .map(|note| LineNote {
                        id: ObjectId(0),
                        ..note.clone()
                    })
                    .collect()
            };
            assert_eq!(notes(a), notes(b));
            for quarter in 0..48 {
                let at = Rational::new(quarter, 4).unwrap();
                for get in properties {
                    let (x, y) = (summed(a, at, get), summed(b, at, get));
                    assert!((x - y).abs() < 1e-6, "beat {at}: {x} vs {y}");
                }
            }
        }
    }

    #[test]
    fn events_cover_the_whole_chart_and_constant_stretches_merge() {
        let layer = EventLayer {
            move_x: vec![
                event(0, 2, 0.0, 0.0, EasingCurve::Linear),
                event(2, 4, 0.0, 675.0, EasingCurve::Linear),
            ],
            move_y: vec![event(1, 3, 0.0, 450.0, EasingCurve::Linear)],
            alpha: vec![event(0, 1, 255.0, 255.0, EasingCurve::Linear)],
            speed: vec![event(0, 1, 9.0, 9.0, EasingCurve::Linear)],
            ..EventLayer::default()
        };
        let (written, codes) = write(&chart(vec![line(vec![layer], Vec::new())]));
        assert!(codes.is_empty(), "{codes:?}");
        let line = &written["judgeLineList"][0];
        assert_eq!(line["bpm"], 120.0);
        // x and y are split where either changes; times are 1/32 beats.
        let moves: Vec<(f64, f64, f64, f64, f64, f64)> = line["judgeLineMoveEvents"]
            .as_array()
            .unwrap()
            .iter()
            .map(|event| {
                let get = |key: &str| event[key].as_f64().unwrap();
                (
                    get("startTime"),
                    get("endTime"),
                    get("start"),
                    get("end"),
                    get("start2"),
                    get("end2"),
                )
            })
            .collect();
        assert_eq!(
            moves,
            [
                (START_TIME, 32.0, 0.5, 0.5, 0.5, 0.5),
                (32.0, 64.0, 0.5, 0.5, 0.5, 0.75),
                (64.0, 96.0, 0.5, 0.75, 0.75, 1.0),
                (96.0, 128.0, 0.75, 1.0, 1.0, 1.0),
                (128.0, END_TIME, 1.0, 1.0, 1.0, 1.0),
            ]
        );
        assert_eq!(
            spans(line, "judgeLineDisappearEvents", "start"),
            [(START_TIME, END_TIME, 1.0, 1.0)]
        );
        // No events at all is 0 everywhere.
        assert_eq!(
            spans(line, "judgeLineRotateEvents", "start"),
            [(START_TIME, END_TIME, 0.0, 0.0)]
        );
        // Speed events start at 0, as Phira reads them.
        assert_eq!(spans(line, "speedEvents", "value"), [(0.0, END_TIME, 2.0, 2.0)]);
    }

    #[test]
    fn curves_become_linear_pieces_and_are_reported() {
        let layer = EventLayer {
            rotate: vec![event(0, 4, 0.0, 90.0, EasingCurve::SineOut)],
            ..EventLayer::default()
        };
        let (written, codes) = write(&chart(vec![line(vec![layer], Vec::new())]));
        assert_eq!(codes, ["pgr.export.easing"]);
        let rotates = spans(&written["judgeLineList"][0], "judgeLineRotateEvents", "start");
        assert_eq!(rotates.len(), PIECES as usize + 1);
        // Halfway through, sine out has turned sin(45°) of the way; official angles are not negated.
        let (start, _, value, _) = rotates[PIECES as usize / 2];
        assert_eq!(start, 64.0);
        assert!((value + 90.0 * std::f64::consts::FRAC_1_SQRT_2).abs() < 1e-9, "{value}");
    }

    #[test]
    fn gradual_speed_becomes_its_average_and_note_heights_follow_it() {
        let layer = EventLayer {
            speed: vec![event(0, 2, 0.0, 9.0, EasingCurve::Linear)],
            ..EventLayer::default()
        };
        let notes = vec![note(LineNoteKind::Tap, 2, 2), note(LineNoteKind::Hold, 4, 5)];
        let (written, codes) = write(&chart(vec![line(vec![layer], notes)]));
        assert_eq!(codes, ["pgr.export.speed_tween"]);
        let line = &written["judgeLineList"][0];
        assert_eq!(
            spans(line, "speedEvents", "value"),
            [(0.0, 64.0, 1.0, 1.0), (64.0, END_TIME, 2.0, 2.0)]
        );
        // One second at speed 1, then one more at speed 2.
        assert_eq!(line["notesAbove"][0]["floorPosition"], 1.0);
        assert_eq!(line["notesAbove"][1]["floorPosition"], 3.0);
        assert_eq!(line["notesAbove"][1]["type"], 3);
        assert_eq!(line["notesAbove"][1]["holdTime"], 32.0);
        assert_eq!(line["numOfNotes"], 2);
        assert_eq!(written["numOfNotes"], 2);
    }

    #[test]
    fn event_and_note_floors_match_a_full_scan_of_the_written_speeds() {
        let layer = EventLayer {
            speed: (0..64)
                .map(|i| {
                    let from = (i % 9 - 4) as f64 / 3.0;
                    let to = (i % 5 - 2) as f64;
                    event(i * 2, i * 2 + 2, from, to, EasingCurve::Linear)
                })
                .collect(),
            ..EventLayer::default()
        };
        let notes = (-1..=130).rev().map(|at| note(LineNoteKind::Tap, at, at)).collect();
        let mut chart = chart(vec![line(vec![layer], notes)]);
        chart.timing.tempo = TempoMap::new(vec![
            TempoChange {
                beat: Rational::ZERO,
                bpm: beat(137),
            },
            TempoChange {
                beat: Rational::new(47, 3).unwrap(),
                bpm: beat(95),
            },
            TempoChange {
                beat: beat(64),
                bpm: beat(320),
            },
        ])
        .unwrap();
        let (output, _) = write(&chart);
        let line = &output["judgeLineList"][0];
        let speeds = line["speedEvents"].as_array().unwrap();
        let notes = line["notesAbove"].as_array().unwrap();
        let field = |value: &Value, key: &str| value[key].as_f64().unwrap();
        let floor = |time: f64| {
            let units: f64 = speeds
                .iter()
                .filter(|span| field(span, "startTime") < time)
                .map(|span| {
                    let duration = field(span, "endTime").min(time) - field(span, "startTime");
                    duration * field(span, "value")
                })
                .sum();
            round(units * (SECONDS_PER_UNIT_BPM / field(line, "bpm")), VALUE_DECIMALS)
        };
        for (items, key) in [(speeds, "startTime"), (notes, "time")] {
            for item in items {
                assert_eq!(field(item, "floorPosition"), floor(field(item, key)));
            }
        }
    }

    #[test]
    fn repeated_and_reversed_rounded_speed_keys_keep_the_file_order_sum() {
        let span = |start: f64, end: f64, value: f64| json!({"startTime": start, "endTime": end, "value": value});
        let mut same_time = [span(0.0, 2.0, 1.0), span(2.0, 2.0, 100.0), span(2.0, 3.0, -2.0)];
        let index = Speeds::index(&mut same_time, SECONDS_PER_UNIT_BPM);
        assert!(index.is_ordered);
        assert_eq!(same_time[1]["floorPosition"], 2.0);
        assert_eq!(same_time[2]["floorPosition"], 2.0);
        assert_eq!(index.floor_at(2.5), 1.0);

        let at = 1.000_000_31;
        let mut reversed = [span(0.0, at, 1.0), span(at, 1.0, 2.0), span(1.0, 2.0, 3.0)];
        let index = Speeds::index(&mut reversed, SECONDS_PER_UNIT_BPM);
        assert!(!index.is_ordered);
        assert_eq!(reversed[1]["floorPosition"], 1.000_001_24);
        assert_eq!(reversed[2]["floorPosition"], 1.0);
        assert_eq!(index.floor_at(1.5), 2.499_999_69);
    }

    #[test]
    fn bpm_changes_keep_their_timing_in_seconds() {
        let layer = EventLayer {
            rotate: vec![event(1, 3, 0.0, 90.0, EasingCurve::Linear)],
            alpha: vec![
                event(0, 0, -255.0, -255.0, EasingCurve::Linear),
                event(3, 3, 0.0, 0.0, EasingCurve::Linear),
            ],
            ..EventLayer::default()
        };
        let mut chart = chart(vec![line(vec![layer], vec![note(LineNoteKind::Tap, 3, 3)])]);
        chart.timing.tempo = TempoMap::new(vec![
            TempoChange {
                beat: beat(0),
                bpm: beat(120),
            },
            TempoChange {
                beat: beat(2),
                bpm: beat(60),
            },
        ])
        .unwrap();
        let (written, codes) = write(&chart);
        assert_eq!(codes, ["pgr.export.tempo"]);
        // Beat 3 is 1 + 1 = 2 seconds in, which is 4 beats at 120 BPM.
        let line = &written["judgeLineList"][0];
        assert_eq!(line["notesAbove"][0]["time"], 128.0);
        // Only the turn needs a breakpoint at the tempo change. The opacity step stays at the note.
        assert_eq!(
            spans(line, "judgeLineRotateEvents", "start"),
            [
                (START_TIME, 32.0, 0.0, 0.0),
                (32.0, 64.0, 0.0, -45.0),
                (64.0, 128.0, -45.0, -90.0),
                (128.0, END_TIME, -90.0, -90.0)
            ]
        );
        assert_eq!(
            spans(line, "judgeLineDisappearEvents", "start"),
            [(START_TIME, 128.0, -1.0, -1.0), (128.0, END_TIME, 0.0, 0.0)]
        );
        let back = Pgr.import(&serde_json::to_vec(&written).unwrap()).unwrap().document;
        let timing = &back.charts[0].timing;
        let read = back.charts[0].lines.as_ref().unwrap().lines[0].notes[0].beat;
        assert_eq!(timing.audio_seconds_at(read).unwrap(), Rational::from_integer(2));
    }

    #[test]
    fn layers_add_up_and_lost_features_are_reported() {
        let first = EventLayer {
            move_x: vec![event(0, 1, 135.0, 135.0, EasingCurve::Linear)],
            ..EventLayer::default()
        };
        let second = first.clone();
        let mut parented = line(vec![first, second], Vec::new());
        parented.parent = Some(ObjectId(9));
        parented.name = "named".into();
        let mut fake = note(LineNoteKind::Tap, 1, 1);
        fake.is_fake = true;
        let mut sized = note(LineNoteKind::Flick, 2, 2);
        sized.size = 2.0;
        parented.notes = vec![fake, sized];
        parented.extended.scale_x = vec![event(0, 1, 1.0, 2.0, EasingCurve::Linear)];
        let (written, codes) = write(&chart(vec![parented]));
        assert_eq!(
            codes,
            [
                "pgr.export.extended",
                "pgr.export.fake_notes",
                "pgr.export.layers",
                "pgr.export.line_looks",
                "pgr.export.note_looks",
                "pgr.export.parent"
            ]
        );
        let line = &written["judgeLineList"][0];
        assert_eq!(line["judgeLineMoveEvents"][0]["start"], 0.7);
        assert_eq!(line["notesAbove"].as_array().unwrap().len(), 1);
        assert_eq!(line["notesAbove"][0]["type"], 4);
        let mut rpe = chart(vec![self::line(Vec::new(), Vec::new())]);
        rpe.lines.as_mut().unwrap().line_length = urg_urc::line::DEFAULT_LINE_LENGTH;
        assert_eq!(
            write(&rpe).1,
            ["pgr.export.line_length"],
            "RPE's shorter lines cannot be kept"
        );
    }

    #[test]
    fn an_offset_without_a_short_decimal_is_rounded_so_it_reads_back() {
        let mut third = chart(Vec::new());
        third.timing.offset = Rational::new(1, 3).unwrap();
        let (written, codes) = write(&third);
        assert_eq!(codes, ["pgr.export.offset_rounded"]);
        assert_eq!(written["offset"], 0.333333);
        let mut tiny = chart(Vec::new());
        tiny.timing.offset = "246519/20000000000000000000000000000000000000"
            .parse()
            .expect("a rational");
        let (written, codes) = write(&tiny);
        assert!(codes.is_empty(), "a short decimal is written as it is");
        assert_eq!(written["offset"], 1.232_595e-32);
        let mut exact = chart(Vec::new());
        exact.timing.offset = "-0.125".parse().expect("a rational");
        let (written, codes) = write(&exact);
        assert!(codes.is_empty());
        assert_eq!(written["offset"], -0.125);
        let mut huge = chart(Vec::new());
        huge.timing.offset = i128::MAX.to_string().parse().expect("a rational");
        let bytes = write_chart(&huge).expect("the chart writes").0;
        assert!(Pgr.import(&bytes).is_ok(), "the largest offset reads back");
    }

    #[test]
    fn times_too_large_to_read_back_are_refused() {
        let far = |beat: i128, length: i128| {
            let mut far = note(LineNoteKind::Hold, 0, 0);
            far.beat = Rational::new(beat, 1).unwrap();
            far.end_beat = Rational::new(beat + length, 1).unwrap();
            chart(vec![line(Vec::new(), vec![far])])
        };
        // Beyond i128 once in 1/32 beats, and a hold whose end only overflows when the reader adds its length.
        for chart in [far(i128::MAX / 16, 0), far(i128::MAX / 64, i128::MAX / 64)] {
            match write_chart(&chart) {
                Ok((bytes, _)) => assert!(Pgr.import(&bytes).is_ok(), "what is written reads back"),
                Err(error) => assert!(matches!(error, FormatError::Overflow(_)), "{error}"),
            }
        }
        assert!(matches!(
            write_chart(&far(i128::MAX / 16, 0)),
            Err(FormatError::Overflow(_))
        ));
    }

    #[test]
    fn rounded_times_are_reported_and_ring_charts_are_refused() {
        let mut odd = note(LineNoteKind::Tap, 0, 0);
        odd.beat = Rational::new(1, 3).unwrap();
        odd.end_beat = odd.beat;
        let (written, codes) = write(&chart(vec![line(Vec::new(), vec![odd])]));
        assert_eq!(codes, ["pgr.export.time_rounded"]);
        assert_eq!(written["judgeLineList"][0]["notesAbove"][0]["time"], 10.666667);
        assert!(write_chart(&Chart::new("ring", beat(120))).is_err());
        let document = Document::new();
        assert!(Pgr.export(&document, &ExportOptions::default()).is_err());
    }
}
