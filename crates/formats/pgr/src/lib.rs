//! Reading and writing official Phigros JSON charts.
//!
//! An official chart is a JSON object with `formatVersion`, `offset` and `judgeLineList`. Each judgment line has its
//! own BPM, measures time in 1/32 of its beat, and holds move, rotate, disappear (opacity) and speed events and the
//! notes above and below it. This crate reads both format versions, 1 and 3, into a URC chart with a judgment line
//! playfield in RPE units, so it converts and writes like an RPE chart. The meaning of every field and number follows
//! Phira's reader for this format; only its behavior is used, not its code. Charts are written back as format
//! version 3. `docs/compatibility/pgr.md` lists what is supported.
//!
//! # Examples
//!
//! ```
//! use urg_format_pgr::Pgr;
//! use urg_urc::ChartFormat;
//!
//! let json = r#"{"formatVersion": 3, "offset": 0.5, "judgeLineList": [{"bpm": 120,
//!     "judgeLineMoveEvents": [{"startTime": -999999, "endTime": 1e9, "start": 0.5, "end": 0.5,
//!         "start2": 0.25, "end2": 0.25}],
//!     "notesAbove": [{"type": 1, "time": 64, "positionX": 2, "holdTime": 0, "speed": 1, "floorPosition": 0}],
//!     "notesBelow": []}]}"#;
//! assert!(Pgr.detect(json.as_bytes()));
//! let imported = Pgr.import(json.as_bytes())?;
//! let chart = &imported.document.charts[0];
//! let line = &chart.lines.as_ref().expect("a judgment line playfield").lines[0];
//! // 64 units of 1/32 beat are beat 2.
//! assert_eq!(line.notes[0].beat.to_string(), "2");
//! assert_eq!(line.notes[0].position_x, 151.875);
//! # Ok::<(), urg_urc::FormatError>(())
//! ```

use serde_json::{Map, Value};
use urg_core::{Diagnostic, Location, Rational, TempoChange, TempoMap, TextPosition};
use urg_urc::line::{
    Easing, EasingCurve, Event, EventLayer, EventValue, JudgeLine, LineNote, LineNoteKind, LinePlayfield, LineSide,
};
use urg_urc::{
    Chart, ChartFormat, Document, ExportOptions, ExportOutput, Extensions, FormatError, IdAllocator, ImportOutput,
    ObjectId, SourceMap, Timing,
};

mod write;

/// The format ID.
pub const FORMAT_ID: &str = "pgr";

/// Official charts measure time in this many units per beat of the line's BPM.
const UNITS_PER_BEAT: i64 = 32;

/// The end time official charts give the last event, meaning "to the end".
const END_TIME: f64 = 1_000_000_000.0;

/// Half the RPE canvas, the unit URC line positions use.
const RPE_HALF_WIDTH: f64 = urg_urc::line::DEFAULT_CANVAS_WIDTH / 2.0;
const RPE_HALF_HEIGHT: f64 = urg_urc::line::DEFAULT_CANVAS_HEIGHT / 2.0;

/// How long Phira draws official judgment lines, in RPE canvas units: 5.75 half screen heights to each side, since
/// Phira measures official lines against the screen's height.
pub const LINE_LENGTH: f64 = 5.75 * 2.0 * RPE_HALF_HEIGHT;

/// Phira moves a note `positionX × 2 × 9 / 160` half screen widths from the line's center.
const NOTE_X_TO_SCREEN: f64 = 2.0 * 9.0 / 160.0;

/// Phira integrates official speeds as they are and RPE speeds times 10 / 45, both divided by the same height ratio,
/// so one official unit is 4.5 RPE units.
const SPEED_TO_RPE: f64 = 45.0 / 10.0;

/// Format version 1 packs both coordinates of a move into one number, `x × 1000 + y`, on a canvas this size.
const V1_WIDTH: f64 = 880.0;
const V1_HEIGHT: f64 = 520.0;
const V1_PACKING: f64 = 1000.0;

/// The most judgment lines a chart may have, so a broken file cannot allocate without bound.
const MAX_LINES: usize = 10_000;

