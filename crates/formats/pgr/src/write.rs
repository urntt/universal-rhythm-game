//! Writing official Phigros JSON from a judgment line chart, the reverse of the reader in the crate root.
//!
//! Official charts have one event list per property, linear events only, and a constant speed in each speed
//! event. The writer reads the summed layers at every point where any event starts or ends and writes each stretch
//! in between as one linear event, which is exact for linear easing. Curved events are cut into short linear
//! pieces, and gradual speed changes become their average speed; both are reported. Every line gets the chart's
//! first BPM, and times are measured in 1/32 of its beat, so charts with BPM changes keep their timing in seconds.

use std::collections::{BTreeMap, HashMap};

use serde_json::{Map, Value, json};
use urg_core::{Diagnostic, Location, Rational, TempoChange, TempoMap};
use urg_urc::animation::{ExportLine, Track, appearance_lines};
use urg_urc::line::{EasingCurve, Event, EventLayer, EventValue, JudgeLine, LineNote, LineNoteKind, LineSide};
use urg_urc::{Chart, FormatError};

use crate::{END_TIME, NOTE_X_TO_SCREEN, RPE_HALF_HEIGHT, RPE_HALF_WIDTH, SPEED_TO_RPE, UNITS_PER_BEAT};

/// The start time official charts give the first event, meaning "from the beginning".
const START_TIME: f64 = -999_999.0;
/// How many linear pieces a curved event becomes at least, and how many steps a speed change becomes.
const PIECES: i64 = 16;
/// The finest a curved event is cut: a 1024th of its length.
const FINEST: i64 = 1024;
/// Digits after the decimal point kept in values, enough to stay within a millionth of an RPE unit.
const VALUE_DECIMALS: i32 = 10;
/// Default digits after the decimal point kept in times that are not exact decimals.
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

/// What an animated value is, for how closely the linear pieces of a curve have to follow it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Position,
    Rotation,
    Opacity,
    Speed,
}

impl Kind {
    /// The largest gap between a curve and its pieces, in RPE units, degrees and 0–255 opacity: below a pixel or
    /// a tenth of a degree on a 1080p screen.
    fn tolerance(self) -> f64 {
        match self {
            Self::Position => 0.5,
            Self::Rotation => 0.1,
            Self::Opacity => 0.5,
            Self::Speed => f64::INFINITY,
        }
    }
}

fn number(value: &EventValue) -> f64 {
    match value {
        EventValue::Number(number) => *number,
        _ => 0.0,
    }
}

/// The beats inside `event` where its linear pieces meet. A speed change becomes [`PIECES`] equal steps. A curve
/// starts as [`PIECES`] equal pieces, with each piece halved while its middle strays from the curve by more than
/// the kind's [tolerance](Kind::tolerance), down to a [`FINEST`]th of the event, so a steep curve such as an
/// exponential one is followed where it bends and a gentle one stays at sixteen pieces (D821).
fn curve_breaks(event: &Event, kind: Kind) -> Vec<Rational> {
    let (from, to) = (number(&event.from), number(&event.to));
    if from == to || (kind != Kind::Speed && is_linear(event)) {
        return Vec::new();
    }
    let length = event.end.checked_sub(event.start).unwrap_or(Rational::ZERO);
    let step = FINEST / PIECES;
    let mut shares: Vec<i64> = (0..=PIECES).map(|piece| piece * step).collect();
    if kind != Kind::Speed {
        let beats = length.to_f64();
        #[expect(clippy::cast_precision_loss, reason = "shares are at most 1024")]
        let eased = |share: i64| event.easing.apply_over(share as f64 / FINEST as f64, beats) * (to - from);
        // Sharp corners of a curve are kept, at the nearest point of the grid.
        #[expect(clippy::cast_possible_truncation, reason = "shares lie between 0 and 1")]
        shares.extend(
            event
                .easing
                .bends()
                .iter()
                .map(|bend| (bend * FINEST as f64).round() as i64),
        );
        shares.sort_unstable();
        shares.dedup();
        let mut index = 0;
        while index + 1 < shares.len() {
            let (low, high) = (shares[index], shares[index + 1]);
            let middle = (low + high) / 2;
            let straight = f64::midpoint(eased(low), eased(high));
            if high - low > 1 && (eased(middle) - straight).abs() > kind.tolerance() {
                shares.insert(index + 1, middle);
            } else {
                index += 1;
            }
        }
    }
    shares
        .into_iter()
        .filter(|share| *share > 0 && *share < FINEST)
        .filter_map(|share| {
            Rational::new(i128::from(share), i128::from(FINEST))
                .and_then(|share| length.checked_mul(share))
                .and_then(|offset| event.start.checked_add(offset))
                .ok()
        })
        .collect()
}

