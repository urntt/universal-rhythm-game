//! Reading and writing PEC charts, the text format of PhiEdit.
//!
//! A PEC file starts with an offset in milliseconds, followed by one command per line: `bp` for tempo changes,
//! `n1` to `n4` for notes (with `#` for note speed and `&` for note size), and `cv`, `cp`, `cd`, `ca`, `cm`, `cr`
//! and `cf` for judgment line speed, position, rotation and opacity. This crate reads it into a URC chart with a
//! judgment line playfield in RPE units, so it converts and writes like an RPE chart. The meaning of every command
//! and number follows Phira's PEC reader; only its behavior is used, not its code. Writing turns the chart back
//! into these commands and reports what PEC cannot hold, such as parent lines or several event layers.
//! `docs/compatibility/pec.md` lists what is supported.
//!
//! # Examples
//!
//! ```
//! use urg_format_pec::Pec;
//! use urg_urc::ChartFormat;
//!
//! let pec = "150\nbp 0.00 120.00\ncp 0 0.00 1024 700\nca 0 0.00 255\ncv 0 0.00 7.00\n\
//!            n1 0 4.00 512 1 0\n# 1.00\n& 1.00\n";
//! assert!(Pec.detect(pec.as_bytes()));
//! let imported = Pec.import(pec.as_bytes())?;
//! let chart = &imported.document.charts[0];
//! let line = &chart.lines.as_ref().expect("a judgment line playfield").lines[0];
//! assert_eq!(line.notes[0].position_x, 337.5);
//! // Phira shifts PEC charts 0.15 seconds earlier than their offset says.
//! assert_eq!(chart.timing.offset.to_string(), "0");
//! # Ok::<(), urg_urc::FormatError>(())
//! ```

mod write;

use urg_core::{Diagnostic, Location, Rational, TempoChange, TempoMap, TextPosition};
use urg_format_rpe::curve_from_id;
use urg_urc::line::{
    Easing, EasingCurve, Event, EventLayer, EventValue, JudgeLine, LineNote, LineNoteKind, LinePlayfield, LineSide,
};
use urg_urc::{
    Chart, ChartFormat, Document, ExportOptions, ExportOutput, Extensions, FormatError, IdAllocator, ImportOutput,
    ObjectId, SourceMap, Timing,
};

/// The format ID.
pub const FORMAT_ID: &str = "pec";

/// The width of the PEC canvas. Line positions run from 0 to this, left to right.
pub const CANVAS_WIDTH: f64 = 2048.0;

/// The height of the PEC canvas. Line positions run from 0 to this, bottom to top.
pub const CANVAS_HEIGHT: f64 = 1400.0;

/// PEC note positions are measured from the line's center in units of half this width.
const NOTE_UNIT: f64 = 1024.0;

/// Half the RPE canvas, the unit URC line positions use.
const RPE_HALF_WIDTH: f64 = urg_urc::line::DEFAULT_CANVAS_WIDTH / 2.0;
const RPE_HALF_HEIGHT: f64 = urg_urc::line::DEFAULT_CANVAS_HEIGHT / 2.0;

/// How long Phira draws PhiEditor judgment lines, in RPE canvas units: 3.91 half screen widths to each side.
pub const LINE_LENGTH: f64 = 3.91 * 2.0 * RPE_HALF_WIDTH;

/// Turns a PEC line speed into an RPE one. Phira divides PEC speeds by 5.85 and multiplies RPE speeds by
/// 10 / 45 / 0.83175, so one PEC unit is 5.85⁻¹ × 4.5 × 0.83175 = 0.83175 × 10 / 13 RPE units.
const SPEED_TO_RPE: f64 = 0.831_75 * 10.0 / 13.0;

/// Phira plays PEC charts this many seconds earlier than their offset says, as PhiEdit does.
const OFFSET_SHIFT: (i128, i128) = (3, 20);

/// The most judgment lines a chart may have, so a stray line number cannot allocate without bound.
const MAX_LINES: usize = 10_000;

/// The PEC format reader.
#[derive(Debug, Clone, Copy, Default)]
pub struct Pec;

/// The animated properties of a PEC line, in the order of [`PecLine::events`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Property {
    X,
    Y,
    Rotate,
    Alpha,
    Speed,
}