/// The official Phigros JSON reader and writer.
#[derive(Debug, Clone, Copy, Default)]
pub struct Pgr;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Version {
    V1,
    V3,
}

/// The event lists of a line, with the URC property each feeds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Move,
    Rotate,
    Alpha,
    Speed,
}

impl Kind {
    const ALL: [(Self, &'static str); 4] = [
        (Self::Move, "judgeLineMoveEvents"),
        (Self::Rotate, "judgeLineRotateEvents"),
        (Self::Alpha, "judgeLineDisappearEvents"),
        (Self::Speed, "speedEvents"),
    ];
}

struct Reader {
    diagnostics: Vec<Diagnostic>,
    version: Version,
}

fn at(path: &str) -> Location {
    Location::Path(path.to_owned())
}

fn json_error(error: &serde_json::Error) -> FormatError {
    let position = (error.line() > 0).then(|| TextPosition {
        line: u32::try_from(error.line()).unwrap_or(u32::MAX),
        column: u32::try_from(error.column()).unwrap_or(u32::MAX),
    });
    FormatError::Unreadable {
        message: format!("not valid JSON: {error}"),
        location: position.map(|position| Location::Text {
            section: None,
            position,
        }),
    }
}

fn unreadable(message: impl Into<String>, path: &str) -> FormatError {
    FormatError::Unreadable {
        message: message.into(),
        location: Some(at(path)),
    }
}

fn number(object: &Map<String, Value>, key: &str) -> Option<f64> {
    object
        .get(key)
        .and_then(Value::as_f64)
        .filter(|value| value.is_finite())
}

fn overflow(what: &str) -> impl Fn(urg_core::RationalError) -> FormatError + '_ {
    move |error| FormatError::Overflow(format!("{what}: {error}"))
}

fn linear() -> Easing {
    Easing {
        curve: EasingCurve::Linear,
        range: None,
        bezier: None,
        expression: None,
    }
}

fn event(start: Rational, end: Rational, from: f64, to: f64) -> Event {
    Event {
        start,
        end,
        from: EventValue::Number(from),
        to: EventValue::Number(to),
        easing: linear(),
        extensions: Extensions::new(),
    }
}

impl Reader {
    fn warn(&mut self, code: &str, message: impl Into<String>, path: &str) {
        self.diagnostics.push(Diagnostic::warning(code, message).at(at(path)));
    }

    /// Turns a move value into RPE x and y.
    fn position(&self, value: f64, second: f64) -> (f64, f64) {
        match self.version {
            Version::V3 => (
                (value * 2.0 - 1.0) * RPE_HALF_WIDTH,
                (second * 2.0 - 1.0) * RPE_HALF_HEIGHT,
            ),
            Version::V1 => {
                let x = (value / V1_PACKING).floor();
                let y = value.rem_euclid(V1_PACKING);
                (
                    (x * 2.0 / V1_WIDTH - 1.0) * RPE_HALF_WIDTH,
                    (y * 2.0 / V1_HEIGHT - 1.0) * RPE_HALF_HEIGHT,
                )
            }
        }
    }

