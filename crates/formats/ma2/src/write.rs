//! Writing a ring playfield as MA2 text.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::ops::Range;

use serde_json::{Map, Value};
use urg_core::{Diagnostic, Location, Rational, Span, TempoMap};
use urg_urc::geometry::slide_path;
use urg_urc::ring::{
    Key, NoteModifiers, PathStep, RingNote, RingNoteKind, SlideDuration, SlideHead, SlideSegment, SlideShape,
    SlideTrack, TapStyle, TouchArea, TouchGroup,
};
use urg_urc::{Chart, Document, ExportOptions, ExportOutput, FormatError};

use crate::{BEATS_PER_BAR, DEFAULT_RESOLUTION, FORMAT_ID, MAX_RESOLUTION, Shape, WRITE_VERSION};

/// The order of lines that share a tick: notes and slide heads, then slides, then their connections.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Order {
    Note,
    Slide,
    Connection,
}

struct Writer<'a> {
    chart: &'a Chart,
    tempo: &'a TempoMap,
    resolution: i128,
    diagnostics: Vec<Diagnostic>,
    rounded: usize,
    lines: Vec<(i128, Order, String)>,
    /// How many slide parts end at each tick and key, for finding connections a reader cannot place.
    ends: BTreeMap<(i128, u8), usize>,
    /// The tick, start key and note of each connection record.
    connections: Vec<(i128, u8, u64)>,
}

fn overflow(error: impl std::fmt::Display) -> FormatError {
    FormatError::Overflow(error.to_string())
}

/// Match Reader::count on each field, not the sum of several fields or the time a note ends.
fn count(field: &str, value: i128) -> Result<u32, FormatError> {
    u32::try_from(value).map_err(|_| overflow(format!("MA2 {field} {value} is outside 0..={}", u32::MAX)))
}

fn elapsed(field: &str, first: i128, last: i128) -> Result<u32, FormatError> {
    let ticks = last
        .checked_sub(first)
        .ok_or_else(|| overflow(format!("MA2 {field} cannot be negative")))?;
    count(field, ticks)
}

/// Round value × units / divisor with ties up. Both scales (ticks per bar and thousandths of a BPM)
/// are small, but the exact input fraction may already use all 128 bits.
fn rounded_units(value: Rational, units: i128, divisor: i128) -> Result<(i128, bool), FormatError> {
    let scale = Rational::new(units, divisor).map_err(overflow)?;
    if let Ok(scaled) = value.checked_mul(scale) {
        if scaled.is_integer() {
            return Ok((scaled.numer(), true));
        }
        return Ok((scaled.floor() + i128::from(scaled.fract() >= Rational::HALF), false));
    }

    // The product need not fit for the rounded answer to fit. Separate the whole units and compare
    // the remaining fraction directly with each half-step, using Rational's overflow-safe ordering.
    let whole = value.floor().checked_mul(units).ok_or_else(|| overflow(value))?;
    let carry = whole.rem_euclid(divisor);
    let fraction = value.fract();
    let (mut low, mut high) = (0, units);
    while low < high {
        let mid = (low + high) / 2;
        let cutoff = Rational::new((2 * mid + 1) * divisor - 2 * carry, 2 * units).map_err(overflow)?;
        if fraction < cutoff {
            high = mid;
        } else {
            low = mid + 1;
        }
    }
    let rounded = whole
        .div_euclid(divisor)
        .checked_add(low)
        .ok_or_else(|| overflow(value))?;
    Ok((rounded, false))
}

/// Writes a number with exactly three decimals, as MA2 writes BPM, and whether that was exact.
fn three_decimals(value: Rational) -> Result<(String, bool), FormatError> {
    let (thousandths, exact) = rounded_units(value, 1000, 1)
        .map_err(|_| overflow(format!("MA2 BPM {value} cannot be written with three decimals")))?;
    if thousandths == 0 {
        return Err(overflow(format!("MA2 BPM {value} rounds to 0.000")));
    }
    let text = format!("{}.{:03}", thousandths / 1000, thousandths % 1000);
    Ok((text, exact))
}