impl Property {
    fn name(self) -> &'static str {
        match self {
            Self::X => "x position",
            Self::Y => "y position",
            Self::Rotate => "rotation",
            Self::Alpha => "opacity",
            Self::Speed => "speed",
        }
    }

    /// Turns a PEC value into the RPE units URC uses.
    fn to_rpe(self, value: f64) -> f64 {
        match self {
            Self::X => (value / NOTE_UNIT - 1.0) * RPE_HALF_WIDTH,
            Self::Y => (value * 2.0 / CANVAS_HEIGHT - 1.0) * RPE_HALF_HEIGHT,
            // Phira negates both PEC and RPE angles, and divides non-negative opacity by 255 in both.
            Self::Rotate => value,
            Self::Alpha if value >= 0.0 => value,
            // Phira keeps negative PEC opacity as it is, while it divides RPE opacity by 255.
            Self::Alpha => value * 255.0,
            Self::Speed => value * SPEED_TO_RPE,
        }
    }
}

/// An event as written, before overlaps are resolved.
#[derive(Debug, Clone)]
struct PecEvent {
    start: Rational,
    end: Rational,
    value: f64,
    curve: EasingCurve,
    line: u32,
}

#[derive(Debug, Default)]
struct PecLine {
    events: [Vec<PecEvent>; 5],
    notes: Vec<(LineNote, u32)>,
    first_line: Option<u32>,
}

struct Reader {
    diagnostics: Vec<Diagnostic>,
    lines: Vec<PecLine>,
    tempo: Vec<(Rational, Rational, u32)>,
    last_note: Option<(usize, usize)>,
    /// Whether a line opacity is one of PhiEditor's codes other than -1.
    has_alpha_codes: bool,
}

fn at(line: u32) -> Location {
    Location::Text {
        section: None,
        position: TextPosition { line, column: 1 },
    }
}

fn number(token: Option<&str>) -> Result<f64, String> {
    let token = token.ok_or("a number is missing")?;
    token
        .parse::<f64>()
        .ok()
        .filter(|value| value.is_finite())
        .ok_or_else(|| format!("`{token}` is not a number"))
}

fn beat(token: Option<&str>) -> Result<Rational, String> {
    let value = number(token)?;
    Rational::from_f64_decimal(value).map_err(|error| format!("beat {value}: {error}"))
}

fn index(token: Option<&str>) -> Result<usize, String> {
    let token = token.ok_or("a line number is missing")?;
    token
        .parse::<usize>()
        .map_err(|_| format!("`{token}` is not a line number"))
}

fn flag(token: Option<&str>, name: &str) -> Result<bool, String> {
    match token {
        Some("1") => Ok(true),
        Some(_) if name == "above" => Ok(false),
        Some("0") => Ok(false),
        Some(other) => Err(format!("the {name} flag `{other}` is not 0 or 1")),
        None => Err(format!("the {name} flag is missing")),
    }
}

impl Reader {
    fn warn(&mut self, code: &str, message: impl Into<String>, line: u32) {
        self.diagnostics.push(Diagnostic::warning(code, message).at(at(line)));
    }

    fn line(&mut self, index: usize, line: u32) -> Result<&mut PecLine, String> {
        if index >= MAX_LINES {
            return Err(format!(
                "line number {index} is too large; at most {} lines are read",
                MAX_LINES
            ));
        }
        if self.lines.len() <= index {
            self.lines.resize_with(index + 1, PecLine::default);
        }
        let target = &mut self.lines[index];
        target.first_line.get_or_insert(line);
        Ok(target)
    }

    fn event(&mut self, index: usize, property: Property, event: PecEvent) -> Result<(), String> {
        let line = event.line;
        self.line(index, line)?.events[property as usize].push(event);
        Ok(())
    }