/// Includes generated curve keys and both endpoints of a hold. All properties on all
/// lines must agree on one timestamp even if only one of them has a nearby key.
fn line_times(line: &ExportLine<'_>) -> impl Iterator<Item = Rational> {
    let events = line.layers.iter().flat_map(|layer| {
        [
            (&layer.move_x, Kind::Position),
            (&layer.move_y, Kind::Position),
            (&layer.rotate, Kind::Rotation),
            (&layer.alpha, Kind::Opacity),
            (&layer.speed, Kind::Speed),
        ]
        .into_iter()
        .flat_map(|(events, kind)| events.iter().map(move |event| (event, kind)))
        .flat_map(|(event, kind)| [event.start, event.end].into_iter().chain(curve_breaks(event, kind)))
        .collect::<Vec<_>>()
    });
    let notes =
        line.notes.iter().filter(|note| !note.is_fake).flat_map(|note| {
            std::iter::once(note.beat).chain((note.kind == LineNoteKind::Hold).then_some(note.end_beat))
        });
    events.filter(|time| !time.is_negative()).chain(notes)
}

/// Turns the summed event lists of each property into linear segments covering the whole chart.
///
/// `properties[i]` holds the event lists, one per layer, whose values add up to property `i`, which is 0 where it
/// has no events. A segment in motion must end at each change of tempo.
fn sample(properties: &[Vec<&[Event]>], changes: &[TempoChange], kind: Kind) -> Segments {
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
        }
        // Official speeds are constant, so every speed change becomes pieces too, each at its own average (D821).
        breaks.extend(curve_breaks(event, kind));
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
            "{count} time(s) were rounded in 1/32 beats, normally to {TIME_DECIMALS} decimal places, with more \
             precision for nearby times; write RPE to keep them exact"
        ),
        "pgr.export.offset_rounded" => format!(
            "the offset is not an exact decimal and was rounded to {TIME_DECIMALS} digits of a second; write RPE to \
             keep it exact"
        ),
        "pgr.export.layers" => {
            format!("{count} line(s) have several event layers; official charts have one, so the values were added")
        }
        "pgr.export.easing" => format!(
            "{count} line(s) have curved events; official events are linear, so each curve became at least {PIECES} \
             linear pieces, more where it bends"
        ),
        "pgr.export.speed_tween" => format!(
            "{count} gradual speed change(s) became {PIECES} steps, each to the average speed over its part, since \
             official speed events are constant"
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
    /// The first object, if any, with a time beyond the reader's range or precision.
    unreadable: Option<Option<u64>>,
    /// Smallest gap between distinct keys sharing a six-decimal time, keyed by that time's bits.
    gaps: HashMap<u64, f64>,
    /// In a group with a zero gap, reject only collisions between keys actually written.
    written: HashMap<u64, Rational>,
}