fn version_at_least(version: &str, wanted: &str) -> bool {
    let parts = |text: &str| -> Vec<u32> { text.split('.').map(|part| part.parse().unwrap_or(0)).collect() };
    parts(version) >= parts(wanted)
}

fn fields(data: Option<&Map<String, Value>>, key: &str) -> Option<Vec<String>> {
    data?.get(key)?.as_array().map(|values| {
        values
            .iter()
            .map(|value| value.as_str().unwrap_or_default().to_owned())
            .collect()
    })
}

impl Writer<'_> {
    fn warn(&mut self, code: &str, message: impl Into<String>, object: Option<u64>) {
        let mut diagnostic = Diagnostic::warning(code, message);
        if let Some(object) = object {
            diagnostic = diagnostic.at(Location::Object {
                chart: self.chart.id.clone(),
                object,
            });
        }
        self.diagnostics.push(diagnostic);
    }

    /// The tick of a beat, rounded to the nearest tick when it falls between two.
    fn tick(&mut self, beat: Rational) -> Result<i128, FormatError> {
        let (tick, exact) = rounded_units(beat, self.resolution, BEATS_PER_BAR)?;
        self.rounded += usize::from(!exact);
        Ok(tick)
    }

    /// The beat a span starting at `start` ends on.
    fn end(&self, span: &Span, start: Rational) -> Result<Rational, FormatError> {
        span.end_beat(start, self.tempo).map_err(overflow)
    }

    fn place(&self, tick: i128) -> Result<String, FormatError> {
        // Both fields are independent u32 counts. If normalizing the tick would overflow the bar,
        // keep the last readable bar and carry the rest in its tick field (D775).
        let max_bar = i128::from(u32::MAX);
        let last = max_bar * self.resolution + max_bar;
        if !(0..=last).contains(&tick) {
            return Err(overflow(format!("MA2 position {tick} ticks is outside 0..={last}")));
        }
        let bar = (tick / self.resolution).min(max_bar);
        Ok(format!("{bar}\t{}", tick - bar * self.resolution))
    }

    fn push(&mut self, tick: i128, order: Order, line: String) {
        self.lines.push((tick, order, line));
    }

    fn prefix(&mut self, modifiers: NoteModifiers, object: u64) -> &'static str {
        if modifiers.is_mine {
            self.warn(
                "ma2.export.mine",
                "MA2 has no mine notes; the note is written as an ordinary note",
                Some(object),
            );
        }
        match (modifiers.is_break, modifiers.is_ex) {
            (false, false) => "NM",
            (true, false) => "BR",
            (false, true) => "EX",
            (true, true) => "BX",
        }
    }

    fn touch(area: TouchArea) -> (u8, char) {
        let group = match area.group() {
            TouchGroup::A => 'A',
            TouchGroup::B => 'B',
            TouchGroup::C => return (0, 'C'),
            TouchGroup::D => 'D',
            TouchGroup::E => 'E',
        };
        (area.index() - 1, group)
    }

    fn size(note: &RingNote) -> String {
        note.extensions
            .object(FORMAT_ID)
            .and_then(|data| data.get("size"))
            .and_then(Value::as_str)
            .unwrap_or("M1")
            .to_owned()
    }

    fn note(&mut self, note: &RingNote) -> Result<(), FormatError> {
        if note.beat.is_negative() {
            self.warn(
                "ma2.export.negative_beat",
                "skipped a note before beat 0",
                Some(note.id.0),
            );
            return Ok(());
        }
        let tick = self.tick(note.beat)?;
        let id = note.id.0;
        match &note.kind {
            RingNoteKind::Tap { key, style } => {
                let prefix = self.prefix(note.modifiers, id);
                let name = match style {
                    TapStyle::Ring => "TAP",
                    TapStyle::Star => "STR",
                    TapStyle::RotatingStar => {
                        self.warn(
                            "ma2.export.rotating_star",
                            "MA2 has no rotating star; the note is written as a star",
                            Some(id),
                        );
                        "STR"
                    }
                };
                self.push(
                    tick,
                    Order::Note,
                    format!("{prefix}{name}\t{}\t{}", self.place(tick)?, key.number() - 1),
                );
            }
            RingNoteKind::Hold { key, duration } => {
                let prefix = self.prefix(note.modifiers, id);
                let length = self.length(duration, note.beat, tick)?;
                self.push(
                    tick,
                    Order::Note,
                    format!("{prefix}HLD\t{}\t{}\t{length}", self.place(tick)?, key.number() - 1),
                );
            }
            RingNoteKind::Touch { area, firework } => {
                let prefix = self.prefix(note.modifiers, id);
                let (key, group) = Self::touch(*area);
                let size = Self::size(note);
                self.push(
                    tick,
                    Order::Note,
                    format!(
                        "{prefix}TTP\t{}\t{key}\t{group}\t{}\t{size}",
                        self.place(tick)?,
                        u8::from(*firework)
                    ),
                );
            }
            RingNoteKind::TouchHold {
                area,
                duration,
                firework,
            } => {
                let prefix = self.prefix(note.modifiers, id);
                let (key, group) = Self::touch(*area);
                let length = self.length(duration, note.beat, tick)?;
                let size = Self::size(note);
                self.push(
                    tick,
                    Order::Note,
                    format!(
                        "{prefix}THO\t{}\t{key}\t{length}\t{group}\t{}\t{size}",
                        self.place(tick)?,
                        u8::from(*firework)
                    ),
                );
            }
            RingNoteKind::Slide { key, head, tracks } => {
                match head {
                    SlideHead::Star => {
                        let prefix = self.prefix(note.modifiers, id);
                        self.push(
                            tick,
                            Order::Note,
                            format!("{prefix}STR\t{}\t{}", self.place(tick)?, key.number() - 1),
                        );
                    }
                    SlideHead::Tap => {
                        let prefix = self.prefix(note.modifiers, id);
                        self.push(
                            tick,
                            Order::Note,
                            format!("{prefix}TAP\t{}\t{}", self.place(tick)?, key.number() - 1),
                        );
                    }
                    SlideHead::Hidden { fade_in } => {
                        if !fade_in {
                            self.warn(
                                "ma2.export.hidden_head",
                                "MA2 always fades in a slide without a head; the slide is written that way",
                                Some(id),
                            );
                        }
                    }
                }
                for track in tracks {
                    self.track(note, *key, track, tick)?;
                }
            }
            RingNoteKind::Raw { format, .. } => {
                self.warn(
                    "ma2.export.raw",
                    format!("skipped a note kept as raw `{format}` text, which MA2 cannot hold"),
                    Some(id),
                );
            }
        }
        Ok(())
    }

    /// The length in ticks of a span that starts at `start`.
    fn length(&mut self, span: &Span, start: Rational, first: i128) -> Result<u32, FormatError> {
        let end = self.end(span, start)?;
        elapsed("hold length", first, self.tick(end)?)
    }

    fn track(&mut self, note: &RingNote, start: Key, track: &SlideTrack, first: i128) -> Result<(), FormatError> {
        let id = note.id.0;
        if track.modifiers.is_ex {
            self.warn(
                "ma2.export.ex_slide",
                "MA2 has no EX slides; the slide is written without EX",
                Some(id),
            );
        }
        if track.modifiers.is_mine {
            self.warn(
                "ma2.export.mine",
                "MA2 has no mine notes; the slide is written as an ordinary slide",
                Some(id),
            );
        }
        if track.segments.is_empty() {
            self.warn(
                "ma2.export.empty_slide",
                "skipped a slide path with no segments",
                Some(id),
            );
            return Ok(());
        }

        let wait_end = self.end(&track.wait, note.beat)?;
        let moving = self.tick(wait_end)?;
        let mut wait = elapsed("slide wait", first, moving)?;
        let spans = match &track.duration {
            SlideDuration::Total(span) => std::slice::from_ref(span),
            SlideDuration::PerSegment(spans) => spans.as_slice(),
        };
        // Match timing to the original path. Expanding a bend or Slide Code must not retime its neighbors.
        // As in slide_sections, use the whole duration if the number of spans does not match the path.
        let individual = spans.len() == track.segments.len();
        let mut lengths = Vec::with_capacity(track.segments.len());
        let mut beat = wait_end;
        let mut tick = moving;
        let mut segments: Vec<SlideSegment> = Vec::with_capacity(track.segments.len());
        let mut split = false;
        let mut coded = false;
        let mut from = start;
        for (index, segment) in track.segments.iter().enumerate() {
            let begin = segments.len();
            match (&segment.shape, Shape::of(from, segment), segment.via) {
                (SlideShape::ViaKey, None, Some(via)) => {
                    split = true;
                    segments.push(SlideSegment {
                        shape: SlideShape::Straight,
                        end: via,
                        via: None,
                    });
                    segments.push(SlideSegment {
                        shape: SlideShape::Straight,
                        end: segment.end,
                        via: None,
                    });
                }
                (SlideShape::Code { steps }, _, _) => {
                    coded = true;
                    segments.extend(Self::code_segments(from, steps, segment.end));
                }
                _ => segments.push(segment.clone()),
            }
            if individual {
                let end = self.end(&spans[index], beat)?;
                tick = self.share(from, &segments[begin..], beat..end, tick, &mut lengths)?;
                beat = end;
            }
            from = segment.end;
        }
        if coded {
            self.warn(
                "ma2.export.slide_code",
                "MA2 has no Slide Code; the path is written as straight segments through its A nodes",
                Some(id),
            );
        }
        if split {
            self.warn(
                "ma2.export.bend",
                "MA2 bends a slide only two keys from its start; the slide is written as straight segments",
                Some(id),
            );
        }

        if !individual {
            let end = spans.iter().try_fold(wait_end, |beat, span| self.end(span, beat))?;
            self.share(start, &segments, wait_end..end, moving, &mut lengths)?;
        }
        let sections = if individual { spans.len() } else { 1 };
        if segments.len() > sections {
            self.warn(
                "ma2.export.split_duration",
                "MA2 times each part of a chained slide; shared durations are split by path length in seconds",
                Some(id),
            );
        }

        let prefix = if track.modifiers.is_break { "BR" } else { "NM" };
        let mut tick = first;
        let mut from = start;
        for (index, (segment, length)) in segments.iter().zip(lengths).enumerate() {
            let length = count("slide length", length)?;
            let shape = Shape::of(from, segment).unwrap_or(Shape::Straight);
            let (prefix, order) = if index == 0 {
                (prefix, Order::Slide)
            } else {
                ("CN", Order::Connection)
            };
            let line = format!(
                "{prefix}{}\t{}\t{}\t{wait}\t{length}\t{}",
                shape.code(),
                self.place(tick)?,
                from.number() - 1,
                segment.end.number() - 1,
            );
            self.push(tick, order, line);
            if index > 0 {
                self.connections.push((tick, from.number(), id));
            }
            tick += i128::from(wait) + i128::from(length);
            *self.ends.entry((tick, segment.end.number())).or_default() += 1;
            wait = 0;
            from = segment.end;
        }
        Ok(())
    }

    /// Straight segments through the `A` nodes of a Slide Code path, which are keys, ending at `end`. A path that
    /// comes back to where it started without passing another key becomes a full circle.
    fn code_segments(start: Key, steps: &[PathStep], end: Key) -> Vec<SlideSegment> {
        let straight = |end| SlideSegment {
            shape: SlideShape::Straight,
            end,
            via: None,
        };
        let mut segments = Vec::new();
        let mut corner = start;
        for step in steps {
            if let PathStep::Node { area } = step
                && area.group() == TouchGroup::A
                && let Ok(key) = Key::new(area.index())
                && key != corner
            {
                segments.push(straight(key));
                corner = key;
            }
        }
        if corner != end {
            segments.push(straight(end));
        } else if segments.is_empty() {
            segments.push(SlideSegment {
                shape: SlideShape::Arc { clockwise: true },
                end,
                via: None,
            });
        }
        segments
    }

    /// Append one timed section and return its exact rounded end tick, even when some parts round to zero.
    fn share(
        &mut self,
        start: Key,
        segments: &[SlideSegment],
        beats: Range<Rational>,
        first: i128,
        lengths: &mut Vec<i128>,
    ) -> Result<i128, FormatError> {
        let last = self.tick(beats.end)?;
        if last < first {
            return Err(overflow("MA2 cannot store a negative slide duration"));
        }
        if segments.len() <= 1 || last == first {
            lengths.extend(std::iter::repeat_n(last - first, segments.len()));
            return Ok(last);
        }

        // Motion is uniform in seconds. Even at constant BPM, rounding before interpolation can
        // shift a joint by a tick, so map each joint independently and only then take differences.
        let begin = self.tempo.seconds_at(beats.start).map_err(overflow)?;
        let end = self.tempo.seconds_at(beats.end).map_err(overflow)?;
        let duration = end.checked_sub(begin).map_err(overflow)?;
        let mut from = start;
        let weights: Vec<f64> = segments
            .iter()
            .map(|segment| {
                let length = slide_path(from, std::slice::from_ref(segment)).length();
                from = segment.end;
                length
            })
            .collect();
        let sum: f64 = weights.iter().sum();
        // Rotating an equal-length chord can change its last few bits. Use exact fractions for these
        // paths (including a stationary chain) so even thirds can land exactly on a tempo change.
        let equal = sum == 0.0
            || !sum.is_finite()
            || weights
                .iter()
                .all(|length| (length - weights[0]).abs() <= 32.0 * f64::EPSILON * weights[0]);
        let mut covered = 0.0;
        let mut previous = first;
        for (index, weight) in weights[..weights.len() - 1].iter().enumerate() {
            covered += weight;
            let fraction = if equal {
                Rational::new((index + 1) as i128, weights.len() as i128)
            } else {
                Rational::from_f64_decimal(covered / sum)
            }
            .map_err(overflow)?;
            let offset = duration.checked_mul(fraction).map_err(overflow)?;
            let at = begin.checked_add(offset).map_err(overflow)?;
            let beat = self.tempo.beat_at(at).map_err(overflow)?;
            let reached = self.tick(beat)?.clamp(previous, last);
            lengths.push(reached - previous);
            previous = reached;
        }
        lengths.push(last - previous);
        Ok(last)
    }
}