    fn command(&mut self, text: &str, line: u32) -> Result<(), String> {
        let mut tokens = text.split_whitespace();
        let Some(command) = tokens.next() else {
            return Ok(());
        };
        let instant = |start: Rational, value: f64| PecEvent {
            start,
            end: start,
            value,
            curve: EasingCurve::Linear,
            line,
        };
        let tween = |token: Option<&str>| -> Result<EasingCurve, String> {
            let id = number(token)?;
            // Phira looks PEC easings up in its RPE table, where 0 and unknown numbers are linear.
            Ok(curve_from_id(id as i64).unwrap_or(EasingCurve::Linear))
        };
        match command {
            "bp" => {
                let start = beat(tokens.next())?;
                let bpm = number(tokens.next())?;
                let bpm = Rational::from_f64_decimal(bpm).map_err(|error| format!("BPM {bpm}: {error}"))?;
                no_more(tokens)?;
                self.tempo.push((start, bpm, line));
                Ok(())
            }
            "n1" | "n2" | "n3" | "n4" => {
                let index = index(tokens.next())?;
                let start = beat(tokens.next())?;
                let end = if command == "n2" { beat(tokens.next())? } else { start };
                let x = number(tokens.next())?;
                let above = flag(tokens.next(), "above")?;
                let fake = flag(tokens.next(), "fake")?;
                let kind = match command {
                    "n1" => LineNoteKind::Tap,
                    "n2" => LineNoteKind::Hold,
                    "n3" => LineNoteKind::Flick,
                    _ => LineNoteKind::Drag,
                };
                let note = LineNote {
                    tint: None,
                    hit_effect_tint: None,
                    id: ObjectId(0),
                    kind,
                    beat: start,
                    end_beat: end.max(start),
                    position_x: x / NOTE_UNIT * RPE_HALF_WIDTH,
                    side: if above { LineSide::Above } else { LineSide::Below },
                    is_fake: fake,
                    speed: 1.0,
                    size: 1.0,
                    judge_area: 1.0,
                    y_offset: 0.0,
                    visible_time: 999_999.0,
                    alpha: 255.0,
                    hitsound: None,
                    extensions: Extensions::new(),
                };
                let mut note = note;
                // `#` and `&` may follow on the same line. They are read first, so a bad one skips the whole line.
                while let Some(modifier) = tokens.next() {
                    apply_modifier(&mut note, modifier, tokens.next())?;
                }
                if end < start {
                    self.warn(
                        "pec.hold_ends_early",
                        "a hold ends before it starts; it is read as a tap length",
                        line,
                    );
                }
                let target = self.line(index, line)?;
                target.notes.push((note, line));
                self.last_note = Some((index, target.notes.len() - 1));
                Ok(())
            }
            "#" | "&" => {
                let value = tokens.next();
                no_more(tokens)?;
                self.modifier(command, value)
            }
            "cv" | "cd" | "ca" => {
                let index = index(tokens.next())?;
                let start = beat(tokens.next())?;
                let value = number(tokens.next())?;
                let property = match command {
                    "cv" => Property::Speed,
                    "cd" => Property::Rotate,
                    _ => Property::Alpha,
                };
                no_more(tokens)?;
                self.event(index, property, instant(start, value))
            }
            "cp" => {
                let index = index(tokens.next())?;
                let start = beat(tokens.next())?;
                let x = number(tokens.next())?;
                let y = number(tokens.next())?;
                no_more(tokens)?;
                self.event(index, Property::X, instant(start, x))?;
                self.event(index, Property::Y, instant(start, y))
            }
            "cm" => {
                let index = index(tokens.next())?;
                let start = beat(tokens.next())?;
                let end = beat(tokens.next())?;
                let x = number(tokens.next())?;
                let y = number(tokens.next())?;
                let curve = tween(tokens.next())?;
                no_more(tokens)?;
                for (property, value) in [(Property::X, x), (Property::Y, y)] {
                    let event = PecEvent {
                        start,
                        end,
                        value,
                        curve,
                        line,
                    };
                    self.event(index, property, event)?;
                }
                Ok(())
            }
            "cr" | "cf" => {
                let index = index(tokens.next())?;
                let start = beat(tokens.next())?;
                let end = beat(tokens.next())?;
                let value = number(tokens.next())?;
                let (property, curve) = if command == "cr" {
                    (Property::Rotate, tween(tokens.next())?)
                } else {
                    // Phira fades opacity linearly.
                    (Property::Alpha, EasingCurve::Linear)
                };
                no_more(tokens)?;
                self.event(
                    index,
                    property,
                    PecEvent {
                        start,
                        end,
                        value,
                        curve,
                        line,
                    },
                )
            }
            other => {
                self.warn(
                    "pec.unknown_command",
                    format!("unknown command `{other}`; skipped"),
                    line,
                );
                Ok(())
            }
        }
    }