impl Clock<'_> {
    /// Seconds × BPM / 60 × 32, which is beat × 32 when the BPM never changes.
    fn exact(&self, beat: Rational) -> Option<Rational> {
        let units = Rational::from_integer(UNITS_PER_BEAT);
        if self.tempo.changes().len() == 1 {
            beat.checked_mul(units).ok()
        } else {
            self.tempo
                .seconds_at(beat)
                .ok()
                .and_then(|seconds| seconds.checked_mul(self.bpm).ok())
                .and_then(|value| value.checked_mul(units).ok())
                .and_then(|value| value.checked_div(Rational::from_integer(60)).ok())
        }
    }

    /// Bound the rounding error across all lines. Keeping exact decimals while rounding
    /// their neighbors independently could otherwise put a later key before an earlier one.
    fn find_crowded_times(&mut self, lines: &[ExportLine<'_>]) {
        // A chart on the usual constant-BPM grid needs no working set or sort.
        let grid = i128::from(UNITS_PER_BEAT) * 10i128.pow(TIME_DECIMALS as u32);
        let times = || lines.iter().flat_map(line_times);
        if self.tempo.changes().len() == 1
            && times().all(|beat| grid % beat.denom() == 0 && beat.to_f64().abs() * UNITS_PER_BEAT as f64 <= END_TIME)
        {
            return;
        }
        let mut beats: Vec<_> = times()
            .chain(self.tempo.changes().iter().map(|change| change.beat))
            .collect();
        beats.sort_unstable();
        beats.dedup();
        let mut previous = None;
        for beat in beats {
            let Some(exact) = self.exact(beat) else {
                // Unused keys need not be encodable. Check them when actually written.
                continue;
            };
            let value = exact.to_f64();
            let key = round(value, TIME_DECIMALS).to_bits();
            if let Some((last_key, last_value)) = previous
                && key == last_key
            {
                let gap = value - last_value;
                let smallest = self.gaps.entry(key).or_insert(gap);
                *smallest = smallest.min(gap);
            }
            previous = Some((key, value));
        }
    }

    fn rounded(value: f64, rounded: f64, gap: f64) -> f64 {
        // Each neighbor can move by strictly less than half the gap. Use the fewest
        // additional digits needed so other formats can still store the resulting fractions.
        for decimals in TIME_DECIMALS + 1..=i128::MAX.ilog10() as i32 {
            let candidate = round(value, decimals);
            if (candidate - value).abs() < gap / 2.0 && round(candidate, TIME_DECIMALS) == rounded {
                return candidate;
            }
        }
        value
    }

    fn read_beat(units: f64) -> Option<Rational> {
        Rational::from_f64_decimal(units)
            .and_then(|units| units.checked_div(Rational::from_integer(UNITS_PER_BEAT)))
            .ok()
    }

    fn units(&mut self, beat: Rational) -> f64 {
        let Some(exact) = self.exact(beat) else {
            // Falling back to beat * 32 here would silently discard tempo changes.
            self.unreadable.get_or_insert(self.object);
            return 0.0;
        };
        let value = exact.to_f64();
        // Integer ticks in the normal chart range already round-trip through JSON.
        if self.gaps.is_empty() && exact.is_integer() && value.abs() <= END_TIME {
            return value;
        }
        let rounded = round(value, TIME_DECIMALS);
        let gap = self.gaps.get(&rounded.to_bits()).copied();
        if gap == Some(0.0) && *self.written.entry(value.to_bits()).or_insert(beat) != beat {
            self.unreadable.get_or_insert(self.object);
        }
        let (value, readable) = if Rational::from_f64_decimal(value).is_ok_and(|read| read == exact) {
            (value, exact.checked_div(Rational::from_integer(UNITS_PER_BEAT)).is_ok())
        } else {
            self.losses.add("pgr.export.time_rounded", self.object);
            let encoded = match gap {
                Some(0.0) => value,
                Some(gap) => Self::rounded(value, rounded, gap),
                None => rounded,
            };
            (encoded, Self::read_beat(encoded).is_some())
        };
        if !readable {
            self.unreadable.get_or_insert(self.object);
        }
        value
    }

    /// Subtract the encoded endpoints as decimals, just as the reader adds them (D385).
    fn length(&mut self, start: f64, end: Rational) -> f64 {
        let end = self.units(end);
        let length =
            Rational::from_f64_decimal(start).and_then(|start| Rational::from_f64_decimal(end)?.checked_sub(start));
        let Ok(length) = length else {
            self.unreadable.get_or_insert(self.object);
            return 0.0;
        };
        let value = length.to_f64();
        if !Rational::from_f64_decimal(value).is_ok_and(|read| read == length) {
            self.losses.add("pgr.export.time_rounded", self.object);
        }
        let value = value.max(0.0);
        let tail = Self::read_beat(start)
            .zip(Self::read_beat(value))
            .and_then(|(head, duration)| head.checked_add(duration).ok());
        if tail.is_none() {
            self.unreadable.get_or_insert(self.object);
        }
        value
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
        .map_while(|(index, segment)| {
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
            // Only the fixed end marker means "hold through the end" (D723). Moving it
            // beyond a late key would change how the last event is read.
            if start > end {
                clock.unreadable.get_or_insert(clock.object);
                return None;
            }
            let mut object = Map::new();
            object.insert("startTime".into(), json!(start));
            object.insert("endTime".into(), json!(end));
            fields(segment, &mut object);
            Some(Value::Object(object))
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
        // Preserve the file-order sum if a span is out of order or overlaps its neighbor.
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
        || extended.paint.is_some()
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

    let moves = sample(
        &[pick(|layer| &layer.move_x), pick(|layer| &layer.move_y)],
        changes,
        Kind::Position,
    );
    curved |= moves.approximated;
    let move_events = events(&moves.segments, clock, true, |segment, object| {
        object.insert("start".into(), json!(position_x(segment.from[0])));
        object.insert("end".into(), json!(position_x(segment.to[0])));
        object.insert("start2".into(), json!(position_y(segment.from[1])));
        object.insert("end2".into(), json!(position_y(segment.to[1])));
    });
    let rotates = sample(&[pick(|layer| &layer.rotate)], changes, Kind::Rotation);
    curved |= rotates.approximated;
    // Phira negates RPE angles but not official ones.
    let rotate_events = events(&rotates.segments, clock, true, |segment, object| {
        object.insert("start".into(), json!(round(0.0 - segment.from[0], VALUE_DECIMALS)));
        object.insert("end".into(), json!(round(0.0 - segment.to[0], VALUE_DECIMALS)));
    });
    let alphas = sample(&[pick(|layer| &layer.alpha)], changes, Kind::Opacity);
    curved |= alphas.approximated;
    let alpha_events = events(&alphas.segments, clock, true, |segment, object| {
        object.insert("start".into(), json!(round(segment.from[0] / 255.0, VALUE_DECIMALS)));
        object.insert("end".into(), json!(round(segment.to[0] / 255.0, VALUE_DECIMALS)));
    });
    if curved {
        clock.losses.add("pgr.export.easing", Some(line.id.0));
    }

    let segments = sample(&[pick(|layer| &layer.speed)], changes, Kind::Speed).segments;
    for layer in prepared.layers.iter() {
        for _ in layer.speed.iter().filter(|event| event.from != event.to) {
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
            clock.length(time, note.end_beat)
        } else {
            0.0
        };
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
        gaps: HashMap::new(),
        written: HashMap::new(),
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
    clock.find_crowded_times(&prepared);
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
            "a time{at} exceeds the range or precision of an official chart"
        )));
    }
    let offset = offset(chart.timing.offset, &mut clock.losses);
    let mut root = json!({
        "formatVersion": 3,
        "offset": offset,
        "numOfNotes": total,
        "judgeLineList": lines,
    });
    // Phigros 4.0 noise areas, such as those that stand for converted mines (D830).
    let areas = urg_urc::noise::areas(chart);
    if !areas.is_empty() {
        root[urg_urc::noise::LIST_KEY] = Value::Array(urg_urc::noise::official_list(
            &areas,
            playfield.canvas_width,
            playfield.canvas_height,
            chart.timing.offset.to_f64(),
        ));
    }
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
        assert!(
            rotates.len() > PIECES as usize,
            "at least sixteen pieces and the hold after them"
        );
        // Halfway through, sine out has turned sin(45°) of the way; official angles are not negated.
        let (_, _, value, _) = rotates
            .iter()
            .find(|span| span.0 == 64.0)
            .expect("a piece starts halfway");
        assert!((value + 90.0 * std::f64::consts::FRAC_1_SQRT_2).abs() < 1e-9, "{value}");
    }

    #[test]
    fn a_steep_curve_is_cut_finer_where_it_bends_and_stays_within_a_tenth_of_a_degree() {
        let layer = EventLayer {
            rotate: vec![event(0, 4, 0.0, 360.0, EasingCurve::ExpoIn)],
            ..EventLayer::default()
        };
        let (written, _) = write(&chart(vec![line(vec![layer], Vec::new())]));
        let rotates = spans(&written["judgeLineList"][0], "judgeLineRotateEvents", "start");
        let curve = |time: f64| {
            -360.0
                * Easing {
                    curve: EasingCurve::ExpoIn,
                    ..Easing::LINEAR
                }
                .apply(time / 128.0)
        };
        let mut first_half = 0;
        for &(start, end, from, to) in rotates.iter().filter(|span| span.1 <= 128.0) {
            first_half += usize::from(end <= 64.0);
            // The middle of each piece is where a straight line strays furthest from a curve this smooth. Expo in
            // jumps by a thousandth of its change at its very start, which only the finest piece can hold.
            let middle = f64::midpoint(start, end);
            #[expect(clippy::cast_precision_loss, reason = "a small constant")]
            let finest = end - start <= 128.0 / FINEST as f64 + 1e-9;
            assert!(
                finest || (f64::midpoint(from, to) - curve(middle)).abs() <= 0.1 + 1e-6,
                "{start}..{end}"
            );
        }
        let pieces = rotates.iter().filter(|span| span.1 <= 128.0).count();
        assert!(
            pieces > 2 * first_half,
            "most pieces are where the curve bends: {first_half} of {pieces}"
        );
    }

    #[test]
    fn gradual_speed_becomes_steps_at_their_averages_and_note_heights_follow_it() {
        let layer = EventLayer {
            speed: vec![event(0, 2, 0.0, 9.0, EasingCurve::Linear)],
            ..EventLayer::default()
        };
        let notes = vec![note(LineNoteKind::Tap, 2, 2), note(LineNoteKind::Hold, 4, 5)];
        let (written, codes) = write(&chart(vec![line(vec![layer], notes)]));
        assert_eq!(codes, ["pgr.export.speed_tween"]);
        let line = &written["judgeLineList"][0];
        // Sixteen steps, each at the average of its sixteenth of the change (D821).
        let mut expected: Vec<_> = (0..16)
            .map(|piece| {
                let speed = f64::from(2 * piece + 1) / 16.0;
                (f64::from(piece) * 4.0, f64::from(piece + 1) * 4.0, speed, speed)
            })
            .collect();
        expected.push((64.0, END_TIME, 2.0, 2.0));
        assert_eq!(spans(line, "speedEvents", "value"), expected);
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
    fn nearby_keys_keep_their_order_across_tracks_notes_and_hold_ends() {
        let first = Rational::new(1, 100_000_000).unwrap();
        let second = Rational::new(1, 90_000_000).unwrap();
        let steps = || {
            [(beat(0), 4.5), (first, 9.0), (second, 13.5)]
                .map(|(at, value)| Event {
                    start: at,
                    end: at,
                    ..event(0, 0, value, value, EasingCurve::Linear)
                })
                .to_vec()
        };
        let layer = EventLayer {
            move_x: steps(),
            move_y: steps(),
            rotate: steps(),
            alpha: steps(),
            speed: steps(),
        };
        let hold = LineNote {
            beat: first,
            end_beat: second,
            ..note(LineNoteKind::Hold, 0, 0)
        };
        let tap = LineNote {
            beat: second,
            end_beat: second,
            ..note(LineNoteKind::Tap, 0, 0)
        };
        let below = LineNote {
            side: LineSide::Below,
            ..tap.clone()
        };
        let chart = chart(vec![line(Vec::new(), vec![below]), line(vec![layer], vec![tap, hold])]);
        let (bytes, diagnostics) = write_chart(&chart).unwrap();
        assert_eq!(diagnostics.len(), 1);
        assert_eq!(diagnostics[0].code, "pgr.export.time_rounded");
        let read = Pgr.import(&bytes).unwrap();
        assert!(read.diagnostics.is_empty(), "{:?}", read.diagnostics);
        let written: Value = serde_json::from_slice(&bytes).unwrap();
        let lines = &written["judgeLineList"];
        let time = lines[0]["notesBelow"][0]["time"].as_f64().unwrap();
        assert_eq!(time, 3.6e-7);
        let line = &lines[1];
        assert_eq!(line["notesAbove"][0]["time"], 3.2e-7);
        assert_eq!(line["notesAbove"][1]["time"], time);
        for key in [
            "speedEvents",
            "judgeLineMoveEvents",
            "judgeLineRotateEvents",
            "judgeLineDisappearEvents",
        ] {
            let events = line[key].as_array().unwrap();
            assert_eq!(events.len(), 3);
            assert_eq!(events[0]["endTime"], 3.2e-7);
            assert_eq!(events[1]["startTime"], 3.2e-7);
            assert_eq!(events[1]["endTime"], time);
            assert_eq!(events[2]["startTime"], time);
        }
        let floor = round(
            (3.2e-7 + 2.0 * (time - 3.2e-7)) * SECONDS_PER_UNIT_BPM / 120.0,
            VALUE_DECIMALS,
        );
        assert_eq!(line["notesAbove"][1]["floorPosition"], floor);
        assert_eq!(line["speedEvents"][2]["floorPosition"], floor);
        let lines = &read.document.charts[0].lines.as_ref().unwrap().lines;
        assert_eq!(lines[1].layers[0].speed.len(), 3);
        assert_eq!(lines[1].notes[0].beat, first);
        assert_eq!(lines[1].notes[0].end_beat, lines[1].notes[1].beat);
        assert_eq!(lines[0].notes[0].beat, lines[1].notes[1].beat);
        assert_eq!(write_chart(&read.document.charts[0]).unwrap().0, bytes);
    }

    #[test]
    fn rounding_up_cannot_overtake_an_exact_key_on_another_line() {
        let at = |beat| LineNote {
            beat,
            end_beat: beat,
            ..note(LineNoteKind::Tap, 0, 0)
        };
        let chart = chart(vec![
            line(Vec::new(), vec![at(Rational::new(1, 50_000_001).unwrap())]),
            line(Vec::new(), vec![at(Rational::new(1, 50_000_000).unwrap())]),
            line(Vec::new(), vec![at(Rational::new(1, 3).unwrap())]),
        ]);
        let (written, codes) = write(&chart);
        assert_eq!(codes, ["pgr.export.time_rounded"]);
        let time = |i: usize| written["judgeLineList"][i]["notesAbove"][0]["time"].as_f64().unwrap();
        assert!(time(0) < time(1), "{} vs {}", time(0), time(1));
        assert_eq!(time(1), 6.4e-7);
        assert_eq!(time(2), 10.666667);
    }

    #[test]
    fn triplet_hold_ends_at_the_simultaneous_tap_after_rounding() {
        let first = Rational::new(1, 3).unwrap();
        let second = Rational::new(2, 3).unwrap();
        let hold = LineNote {
            beat: first,
            end_beat: second,
            ..note(LineNoteKind::Hold, 0, 0)
        };
        let tap = LineNote {
            beat: second,
            end_beat: second,
            ..note(LineNoteKind::Tap, 0, 0)
        };
        let (bytes, diagnostics) = write_chart(&chart(vec![line(Vec::new(), vec![hold, tap])])).unwrap();
        assert_eq!(diagnostics.len(), 1);
        assert_eq!(diagnostics[0].code, "pgr.export.time_rounded");
        let written: Value = serde_json::from_slice(&bytes).unwrap();
        let notes = &written["judgeLineList"][0]["notesAbove"];
        assert_eq!(notes[0]["time"], 10.666667);
        assert_eq!(notes[0]["holdTime"], 10.666666);
        assert_eq!(notes[1]["time"], 21.333333);
        let read = Pgr.import(&bytes).unwrap();
        let notes = &read.document.charts[0].lines.as_ref().unwrap().lines[0].notes;
        assert_eq!(notes[0].end_beat, notes[1].beat);
        assert_eq!(write_chart(&read.document.charts[0]).unwrap().0, bytes);
    }

    fn doubled_tempo() -> TempoMap {
        TempoMap::new(vec![
            TempoChange {
                beat: beat(0),
                bpm: beat(120),
            },
            TempoChange {
                beat: beat(1),
                bpm: beat(240),
            },
        ])
        .unwrap()
    }

    #[test]
    fn generated_curve_keys_share_the_note_clock_after_a_tempo_change() {
        let layer = EventLayer {
            rotate: vec![Event {
                end: Rational::new(2_500_001, 2_500_000).unwrap(),
                ..event(1, 2, 0.0, 90.0, EasingCurve::SineOut)
            }],
            ..EventLayer::default()
        };
        let at = Rational::new(41_000_001, 41_000_000).unwrap();
        let tap = LineNote {
            beat: at,
            end_beat: at,
            ..note(LineNoteKind::Tap, 0, 0)
        };
        let mut chart = chart(vec![line(vec![layer], vec![tap])]);
        chart.timing.tempo = doubled_tempo();
        let (written, _) = write(&chart);
        let line = &written["judgeLineList"][0];
        let first = line["judgeLineRotateEvents"][1]["endTime"].as_f64().unwrap();
        let tap = line["notesAbove"][0]["time"].as_f64().unwrap();
        assert_eq!(first, 32.000_000_4);
        assert!(32.0 < tap && tap < first, "{tap}");
    }

    #[test]
    fn unrepresentable_tempo_times_cannot_fall_back_to_the_wrong_bpm() {
        // With the faster tempo the two times should be about 40 and 41.6. Treating the
        // unrepresentable one as a first-tempo beat would instead write 48 before 41.6.
        let at = Rational::new(15 * 10i128.pow(37) + 1, 10i128.pow(38)).unwrap();
        let taps = [at, Rational::new(8, 5).unwrap()].map(|at| LineNote {
            beat: at,
            end_beat: at,
            ..note(LineNoteKind::Tap, 0, 0)
        });
        let mut chart = chart(vec![line(Vec::new(), taps.to_vec())]);
        chart.timing.tempo = doubled_tempo();
        assert!(chart.timing.tempo.seconds_at(at).is_err());
        assert!(matches!(write_chart(&chart), Err(FormatError::Overflow(_))));
    }

    #[test]
    fn distinct_keys_that_share_one_float_are_refused() {
        let close = Rational::new(10i128.pow(18) + 1, 10i128.pow(18)).unwrap();
        let taps = [beat(1), close].map(|at| LineNote {
            beat: at,
            end_beat: at,
            ..note(LineNoteKind::Tap, 0, 0)
        });
        let chart = chart(vec![line(Vec::new(), taps.to_vec())]);
        assert!(matches!(write_chart(&chart), Err(FormatError::Overflow(_))));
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
    fn last_key_can_start_at_the_end_marker_but_not_beyond_it() {
        let limit = END_TIME as i64 / UNITS_PER_BEAT;
        let at = |last| {
            let steps = vec![
                event(-limit, -limit, 4.5, 4.5, EasingCurve::Linear),
                event(last, last, 9.0, 9.0, EasingCurve::Linear),
            ];
            let layer = EventLayer {
                rotate: steps.clone(),
                speed: steps,
                ..EventLayer::default()
            };
            chart(vec![line(vec![layer], Vec::new())])
        };
        let (bytes, diagnostics) = write_chart(&at(limit)).unwrap();
        assert!(diagnostics.is_empty());
        let written: Value = serde_json::from_slice(&bytes).unwrap();
        let line = &written["judgeLineList"][0];
        for (key, start) in [("judgeLineRotateEvents", START_TIME), ("speedEvents", 0.0)] {
            assert_eq!(line[key][0]["startTime"], start);
            assert_eq!(line[key][0]["endTime"], END_TIME);
            assert_eq!(line[key][1]["startTime"], END_TIME);
            assert_eq!(line[key][1]["endTime"], END_TIME);
        }
        let read = Pgr.import(&bytes).unwrap();
        assert!(read.diagnostics.is_empty());
        let layer = &read.document.charts[0].lines.as_ref().unwrap().lines[0].layers[0];
        assert_eq!(layer.rotate[1].start, beat(limit));
        assert_eq!(layer.speed[1].start, beat(limit));
        assert!(matches!(write_chart(&at(limit + 1)), Err(FormatError::Overflow(_))));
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