    /// Reads one event list into `layer`. `scale` turns line time units into chart beats.
    fn events(
        &mut self,
        line: &Map<String, Value>,
        kind: Kind,
        key: &str,
        path: &str,
        scale: Rational,
        layer: &mut EventLayer,
    ) -> Result<(), FormatError> {
        let Some(list) = line.get(key) else {
            return Ok(());
        };
        let Some(list) = list.as_array() else {
            self.warn(
                "pgr.invalid_event",
                format!("`{key}` is not a list; skipped"),
                &format!("{path}.{key}"),
            );
            return Ok(());
        };
        let mut first_speed = true;
        for (index, value) in list.iter().enumerate() {
            let path = format!("{path}.{key}[{index}]");
            let Some(object) = value.as_object() else {
                self.warn("pgr.invalid_event", "an event is not an object; skipped", &path);
                continue;
            };
            let (Some(start), Some(end)) = (number(object, "startTime"), number(object, "endTime")) else {
                self.warn(
                    "pgr.invalid_event",
                    "an event has no `startTime` or `endTime`; skipped",
                    &path,
                );
                continue;
            };
            if start > end {
                self.warn(
                    "pgr.reversed_event",
                    "an event ends before it starts; skipped, as Phira does",
                    &path,
                );
                continue;
            }
            // Phira starts the first speed event at 0 and clamps other event times to 0.
            let start = if kind == Kind::Speed && first_speed {
                0.0
            } else {
                start.max(0.0)
            };
            first_speed &= kind != Kind::Speed;
            let to_beat = |time: f64| {
                Rational::from_f64_decimal(time)
                    .and_then(|time| time.checked_mul(scale))
                    .map_err(overflow("event time"))
            };
            let through_end = index + 1 == list.len() && end == END_TIME;
            let (start, end) = (to_beat(start)?, to_beat(end.max(0.0))?);
            let component = |from, to| {
                // URC holds a constant after the event. Keep its actual onset, without
                // turning the open-ended marker into a keyframe millions of beats later.
                let stop = if through_end && from == to { start } else { end };
                event(start, stop, from, to)
            };
            let values = match kind {
                Kind::Speed => number(object, "value").map(|value| (value, value)),
                _ => number(object, "start").zip(number(object, "end")),
            };
            let Some((from, to)) = values else {
                self.warn("pgr.invalid_event", "an event has no value; skipped", &path);
                continue;
            };
            match kind {
                Kind::Move => {
                    let (second_from, second_to) = match self.version {
                        Version::V3 => (
                            number(object, "start2").unwrap_or(0.0),
                            number(object, "end2").unwrap_or(0.0),
                        ),
                        Version::V1 => (0.0, 0.0),
                    };
                    let (x_from, y_from) = self.position(from, second_from);
                    let (x_to, y_to) = self.position(to, second_to);
                    layer.move_x.push(component(x_from, x_to));
                    layer.move_y.push(component(y_from, y_to));
                }
                // Phira uses official angles as they are and negates RPE ones.
                Kind::Rotate => layer.rotate.push(component(0.0 - from, 0.0 - to)),
                Kind::Alpha => layer.alpha.push(component(from * 255.0, to * 255.0)),
                Kind::Speed => layer.speed.push(component(from * SPEED_TO_RPE, to * SPEED_TO_RPE)),
            }
        }
        Ok(())
    }

    fn notes(
        &mut self,
        line: &Map<String, Value>,
        side: LineSide,
        path: &str,
        scale: Rational,
        notes: &mut Vec<(LineNote, String)>,
    ) -> Result<(), FormatError> {
        let key = if side == LineSide::Above {
            "notesAbove"
        } else {
            "notesBelow"
        };
        let Some(list) = line.get(key) else {
            return Ok(());
        };
        let Some(list) = list.as_array() else {
            self.warn(
                "pgr.invalid_note",
                format!("`{key}` is not a list; skipped"),
                &format!("{path}.{key}"),
            );
            return Ok(());
        };
        for (index, value) in list.iter().enumerate() {
            let path = format!("{path}.{key}[{index}]");
            let Some(object) = value.as_object() else {
                self.warn("pgr.invalid_note", "a note is not an object; skipped", &path);
                continue;
            };
            let kind = match object.get("type").and_then(Value::as_i64) {
                Some(1) => LineNoteKind::Tap,
                Some(2) => LineNoteKind::Drag,
                Some(3) => LineNoteKind::Hold,
                Some(4) => LineNoteKind::Flick,
                _ => {
                    self.warn("pgr.unknown_note_type", "a note's `type` is not 1 to 4; skipped", &path);
                    continue;
                }
            };
            let Some(time) = number(object, "time") else {
                self.warn("pgr.invalid_note", "a note has no `time`; skipped", &path);
                continue;
            };
            let hold_time = if kind == LineNoteKind::Hold {
                number(object, "holdTime").unwrap_or(0.0)
            } else {
                0.0
            };
            if hold_time < 0.0 {
                self.warn(
                    "pgr.negative_hold",
                    "a hold has a negative `holdTime`; it is read as 0",
                    &path,
                );
            }
            let to_beat = |time: f64| {
                Rational::from_f64_decimal(time)
                    .and_then(|time| time.checked_mul(scale))
                    .map_err(overflow("note time"))
            };
            let beat = to_beat(time)?;
            // The two are added as written, not as floats, whose sum can gain a digit such as 40.4210530000001,
            // which the next write keeps, so that the file would change each time it is saved (D385).
            let end_beat = beat
                .checked_add(to_beat(hold_time.max(0.0))?)
                .map_err(overflow("note time"))?;
            let position_x = number(object, "positionX").unwrap_or(0.0) * NOTE_X_TO_SCREEN * RPE_HALF_WIDTH;
            // Phira ignores the speed of holds, and `floorPosition` altogether.
            let speed = if kind == LineNoteKind::Hold {
                1.0
            } else {
                number(object, "speed").unwrap_or(1.0)
            };
            let note = LineNote {
                tint: None,
                hit_effect_tint: None,
                id: ObjectId(0),
                kind,
                beat,
                end_beat,
                position_x,
                side,
                is_fake: false,
                speed,
                size: 1.0,
                judge_area: 1.0,
                y_offset: 0.0,
                visible_time: 999_999.0,
                alpha: 255.0,
                hitsound: None,
                extensions: Extensions::new(),
            };
            notes.push((note, path));
        }
        Ok(())
    }
}