    fn modifier(&mut self, modifier: &str, value: Option<&str>) -> Result<(), String> {
        let Some((index, position)) = self.last_note else {
            return Err(format!("`{modifier}` comes before any note"));
        };
        apply_modifier(&mut self.lines[index].notes[position].0, modifier, value)
    }

    /// Turns one property's events into URC events, resolving overlaps the way Phira does: events are sorted by
    /// their end, and one that starts before the previous one ends starts at that end instead.
    fn events(&mut self, mut events: Vec<PecEvent>, property: Property) -> Vec<Event> {
        events.sort_by(|a, b| a.end.cmp(&b.end).then(a.start.cmp(&b.start)));
        let mut previous_end: Option<Rational> = None;
        let mut last_value: Option<f64> = None;
        let mut result = Vec::with_capacity(events.len());
        for mut event in events {
            if let Some(end) = previous_end
                && event.start < end
            {
                self.warn(
                    "pec.overlapping_events",
                    format!(
                        "a {} event starts before the previous one ends; it starts at that end",
                        property.name()
                    ),
                    event.line,
                );
                event.start = end;
                event.end = event.end.max(end);
            }
            previous_end = Some(event.end);
            let value = property.to_rpe(event.value);
            if property == Property::Alpha && event.value < 0.0 && (-event.value).floor() != 1.0 {
                self.has_alpha_codes = true;
                self.warn(
                    "pec.alpha_extension",
                    "negative opacity other than -1 is a PhiEditor code that hides only some notes; URG keeps it for \
                     PEC and PBC, but RPE hides all notes of the line",
                    event.line,
                );
            }
            // Phira integrates height starting at the first cv. Until then the notes
            // stand still, even when the first speed command sets a nonzero value.
            let from = if property == Property::Speed && last_value.is_none() && event.start.is_positive() {
                0.0
            } else if event.start == event.end {
                value
            } else if let Some(last) = last_value {
                last
            } else {
                self.warn(
                    "pec.tween_without_start",
                    format!(
                        "a {} change comes before any value is set; it starts at its end value",
                        property.name()
                    ),
                    event.line,
                );
                value
            };
            last_value = Some(value);
            result.push(Event {
                start: event.start,
                end: event.end,
                from: EventValue::Number(from),
                to: EventValue::Number(value),
                easing: Easing {
                    curve: event.curve,
                    range: None,
                    bezier: None,
                    expression: None,
                },
                extensions: Extensions::new(),
            });
        }
        result
    }
}

/// Applies `#` (note speed) or `&` (note size) to a note.
fn apply_modifier(note: &mut LineNote, modifier: &str, value: Option<&str>) -> Result<(), String> {
    let target = match modifier {
        "#" => &mut note.speed,
        "&" => &mut note.size,
        other => return Err(format!("unexpected `{other}`")),
    };
    *target = number(value)?;
    Ok(())
}

fn no_more<'a>(mut tokens: impl Iterator<Item = &'a str>) -> Result<(), String> {
    match tokens.next() {
        Some(extra) => Err(format!("unexpected `{extra}` at the end of the line")),
        None => Ok(()),
    }
}