/// The BPM that lasts longest up to `end`, as `BPM_DEF` reports.
fn main_bpm(tempo: &TempoMap, end: Rational) -> Rational {
    let changes = tempo.changes();
    let mut spans: BTreeMap<Rational, Rational> = BTreeMap::new();
    for (index, change) in changes.iter().enumerate() {
        let until = changes.get(index + 1).map_or(end, |next| next.beat).max(change.beat);
        let span = until.checked_sub(change.beat).unwrap_or(Rational::ZERO);
        let entry = spans.entry(change.bpm).or_insert(Rational::ZERO);
        *entry = entry.checked_add(span).unwrap_or(*entry);
    }
    let first = changes[0].bpm;
    let longest = spans.values().copied().max().unwrap_or(Rational::ZERO);
    if longest.is_zero() {
        return first;
    }
    // The first BPM wins a tie, then the earliest.
    if spans.get(&first) == Some(&longest) {
        return first;
    }
    changes
        .iter()
        .map(|change| change.bpm)
        .find(|bpm| spans.get(bpm) == Some(&longest))
        .unwrap_or(first)
}

pub(crate) fn write(document: &Document, options: &ExportOptions) -> Result<ExportOutput, FormatError> {
    let chart = match &options.chart {
        Some(id) => document
            .chart(id)
            .ok_or_else(|| FormatError::UnknownChart(id.clone()))?,
        None => document
            .charts
            .iter()
            .find(|chart| chart.ring.is_some())
            .ok_or_else(|| FormatError::NothingToExport("no chart has a ring playfield; convert it first".into()))?,
    };
    let Some(ring) = &chart.ring else {
        return Err(FormatError::NothingToExport(format!(
            "chart `{}` has no ring playfield",
            chart.id
        )));
    };
    let data = chart.extensions.object(FORMAT_ID);
    let resolution = data
        .and_then(|data| data.get("resolution"))
        .and_then(Value::as_u64)
        .map(i128::from)
        .filter(|value| (1..=MAX_RESOLUTION).contains(value))
        .unwrap_or(DEFAULT_RESOLUTION);
    let mut writer = Writer {
        chart,
        tempo: &chart.timing.tempo,
        resolution,
        diagnostics: Vec::new(),
        rounded: 0,
        lines: Vec::new(),
        ends: BTreeMap::new(),
        connections: Vec::new(),
    };
    if !chart.timing.offset.is_zero() {
        writer.warn(
            "ma2.export.offset",
            format!(
                "MA2 has no audio offset; the {}-second offset is not written",
                chart.timing.offset
            ),
            None,
        );
    }
    if !ring.speed_changes.is_empty() {
        writer.warn(
            "ma2.export.speed_changes",
            format!("MA2 has no speed changes; {} are not written", ring.speed_changes.len()),
            None,
        );
    }

    let mut notes: Vec<&RingNote> = ring.notes.iter().collect();
    notes.sort_by_key(|note| note.beat);
    let mut end = Rational::ZERO;
    for note in &notes {
        writer.note(note)?;
        end = end.max(note.beat);
    }
    let mut ambiguous: Vec<u64> = std::mem::take(&mut writer.connections)
        .into_iter()
        .filter(|(tick, key, _)| writer.ends.get(&(*tick, *key)).is_some_and(|count| *count > 1))
        .map(|(.., id)| id)
        .collect();
    ambiguous.dedup();
    for id in ambiguous {
        writer.warn(
            "ma2.export.ambiguous_connection",
            "another slide part ends on the key and tick where this chained slide continues, so a reader may join \
             the next part to the wrong slide",
            Some(id),
        );
    }
    let mut lines = std::mem::take(&mut writer.lines);
    lines.sort_by_key(|(tick, order, _)| (*tick, *order));

    let tempo = &chart.timing.tempo;
    let mut text = String::new();
    let version = fields(data, "version").unwrap_or_default();
    let first_version = version.first().cloned().unwrap_or_else(|| "0.00.00".into());
    let record_version = version
        .get(1)
        .filter(|kept| version_at_least(kept, WRITE_VERSION))
        .cloned()
        .unwrap_or_else(|| WRITE_VERSION.into());
    let _ = writeln!(text, "VERSION\t{first_version}\t{record_version}");
    let fes = data.and_then(|data| data.get("fesMode")).and_then(Value::as_bool) == Some(true);
    let _ = writeln!(text, "FES_MODE\t{}", u8::from(fes));
    let bpms: Vec<Rational> = tempo.changes().iter().map(|change| change.bpm).collect();
    let decimal = |bpm: Rational| three_decimals(bpm).map(|(text, _)| text);
    let max = bpms.iter().copied().max().unwrap_or(Rational::ONE);
    let min = bpms.iter().copied().min().unwrap_or(Rational::ONE);
    let _ = writeln!(
        text,
        "BPM_DEF\t{}\t{}\t{}\t{}",
        decimal(bpms[0])?,
        decimal(main_bpm(tempo, end))?,
        decimal(max)?,
        decimal(min)?
    );
    let meter = fields(data, "meterDefault").unwrap_or_else(|| vec!["4".into(), "4".into()]);
    let _ = writeln!(text, "MET_DEF\t{}", meter.join("\t"));
    let _ = writeln!(text, "RESOLUTION\t{resolution}");
    let clock = fields(data, "clock").unwrap_or_else(|| vec![resolution.to_string()]);
    let _ = writeln!(text, "CLK_DEF\t{}", clock.join("\t"));
    let code = fields(data, "compatibleCode").unwrap_or_else(|| vec!["MA2".into()]);
    let _ = writeln!(text, "COMPATIBLE_CODE\t{}", code.join("\t"));
    text.push('\n');

    let mut inexact = 0;
    for change in tempo.changes() {
        let tick = writer.tick(change.beat)?;
        let (bpm, exact) = three_decimals(change.bpm)?;
        if !exact {
            inexact += 1;
        }
        let _ = writeln!(text, "BPM\t{}\t{bpm}", writer.place(tick)?);
    }
    if inexact > 0 {
        writer.warn(
            "ma2.export.bpm_rounded",
            format!("MA2 writes BPM with three decimals; {inexact} BPM values were rounded"),
            None,
        );
    }
    let mut wrote_meter = false;
    for (beat, numerator, denominator) in meters_of(chart, data) {
        // MA2 has no time before bar 0, and a part of 0 does not read back.
        if beat.is_negative() || numerator == 0 || denominator == 0 {
            continue;
        }
        let tick = writer.tick(beat)?;
        // MA2 files start with a meter line; a chart in 4/4 until its first signature says so.
        if !wrote_meter && tick > 0 {
            text.push_str("MET\t0\t0\t4\t4\n");
        }
        let numerator = count("meter numerator", i128::from(numerator))?;
        let denominator = count("meter denominator", i128::from(denominator))?;
        let _ = writeln!(text, "MET\t{}\t{numerator}\t{denominator}", writer.place(tick)?);
        wrote_meter = true;
    }
    if !wrote_meter {
        text.push_str("MET\t0\t0\t4\t4\n");
    }
    text.push('\n');

    for (_, _, line) in &lines {
        text.push_str(line);
        text.push('\n');
    }
    let records: Vec<&str> = data
        .and_then(|data| data.get("records"))
        .and_then(Value::as_array)
        .map(|records| records.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default();
    if !records.is_empty() {
        text.push('\n');
        for record in records {
            text.push_str(record);
            text.push('\n');
        }
    }
    if writer.rounded > 0 {
        let rounded = writer.rounded;
        writer.warn(
            "ma2.export.rounded",
            format!("{rounded} times fell between ticks and were rounded to the nearest tick"),
            None,
        );
    }
    Ok(ExportOutput {
        bytes: text.into_bytes(),
        diagnostics: writer.diagnostics,
    })
}

/// The chart's time signatures as beat, numerator and denominator. Files written before D232 kept MA2 meter lines in
/// the `meters` extension field, which is read when the chart has none of its own.
fn meters_of(chart: &Chart, data: Option<&Map<String, Value>>) -> Vec<(Rational, u64, u64)> {
    if !chart.timing.meters.is_empty() {
        return chart
            .timing
            .meters
            .iter()
            .map(|meter| (meter.beat, u64::from(meter.numerator), u64::from(meter.denominator)))
            .collect();
    }
    data.and_then(|data| data.get("meters"))
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|meter| {
            Some((
                meter.get("beat")?.as_str()?.parse().ok()?,
                meter.get("numerator")?.as_u64()?,
                meter.get("denominator")?.as_u64()?,
            ))
        })
        .collect()
}