impl ChartFormat for Pgr {
    fn id(&self) -> &'static str {
        FORMAT_ID
    }

    fn name(&self) -> &'static str {
        "Phigros (official JSON)"
    }

    fn file_extensions(&self) -> &'static [&'static str] {
        &["json"]
    }

    fn detect(&self, bytes: &[u8]) -> bool {
        let text = String::from_utf8_lossy(&bytes[..bytes.len().min(1 << 16)]);
        let text = text.trim_start_matches('\u{feff}').trim_start();
        text.starts_with('{')
            && text.contains("\"formatVersion\"")
            && text.contains("\"judgeLineList\"")
            && !text.contains("\"META\"")
    }

    fn import(&self, bytes: &[u8]) -> Result<ImportOutput, FormatError> {
        let bytes = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes);
        let root: Value = serde_json::from_slice(bytes).map_err(|error| json_error(&error))?;
        let Value::Object(root) = root else {
            return Err(unreadable("the chart is not a JSON object", ""));
        };
        let version = match root.get("formatVersion").and_then(Value::as_i64) {
            Some(1) => Version::V1,
            Some(3) => Version::V3,
            Some(other) => {
                return Err(unreadable(
                    format!("formatVersion {other} is not 1 or 3"),
                    "formatVersion",
                ));
            }
            None => return Err(unreadable("`formatVersion` is missing", "formatVersion")),
        };
        let mut reader = Reader {
            diagnostics: Vec::new(),
            version,
        };
        let offset = match root.get("offset") {
            None => 0.0,
            Some(value) => value.as_f64().filter(|value| value.is_finite()).unwrap_or_else(|| {
                reader.warn("pgr.invalid_offset", "`offset` is not a number; 0 is used", "offset");
                0.0
            }),
        };
        let lines = root
            .get("judgeLineList")
            .and_then(Value::as_array)
            .ok_or_else(|| unreadable("`judgeLineList` is missing or not a list", "judgeLineList"))?;
        if lines.len() > MAX_LINES {
            return Err(unreadable(
                format!("the chart has {} lines; at most {MAX_LINES} are read", lines.len()),
                "judgeLineList",
            ));
        }

        // Each line has its own BPM. The chart uses the first valid one, and every line's times are scaled to it.
        let line_bpm = |line: &Value| {
            line.get("bpm")
                .and_then(Value::as_f64)
                .filter(|bpm| bpm.is_finite() && *bpm > 0.0)
                .and_then(|bpm| Rational::from_f64_decimal(bpm).ok())
        };
        let bpm = match lines.iter().find_map(line_bpm) {
            Some(bpm) => bpm,
            None => {
                reader.diagnostics.push(Diagnostic::warning(
                    "pgr.missing_bpm",
                    "no line has a valid BPM; assuming 120",
                ));
                Rational::from_integer(120)
            }
        };
        let tempo = TempoMap::new(vec![TempoChange {
            beat: Rational::ZERO,
            bpm,
        }])
        .map_err(|error| FormatError::Unreadable {
            message: format!("invalid tempo: {error}"),
            location: None,
        })?;
        let offset = Rational::from_f64_decimal(offset).map_err(overflow("offset"))?;

        let mut chart = Chart::new("chart", Rational::ONE);
        chart.timing = Timing {
            offset,
            tempo,
            meters: Vec::new(),
        };
        let mut ids = IdAllocator::new();
        let mut source_map = SourceMap::new();
        let mut judge_lines = Vec::with_capacity(lines.len());
        for (index, value) in lines.iter().enumerate() {
            let path = format!("judgeLineList[{index}]");
            let id = ids.allocate()?;
            source_map.insert(chart.id.clone(), id.0, at(&path));
            let empty = Map::new();
            let line = value.as_object().unwrap_or_else(|| {
                reader.warn(
                    "pgr.invalid_line",
                    "a judgment line is not an object; it is left empty",
                    &path,
                );
                &empty
            });
            let own_bpm = line_bpm(value).unwrap_or_else(|| {
                if !line.is_empty() {
                    reader.warn(
                        "pgr.invalid_line_bpm",
                        "the line has no valid BPM; the chart's is used",
                        &path,
                    );
                }
                bpm
            });
            // One unit is 1/32 of a beat at the line's BPM, which is `bpm / own_bpm / 32` chart beats.
            let scale = bpm
                .checked_div(own_bpm)
                .and_then(|ratio| ratio.checked_div(Rational::from_integer(UNITS_PER_BEAT)))
                .map_err(overflow("line BPM"))?;
            let mut layer = EventLayer::default();
            for (kind, key) in Kind::ALL {
                reader.events(line, kind, key, &path, scale, &mut layer)?;
            }
            let mut notes = Vec::new();
            reader.notes(line, LineSide::Above, &path, scale, &mut notes)?;
            reader.notes(line, LineSide::Below, &path, scale, &mut notes)?;
            notes.sort_by_key(|(note, _)| note.beat);
            let notes = notes
                .into_iter()
                .map(|(mut note, path)| {
                    note.id = ids.allocate()?;
                    source_map.insert(chart.id.clone(), note.id.0, at(&path));
                    Ok::<_, FormatError>(note)
                })
                .collect::<Result<Vec<_>, _>>()?;
            judge_lines.push(JudgeLine {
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
        let playfield = LinePlayfield {
            lines: judge_lines,
            line_length: LINE_LENGTH,
            ..LinePlayfield::default()
        };
        // Phigros 4.0 noise areas (D830), kept so that writing the chart again keeps them.
        match root.get(urg_urc::noise::LIST_KEY) {
            None | Some(Value::Null) => {}
            Some(Value::Array(list)) => {
                let (areas, losses) = urg_urc::noise::read_official_list(
                    list,
                    playfield.canvas_width,
                    playfield.canvas_height,
                    chart.timing.offset.to_f64(),
                );
                urg_urc::noise::set_areas(&mut chart.extensions, &areas);
                if losses.unreadable > 0 {
                    reader.warn(
                        "pgr.invalid_noise_area",
                        format!(
                            "{} noise area(s) are not readable rectangles; skipped",
                            losses.unreadable
                        ),
                        urg_urc::noise::LIST_KEY,
                    );
                }
                if losses.animated > 0 {
                    reader.warn(
                        "pgr.noise_area_motion",
                        format!(
                            "{} noise area(s) move, turn, grow or take away from others; they are kept where they \
                             start",
                            losses.animated
                        ),
                        urg_urc::noise::LIST_KEY,
                    );
                }
            }
            Some(_) => reader.warn(
                "pgr.invalid_noise_area",
                format!("`{}` is not a list; skipped", urg_urc::noise::LIST_KEY),
                urg_urc::noise::LIST_KEY,
            ),
        }
        chart.lines = Some(playfield);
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
                "{} judgment lines exceed URG's official JSON limit of {MAX_LINES}. Keep URC or choose RPE",
                field.lines.len()
            )));
        }
        let reactive = urg_urc::animation::reactive_events(chart);
        let judge_motion = urg_urc::animation::judge_motion_lines(chart);
        let (prepared, intro) =
            urg_urc::animation::line_intro(chart, FORMAT_ID, urg_urc::animation::IntroPolicy::NonnegativeEvents)?;
        let (chart, baked) = urg_urc::animation::bake_expressions(&prepared, urg_urc::animation::BAKE_STEPS_PER_BEAT);
        let (bytes, mut diagnostics) = write::write_chart(&chart)?;
        diagnostics.extend(intro);
        if baked > 0 {
            diagnostics.push(urg_urc::animation::expression_loss(
                "pgr",
                "official Phigros charts",
                baked,
            ));
        }
        if reactive > 0 {
            diagnostics.push(urg_urc::animation::reactive_loss(
                "pgr",
                "official Phigros charts",
                reactive,
            ));
        }
        if judge_motion > 0 {
            diagnostics.push(urg_urc::animation::judge_motion_loss(
                "pgr",
                "official Phigros charts",
                judge_motion,
            ));
        }
        diagnostics.extend(urg_urc::meter::loss("pgr", "official Phigros charts", &chart));
        Ok(ExportOutput { bytes, diagnostics })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(text: &str) -> ImportOutput {
        Pgr.import(text.as_bytes()).expect("the chart reads")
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

    fn values(event: &Event) -> (f64, f64) {
        match (&event.from, &event.to) {
            (EventValue::Number(from), EventValue::Number(to)) => (*from, *to),
            other => panic!("expected numbers, got {other:?}"),
        }
    }

    fn r(num: i128, den: i128) -> Rational {
        Rational::new(num, den).expect("a valid fraction")
    }

    #[test]
    fn describes_itself() {
        assert_eq!(
            (Pgr.id(), Pgr.name(), Pgr.file_extensions()),
            ("pgr", "Phigros (official JSON)", &["json"][..])
        );
    }

    #[test]
    fn too_many_lines_are_an_error() {
        let text = format!(
            r#"{{"formatVersion": 3, "judgeLineList": [{}]}}"#,
            vec!["{}"; MAX_LINES + 1].join(",")
        );
        assert!(matches!(
            Pgr.import(text.as_bytes()),
            Err(FormatError::Unreadable { .. })
        ));
    }

    #[test]
    fn detects_official_charts_only() {
        assert!(Pgr.detect(br#"{"formatVersion":3,"offset":0,"judgeLineList":[]}"#));
        assert!(Pgr.detect(b"\xef\xbb\xbf {\"formatVersion\": 1, \"judgeLineList\": []}"));
        assert!(!Pgr.detect(br#"{"META":{"RPEVersion":150},"formatVersion":3,"judgeLineList":[]}"#));
        assert!(!Pgr.detect(b"0\nbp 0 120\n"));
    }

    #[test]
    fn to_the_end_only_shortens_the_last_constant_event() {
        let output = read(
            r#"{"formatVersion":3,"offset":0,"judgeLineList":[{"bpm":60,
                "speedEvents":[{"startTime":0,"endTime":64,"value":1},{"startTime":64,"endTime":1e9,"value":0}],
                "judgeLineMoveEvents":[{"startTime":32,"endTime":1e9,"start":0.25,"end":0.25,
                    "start2":0.5,"end2":0.75}],
                "judgeLineRotateEvents":[{"startTime":0,"endTime":999999999,"start":90,"end":90}],
                "judgeLineDisappearEvents":[{"startTime":0,"endTime":1e9,"start":1,"end":1},
                    {"startTime":32,"endTime":1e9,"start":0.5,"end":0.5}]}]}"#,
        );
        let layer = &lines(&output)[0].layers[0];
        assert_eq!(layer.speed[0].end, r(2, 1));
        assert_eq!(layer.speed[1].start, r(2, 1));
        assert_eq!(layer.speed[1].end, r(2, 1));
        assert_eq!(layer.move_x[0].end, Rational::ONE);
        assert_eq!(layer.move_y[0].end, r(1_000_000_000, 32));
        assert_eq!(layer.rotate[0].end, r(999_999_999, 32));
        assert_eq!(layer.alpha[0].end, r(1_000_000_000, 32));
        assert_eq!(layer.alpha[1].end, Rational::ONE);
        for (at, speed) in [(r(1, 1), 4.5), (r(2, 1), 0.0), (r(50, 1), 0.0)] {
            assert_eq!(urg_urc::animation::number_at(&layer.speed, at), Some(speed));
        }
    }

    #[test]
    fn reads_version_3_events_in_rpe_units() {
        let output = read(
            r#"{"formatVersion": 3, "offset": -0.25, "judgeLineList": [{"bpm": 150,
                "judgeLineMoveEvents": [{"startTime": -999999, "endTime": 32, "start": 0.5, "end": 1,
                    "start2": 0, "end2": 0.75}],
                "judgeLineRotateEvents": [{"startTime": 16, "endTime": 48, "start": 0, "end": 90}],
                "judgeLineDisappearEvents": [{"startTime": 0, "endTime": 0, "start": 1, "end": 1}],
                "speedEvents": [{"startTime": 8, "endTime": 64, "value": 2}, {"startTime": 64, "endTime": 1e9,
                    "value": 0.5}]}]}"#,
        );
        assert!(codes(&output).is_empty(), "{:?}", output.diagnostics);
        let chart = &output.document.charts[0];
        assert_eq!(chart.timing.offset, r(-1, 4));
        assert_eq!(chart.timing.tempo.changes()[0].bpm, Rational::from_integer(150));
        // Phira draws official lines 5.75 half screen heights to each side.
        assert_eq!(chart.lines.as_ref().unwrap().line_length, 5175.0);
        let layer = &lines(&output)[0].layers[0];
        // Times before 0 start at 0, and 32 units are one beat.
        assert_eq!(
            (layer.move_x[0].start, layer.move_x[0].end),
            (Rational::ZERO, Rational::ONE)
        );
        assert_eq!(values(&layer.move_x[0]), (0.0, 675.0));
        assert_eq!(values(&layer.move_y[0]), (-450.0, 225.0));
        assert_eq!(layer.rotate[0].start, r(1, 2));
        assert_eq!(values(&layer.rotate[0]), (0.0, -90.0));
        assert!(values(&layer.rotate[0]).0.is_sign_positive());
        assert_eq!(values(&layer.alpha[0]), (255.0, 255.0));
        // The first speed event starts at 0, and speeds are 4.5 times larger in RPE.
        assert_eq!(layer.speed[0].start, Rational::ZERO);
        assert_eq!(values(&layer.speed[0]), (9.0, 9.0));
        assert_eq!(layer.speed[1].start, Rational::from_integer(2));
        assert_eq!(values(&layer.speed[1]), (2.25, 2.25));
    }

    #[test]
    fn reads_packed_version_1_positions() {
        let output = read(
            r#"{"formatVersion": 1, "offset": 0, "judgeLineList": [{"bpm": 120,
                "judgeLineMoveEvents": [{"startTime": 0, "endTime": 32, "start": 440260, "end": 880520}]}]}"#,
        );
        let layer = &lines(&output)[0].layers[0];
        assert_eq!(values(&layer.move_x[0]), (0.0, 675.0));
        assert_eq!(values(&layer.move_y[0]), (0.0, 450.0));
    }

    #[test]
    fn lines_with_other_bpms_are_scaled_to_the_chart() {
        let output = read(
            r#"{"formatVersion": 3, "offset": 0, "judgeLineList": [
                {"bpm": 120, "notesAbove": [{"type": 1, "time": 32, "positionX": 0, "speed": 1}]},
                {"bpm": 240, "notesAbove": [{"type": 1, "time": 32, "positionX": 0, "speed": 1}]}]}"#,
        );
        let lines = lines(&output);
        assert_eq!(lines[0].notes[0].beat, Rational::ONE);
        // A beat at 240 BPM is half a beat at 120 BPM.
        assert_eq!(lines[1].notes[0].beat, r(1, 2));
    }

    #[test]
    fn reads_notes_above_and_below() {
        let output = read(
            r#"{"formatVersion": 3, "offset": 0, "judgeLineList": [{"bpm": 120,
                "notesAbove": [{"type": 3, "time": 64, "positionX": -4, "holdTime": 48, "speed": 2.5,
                    "floorPosition": 3.2}, {"type": 2, "time": 16, "positionX": 1, "speed": 1.5}],
                "notesBelow": [{"type": 4, "time": 32, "positionX": 8, "speed": 0.5}]}]}"#,
        );
        assert!(codes(&output).is_empty(), "{:?}", output.diagnostics);
        let notes = &lines(&output)[0].notes;
        assert_eq!(
            notes.iter().map(|note| note.kind).collect::<Vec<_>>(),
            [LineNoteKind::Drag, LineNoteKind::Flick, LineNoteKind::Hold]
        );
        assert_eq!((notes[0].side, notes[0].speed), (LineSide::Above, 1.5));
        assert_eq!((notes[1].side, notes[1].position_x), (LineSide::Below, 607.5));
        let hold = &notes[2];
        assert_eq!((hold.beat, hold.end_beat), (Rational::from_integer(2), r(7, 2)));
        assert_eq!(hold.position_x, -303.75);
        // Phira ignores the speed of holds.
        assert_eq!(hold.speed, 1.0);
        assert!(hold.id.0 > notes[1].id.0);
    }

    #[test]
    fn a_hold_ends_where_its_time_and_length_add_up_as_written() {
        // As floats, 0.1 + 0.2 is 0.30000000000000004.
        let output = read(
            r#"{"formatVersion": 3, "offset": 0, "judgeLineList": [{"bpm": 120,
                "notesAbove": [{"type": 3, "time": 0.1, "positionX": 0, "holdTime": 0.2, "speed": 1}]}]}"#,
        );
        let hold = &lines(&output)[0].notes[0];
        assert_eq!(hold.end_beat, r(3, 320));
    }

    #[test]
    fn broken_parts_are_skipped_with_warnings() {
        let output = read(
            r#"{"formatVersion": 3, "offset": "x", "judgeLineList": [{"bpm": 0,
                "judgeLineRotateEvents": [{"startTime": 10, "endTime": 5, "start": 0, "end": 1}, 3,
                    {"startTime": 0, "endTime": 1}],
                "speedEvents": "fast",
                "notesAbove": [{"type": 5, "time": 0}, {"type": 1}, 9, {"type": 3, "time": 0, "holdTime": -4}],
                "notesBelow": "none"},
                7]}"#,
        );
        assert_eq!(
            codes(&output),
            [
                "pgr.invalid_offset",
                "pgr.missing_bpm",
                "pgr.invalid_line_bpm",
                "pgr.reversed_event",
                "pgr.invalid_event",
                "pgr.invalid_event",
                "pgr.invalid_event",
                "pgr.unknown_note_type",
                "pgr.invalid_note",
                "pgr.invalid_note",
                "pgr.negative_hold",
                "pgr.invalid_note",
                "pgr.invalid_line",
            ]
        );
        let lines = lines(&output);
        assert_eq!(lines.len(), 2);
        assert!(lines[0].layers[0].rotate.is_empty());
        assert_eq!(lines[0].notes.len(), 1);
        assert_eq!(lines[0].notes[0].end_beat, Rational::ZERO);
        assert_eq!(
            output.source_map.get("chart", lines[0].notes[0].id.0),
            Some(&at("judgeLineList[0].notesAbove[3]"))
        );
    }

    #[test]
    fn unknown_versions_and_shapes_are_errors() {
        for text in [
            "[]",
            "{",
            r#"{"formatVersion": 2, "judgeLineList": []}"#,
            r#"{"judgeLineList": []}"#,
            r#"{"formatVersion": 3}"#,
        ] {
            assert!(
                matches!(Pgr.import(text.as_bytes()), Err(FormatError::Unreadable { .. })),
                "{text}"
            );
        }
    }
}