impl ChartFormat for Pec {
    fn id(&self) -> &'static str {
        FORMAT_ID
    }

    fn name(&self) -> &'static str {
        "PEC"
    }

    fn file_extensions(&self) -> &'static [&'static str] {
        &["pec"]
    }

    fn detect(&self, bytes: &[u8]) -> bool {
        let text = String::from_utf8_lossy(&bytes[..bytes.len().min(1 << 16)]);
        let mut lines = text
            .trim_start_matches('\u{feff}')
            .lines()
            .filter(|line| !line.trim().is_empty());
        let offset = lines.next().is_some_and(|line| number(Some(line.trim())).is_ok());
        offset && lines.any(|line| line.trim_start().starts_with("bp "))
    }

    fn import(&self, bytes: &[u8]) -> Result<ImportOutput, FormatError> {
        let text = String::from_utf8_lossy(bytes);
        let text = text.strip_prefix('\u{feff}').unwrap_or(&text);
        let mut reader = Reader {
            diagnostics: Vec::new(),
            lines: Vec::new(),
            tempo: Vec::new(),
            last_note: None,
            has_alpha_codes: false,
        };
        let mut offset = None;
        for (number_index, text) in text.lines().enumerate() {
            let line = u32::try_from(number_index + 1).unwrap_or(u32::MAX);
            let text = text.trim();
            if text.is_empty() {
                continue;
            }
            if offset.is_none() {
                let milliseconds = number(Some(text)).map_err(|message| FormatError::Unreadable {
                    message: format!("the first line must be the offset in milliseconds: {message}"),
                    location: Some(at(line)),
                })?;
                offset = Some(milliseconds);
                continue;
            }
            if let Err(message) = reader.command(text, line) {
                reader.warn("pec.invalid_command", format!("{message}; the line is skipped"), line);
            }
        }
        let Some(offset) = offset else {
            return Err(FormatError::Unreadable {
                message: "the file is empty".into(),
                location: None,
            });
        };

        let mut changes = Vec::new();
        let tempo = std::mem::take(&mut reader.tempo);
        for (beat, bpm, line) in tempo {
            if bpm.is_positive() && !beat.is_negative() {
                changes.push(TempoChange { beat, bpm });
            } else {
                reader.warn("pec.invalid_bpm", "a BPM entry is not positive; skipped", line);
            }
        }
        changes.sort_by_key(|change| change.beat);
        changes.dedup_by_key(|change| change.beat);
        match changes.first_mut() {
            None => {
                reader.diagnostics.push(Diagnostic::warning(
                    "pec.missing_bpm",
                    "the chart has no valid BPM; assuming 120",
                ));
                changes.push(TempoChange {
                    beat: Rational::ZERO,
                    bpm: Rational::from_integer(120),
                });
            }
            Some(first) if !first.beat.is_zero() => {
                reader.diagnostics.push(Diagnostic::warning(
                    "pec.late_first_bpm",
                    "the first BPM does not start at beat 0; it is used from beat 0",
                ));
                first.beat = Rational::ZERO;
            }
            Some(_) => {}
        }
        let tempo = TempoMap::new(changes).map_err(|error| FormatError::Unreadable {
            message: format!("invalid tempo: {error}"),
            location: None,
        })?;
        let offset = Rational::from_f64_decimal(offset)
            .and_then(|ms| ms.checked_div(Rational::from_integer(1000)))
            .and_then(|seconds| seconds.checked_sub(Rational::new(OFFSET_SHIFT.0, OFFSET_SHIFT.1)?))
            .map_err(|error| FormatError::Overflow(format!("offset: {error}")))?;

        let mut chart = Chart::new("chart", Rational::ONE);
        chart.timing = Timing {
            offset,
            tempo,
            meters: Vec::new(),
        };
        let mut ids = IdAllocator::new();
        let mut source_map = SourceMap::new();
        let mut lines = Vec::with_capacity(reader.lines.len());
        for pec_line in std::mem::take(&mut reader.lines) {
            let id = ids.allocate()?;
            if let Some(first) = pec_line.first_line {
                source_map.insert(chart.id.clone(), id.0, at(first));
            }
            let [x, y, rotate, alpha, speed] = pec_line.events;
            let layer = EventLayer {
                move_x: reader.events(x, Property::X),
                move_y: reader.events(y, Property::Y),
                rotate: reader.events(rotate, Property::Rotate),
                alpha: reader.events(alpha, Property::Alpha),
                speed: reader.events(speed, Property::Speed),
            };
            let mut notes = pec_line.notes;
            notes.sort_by_key(|(note, _)| note.beat);
            let notes = notes
                .into_iter()
                .map(|(mut note, line)| {
                    note.id = ids.allocate()?;
                    source_map.insert(chart.id.clone(), note.id.0, at(line));
                    Ok::<_, FormatError>(note)
                })
                .collect::<Result<Vec<_>, _>>()?;
            lines.push(JudgeLine {
                attach_ui: None,
                id,
                name: String::new(),
                texture: None,
                parent: None,
                rotate_with_parent: false,
                offset_axes: Default::default(),
                z_order: 0,
                is_cover: true,
                bpm_factor: 1.0,
                layers: vec![layer],
                judge_layers: None,
                extended: Default::default(),
                controls: Default::default(),
                notes,
                extensions: Extensions::new(),
            });
        }
        chart.lines = Some(LinePlayfield {
            lines,
            line_length: LINE_LENGTH,
            ..LinePlayfield::default()
        });
        // Phira reads every PEC chart with PhiEditor's opacity codes on; marking the charts that use them keeps
        // their meaning when they are saved as URC or written as PBC (D314).
        if reader.has_alpha_codes {
            urg_format_pbc::mark_alpha_codes(&mut chart);
        }
        let mut document = Document::new();
        document.charts.push(chart);
        Ok(ImportOutput {
            document,
            diagnostics: reader.diagnostics,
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
        if let Some(field) = &chart.lines
            && field.lines.len() > MAX_LINES
        {
            return Err(FormatError::Overflow(format!(
                "{} judgment lines exceed URG's PEC limit of {MAX_LINES}. Keep URC or choose RPE",
                field.lines.len()
            )));
        }
        let reactive = urg_urc::animation::reactive_events(chart);
        let judge_motion = urg_urc::animation::judge_motion_lines(chart);
        let (chart, baked) = urg_urc::animation::bake_expressions(chart, urg_urc::animation::BAKE_STEPS_PER_BEAT);
        let (text, mut diagnostics) = write::write_chart(&chart)?;
        diagnostics.extend(urg_urc::noise::left_out(&chart, "pec", "PEC"));
        if baked > 0 {
            diagnostics.push(urg_urc::animation::expression_loss("pec", "PEC", baked));
        }
        if reactive > 0 {
            diagnostics.push(urg_urc::animation::reactive_loss("pec", "PEC", reactive));
        }
        if judge_motion > 0 {
            diagnostics.push(urg_urc::animation::judge_motion_loss("pec", "PEC", judge_motion));
        }
        diagnostics.extend(urg_urc::meter::loss("pec", "PEC", &chart));
        Ok(ExportOutput {
            bytes: text.into_bytes(),
            diagnostics,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(text: &str) -> ImportOutput {
        Pec.import(text.as_bytes()).expect("the chart reads")
    }

    fn lines(output: &ImportOutput) -> &[JudgeLine] {
        &output.document.charts[0]
            .lines
            .as_ref()
            .expect("a judgment line playfield")
            .lines
    }

    fn codes(output: &ImportOutput) -> Vec<&str> {
        output
            .diagnostics
            .iter()
            .map(|diagnostic| diagnostic.code.as_str())
            .collect()
    }

    fn number_of(value: &EventValue) -> f64 {
        match value {
            EventValue::Number(number) => *number,
            other => panic!("expected a number, got {other:?}"),
        }
    }

    #[test]
    fn describes_itself() {
        assert_eq!(
            (Pec.id(), Pec.name(), Pec.file_extensions()),
            ("pec", "PEC", &["pec"][..])
        );
    }

    #[test]
    fn detects_pec_text() {
        assert!(Pec.detect(b"\xef\xbb\xbf0\r\nbp 0.00 150.00\r\n"));
        assert!(Pec.detect(b"\n  -20\nn1 0 1 0 1 0\nbp 0 120\n"));
        assert!(!Pec.detect(b"{\"META\": {}}"));
        assert!(!Pec.detect(b"0\nn1 0 1 0 1 0\n"));
        assert!(!Pec.detect(b"&title=x\n"));
    }

    #[test]
    fn reads_tempo_and_offset() {
        let output = read("1000\nbp 4.00 90\nbp 0.00 180.5\n");
        let timing = &output.document.charts[0].timing;
        assert_eq!(timing.offset, Rational::new(17, 20).unwrap());
        let changes = timing.tempo.changes();
        assert_eq!(changes.len(), 2);
        assert_eq!(changes[0].bpm, Rational::new(361, 2).unwrap());
        assert_eq!(changes[1].beat, Rational::from_integer(4));
        assert!(codes(&output).is_empty());
        // Phira draws PhiEditor lines 3.91 half screen widths to each side.
        let playfield = output.document.charts[0].lines.as_ref().unwrap();
        assert!((playfield.line_length - 5278.5).abs() < 1e-9);
    }

    #[test]
    fn repairs_missing_and_late_tempo() {
        let output = read("0\nbp 2 120\nbp 3 -5\n");
        assert_eq!(output.document.charts[0].timing.tempo.changes()[0].beat, Rational::ZERO);
        assert_eq!(codes(&output), ["pec.invalid_bpm", "pec.late_first_bpm"]);

        let output = read("0\nn1 0 1 0 1 0\n");
        assert_eq!(
            output.document.charts[0].timing.tempo.changes()[0].bpm,
            Rational::from_integer(120)
        );
        assert_eq!(codes(&output), ["pec.missing_bpm"]);
    }

    #[test]
    fn reads_notes_with_modifiers() {
        let text = "0\nbp 0 120\nn2 1 1.5 3.25 -1024 1 0\n# 2.5\n& 0.5\nn3 1 1 0 2 1 # 3 & 2\nn4 0 2 1024 0 0\n";
        let output = read(text);
        let lines = lines(&output);
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[0].notes.len(), 1);
        let drag = &lines[0].notes[0];
        assert_eq!(drag.kind, LineNoteKind::Drag);
        assert_eq!(drag.position_x, 675.0);
        assert_eq!(drag.side, LineSide::Below);

        let notes = &lines[1].notes;
        assert_eq!(notes[0].kind, LineNoteKind::Flick);
        assert!(notes[0].is_fake);
        assert_eq!(notes[0].side, LineSide::Below);
        assert_eq!((notes[0].speed, notes[0].size), (3.0, 2.0));
        assert_eq!(notes[1].kind, LineNoteKind::Hold);
        assert_eq!(notes[1].beat, Rational::new(3, 2).unwrap());
        assert_eq!(notes[1].end_beat, Rational::new(13, 4).unwrap());
        assert_eq!(notes[1].position_x, -675.0);
        assert_eq!(notes[1].side, LineSide::Above);
        assert_eq!((notes[1].speed, notes[1].size), (2.5, 0.5));
        assert!(codes(&output).is_empty());
        // Notes are numbered after their line, in time order.
        assert!(lines[1].id.0 < notes[0].id.0 && notes[0].id.0 < notes[1].id.0);
    }

    #[test]
    fn a_late_first_speed_leaves_notes_stationary_until_its_beat() {
        use urg_urc::scroll::Scroll;

        let output = read("150\nbp 0 120\ncv 0 2 5.85\ncv 0 4 11.7\n");
        let chart = &output.document.charts[0];
        let scroll = Scroll::new(&lines(&output)[0].layers, &chart.timing.tempo);
        assert_eq!(scroll.distance(Rational::from(1)), 0.0);
        assert_eq!(scroll.distance(Rational::from(2)), 0.0);
        assert!((scroll.distance(Rational::from(4)) - 450.0).abs() < 1e-8);
        assert!((scroll.distance(Rational::from(5)) - 900.0).abs() < 1e-8);
        let written = Pec.export(&output.document, &ExportOptions::default()).unwrap();
        let text = std::str::from_utf8(&written.bytes).unwrap();
        assert!(text.contains("cv 0 0 0\ncv 0 2 5.85\ncv 0 4 11.7\n"));
        let again = Pec.import(text.as_bytes()).unwrap();
        assert_eq!(
            Pec.export(&again.document, &ExportOptions::default()).unwrap().bytes,
            written.bytes
        );
    }

    #[test]
    fn converts_line_events_to_rpe_units() {
        let text = "0\nbp 0 120\ncp 0 0 1024 700\ncd 0 0 30\nca 0 0 255\ncv 0 0 13\n\
                    cm 0 1 2 2048 1400 4\ncr 0 1 2 -90 3\ncf 0 1 2 0\n";
        let output = read(text);
        let layer = &lines(&output)[0].layers[0];
        assert_eq!(layer.move_x.len(), 2);
        assert_eq!(number_of(&layer.move_x[0].to), 0.0);
        assert_eq!(number_of(&layer.move_y[0].to), 0.0);
        let move_x = &layer.move_x[1];
        assert_eq!((number_of(&move_x.from), number_of(&move_x.to)), (0.0, 675.0));
        assert_eq!(number_of(&layer.move_y[1].to), 450.0);
        assert_eq!(move_x.easing.curve, curve_from_id(4).expect("a known easing"));
        assert_eq!(layer.rotate[1].easing.curve, curve_from_id(3).expect("a known easing"));
        assert_eq!(
            (number_of(&layer.rotate[1].from), number_of(&layer.rotate[1].to)),
            (30.0, -90.0)
        );
        assert_eq!(layer.alpha[1].easing.curve, EasingCurve::Linear);
        assert_eq!(
            (number_of(&layer.alpha[1].from), number_of(&layer.alpha[1].to)),
            (255.0, 0.0)
        );
        assert!((number_of(&layer.speed[0].to) - 8.3175).abs() < 1e-9);
        assert!(codes(&output).is_empty());
    }

    #[test]
    fn unknown_easings_are_linear() {
        let output = read("0\nbp 0 120\ncp 0 0 0 0\ncm 0 1 2 10 10 0\ncm 0 2 3 20 20 99\n");
        let layer = &lines(&output)[0].layers[0];
        assert_eq!(layer.move_x[1].easing.curve, EasingCurve::Linear);
        assert_eq!(layer.move_x[2].easing.curve, EasingCurve::Linear);
    }

    #[test]
    fn overlapping_events_start_at_the_previous_end() {
        let output = read("0\nbp 0 120\ncr 0 0 4 90 1\ncr 0 2 6 180 1\n");
        let rotate = &lines(&output)[0].layers[0].rotate;
        assert_eq!(rotate[1].start, Rational::from_integer(4));
        assert_eq!(number_of(&rotate[1].from), 90.0);
        assert_eq!(codes(&output), ["pec.tween_without_start", "pec.overlapping_events"]);
    }

    #[test]
    fn negative_opacity_is_kept() {
        let output = read("0\nbp 0 120\nca 0 0 -1\nca 1 0 -2.5\n");
        let lines = lines(&output);
        assert_eq!(number_of(&lines[0].layers[0].alpha[0].to), -255.0);
        assert_eq!(number_of(&lines[1].layers[0].alpha[0].to), -637.5);
        assert_eq!(codes(&output), ["pec.alpha_extension"]);
        assert!(urg_format_pbc::has_alpha_codes(&output.document.charts[0]));
        let plain = read("0\nbp 0 120\nca 0 0 -1\n");
        assert!(!urg_format_pbc::has_alpha_codes(&plain.document.charts[0]));
    }

    #[test]
    fn bad_lines_are_skipped_with_warnings() {
        let text = "0\nbp 0 120\nn1 0 1 0 1 2\nn1 x 1 0 1 0\n# 2\nzz 1 2\ncv 0 0 1 extra\nn2 0 2 1 0 1 0\n\
                    cv 20000 0 1\n";
        let output = read(text);
        assert_eq!(
            codes(&output),
            [
                "pec.invalid_command",
                "pec.invalid_command",
                "pec.invalid_command",
                "pec.unknown_command",
                "pec.invalid_command",
                "pec.hold_ends_early",
                "pec.invalid_command",
            ]
        );
        let lines = lines(&output);
        assert_eq!(lines.len(), 1);
        let hold = &lines[0].notes[0];
        assert_eq!(hold.end_beat, hold.beat);
        assert!(lines[0].layers[0].speed.is_empty());
    }

    #[test]
    fn empty_and_offsetless_files_are_errors() {
        assert!(matches!(Pec.import(b"\n \n"), Err(FormatError::Unreadable { .. })));
        assert!(matches!(Pec.import(b"bp 0 120\n"), Err(FormatError::Unreadable { .. })));
    }

    #[test]
    fn source_map_points_at_lines() {
        let output = read("0\nbp 0 120\n\nn1 0 1 0 1 0\n");
        let note = &lines(&output)[0].notes[0];
        assert_eq!(output.source_map.get("chart", note.id.0), Some(&at(4)));
    }
}
