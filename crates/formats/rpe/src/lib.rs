//! Reading and writing Re:PhiEdit (RPE) charts.
//!
//! An RPE chart is a JSON file with a tempo list (`BPMList`), metadata (`META`) and judgment lines
//! (`judgeLineList`). This crate maps one RPE file to one URC chart with a judgment line playfield. Coordinates
//! stay in RPE units: a 1350 by 900 canvas centered at the origin. Fields that URC has no place for are kept in
//! the `rpe` extension namespace and written back on export. `docs/compatibility/rpe.md` lists what is supported.
//!
//! # Examples
//!
//! ```
//! use urg_format_rpe::Rpe;
//! use urg_urc::{ChartFormat, ExportOptions};
//!
//! let json = r#"{
//!     "BPMList": [{"bpm": 120.0, "startTime": [0, 0, 1]}],
//!     "META": {"RPEVersion": 150, "name": "Example", "offset": 0, "song": "song.ogg", "newField": 1},
//!     "judgeLineList": [{
//!         "eventLayers": [{"moveXEvents": [{"start": 0.0, "end": 100.0, "easingType": 2,
//!                                           "startTime": [0, 0, 1], "endTime": [4, 0, 1]}]}],
//!         "notes": [{"type": 1, "startTime": [1, 0, 1], "endTime": [1, 0, 1], "positionX": 0.0, "above": 1}]
//!     }]
//! }"#;
//! let imported = Rpe.import(json.as_bytes())?;
//! let lines = imported.document.charts[0].lines.as_ref().expect("a judgment line playfield");
//! assert_eq!(lines.lines[0].notes.len(), 1);
//!
//! // Fields URC has no place for, such as `newField`, are written back.
//! let exported = Rpe.export(&imported.document, &ExportOptions::default())?;
//! assert!(String::from_utf8_lossy(&exported.bytes).contains("newField"));
//! # Ok::<(), urg_urc::FormatError>(())
//! ```

mod easing;
mod triples;

use serde_json::{Map, Number, Value};
use triples::Triples;
use urg_core::{Diagnostic, Location, Rational, TempoChange, TempoMap, TextPosition};
use urg_urc::line::{
    ControlPoint, Easing, EasingCurve, Event, EventLayer, EventValue, ExtendedEvents, JudgeLine, LineControls,
    LineNote, LineNoteKind, LinePlayfield, LineSide, UiElement,
};
use urg_urc::text::Source;
use urg_urc::{
    Chart, ChartFormat, Document, ExportOptions, ExportOutput, Extensions, FormatError, IdAllocator, ImportOutput,
    ObjectId, Resource, ResourceKind, SourceMap, Timing,
};

pub use easing::{curve_from_id, curve_to_id};

/// The format ID, also used as the extension namespace for RPE-only data.
pub const FORMAT_ID: &str = "rpe";

/// The version of the data this crate stores in the `rpe` extension namespace.
pub const EXTENSION_VERSION: u32 = 1;

/// The `RPEVersion` written when the source did not say.
pub const DEFAULT_RPE_VERSION: u64 = 150;

/// The `hitsound` names that Phira plays its own Tap, Flick and Drag sounds for, not a file (D816).
pub const BUILT_IN_HITSOUNDS: [&str; 3] = ["tap.mp3", "flick.mp3", "drag.mp3"];

/// The prefix of the IDs of the resources for the files that notes name as their hit sounds (D816).
pub const HITSOUND_ID: &str = "hitsound";

/// List each file that a line note of `document` names as its hit sound once, sorted, as a hit sound resource with
/// an ID from [`HITSOUND_ID`], so a host gives the chart the file and an export keeps it (D816). Phira's own three
/// names and paths that leave the chart's folder are left out. Replaces the hit sound resources the document had.
pub fn declare_hitsounds(document: &mut Document) {
    let mut named: Vec<String> = document
        .charts
        .iter()
        .filter_map(|chart| chart.lines.as_ref())
        .flat_map(|field| &field.lines)
        .flat_map(|line| &line.notes)
        .filter_map(|note| note.hitsound.clone())
        .filter(|path| !BUILT_IN_HITSOUNDS.contains(&path.as_str()))
        .filter(|path| urg_urc::validate::check_relative_path(path).is_ok())
        .collect();
    named.sort_unstable();
    named.dedup();
    document
        .resources
        .retain(|resource| resource.kind != ResourceKind::Hitsound);
    for (index, path) in named.into_iter().enumerate() {
        document.resources.push(Resource {
            rights: None,
            id: format!("{HITSOUND_ID}_{index}"),
            kind: ResourceKind::Hitsound,
            path,
            extensions: Extensions::new(),
        });
    }
}

/// The prefix of the IDs of the resources for the images that judgment lines are drawn with (D821).
pub const TEXTURE_ID: &str = "texture";

/// List each image that a judgment line of `document` is drawn with once, sorted, as a texture resource with an ID
/// from [`TEXTURE_ID`], so a host gives the chart the file and a conversion or export carries it along (D821).
/// Paths that leave the chart's folder are left out. Replaces the texture resources the document had.
pub fn declare_textures(document: &mut Document) {
    let mut named: Vec<String> = document
        .charts
        .iter()
        .filter_map(|chart| chart.lines.as_ref())
        .flat_map(|field| &field.lines)
        .filter_map(|line| line.texture.clone())
        .filter(|path| urg_urc::validate::check_relative_path(path).is_ok())
        .collect();
    named.sort_unstable();
    named.dedup();
    document
        .resources
        .retain(|resource| resource.kind != ResourceKind::Texture);
    for (index, path) in named.into_iter().enumerate() {
        document.resources.push(Resource {
            rights: None,
            id: format!("{TEXTURE_ID}_{index}"),
            kind: ResourceKind::Texture,
            path,
            extensions: Extensions::new(),
        });
    }
}

/// The RPE format adapter.
#[derive(Debug, Clone, Copy, Default)]
pub struct Rpe;

/// Converts an RPE time triple `[whole, numerator, denominator]` to beats.
///
/// # Errors
///
/// Returns a message when the value is not a list of three numbers.
pub fn beat_from_triple(value: &Value) -> Result<Rational, String> {
    let parts = value
        .as_array()
        .filter(|parts| parts.len() == 3)
        .ok_or("a time is not a list of three numbers")?;
    let mut numbers = [Rational::ZERO; 3];
    for (slot, part) in numbers.iter_mut().zip(parts) {
        *slot = match part {
            Value::Number(number) if number.is_i64() => Rational::from_integer(number.as_i64().unwrap_or(0)),
            Value::Number(number) => Rational::from_f64_decimal(number.as_f64().unwrap_or(0.0))
                .map_err(|_| "a time part is not a finite number")?,
            _ => return Err("a time part is not a number".into()),
        };
    }
    let [whole, numerator, denominator] = numbers;
    if denominator.is_zero() {
        return Ok(whole);
    }
    numerator
        .checked_div(denominator)
        .and_then(|fraction| whole.checked_add(fraction))
        .map_err(|_| "a time is too large".into())
}

/// Converts beats to an RPE time triple.
///
/// Phira reads a triple as an `i32` whole part and `u32` numerator and denominator. Use [`fit_beat`] first when the
/// value may not fit.
pub fn beat_to_triple(beat: Rational) -> Value {
    let whole = beat.floor();
    let fraction = beat.fract();
    let to_value = |n: i128| i64::try_from(n).map_or_else(|_| Value::from(n as f64), Value::from);
    Value::Array(vec![
        to_value(whole),
        to_value(fraction.numer()),
        to_value(fraction.denom()),
    ])
}

/// The default grid for a beat that does not fit an RPE triple. Crowded times use a finer grid.
pub const ROUNDING_STEPS: i128 = 1920;

/// Returns the beat as Phira can read it, and whether it had to be rounded.
///
/// A beat whose fraction needs a numerator or denominator above `u32::MAX` is rounded to the nearest
/// 1/[`ROUNDING_STEPS`] beat. Returns `None` when the whole part does not fit an `i32`.
/// When exporting a whole chart, neighboring keys may require finer rounding to preserve their order.
pub fn fit_beat(beat: Rational) -> Option<(Rational, bool)> {
    i32::try_from(beat.floor()).ok()?;
    // The fraction is reduced and strictly less than one, so a fitting denominator suffices.
    if u32::try_from(beat.denom()).is_ok() {
        return Some((beat, false));
    }
    let rounded = Rational::new(triples::nearest(beat, ROUNDING_STEPS)?, ROUNDING_STEPS).ok()?;
    i32::try_from(rounded.floor()).ok()?;
    Some((rounded, true))
}

/// Returns the signed integer milliseconds Phira accepts and the same value in exact seconds.
///
/// Ties round toward positive infinity. A package writer can put the difference from `offset` in
/// the information file without rounding independently of the inner RPE chart.
///
/// # Errors
///
/// Returns [`FormatError::Overflow`] for arithmetic overflow or a result outside signed 32-bit milliseconds.
pub fn fit_offset(offset: Rational) -> Result<(i32, Rational), FormatError> {
    let encoded = offset
        .round_to(1000)
        .map_err(|error| FormatError::Overflow(format!("RPE offset {offset} s: {error}")))?;
    let millis = encoded
        .checked_mul(Rational::from_integer(1000))
        .map_err(|error| FormatError::Overflow(format!("RPE offset {offset} s: {error}")))?;
    let value = i32::try_from(millis.numer())
        .map_err(|_| FormatError::Overflow(format!("RPE offset {offset} s exceeds signed 32-bit milliseconds")))?;
    Ok((value, encoded))
}

fn f64_value(value: f64) -> Value {
    Number::from_f64(value).map_or(Value::from(0), Value::Number)
}

/// RPE's control curves: the key on a line, the key of each point's value, and the value of the two points RPE
/// writes on every line, which change nothing.
const CONTROL_KEYS: [(&str, &str, f64); 5] = [
    ("alphaControl", "alpha", 1.0),
    ("posControl", "pos", 1.0),
    ("sizeControl", "size", 1.0),
    ("yControl", "y", 1.0),
    ("skewControl", "skew", 0.0),
];

/// The distance of the last point RPE writes by default.
const CONTROL_END: f64 = 9_999_999.0;

/// The two points RPE writes when a control curve changes nothing.
fn default_control(value: f64) -> [ControlPoint; 2] {
    [0.0, CONTROL_END].map(|distance| ControlPoint {
        distance,
        value,
        curve: EasingCurve::Linear,
    })
}

/// Reads a control curve, or returns `None` when it is not a list of points with exactly `x`, the value and an
/// optional `easing`, all numbers, so the caller can keep it as it is. The default curve reads as empty.
///
/// In RPE a point's easing leads from the point before it to this one, as Phira plays it (D294), while a URC point's
/// `curve` leads from it to the next point, so each point takes the easing of the point after it. The first point's
/// easing leads to nothing and is not kept; the last point's curve is linear.
fn control_points(value: &Value, value_key: &str, default: f64) -> Option<Vec<ControlPoint>> {
    let mut points = Vec::new();
    for item in value.as_array()? {
        let point = item.as_object()?;
        if point
            .keys()
            .any(|key| key != "x" && key != value_key && key != "easing")
        {
            return None;
        }
        let curve = match point.get("easing") {
            Some(id) => curve_from_id(id.as_i64()?)?,
            None => EasingCurve::Linear,
        };
        points.push(ControlPoint {
            distance: point.get("x")?.as_f64()?,
            value: point.get(value_key)?.as_f64()?,
            curve,
        });
    }
    if points == default_control(default) {
        points.clear();
    }
    let curves: Vec<_> = points.iter().skip(1).map(|point| point.curve).collect();
    for (point, curve) in points.iter_mut().zip(curves.into_iter().chain([EasingCurve::Linear])) {
        point.curve = curve;
    }
    Some(points)
}

/// Writes a control curve, each point with the easing that leads to it from the point before it (D294); the first
/// point's is linear.
fn control_json(points: &[ControlPoint], value_key: &str) -> Value {
    let leading = std::iter::once(EasingCurve::Linear).chain(points.iter().map(|point| point.curve));
    Value::Array(
        points
            .iter()
            .zip(leading)
            .map(|(point, curve)| {
                let mut object = Map::new();
                object.insert("easing".into(), Value::from(curve_to_id(curve)));
                object.insert(value_key.into(), f64_value(point.value));
                object.insert("x".into(), f64_value(point.distance));
                Value::Object(object)
            })
            .collect(),
    )
}

fn take(map: &mut Map<String, Value>, key: &str) -> Option<Value> {
    map.shift_remove(key)
}

fn take_f64(map: &mut Map<String, Value>, key: &str, default: f64) -> f64 {
    take(map, key).and_then(|value| value.as_f64()).unwrap_or(default)
}

fn take_string(map: &mut Map<String, Value>, key: &str) -> String {
    match take(map, key) {
        Some(Value::String(text)) => text,
        Some(Value::Number(number)) => number.to_string(),
        _ => String::new(),
    }
}

fn extensions_from(rest: Map<String, Value>) -> Extensions {
    let mut extensions = Extensions::new();
    if !rest.is_empty() {
        extensions.insert_object(FORMAT_ID, EXTENSION_VERSION, rest);
    }
    extensions
}

fn preserved(extensions: &Extensions) -> Map<String, Value> {
    extensions.object(FORMAT_ID).cloned().unwrap_or_default()
}

struct Importer {
    diagnostics: Vec<Diagnostic>,
    source_map: SourceMap,
    chart_id: String,
}

impl Importer {
    fn warn(&mut self, code: &str, message: impl Into<String>, path: &str) {
        self.diagnostics
            .push(Diagnostic::warning(code, message).at(Location::Path(path.to_owned())));
    }

    fn tempo(&mut self, list: Option<Value>) -> Result<(TempoMap, Map<String, Value>), FormatError> {
        // Sort the whole entry, including its source position. Two spellings of the same rational beat should
        // refer to the same change. Never take the first entry's BPM and the second entry's extra fields.
        let mut by_beat = std::collections::BTreeMap::new();
        if let Some(Value::Array(list)) = list {
            for (index, item) in list.into_iter().enumerate() {
                let path = format!("BPMList[{index}]");
                let mut fields = match item {
                    Value::Object(fields) => fields,
                    _ => Map::new(),
                };
                let beat = take(&mut fields, "startTime").map(|v| beat_from_triple(&v));
                let bpm = take(&mut fields, "bpm")
                    .and_then(|v| v.as_f64())
                    .map(Rational::from_f64_decimal);
                match (beat, bpm) {
                    (Some(Ok(beat)), Some(Ok(bpm))) if bpm.is_positive() => {
                        if let std::collections::btree_map::Entry::Vacant(entry) = by_beat.entry(beat) {
                            entry.insert((bpm, fields, path));
                        } else {
                            self.warn("rpe.duplicate_bpm", "a BPM already starts at this beat; skipped", &path);
                        }
                    }
                    _ => self.warn("rpe.invalid_bpm", "a BPM entry is invalid; skipped", &path),
                }
            }
        }
        let mut changes = Vec::with_capacity(by_beat.len());
        let mut extra = Map::new();
        for (mut beat, (bpm, fields, path)) in by_beat {
            if changes.is_empty() && !beat.is_zero() {
                self.warn(
                    "rpe.late_first_bpm",
                    "the first BPM does not start at beat 0; it is used from beat 0",
                    &path,
                );
                beat = Rational::ZERO;
            }
            if !fields.is_empty() {
                extra.insert(beat.to_string(), Value::Object(fields));
            }
            changes.push(TempoChange { beat, bpm });
        }
        if changes.is_empty() {
            self.warn("rpe.missing_bpm", "the chart has no valid BPM; assuming 120", "BPMList");
            changes.push(TempoChange {
                beat: Rational::ZERO,
                bpm: Rational::from_integer(120),
            });
        }
        let tempo = TempoMap::new(changes).map_err(|error| FormatError::Unreadable {
            message: format!("invalid tempo: {error}"),
            location: None,
        })?;
        Ok((tempo, extra))
    }

    fn event(&mut self, value: Value, path: &str, kind: ValueKind) -> Option<Event> {
        let Value::Object(mut map) = value else {
            self.warn("rpe.invalid_event", "an event is not an object; skipped", path);
            return None;
        };
        let start = take(&mut map, "startTime").map(|v| beat_from_triple(&v));
        let end = take(&mut map, "endTime").map(|v| beat_from_triple(&v));
        let (Some(Ok(start)), Some(Ok(end))) = (start, end) else {
            self.warn(
                "rpe.invalid_time",
                "an event has no valid start or end time; skipped",
                path,
            );
            return None;
        };
        let from = take(&mut map, "start");
        let to = take(&mut map, "end");
        let (Some(from), Some(to)) = (kind.read(from), kind.read(to)) else {
            self.warn(
                "rpe.invalid_event_value",
                "an event has values of the wrong type; skipped",
                path,
            );
            return None;
        };

        let id = take(&mut map, "easingType").and_then(|v| v.as_i64()).unwrap_or(1);
        let curve = match curve_from_id(id) {
            Some(curve) => curve,
            None => {
                // A curve between equal values changes nothing; RPE leaves such numbers in events it never eases,
                // such as the incline events of a fresh line.
                if from != to {
                    self.warn(
                        "rpe.unknown_easing",
                        format!("easing type {id} is unknown; using linear"),
                        path,
                    );
                }
                map.insert("easingType".into(), Value::from(id));
                urg_urc::line::EasingCurve::Linear
            }
        };
        let left = take_f64(&mut map, "easingLeft", 0.0);
        let right = take_f64(&mut map, "easingRight", 1.0);
        let range = (left != 0.0 || right != 1.0).then_some([left, right]);
        let bezier_on = take(&mut map, "bezier").and_then(|v| v.as_i64()).unwrap_or(0) == 1;
        let points = take(&mut map, "bezierPoints");
        let bezier = if bezier_on {
            points.and_then(|points| {
                let points: Vec<f64> = points.as_array()?.iter().filter_map(Value::as_f64).collect();
                <[f64; 4]>::try_from(points).ok()
            })
        } else {
            None
        };
        if map.get("linkgroup").and_then(Value::as_i64) == Some(0) {
            map.shift_remove("linkgroup");
        }
        Some(Event {
            start,
            end,
            from,
            to,
            easing: Easing {
                curve,
                range,
                bezier,
                expression: None,
            },
            extensions: extensions_from(map),
        })
    }

    fn events(&mut self, value: Option<Value>, path: &str, kind: ValueKind) -> Vec<Event> {
        let Some(Value::Array(items)) = value else {
            return Vec::new();
        };
        items
            .into_iter()
            .enumerate()
            .filter_map(|(index, item)| self.event(item, &format!("{path}[{index}]"), kind))
            .collect()
    }

    fn note(&mut self, value: Value, path: &str, id: ObjectId) -> Option<LineNote> {
        let Value::Object(mut map) = value else {
            self.warn("rpe.invalid_note", "a note is not an object; skipped", path);
            return None;
        };
        let beat = take(&mut map, "startTime").map(|v| beat_from_triple(&v));
        let Some(Ok(beat)) = beat else {
            self.warn("rpe.invalid_time", "a note has no valid start time; skipped", path);
            return None;
        };
        let end_beat = take(&mut map, "endTime")
            .and_then(|v| beat_from_triple(&v).ok())
            .unwrap_or(beat);
        let type_id = take(&mut map, "type").and_then(|v| v.as_i64()).unwrap_or(1);
        let kind = match type_id {
            1 => LineNoteKind::Tap,
            2 => LineNoteKind::Hold,
            3 => LineNoteKind::Flick,
            4 => LineNoteKind::Drag,
            other => {
                self.warn(
                    "rpe.unknown_note_type",
                    format!("note type {other} is unknown; read as a tap"),
                    path,
                );
                map.insert("type".into(), Value::from(other));
                LineNoteKind::Tap
            }
        };
        let end_beat = if kind == LineNoteKind::Hold {
            if end_beat < beat {
                self.warn(
                    "rpe.reversed_hold",
                    "a hold ends before it starts; it is read as ending at once",
                    path,
                );
            }
            end_beat.max(beat)
        } else {
            beat
        };
        let side = match take(&mut map, "above").and_then(|v| v.as_i64()) {
            Some(1) | None => LineSide::Above,
            Some(_) => LineSide::Below,
        };
        let is_fake = take(&mut map, "isFake").and_then(|v| v.as_i64()).unwrap_or(0) != 0;
        let hitsound = match take(&mut map, "hitsound") {
            Some(Value::String(text)) if !text.is_empty() => Some(text),
            _ => None,
        };
        let tint = take_rgb(&mut map, "tint");
        let hit_effect_tint = take_rgb(&mut map, "tintHitEffects");
        let note = LineNote {
            id,
            kind,
            beat,
            end_beat,
            position_x: take_f64(&mut map, "positionX", 0.0),
            side,
            is_fake,
            speed: take_f64(&mut map, "speed", 1.0),
            size: take_f64(&mut map, "size", 1.0),
            y_offset: take_f64(&mut map, "yOffset", 0.0),
            judge_area: take_f64(&mut map, "judgeArea", 1.0),
            visible_time: take_f64(&mut map, "visibleTime", 999_999.0),
            alpha: take_f64(&mut map, "alpha", 255.0),
            hitsound,
            tint,
            hit_effect_tint,
            extensions: extensions_from(map),
        };
        self.source_map
            .insert(self.chart_id.clone(), id.0, Location::Path(path.to_owned()));
        Some(note)
    }
}

#[derive(Debug, Clone, Copy)]
enum ValueKind {
    Number,
    Color,
    Text,
}

impl ValueKind {
    fn read(self, value: Option<Value>) -> Option<EventValue> {
        match (self, value?) {
            (Self::Number, value) => value.as_f64().map(EventValue::Number),
            (Self::Color, Value::Array(parts)) if parts.len() == 3 => {
                let mut rgb = [0_u8; 3];
                for (slot, part) in rgb.iter_mut().zip(parts) {
                    *slot = u8::try_from(part.as_f64()?.round().clamp(0.0, 255.0) as i64).ok()?;
                }
                Some(EventValue::Color(rgb))
            }
            (Self::Text, Value::String(text)) => Some(EventValue::Text(text)),
            _ => None,
        }
    }
}

const LAYER_KEYS: [&str; 5] = [
    "moveXEvents",
    "moveYEvents",
    "rotateEvents",
    "alphaEvents",
    "speedEvents",
];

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

impl ChartFormat for Rpe {
    fn id(&self) -> &'static str {
        FORMAT_ID
    }

    fn name(&self) -> &'static str {
        "Re:PhiEdit (RPE JSON)"
    }

    fn file_extensions(&self) -> &'static [&'static str] {
        &["json"]
    }

    fn detect(&self, bytes: &[u8]) -> bool {
        let text = String::from_utf8_lossy(&bytes[..bytes.len().min(1 << 16)]);
        text.trim_start().starts_with('{') && text.contains("\"META\"") && text.contains("judgeLineList")
            || text.contains("\"BPMList\"") && text.contains("judgeLineList")
    }

    #[allow(clippy::too_many_lines)]
    fn import(&self, bytes: &[u8]) -> Result<ImportOutput, FormatError> {
        let bytes = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes);
        // Phira reads a chart that is not UTF-8 with its invalid bytes replaced; reading it in the code page it was
        // saved in keeps names and texts readable (D376).
        let (decoded, encoding) = match std::str::from_utf8(bytes) {
            Ok(_) => (None, None),
            Err(_) => {
                let (text, source) = urg_urc::text::read(bytes);
                (Some(text), Some(source))
            }
        };
        let json = decoded.as_ref().map_or(bytes, String::as_bytes);
        let root: Value = serde_json::from_slice(json).map_err(|error| json_error(&error))?;
        let Value::Object(mut root) = root else {
            return Err(FormatError::Unreadable {
                message: "the chart is not a JSON object".into(),
                location: None,
            });
        };
        let mut importer = Importer {
            diagnostics: Vec::new(),
            source_map: SourceMap::new(),
            chart_id: "chart".to_owned(),
        };
        match encoding {
            Some(Source::Legacy(encoding)) => importer.diagnostics.push(Diagnostic::warning(
                "rpe.legacy_encoding",
                format!(
                    "the chart is not UTF-8; it was read as {} and is written back as UTF-8",
                    encoding.name()
                ),
            )),
            Some(Source::Invalid(error)) => importer.diagnostics.push(Diagnostic::warning(
                "rpe.invalid_utf8",
                format!("the chart is not valid UTF-8 ({error}); invalid bytes were replaced"),
            )),
            Some(Source::Utf16 { is_valid: false }) => importer.diagnostics.push(Diagnostic::warning(
                "rpe.invalid_utf16",
                "the chart is not valid UTF-16; invalid characters were replaced",
            )),
            Some(Source::Utf16 { is_valid: true } | Source::Utf8) | None => {}
        }

        let mut meta = match take(&mut root, "META") {
            Some(Value::Object(meta)) => meta,
            _ => {
                importer.warn("rpe.missing_meta", "the chart has no META object", "META");
                Map::new()
            }
        };

        let (tempo, tempo_fields) = importer.tempo(take(&mut root, "BPMList"))?;

        let offset = match take(&mut meta, "offset") {
            None => Rational::ZERO,
            Some(value) => value
                .as_f64()
                .and_then(|ms| Rational::from_f64_decimal(ms).ok())
                .and_then(|ms| ms.checked_div(Rational::from_integer(1000)).ok())
                .unwrap_or_else(|| {
                    importer.warn(
                        "rpe.invalid_offset",
                        "invalid millisecond offset; using zero",
                        "META.offset",
                    );
                    Rational::ZERO
                }),
        };

        let mut document = Document::new();
        document.metadata.title = take_string(&mut meta, "name");
        document.metadata.artist = take_string(&mut meta, "composer");
        document.metadata.illustrator = take_string(&mut meta, "illustration");
        let mut chart = Chart::new(importer.chart_id.clone(), Rational::ONE);
        chart.timing = Timing {
            offset,
            tempo,
            meters: Vec::new(),
        };
        chart.level = take_string(&mut meta, "level");
        chart.designer = take_string(&mut meta, "charter");
        for (key, id, kind) in [
            ("song", "music", ResourceKind::Music),
            ("background", "illustration", ResourceKind::Illustration),
        ] {
            let path = take_string(&mut meta, key);
            if path.is_empty() {
                continue;
            }
            document.resources.push(Resource {
                rights: None,
                id: id.into(),
                kind,
                path,
                extensions: Extensions::new(),
            });
            match kind {
                ResourceKind::Music => chart.music = Some(id.into()),
                _ => chart.illustration = Some(id.into()),
            }
        }

        let lines_value = match take(&mut root, "judgeLineList") {
            Some(Value::Array(lines)) => lines,
            _ => {
                importer.warn("rpe.missing_lines", "the chart has no judgeLineList", "judgeLineList");
                Vec::new()
            }
        };
        let mut ids = IdAllocator::new();
        let line_ids: Vec<ObjectId> = lines_value.iter().map(|_| ids.allocate()).collect::<Result<_, _>>()?;
        let mut lines = Vec::with_capacity(lines_value.len());
        for (index, value) in lines_value.into_iter().enumerate() {
            let path = format!("judgeLineList[{index}]");
            let id = line_ids[index];
            let Value::Object(mut map) = value else {
                importer.warn(
                    "rpe.invalid_line",
                    "a judgment line is not an object; replaced with an empty line",
                    &path,
                );
                lines.push(empty_line(id));
                continue;
            };
            importer
                .source_map
                .insert(importer.chart_id.clone(), id.0, Location::Path(path.clone()));
            let father = take(&mut map, "father").and_then(|v| v.as_i64()).unwrap_or(-1);
            let parent = if father < 0 {
                None
            } else if let Some(parent) = usize::try_from(father)
                .ok()
                .and_then(|i| line_ids.get(i))
                .filter(|&&p| p != id)
            {
                Some(*parent)
            } else {
                importer.warn(
                    "rpe.invalid_father",
                    format!("father line {father} does not exist; ignored"),
                    &path,
                );
                None
            };
            let mut layers = Vec::new();
            let mut layer_fields = Map::new();
            let mut keep_layers = 0;
            if let Some(Value::Array(items)) = take(&mut map, "eventLayers") {
                for (layer_index, item) in items.into_iter().enumerate() {
                    let Value::Object(mut layer) = item else {
                        layers.push(EventLayer::default());
                        continue;
                    };
                    let layer_path = format!("{path}.eventLayers[{layer_index}]");
                    let mut read = |key: &str| {
                        let value = take(&mut layer, key);
                        importer.events(value, &format!("{layer_path}.{key}"), ValueKind::Number)
                    };
                    let (move_x, move_y, rotate, alpha, speed) = (
                        read(LAYER_KEYS[0]),
                        read(LAYER_KEYS[1]),
                        read(LAYER_KEYS[2]),
                        read(LAYER_KEYS[3]),
                        read(LAYER_KEYS[4]),
                    );
                    if !layer.is_empty() {
                        layer_fields.insert(layer_index.to_string(), Value::Object(layer));
                        keep_layers = layer_index + 1;
                    }
                    layers.push(EventLayer {
                        move_x,
                        move_y,
                        rotate,
                        alpha,
                        speed,
                    });
                }
            }
            // A layer with only newer event types still owns its slot, as do any gaps before it.
            if !layer_fields.is_empty() {
                map.insert("eventLayers".into(), Value::Object(layer_fields));
            }
            while layers.len() > keep_layers && layers.last().is_some_and(|layer| *layer == EventLayer::default()) {
                layers.pop();
            }
            let mut extended = ExtendedEvents::default();
            if let Some(Value::Object(mut ext)) = take(&mut map, "extended") {
                let ext_path = format!("{path}.extended");
                extended.scale_x = importer.events(
                    take(&mut ext, "scaleXEvents"),
                    &format!("{ext_path}.scaleXEvents"),
                    ValueKind::Number,
                );
                extended.scale_y = importer.events(
                    take(&mut ext, "scaleYEvents"),
                    &format!("{ext_path}.scaleYEvents"),
                    ValueKind::Number,
                );
                extended.color = importer.events(
                    take(&mut ext, "colorEvents"),
                    &format!("{ext_path}.colorEvents"),
                    ValueKind::Color,
                );
                extended.text = importer.events(
                    take(&mut ext, "textEvents"),
                    &format!("{ext_path}.textEvents"),
                    ValueKind::Text,
                );
                extended.incline = importer.events(
                    take(&mut ext, "inclineEvents"),
                    &format!("{ext_path}.inclineEvents"),
                    ValueKind::Number,
                );
                // A line paints whenever the list is there, as Phira reads it (D815).
                extended.paint = match take(&mut ext, "paintEvents") {
                    None | Some(Value::Null) => None,
                    Some(events) => {
                        Some(importer.events(Some(events), &format!("{ext_path}.paintEvents"), ValueKind::Number))
                    }
                };
                // Phira plays a GIF texture whenever the list is there, even empty (D329).
                extended.gif = match take(&mut ext, "gifEvents") {
                    None | Some(Value::Null) => None,
                    Some(events) => {
                        Some(importer.events(Some(events), &format!("{ext_path}.gifEvents"), ValueKind::Number))
                    }
                };
                if !ext.is_empty() {
                    map.insert("extended".into(), Value::Object(ext));
                }
            }
            let mut notes = Vec::new();
            if let Some(Value::Array(items)) = take(&mut map, "notes") {
                for (note_index, item) in items.into_iter().enumerate() {
                    let note_path = format!("{path}.notes[{note_index}]");
                    let note_id = ids.allocate()?;
                    if let Some(note) = importer.note(item, &note_path, note_id) {
                        notes.push(note);
                    }
                }
            }
            notes.sort_by_key(|note| note.beat);
            map.shift_remove("numOfNotes");
            let mut controls = LineControls::default();
            for ((key, value_key, default), points) in CONTROL_KEYS.iter().zip([
                &mut controls.alpha,
                &mut controls.position_x,
                &mut controls.size,
                &mut controls.y,
                &mut controls.skew,
            ]) {
                // A curve this cannot read exactly stays in the extension data and is written back as it was.
                if let Some(read) = map
                    .get(*key)
                    .and_then(|value| control_points(value, value_key, *default))
                {
                    *points = read;
                    map.shift_remove(*key);
                }
            }
            let texture = match take(&mut map, "Texture") {
                Some(Value::String(texture)) if texture != "line.png" && !texture.is_empty() => Some(texture),
                _ => None,
            };
            // A name Phira does not know stays in the extension data and is written back as it was.
            let attach_ui = match map.get("attachUI") {
                Some(Value::Null) => {
                    map.shift_remove("attachUI");
                    None
                }
                Some(Value::String(name)) => {
                    let element = UiElement::from_rpe_name(name);
                    if element.is_some() {
                        map.shift_remove("attachUI");
                    }
                    element
                }
                _ => None,
            };
            lines.push(JudgeLine {
                id,
                name: take_string(&mut map, "Name"),
                texture,
                parent,
                rotate_with_parent: take(&mut map, "rotateWithFather")
                    .is_some_and(|v| v.as_bool().unwrap_or(v.as_i64() == Some(1))),
                offset_axes: urg_urc::line::OffsetAxes::Parent,
                attach_ui,
                z_order: take(&mut map, "zOrder")
                    .and_then(|v| v.as_i64())
                    .and_then(|v| i32::try_from(v).ok())
                    .unwrap_or(0),
                is_cover: take(&mut map, "isCover").and_then(|v| v.as_i64()).unwrap_or(1) != 0,
                bpm_factor: take_f64(&mut map, "bpmfactor", 1.0),
                layers,
                judge_layers: None,
                extended,
                controls,
                notes,
                extensions: extensions_from(map),
            });
        }
        chart.lines = Some(LinePlayfield {
            lines,
            ..LinePlayfield::default()
        });

        let mut data = Map::new();
        if !tempo_fields.is_empty() {
            data.insert("tempo".into(), Value::Object(tempo_fields));
        }
        if !meta.is_empty() {
            data.insert("meta".into(), Value::Object(meta));
        }
        if !root.is_empty() {
            data.insert("root".into(), Value::Object(root));
        }
        if !data.is_empty() {
            chart.extensions.insert_object(FORMAT_ID, EXTENSION_VERSION, data);
        }
        document.charts.push(chart);
        declare_hitsounds(&mut document);
        declare_textures(&mut document);
        Ok(ImportOutput {
            document,
            diagnostics: importer.diagnostics,
            source_map: importer.source_map,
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
        let (chart, baked) = urg_urc::animation::bake_expressions(chart, urg_urc::animation::BAKE_STEPS_PER_BEAT);
        let chart = chart.as_ref();
        let Some(playfield) = &chart.lines else {
            return Err(FormatError::NothingToExport(format!(
                "chart `{}` has no judgment line playfield",
                chart.id
            )));
        };
        let mut diagnostics = Vec::new();
        diagnostics.extend(urg_urc::noise::left_out(chart, "rpe", "RPE"));
        if baked > 0 {
            diagnostics.push(urg_urc::animation::expression_loss("rpe", "RPE", baked));
        }
        if reactive > 0 {
            diagnostics.push(urg_urc::animation::reactive_loss("rpe", "RPE", reactive));
        }
        if screen_offset > 0 {
            diagnostics.push(urg_urc::animation::screen_offset_loss("rpe", "RPE", screen_offset));
        }
        if judge_motion > 0 {
            diagnostics.push(urg_urc::animation::judge_motion_loss("rpe", "RPE", judge_motion));
        }
        diagnostics.extend(urg_urc::meter::loss("rpe", "RPE", chart));
        if (playfield.canvas_width, playfield.canvas_height)
            != (
                urg_urc::line::DEFAULT_CANVAS_WIDTH,
                urg_urc::line::DEFAULT_CANVAS_HEIGHT,
            )
        {
            diagnostics.push(Diagnostic::warning(
                "rpe.export.canvas_size",
                format!(
                    "the canvas is {}x{}; RPE uses 1350x900 and coordinates are written unscaled",
                    playfield.canvas_width, playfield.canvas_height
                ),
            ));
        }
        if !playfield.has_line_length(urg_urc::line::DEFAULT_LINE_LENGTH) {
            diagnostics.push(Diagnostic::warning(
                "rpe.export.line_length",
                format!(
                    "the judgment lines are {} canvas units long; RPE lines are always {} units long",
                    playfield.line_length,
                    urg_urc::line::DEFAULT_LINE_LENGTH
                ),
            ));
        }
        let saved = preserved(&chart.extensions);
        let mut root = saved
            .get("root")
            .and_then(Value::as_object)
            .cloned()
            .unwrap_or_default();
        let mut meta = saved
            .get("meta")
            .and_then(Value::as_object)
            .cloned()
            .unwrap_or_default();

        let mut triples = Triples::new(&chart.timing.tempo, playfield)?;
        let bpm_list: Vec<Value> = chart
            .timing
            .tempo
            .changes()
            .iter()
            .enumerate()
            .map(|(index, change)| {
                let mut entry = saved
                    .get("tempo")
                    .and_then(|tempo| tempo.get(change.beat.to_string()))
                    .and_then(Value::as_object)
                    .cloned()
                    .unwrap_or_default();
                // Compare with the decimal the reader reconstructs. Binary representation alone would
                // incorrectly flag ordinary decimal tempos such as 123.45.
                let bpm = change.bpm.to_f64();
                let Some(read) = Rational::from_f64_decimal(bpm).ok().filter(|value| value.is_positive()) else {
                    return Err(FormatError::Overflow(format!(
                        "RPE BPM {} at beat {} cannot be read back as a decimal",
                        change.bpm, change.beat
                    )));
                };
                if read != change.bpm {
                    diagnostics.push(
                        Diagnostic::warning(
                            "rpe.export.bpm_rounded",
                            format!(
                                "tempo at beat {} was rounded from {} to {bpm} BPM",
                                change.beat, change.bpm
                            ),
                        )
                        .at(Location::Path(format!("BPMList[{index}].bpm"))),
                    );
                }
                entry.insert("bpm".into(), f64_value(bpm));
                entry.insert("startTime".into(), triples.write(change.beat));
                Ok(Value::Object(entry))
            })
            .collect::<Result<_, _>>()?;
        root.insert("BPMList".into(), Value::Array(bpm_list));

        meta.entry("RPEVersion")
            .or_insert_with(|| Value::from(DEFAULT_RPE_VERSION));
        let resource_path = |id: &Option<String>| {
            id.as_deref()
                .and_then(|id| document.resource(id))
                .map(|resource| resource.path.clone())
                .unwrap_or_default()
        };
        meta.insert("background".into(), Value::String(resource_path(&chart.illustration)));
        meta.insert("charter".into(), Value::String(chart.designer.clone()));
        meta.insert("composer".into(), Value::String(document.metadata.artist.clone()));
        meta.insert(
            "illustration".into(),
            Value::String(document.metadata.illustrator.clone()),
        );
        meta.insert("level".into(), Value::String(chart.level.clone()));
        meta.insert("name".into(), Value::String(document.metadata.title.clone()));
        let offset = chart.timing.offset;
        let (millis, encoded) = fit_offset(offset)?;
        if encoded != offset {
            diagnostics.push(
                Diagnostic::warning(
                    "rpe.export.offset_rounded",
                    format!("the chart offset was rounded from {offset} s to {millis} ms for RPE"),
                )
                .at(Location::Path("META.offset".into())),
            );
        }
        meta.insert("offset".into(), Value::from(millis));
        meta.insert("song".into(), Value::String(resource_path(&chart.music)));
        root.insert("META".into(), Value::Object(meta));

        let index_of = |id: ObjectId| playfield.lines.iter().position(|line| line.id == id);
        let mut rounded_alphas = 0;
        let mut lines = Vec::with_capacity(playfield.lines.len());
        for line in &playfield.lines {
            let mut map = preserved(&line.extensions);
            map.insert("Name".into(), Value::String(line.name.clone()));
            map.insert(
                "Texture".into(),
                Value::String(line.texture.clone().unwrap_or_else(|| "line.png".into())),
            );
            map.insert("bpmfactor".into(), f64_value(line.bpm_factor));
            let layer_fields = take(&mut map, "eventLayers");
            let layers: Vec<Value> = line
                .layers
                .iter()
                .enumerate()
                .map(|(index, layer)| {
                    let mut object = layer_fields
                        .as_ref()
                        .and_then(|fields| fields.get(index.to_string()))
                        .and_then(Value::as_object)
                        .cloned()
                        .unwrap_or_default();
                    for (key, events) in
                        LAYER_KEYS
                            .iter()
                            .zip([&layer.move_x, &layer.move_y, &layer.rotate, &layer.alpha, &layer.speed])
                    {
                        // An empty array contributes an empty animation to Phira's chain, which can
                        // mask later layers. Omit only that track and keep the layer's original index.
                        if events.is_empty() {
                            object.remove(*key);
                        } else {
                            object.insert((*key).into(), track_json(events, &mut triples));
                        }
                    }
                    Value::Object(object)
                })
                .collect();
            map.insert("eventLayers".into(), Value::Array(layers));
            for ((key, value_key, default), points) in CONTROL_KEYS.iter().zip([
                &line.controls.alpha,
                &line.controls.position_x,
                &line.controls.size,
                &line.controls.y,
                &line.controls.skew,
            ]) {
                // An empty curve can stand for an unreadable original. An explicit replacement takes precedence.
                if !points.is_empty() || !map.contains_key(*key) {
                    let points = if points.is_empty() {
                        &default_control(*default)[..]
                    } else {
                        points
                    };
                    map.insert((*key).into(), control_json(points, value_key));
                }
            }
            let mut extended = map
                .get("extended")
                .and_then(Value::as_object)
                .cloned()
                .unwrap_or_default();
            for (key, events) in [
                ("scaleXEvents", &line.extended.scale_x),
                ("scaleYEvents", &line.extended.scale_y),
                ("colorEvents", &line.extended.color),
                ("textEvents", &line.extended.text),
                ("inclineEvents", &line.extended.incline),
            ] {
                if !events.is_empty() {
                    extended.insert(key.into(), track_json(events, &mut triples));
                }
            }
            if let Some(events) = &line.extended.gif {
                extended.insert("gifEvents".into(), track_json(events, &mut triples));
            }
            if let Some(events) = &line.extended.paint {
                extended.insert("paintEvents".into(), track_json(events, &mut triples));
            }
            if !extended.is_empty() {
                map.insert("extended".into(), Value::Object(extended));
            }
            let father = line
                .parent
                .and_then(index_of)
                .map_or(-1, |index| i64::try_from(index).unwrap_or(-1));
            map.insert("father".into(), Value::from(father));
            map.insert("isCover".into(), Value::from(i64::from(line.is_cover)));
            let mut notes = Vec::with_capacity(line.notes.len());
            for note in &line.notes {
                // Phira accepts u16 (including 256), but rejects a floating-point token even for 255.0.
                if !(0.0..=f64::from(u16::MAX)).contains(&note.alpha) {
                    return Err(FormatError::Overflow(format!(
                        "note {}: alpha {} is outside the RPE unsigned 16-bit range",
                        note.id.0, note.alpha
                    )));
                }
                rounded_alphas += usize::from(note.alpha.fract() != 0.0);
                #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
                let alpha = note.alpha.round() as u16;
                notes.push(note_json(note, alpha, &mut triples));
            }
            map.insert("notes".into(), Value::Array(notes));
            map.insert(
                "numOfNotes".into(),
                Value::from(line.notes.iter().filter(|note| !note.is_fake).count()),
            );
            if line.rotate_with_parent {
                map.insert("rotateWithFather".into(), Value::Bool(true));
            }
            map.insert("zOrder".into(), Value::from(line.z_order));
            if let Some(element) = line.attach_ui {
                map.insert("attachUI".into(), Value::from(element.rpe_name()));
            }
            lines.push(Value::Object(map));
        }
        root.insert("judgeLineList".into(), Value::Array(lines));
        if rounded_alphas > 0 {
            diagnostics.push(Diagnostic::warning(
                "rpe.export.alpha_rounded",
                format!("{rounded_alphas} note opacity value(s) were rounded to whole numbers for RPE"),
            ));
        }
        if triples.rounded > 0 {
            diagnostics.push(Diagnostic::warning(
                "rpe.export.beat_rounded",
                format!(
                    "{} time(s) exceeded Phira's 32-bit fractions and were rounded to the nearest \
                     1/{ROUNDING_STEPS} beat or a finer fraction to keep nearby times distinct",
                    triples.rounded
                ),
            ));
        }

        let mut bytes = serde_json::to_vec(&Value::Object(root))
            .map_err(|error| FormatError::Overflow(format!("cannot serialize the chart: {error}")))?;
        bytes.push(b'\n');
        Ok(ExportOutput { bytes, diagnostics })
    }
}

fn empty_line(id: ObjectId) -> JudgeLine {
    JudgeLine {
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
        layers: Vec::new(),
        judge_layers: None,
        extended: ExtendedEvents::default(),
        controls: Default::default(),
        notes: Vec::new(),
        extensions: Extensions::new(),
    }
}

fn value_json(value: &EventValue) -> Value {
    match value {
        EventValue::Number(number) => f64_value(*number),
        EventValue::Color(rgb) => Value::Array(rgb.iter().map(|&c| Value::from(c)).collect()),
        EventValue::Text(text) => Value::String(text.clone()),
    }
}

/// Takes a color Phira reads as three whole numbers from 0 to 255 (D332). Anything else stays in `map`, to be kept as
/// it was; `null` is taken as no color.
fn take_rgb(map: &mut Map<String, Value>, key: &str) -> Option<[u8; 3]> {
    let read = match map.get(key)? {
        Value::Null => None,
        Value::Array(items) if items.len() == 3 => {
            let mut rgb = [0; 3];
            for (channel, item) in rgb.iter_mut().zip(items) {
                *channel = item.as_u64().and_then(|value| u8::try_from(value).ok())?;
            }
            Some(rgb)
        }
        _ => return None,
    };
    map.shift_remove(key);
    read
}

/// The events of one track as RPE writes them. Phira works out how far through an event a moment is by dividing
/// by its length, so at the very beat of an event that starts and ends there it computes no value and the line
/// vanishes for that frame (D821). Such an instant change, as PEC's `cp` and a URC jump give, is written as an event
/// that holds its new value until the next event starts, or for a beat when none follows; one that a later event
/// starting at the same beat replaces is left out, and one that opens its track keeps its starting value up to the
/// jump. Phira draws the same values either way.
fn track_json(events: &[Event], triples: &mut Triples) -> Value {
    let mut written: Vec<Event> = Vec::with_capacity(events.len());
    for (index, event) in events.iter().enumerate() {
        if event.start != event.end {
            written.push(event.clone());
            continue;
        }
        // A later event that starts at the same beat takes over there anyway. After a longer event that starts at
        // the same beat the jump lasts only that instant, so it stays as written.
        let same = |other: usize| events[other].start == event.start;
        if (index + 1..events.len()).any(same) {
            continue;
        }
        if (0..index).any(same) {
            written.push(event.clone());
            continue;
        }
        let end = events
            .iter()
            .map(|later| later.start)
            .filter(|start| *start > event.start)
            .min()
            // A beat later is made from the beat as written, so that it fits Phira's fractions as that one does.
            .or_else(|| triples.encoded(event.start).checked_add(Rational::ONE).ok());
        match end {
            Some(end) => written.push(Event {
                end,
                from: event.to.clone(),
                ..event.clone()
            }),
            None => written.push(event.clone()),
        }
    }
    // Before the first event Phira shows its starting value, so when a jump opened the track the value before it
    // is kept in an event of its own.
    let opening = events.iter().map(|event| event.start).min();
    let first = opening.and_then(|start| events.iter().find(|event| event.start == start));
    let shown = opening.and_then(|start| written.iter().find(|event| event.start == start));
    if let (Some(first), Some(shown)) = (first, shown)
        && first.start == first.end
        && first.from != shown.from
    {
        let before = if first.start > Rational::ZERO {
            Some(Rational::ZERO)
        } else {
            triples.encoded(first.start).checked_sub(Rational::ONE).ok()
        };
        if let Some(before) = before {
            written.insert(
                0,
                Event {
                    start: before,
                    end: first.start,
                    to: first.from.clone(),
                    ..first.clone()
                },
            );
        }
    }
    Value::Array(written.iter().map(|event| event_json(event, triples)).collect())
}

fn event_json(event: &Event, triples: &mut Triples) -> Value {
    let mut map = preserved(&event.extensions);
    let bezier = event.easing.bezier;
    map.insert("bezier".into(), Value::from(i64::from(bezier.is_some())));
    map.insert(
        "bezierPoints".into(),
        Value::Array(bezier.unwrap_or([0.0; 4]).iter().map(|&p| f64_value(p)).collect()),
    );
    let [left, right] = event.easing.range.unwrap_or([0.0, 1.0]);
    map.insert("easingLeft".into(), f64_value(left));
    map.insert("easingRight".into(), f64_value(right));
    // Linear stands in for an unknown type until the user selects a different curve.
    if event.easing.curve != EasingCurve::Linear || !map.contains_key("easingType") {
        map.insert("easingType".into(), Value::from(curve_to_id(event.easing.curve)));
    }
    map.insert("end".into(), value_json(&event.to));
    map.insert("endTime".into(), triples.write(event.end));
    map.entry("linkgroup").or_insert_with(|| Value::from(0));
    map.insert("start".into(), value_json(&event.from));
    map.insert("startTime".into(), triples.write(event.start));
    Value::Object(map)
}

fn note_json(note: &LineNote, alpha: u16, triples: &mut Triples) -> Value {
    let mut map = preserved(&note.extensions);
    map.insert(
        "above".into(),
        Value::from(if note.side == LineSide::Above { 1 } else { 2 }),
    );
    map.insert("alpha".into(), Value::from(alpha));
    map.insert("endTime".into(), triples.write(note.end_beat));
    if let Some(hitsound) = &note.hitsound {
        map.insert("hitsound".into(), Value::String(hitsound.clone()));
    }
    if let Some(tint) = note.tint {
        map.insert("tint".into(), Value::from(tint.to_vec()));
    }
    if let Some(tint) = note.hit_effect_tint {
        map.insert("tintHitEffects".into(), Value::from(tint.to_vec()));
    }
    map.insert("isFake".into(), Value::from(i64::from(note.is_fake)));
    #[allow(clippy::float_cmp)]
    if note.judge_area != 1.0 {
        map.insert("judgeArea".into(), f64_value(note.judge_area));
    }
    map.insert("positionX".into(), f64_value(note.position_x));
    map.insert("size".into(), f64_value(note.size));
    map.insert("speed".into(), f64_value(note.speed));
    map.insert("startTime".into(), triples.write(note.beat));
    let type_id = match note.kind {
        LineNoteKind::Tap => 1,
        LineNoteKind::Hold => 2,
        LineNoteKind::Flick => 3,
        LineNoteKind::Drag => 4,
    };
    if note.kind != LineNoteKind::Tap || !map.contains_key("type") {
        map.insert("type".into(), Value::from(type_id));
    }
    map.insert("visibleTime".into(), f64_value(note.visible_time));
    map.insert("yOffset".into(), f64_value(note.y_offset));
    Value::Object(map)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r#"{
  "BPMList": [{"bpm": 120.0, "startTime": [0, 0, 1]}, {"bpm": 150.5, "startTime": [8, 1, 2]}],
  "META": {"RPEVersion": 160, "background": "bg.png", "charter": "Alice", "composer": "Bob", "id": "123",
           "illustration": "Carol", "level": "IN Lv.13", "name": "Test", "offset": -25, "song": "song.ogg"},
  "judgeLineGroup": ["Default"],
  "judgeLineList": [
    {"Group": 0, "Name": "main", "Texture": "line.png", "bpmfactor": 1.0, "father": -1, "isCover": 1, "zOrder": 0,
     "eventLayers": [
       {"alphaEvents": [{"bezier": 0, "bezierPoints": [0,0,0,0], "easingLeft": 0.0, "easingRight": 1.0,
                         "easingType": 1, "end": 255.0, "endTime": [1,0,1], "linkgroup": 0, "start": 0.0,
                         "startTime": [0,0,1]}],
        "moveXEvents": [{"easingType": 4, "start": 0.0, "end": 300.0, "startTime": [0,0,1], "endTime": [2,1,4],
                         "easingLeft": 0.25, "easingRight": 0.75}],
        "moveYEvents": [], "rotateEvents": [{"bezier": 1, "bezierPoints": [0.1, 0.2, 0.3, 0.4], "easingType": 1,
                         "start": 0.0, "end": 90.0, "startTime": [0,0,1], "endTime": [4,0,1]}],
        "speedEvents": [{"start": 10.0, "end": 10.0, "startTime": [0,0,1], "endTime": [1,0,1], "linkgroup": 0}]},
       null
     ],
     "extended": {"colorEvents": [{"start": [255, 0, 0], "end": [0, 0, 255], "startTime": [0,0,1], "endTime": [1,0,1],
                                   "easingType": 2}],
                  "textEvents": [{"start": "hi", "end": "there", "startTime": [0,0,1], "endTime": [1,0,1]}],
                  "paintEvents": [{"start": 1, "end": 1, "startTime": [0,0,1], "endTime": [1,0,1]}]},
     "notes": [
       {"above": 1, "alpha": 255, "endTime": [1,0,1], "isFake": 0, "positionX": -100.5, "size": 1.0, "speed": 1.0,
        "startTime": [1,0,1], "type": 1, "visibleTime": 999999.0, "yOffset": 0.0, "tint": [255, 128, 0],
        "tintHitEffects": [1, 2, 300]},
       {"above": 2, "alpha": 128, "endTime": [3,1,2], "isFake": 1, "positionX": 0.0, "size": 1.5, "speed": 2.0,
        "startTime": [2,0,1], "type": 2, "visibleTime": 1.0, "yOffset": 10.0, "hitsound": "a.wav"}
     ],
     "numOfNotes": 1, "alphaControl": [{"alpha": 1.0, "easing": 1, "x": 0.0}]},
    {"Name": "child", "father": 0, "rotateWithFather": true, "eventLayers": [], "notes": [
       {"type": 4, "startTime": [0,1,3], "endTime": [0,1,3], "positionX": 50.0},
       {"type": 3, "startTime": [5,0,1], "endTime": [5,0,1], "positionX": 50.0}]}
  ],
  "multiLineString": "1"
}"#;

    #[test]
    fn charts_that_are_not_utf8_are_read_in_a_legacy_code_page() {
        // 天空之城 in GBK.
        let gbk: &[u8] = &[204, 236, 191, 213, 214, 174, 179, 199];
        let (before, after) = SAMPLE.split_once("Test").unwrap();
        let chart = [before.as_bytes(), gbk, after.as_bytes()].concat();
        let output = Rpe.import(&chart).unwrap();
        assert_eq!(output.document.metadata.title, "天空之城");
        let codes: Vec<&str> = output.diagnostics.iter().map(|d| d.code.as_str()).collect();
        assert_eq!(codes, ["rpe.legacy_encoding"]);
        let chart = [before.as_bytes(), b"\xff\xff", after.as_bytes()].concat();
        let output = Rpe.import(&chart).unwrap();
        assert_eq!(output.document.metadata.title, "\u{fffd}\u{fffd}");
        assert_eq!(output.diagnostics[0].code, "rpe.invalid_utf8");
    }

    #[test]
    fn imports_lines_notes_and_events() {
        let output = Rpe.import(SAMPLE.as_bytes()).unwrap();
        assert!(output.diagnostics.is_empty(), "{:?}", output.diagnostics);
        let document = output.document;
        assert_eq!(document.metadata.title, "Test");
        let sound = document
            .resources
            .iter()
            .find(|resource| resource.kind == ResourceKind::Hitsound);
        assert_eq!(
            sound.map(|resource| (resource.id.as_str(), resource.path.as_str())),
            Some(("hitsound_0", "a.wav")),
            "the note's own hit sound is a resource the host gives the chart (D816)"
        );
        let chart = &document.charts[0];
        assert_eq!(chart.timing.offset, Rational::new(-1, 40).unwrap());
        assert_eq!(chart.timing.tempo.changes()[1].beat, Rational::new(17, 2).unwrap());
        let lines = &chart.lines.as_ref().unwrap().lines;
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[1].parent, Some(lines[0].id));
        assert!(lines[1].rotate_with_parent);
        let layer = &lines[0].layers[0];
        assert_eq!(layer.move_x[0].easing.curve, urg_urc::line::EasingCurve::QuadOut);
        assert_eq!(layer.move_x[0].easing.range, Some([0.25, 0.75]));
        assert_eq!(layer.rotate[0].easing.bezier, Some([0.1, 0.2, 0.3, 0.4]));
        assert_eq!(lines[0].extended.color[0].from, EventValue::Color([255, 0, 0]));
        let notes = &lines[0].notes;
        assert_eq!(notes[1].kind, LineNoteKind::Hold);
        assert_eq!(notes[1].end_beat, Rational::new(7, 2).unwrap());
        assert!(notes[1].is_fake);
        assert_eq!(notes[1].side, LineSide::Below);
        assert_eq!(lines[1].notes[0].beat, Rational::new(1, 3).unwrap());
        assert_eq!(lines[1].notes[1].kind, LineNoteKind::Flick);
        assert_eq!(notes[0].tint, Some([255, 128, 0]));
        // Phira cannot read 300 as a color channel, so it is kept as it was.
        assert_eq!(notes[0].hit_effect_tint, None);
        assert!(
            notes[0]
                .extensions
                .object(FORMAT_ID)
                .unwrap()
                .contains_key("tintHitEffects")
        );
        assert_eq!(
            output.source_map.get("chart", notes[1].id.0),
            Some(&Location::Path("judgeLineList[0].notes[1]".into()))
        );
    }

    #[test]
    fn a_hold_that_ends_before_it_starts_is_reported() {
        let json = r#"{"META": {"RPEVersion": 150, "offset": 0}, "BPMList": [{"bpm": 120, "startTime": [0, 0, 1]}],
            "judgeLineList": [{"eventLayers": [{}], "notes": [
                {"type": 2, "startTime": [2, 0, 1], "endTime": [1, 0, 1], "positionX": 0.0, "above": 1}]}]}"#;
        let output = Rpe.import(json.as_bytes()).unwrap();
        let note = &output.document.charts[0].lines.as_ref().unwrap().lines[0].notes[0];
        assert_eq!(note.end_beat, note.beat);
        let reversed: Vec<_> = output
            .diagnostics
            .iter()
            .filter(|diagnostic| diagnostic.code == "rpe.reversed_hold")
            .map(|diagnostic| diagnostic.location.clone())
            .collect();
        assert_eq!(reversed, [Some(Location::Path("judgeLineList[0].notes[0]".into()))]);
    }

    #[test]
    fn gif_events_are_kept_even_when_empty() {
        let line = |extended: &str| {
            format!(r#"{{"notes": [], "Texture": "a.gif", "eventLayers": [{{}}], "extended": {{{extended}}}}}"#)
        };
        let json = format!(
            r#"{{"META": {{"RPEVersion": 150, "offset": 0}}, "BPMList": [{{"bpm": 120, "startTime": [0, 0, 1]}}],
                "judgeLineList": [{}, {}, {}, {}]}}"#,
            line(r#""gifEvents": [{"start": 0, "end": 1, "startTime": [1, 0, 1], "endTime": [2, 0, 1]}]"#),
            line(r#""gifEvents": []"#),
            line(r#""gifEvents": null"#),
            line(""),
        );
        let document = Rpe.import(json.as_bytes()).unwrap().document;
        let lines = &document.charts[0].lines.as_ref().unwrap().lines;
        let gif: Vec<Option<usize>> = lines
            .iter()
            .map(|line| line.extended.gif.as_ref().map(Vec::len))
            .collect();
        assert_eq!(gif, [Some(1), Some(0), None, None]);
        assert_eq!(lines[0].extended.gif.as_ref().unwrap()[0].to, EventValue::Number(1.0));
        let text = String::from_utf8(Rpe.export(&document, &ExportOptions::default()).unwrap().bytes).unwrap();
        assert_eq!(text.matches("gifEvents").count(), 2, "{text}");
        assert_eq!(Rpe.import(text.as_bytes()).unwrap().document, document);
    }

    #[test]
    fn attached_screen_elements_are_read_and_written() {
        let line = |attach: &str| format!(r#"{{"notes": [], "eventLayers": [{{}}]{attach}}}"#);
        let json = format!(
            r#"{{"META": {{"RPEVersion": 150, "offset": 0}}, "BPMList": [{{"bpm": 120, "startTime": [0, 0, 1]}}],
                "judgeLineList": [{}, {}, {}, {}]}}"#,
            line(r#", "attachUI": "combonumber""#),
            line(r#", "attachUI": null"#),
            line(r#", "attachUI": "lives""#),
            line(""),
        );
        let document = Rpe.import(json.as_bytes()).unwrap().document;
        let lines = &document.charts[0].lines.as_ref().unwrap().lines;
        let attached: Vec<_> = lines.iter().map(|line| line.attach_ui).collect();
        assert_eq!(attached, [Some(UiElement::ComboNumber), None, None, None]);
        // A name Phira does not know is kept as it was.
        assert!(
            lines[2]
                .extensions
                .object(FORMAT_ID)
                .is_some_and(|data| data.contains_key("attachUI"))
        );
        let text = String::from_utf8(Rpe.export(&document, &ExportOptions::default()).unwrap().bytes).unwrap();
        assert!(text.contains(r#""attachUI":"combonumber""#), "{text}");
        assert!(text.contains(r#""attachUI":"lives""#), "{text}");
        assert_eq!(Rpe.import(text.as_bytes()).unwrap().document, document);
    }

    #[test]
    fn sparse_rpe_layers_omit_empty_tracks_without_shifting_the_remaining_layers() {
        let json = r#"{"META":{"RPEVersion":150,"offset":0},"BPMList":[{"bpm":120,"startTime":[0,0,1]}],
            "judgeLineList":[{"eventLayers":[
                {"moveXEvents":[{"startTime":[0,0,1],"endTime":[1,0,1],"start":0,"end":50}],"alphaEvents":[]},
                null,
                {"alphaEvents":[{"startTime":[0,0,1],"endTime":[1,0,1],"start":102,"end":102}],"custom":3}
            ]}]}"#;
        let first = Rpe.import(json.as_bytes()).unwrap().document;
        let result = Rpe.export(&first, &ExportOptions::default()).unwrap();
        let encoded: Value = serde_json::from_slice(&result.bytes).unwrap();
        let layers = encoded["judgeLineList"][0]["eventLayers"].as_array().unwrap();
        assert_eq!(layers.len(), 3);
        assert!(layers[0].get("alphaEvents").is_none());
        assert_eq!(layers[1], serde_json::json!({}));
        assert!(layers[2].get("moveXEvents").is_none());
        assert_eq!(layers[2]["alphaEvents"][0]["start"].as_f64(), Some(102.0));
        assert_eq!(layers[2]["custom"], 3);
        assert_eq!(Rpe.import(&result.bytes).unwrap().document, first);
    }

    #[test]
    fn invalid_offsets_are_reported_at_meta_instead_of_silently_changing_timing() {
        for value in [r#""later""#, "1e-70"] {
            let source = SAMPLE.replace("-25, \"song\"", &format!("{value}, \"song\""));
            let input = Rpe.import(source.as_bytes()).unwrap();
            assert_eq!(input.document.charts[0].timing.offset, Rational::ZERO);
            let warning = input.diagnostics.iter().find(|d| d.code == "rpe.invalid_offset");
            assert_eq!(
                warning.and_then(|d| d.location.as_ref()),
                Some(&Location::Path("META.offset".into()))
            );
        }
    }

    #[test]
    fn phira_reads_integer_alpha_and_millisecond_offsets() {
        let mut document = Rpe.import(SAMPLE.as_bytes()).unwrap().document;
        let chart = &mut document.charts[0];
        chart.timing.offset = Rational::new(-3, 2000).unwrap();
        let notes = &mut chart.lines.as_mut().unwrap().lines[0].notes;
        notes[0].alpha = 256.0;
        notes[1].alpha = 127.5;

        let exported = Rpe.export(&document, &ExportOptions::default()).unwrap();
        let json: Value = serde_json::from_slice(&exported.bytes).unwrap();
        let notes = &json["judgeLineList"][0]["notes"];
        assert_eq!(notes[0]["alpha"].as_u64(), Some(256));
        assert_eq!(notes[1]["alpha"].as_u64(), Some(128));
        assert_eq!(json["META"]["offset"].as_i64(), Some(-1));
        let codes: Vec<_> = exported.diagnostics.iter().map(|d| d.code.as_str()).collect();
        assert_eq!(codes, ["rpe.export.offset_rounded", "rpe.export.alpha_rounded"]);
    }

    #[test]
    fn phira_integer_limits_are_checked_before_writing() {
        let mut document = Rpe.import(SAMPLE.as_bytes()).unwrap().document;
        for offset in [i32::MIN, i32::MAX] {
            document.charts[0].timing.offset = Rational::new(i128::from(offset), 1000).unwrap();
            document.charts[0].lines.as_mut().unwrap().lines[0].notes[0].alpha = f64::from(u16::MAX);
            let output = Rpe.export(&document, &ExportOptions::default()).unwrap();
            assert!(output.diagnostics.is_empty());
            let json: Value = serde_json::from_slice(&output.bytes).unwrap();
            assert_eq!(json["META"]["offset"].as_i64(), Some(i64::from(offset)));
            let notes = &json["judgeLineList"][0]["notes"];
            assert_eq!(notes[0]["alpha"].as_u64(), Some(u64::from(u16::MAX)));
        }
        for millis in [i128::from(i32::MIN) - 1, i128::from(i32::MAX) + 1, i128::MAX] {
            document.charts[0].timing.offset = Rational::new(millis, 1000).unwrap();
            assert!(matches!(
                Rpe.export(&document, &ExportOptions::default()),
                Err(FormatError::Overflow(_))
            ));
        }
        document.charts[0].timing.offset = Rational::ZERO;
        for alpha in [-1.0, 65_536.0, f64::INFINITY, f64::NAN] {
            document.charts[0].lines.as_mut().unwrap().lines[0].notes[0].alpha = alpha;
            assert!(matches!(
                Rpe.export(&document, &ExportOptions::default()),
                Err(FormatError::Overflow(_))
            ));
        }
    }

    #[test]
    fn semantic_round_trip_keeps_unknown_fields() {
        let first = Rpe.import(SAMPLE.as_bytes()).unwrap().document;
        let exported = Rpe.export(&first, &ExportOptions::default()).unwrap();
        assert!(exported.diagnostics.is_empty());
        let text = String::from_utf8(exported.bytes).unwrap();
        for field in [
            "multiLineString",
            "judgeLineGroup",
            "paintEvents",
            "alphaControl",
            "tint",
            "\"id\":\"123\"",
        ] {
            assert!(text.contains(field), "{field} missing from {text}");
        }
        let second = Rpe.import(text.as_bytes()).unwrap();
        assert!(second.diagnostics.is_empty(), "{:?}", second.diagnostics);
        assert_eq!(first, second.document);
    }

    #[test]
    fn control_curves_read_as_typed_points_and_default_ones_as_empty() {
        let json = r#"{"BPMList":[{"bpm":120.0,"startTime":[0,0,1]}],"META":{"RPEVersion":150,"offset":0},
"judgeLineList":[{"eventLayers":[],"notes":[],
  "alphaControl":[{"alpha":1.0,"easing":1,"x":0.0},{"alpha":1.0,"easing":1,"x":9999999.0}],
  "sizeControl":[{"easing":4,"size":0.5,"x":0.0},{"easing":2,"size":1.0,"x":400.0}],
  "yControl":[{"easing":1,"x":0.0,"y":1.0,"extra":true}],
  "skewControl":[{"easing":99,"skew":0.0,"x":0.0}]}]}"#;
        let document = Rpe.import(json.as_bytes()).unwrap().document;
        let line = &document.charts[0].lines.as_ref().unwrap().lines[0];
        assert!(line.controls.alpha.is_empty(), "the default curve changes nothing");
        assert_eq!(
            line.controls.size,
            [
                ControlPoint {
                    distance: 0.0,
                    value: 0.5,
                    curve: EasingCurve::SineOut
                },
                ControlPoint {
                    distance: 400.0,
                    value: 1.0,
                    curve: EasingCurve::Linear
                }
            ]
        );
        let kept = line.extensions.object(FORMAT_ID).unwrap();
        assert!(
            kept.contains_key("yControl") && kept.contains_key("skewControl"),
            "unreadable curves stay raw"
        );
        assert!(line.controls.y.is_empty() && line.controls.skew.is_empty());

        let exported = Rpe.export(&document, &ExportOptions::default()).unwrap();
        let written: Value = serde_json::from_slice(&exported.bytes).unwrap();
        let line = &written["judgeLineList"][0];
        assert_eq!(
            line["alphaControl"][1]["x"], 9_999_999.0,
            "an empty curve is written as RPE's default"
        );
        assert_eq!(line["posControl"][0]["pos"], 1.0);
        assert_eq!(
            (&line["sizeControl"][0]["easing"], &line["sizeControl"][1]["easing"]),
            (&Value::from(1), &Value::from(2)),
            "each point is written with the easing that leads to it"
        );
        assert_eq!(line["yControl"][0]["extra"], true);
        assert_eq!(line["skewControl"][0]["easing"], 99);
        assert_eq!(Rpe.import(&exported.bytes).unwrap().document, document);
    }

    #[test]
    fn extra_bpm_fields_follow_the_normalized_beat_and_the_first_valid_entry() {
        let chart = br#"{
          "META": {},
          "BPMList": [
            {"bpm": 166, "startTime": [4, 2, 4], "label": "chorus"},
            {"bpm": 90, "startTime": [1, 0, 1], "label": "intro", "muted": false},
            {"bpm": 180, "startTime": [4, 1, 2], "label": "duplicate"},
            {"bpm": 0, "startTime": [6, 0, 1], "label": "invalid"}
          ],
          "judgeLineList": []
        }"#;
        let output = Rpe.import(chart).unwrap();
        let json = urg_urc::package::document_to_json(&output.document).unwrap();
        let mut document = urg_urc::package::parse_document(&json).unwrap();
        let timing = &mut document.charts[0].timing;
        let mut changes = timing.tempo.changes().to_vec();
        changes[1].bpm = Rational::from(155);
        changes.insert(
            1,
            TempoChange {
                beat: Rational::from(2),
                bpm: Rational::from(100),
            },
        );
        timing.tempo = TempoMap::new(changes).unwrap();
        let exported = Rpe.export(&document, &ExportOptions::default()).unwrap();
        let written: Value = serde_json::from_slice(&exported.bytes).unwrap();
        let entries = written["BPMList"].as_array().unwrap();
        assert_eq!(entries.len(), 3);
        assert_eq!(entries[0]["label"], "intro");
        assert_eq!(entries[0]["muted"], false);
        assert!(entries[1].get("label").is_none());
        assert_eq!(entries[2]["label"], "chorus");
        assert_eq!(entries[2]["bpm"], 155.0);
        let path = |code| {
            output
                .diagnostics
                .iter()
                .find(|d| d.code == code)
                .unwrap()
                .location
                .as_ref()
                .unwrap()
                .to_string()
        };
        assert_eq!(path("rpe.late_first_bpm"), "BPMList[1]");
        assert_eq!(path("rpe.duplicate_bpm"), "BPMList[2]");
        assert_eq!(path("rpe.invalid_bpm"), "BPMList[3]");
    }

    #[test]
    fn extra_layer_fields_survive_urc_and_edits_even_without_known_events() {
        let chart = br#"{
          "META": {}, "BPMList": [{"bpm": 120, "startTime": [0, 0, 1]}],
          "judgeLineList": [{"eventLayers": [
            {"flags": {"enabled": false}, "moveXEvents": [
                {"start": 1, "end": 3, "startTime": [0,0,1], "endTime": [1,0,1]}
            ]},
            null,
            {"newEvents": [{"a": null}]},
            null
          ]}]
        }"#;
        let output = Rpe.import(chart).unwrap();
        let json = urg_urc::package::document_to_json(&output.document).unwrap();
        let mut document = urg_urc::package::parse_document(&json).unwrap();
        let line = &mut document.charts[0].lines.as_mut().unwrap().lines[0];
        line.layers[0].move_x[0].to = EventValue::Number(4.0);
        let saved = Rpe.export(&document, &ExportOptions::default()).unwrap();
        let written: Value = serde_json::from_slice(&saved.bytes).unwrap();
        let layers = written["judgeLineList"][0]["eventLayers"].as_array().unwrap();
        assert_eq!(layers.len(), 3);
        assert_eq!(layers[0]["flags"]["enabled"], false);
        assert_eq!(layers[0]["moveXEvents"][0]["end"], 4.0);
        assert!(layers[1].get("newEvents").is_none());
        assert_eq!(layers[2]["newEvents"], serde_json::json!([{"a":null}]));
        let again = Rpe.import(&saved.bytes).unwrap();
        assert_eq!(
            Rpe.export(&again.document, &ExportOptions::default()).unwrap().bytes,
            saved.bytes
        );
    }

    #[test]
    fn changing_the_fallback_overrides_an_unknown_note_kind_easing_or_control_curve() {
        let input = br#"{
          "META": {}, "BPMList": [{"bpm": 120, "startTime": [0, 0, 1]}],
          "judgeLineList": [{
            "notes": [{"type": 95, "startTime": [0,0,1], "label": "keep"}],
            "eventLayers": [{"moveXEvents": [
              {"start": 0, "end": 1, "startTime": [0,0,1], "endTime": [1,0,1], "easingType": 99, "extra": 41}
            ]}],
            "yControl": [{"x": 0, "y": 1, "easing": 92}]
          }]
        }"#;
        let mut document = Rpe.import(input).unwrap().document;
        let export_line = |doc: &Document| {
            let exported = Rpe.export(doc, &ExportOptions::default()).unwrap();
            let mut out: Value = serde_json::from_slice(&exported.bytes).unwrap();
            out["judgeLineList"][0].take()
        };
        let saved = export_line(&document);
        assert_eq!(saved["notes"][0]["type"], 95);
        assert_eq!(saved["eventLayers"][0]["moveXEvents"][0]["easingType"], 99);
        assert_eq!(saved["yControl"][0]["easing"], 92);

        let line = &mut document.charts[0].lines.as_mut().unwrap().lines[0];
        line.notes[0].kind = LineNoteKind::Flick;
        line.layers[0].move_x[0].easing.curve = EasingCurve::SineOut;
        line.controls.y.push(ControlPoint {
            distance: 0.0,
            value: 0.4,
            curve: EasingCurve::Linear,
        });
        let saved = export_line(&document);
        assert_eq!(saved["notes"][0]["type"], 3);
        assert_eq!(saved["notes"][0]["label"], "keep");
        let motion = &saved["eventLayers"][0]["moveXEvents"][0];
        assert_eq!(motion["easingType"], 2);
        assert_eq!(motion["extra"], 41);
        assert_eq!(saved["yControl"][0]["y"], 0.4);
    }

    #[test]
    fn broken_parts_are_skipped_with_warnings() {
        let chart = r#"{
  "BPMList": [{"bpm": 100, "startTime": [2, 0, 1]}],
  "judgeLineList": [{"eventLayers": [{"moveXEvents": [
      5,
      {"startTime": [0, 0, 1]},
      {"startTime": [0, 0, 1], "endTime": [1, 0, 1], "start": "far", "end": 1},
      {"startTime": [0, 0, 1], "endTime": [1, 0, 1], "start": 0, "end": 1, "easingType": 99},
      {"startTime": [1.5, 0, 1], "endTime": [2, 0, 1], "start": 1, "end": 2}
    ]}],
    "notes": [3, {"type": 1}, {"startTime": [1, 0, 1], "type": 9}]}]
}"#;
        let output = Rpe.import(chart.as_bytes()).expect("reads");
        let mut codes: Vec<&str> = output.diagnostics.iter().map(|d| d.code.as_str()).collect();
        codes.sort_unstable();
        assert_eq!(
            codes,
            [
                "rpe.invalid_event",
                "rpe.invalid_event_value",
                "rpe.invalid_note",
                "rpe.invalid_time",
                "rpe.invalid_time",
                "rpe.late_first_bpm",
                "rpe.missing_meta",
                "rpe.unknown_easing",
                "rpe.unknown_note_type",
            ]
        );
        let chart = &output.document.charts[0];
        assert_eq!(chart.timing.tempo.changes()[0].beat, Rational::ZERO);
        let line = &chart.lines.as_ref().expect("lines").lines[0];
        // The unknown easing reads as linear, and a fractional whole part of a time is kept.
        let starts: Vec<Rational> = line.layers[0].move_x.iter().map(|event| event.start).collect();
        assert_eq!(starts, [Rational::ZERO, Rational::new(3, 2).unwrap()]);
        assert_eq!(line.notes.len(), 1);
        assert_eq!(line.notes[0].kind, LineNoteKind::Tap);
        // Both unknown numbers are written back as they were.
        let exported = Rpe.export(&output.document, &ExportOptions::default()).expect("writes");
        let text = String::from_utf8(exported.bytes).expect("UTF-8");
        assert!(text.contains("\"easingType\":99"), "{text}");
        assert!(text.contains("\"type\":9,"), "{text}");

        // RPE leaves editor numbers in events that never change, such as the incline of a fresh line. Phira does
        // not read them, and a curve between equal values changes nothing, so they are kept without a warning.
        let still = br#"{"BPMList": [{"bpm": 120, "startTime": [0, 0, 1]}], "META": {"RPEVersion": 150},
            "judgeLineList": [{"extended": {"inclineEvents": [
                {"startTime": [0, 0, 1], "endTime": [1, 0, 1], "start": 0.0, "end": 0.0, "easingType": 31}]}}]}"#;
        let output = Rpe.import(still).expect("reads");
        assert!(output.diagnostics.iter().all(|d| d.code != "rpe.unknown_easing"));
        let exported = Rpe.export(&output.document, &ExportOptions::default()).expect("writes");
        assert!(String::from_utf8_lossy(&exported.bytes).contains("\"easingType\":31"));

        let output = Rpe.import(br#"{"BPMList": [], "META": {}}"#).expect("reads");
        let codes: Vec<&str> = output.diagnostics.iter().map(|d| d.code.as_str()).collect();
        assert!(codes.contains(&"rpe.missing_lines"), "{codes:?}");
        assert!(
            output.document.charts[0]
                .lines
                .as_ref()
                .is_none_or(|lines| lines.lines.is_empty())
        );
    }

    #[test]
    fn note_tints_are_read_and_written_and_other_colors_are_kept_as_they_were() {
        let chart = r#"{
  "BPMList": [{"bpm": 120, "startTime": [0, 0, 1]}],
  "META": {"name": 7, "RPEVersion": 160},
  "judgeLineList": [{"extended": {"textEvents": [
      {"startTime": [0, 0, 1], "endTime": [1, 0, 1], "start": 5, "end": "x"}
    ]},
    "notes": [
      {"type": 1, "startTime": [0, 0, 1], "endTime": [0, 0, 1], "tint": [255, 0, 128], "tintHitEffects": [1, 2, 3]},
      {"type": 1, "startTime": [1, 0, 1], "endTime": [1, 0, 1], "tint": null},
      {"type": 1, "startTime": [2, 0, 1], "endTime": [2, 0, 1], "tint": "red", "tintHitEffects": [300, 0, 0]}
    ]}]
}"#;
        let output = Rpe.import(chart.as_bytes()).expect("reads");
        let codes: Vec<&str> = output.diagnostics.iter().map(|d| d.code.as_str()).collect();
        assert_eq!(codes, ["rpe.invalid_event_value"]);
        assert_eq!(output.document.metadata.title, "7");
        let notes = &output.document.charts[0].lines.as_ref().expect("lines").lines[0].notes;
        let tints: Vec<_> = notes.iter().map(|note| (note.tint, note.hit_effect_tint)).collect();
        assert_eq!(
            tints,
            [(Some([255, 0, 128]), Some([1, 2, 3])), (None, None), (None, None)]
        );
        let exported = Rpe.export(&output.document, &ExportOptions::default()).expect("writes");
        let text = String::from_utf8(exported.bytes).expect("UTF-8");
        for written in [
            "\"tint\":[255,0,128]",
            "\"tintHitEffects\":[1,2,3]",
            "\"tint\":\"red\"",
            "\"tintHitEffects\":[300,0,0]",
        ] {
            assert!(text.contains(written), "{written} missing from {text}");
        }
        assert_eq!(text.matches("\"tint\"").count(), 2, "{text}");
    }

    #[test]
    fn invalid_json_reports_a_position() {
        let Err(FormatError::Unreadable {
            location: Some(Location::Text { position, .. }),
            ..
        }) = Rpe.import(b"{\n  \"META\": [,\n}")
        else {
            panic!("expected an unreadable error with a position");
        };
        assert_eq!(position.line, 2);
    }

    #[test]
    fn triples_convert_both_ways() {
        for beat in [
            Rational::ZERO,
            Rational::new(17, 2).unwrap(),
            Rational::new(-1, 3).unwrap(),
        ] {
            assert_eq!(beat_from_triple(&beat_to_triple(beat)).unwrap(), beat);
        }
        assert_eq!(
            beat_from_triple(&serde_json::json!([3, 1, 0])).unwrap(),
            Rational::from_integer(3)
        );
    }

    #[test]
    fn beats_beyond_phira_are_rounded_on_export() {
        let mut document = Rpe.import(SAMPLE.as_bytes()).unwrap().document;
        let ugly = Rational::new(144_592_839_599, 4_294_967_311).unwrap();
        let lines = document.charts[0].lines.as_mut().unwrap();
        lines.lines[0].notes[0].beat = ugly;
        lines.lines[0].notes[0].end_beat = ugly;
        let exported = Rpe.export(&document, &ExportOptions::default()).unwrap();
        assert!(
            exported
                .diagnostics
                .iter()
                .any(|diagnostic| diagnostic.code == "rpe.export.beat_rounded"),
            "{:?}",
            exported.diagnostics
        );
        let back = Rpe.import(&exported.bytes).unwrap().document;
        let expected = ugly.round_to(ROUNDING_STEPS).unwrap();
        let notes = &back.charts[0].lines.as_ref().unwrap().lines[0].notes;
        assert!(notes.iter().any(|note| note.beat == expected), "{notes:?}");
        assert_eq!(
            fit_beat(Rational::new(7, 2).unwrap()),
            Some((Rational::new(7, 2).unwrap(), false))
        );
        assert_eq!(fit_beat(Rational::from_integer(i64::from(i32::MAX) + 1)), None);
        let almost_one = Rational::new(i128::MAX - 1, i128::MAX).unwrap();
        assert_eq!(fit_beat(almost_one), Some((Rational::ONE, true)));
    }

    #[test]
    fn an_instant_event_at_a_rounded_beat_is_held_on_the_rounded_grid() {
        let mut document = Rpe.import(SAMPLE.as_bytes()).unwrap().document;
        let ugly = Rational::new(144_592_839_599, 4_294_967_311).unwrap();
        let lines = document.charts[0].lines.as_mut().unwrap();
        let layer = &mut lines.lines[0].layers[0];
        // One jump that opens the track and one that ends it, both between Phira's fractions.
        let jump = |beat: Rational, from: f64, to: f64| Event {
            start: beat,
            end: beat,
            from: EventValue::Number(from),
            to: EventValue::Number(to),
            easing: Easing::LINEAR,
            extensions: Extensions::new(),
        };
        layer.rotate = vec![jump(ugly, 10.0, 20.0)];
        let exported = Rpe.export(&document, &ExportOptions::default()).unwrap();
        let root: Value = serde_json::from_slice(&exported.bytes).unwrap();
        let fits = |triple: &Value| {
            triple.as_array().is_some_and(|parts| {
                parts[1..]
                    .iter()
                    .all(|part| part.as_u64().is_some_and(|n| n <= u32::MAX.into()))
            })
        };
        let events = root["judgeLineList"][0]["eventLayers"][0]["rotateEvents"]
            .as_array()
            .unwrap();
        assert!(events.len() >= 2, "{events:?}");
        for event in events {
            assert!(fits(&event["startTime"]) && fits(&event["endTime"]), "{event}");
        }
        let back = Rpe.import(&exported.bytes).unwrap().document;
        let rotate = &back.charts[0].lines.as_ref().unwrap().lines[0].layers[0].rotate;
        let rounded = ugly.round_to(ROUNDING_STEPS).unwrap();
        assert!(rotate.iter().any(|event| event.start == rounded), "{rotate:?}");
    }

    #[test]
    fn crowded_times_keep_the_tempo_and_parent_child_motion_in_sync() {
        let source = r#"{
            "META":{"RPEVersion":170,"offset":500},
            "BPMList":[{"bpm":120,"startTime":[0,0,1]},
                       {"bpm":240,"startTime":[0,1,4294967296],"label":"fast"}],
            "judgeLineList":[
                {"eventLayers":[{"moveXEvents":[{"start":0,"end":120,
                    "startTime":[0,1,10000],"endTime":[0,500001,5000000000]}]}]},
                {"father":0,"rotateWithFather":true,
                 "eventLayers":[null,{"alphaEvents":[{"start":0,"end":255,
                    "startTime":[0,1,10000],"endTime":[0,500001,5000000000]}]}],
                 "extended":{"gifEvents":[{"start":0,"end":1,
                    "startTime":[0,1,4294967296],"endTime":[0,500001,5000000000]}]},
                 "notes":[{"type":2,"isFake":1,"visibleTime":1,
                            "startTime":[0,1,10000],"endTime":[0,500001,5000000000]},
                          {"type":2,"isFake":0,"visibleTime":1,"startTime":[4,0,1],"endTime":[8,0,1]}]}
            ]}"#;
        let document = Rpe.import(source.as_bytes()).unwrap().document;
        let exported = Rpe.export(&document, &ExportOptions::default()).unwrap();
        assert_eq!(exported.diagnostics.len(), 1);
        assert_eq!(exported.diagnostics[0].code, "rpe.export.beat_rounded");
        let back = Rpe.import(&exported.bytes).unwrap();
        assert!(back.diagnostics.is_empty(), "{:?}", back.diagnostics);
        let chart = &back.document.charts[0];
        let changes = chart.timing.tempo.changes();
        assert_eq!(changes.len(), 2);
        assert_eq!(changes[1].bpm, Rational::from(240));
        let lines = &chart.lines.as_ref().unwrap().lines;
        let child = &lines[1];
        assert_eq!(child.parent, Some(lines[0].id));
        assert!(child.rotate_with_parent);
        let fake = &child.notes[0];
        assert!(fake.is_fake && fake.kind == LineNoteKind::Hold);
        assert_eq!(fake.beat, Rational::new(1, 10000).unwrap());
        assert!(fake.end_beat > fake.beat);
        let movement = &lines[0].layers[0].move_x[0];
        let alpha = &child.layers[1].alpha[0];
        let gif = &child.extended.gif.as_ref().unwrap()[0];
        assert_eq!((movement.start, movement.end), (fake.beat, fake.end_beat));
        assert_eq!((alpha.start, alpha.end), (fake.beat, fake.end_beat));
        assert_eq!((gif.start, gif.end), (changes[1].beat, fake.end_beat));
        let hold = &child.notes[1];
        let at = |beat| chart.timing.audio_seconds_at(beat).unwrap().to_f64();
        assert!((at(hold.beat) - hold.visible_time - 0.5).abs() < 1e-8);
        assert!((at(hold.end_beat) - 2.5).abs() < 1e-8);
        let encoded: Value = serde_json::from_slice(&exported.bytes).unwrap();
        assert_eq!(encoded["BPMList"][1]["label"], "fast");
        assert_eq!(encoded["judgeLineList"][1]["numOfNotes"], 1);
        assert_eq!(
            Rpe.export(&back.document, &ExportOptions::default()).unwrap().bytes,
            exported.bytes
        );
    }

    #[test]
    fn near_zero_keys_are_distinct_in_phira_even_across_lines() {
        let source = r#"{
            "META":{},"BPMList":[{"bpm":120,"startTime":[0,0,1]}],
            "judgeLineList":[
                {"notes":[{"type":1,"startTime":[-1,4294967295,4294967296]},
                          {"type":4,"startTime":[0,1,4294967296],"isFake":1}]},
                {"notes":[{"type":3,"startTime":[0,1,4294967297]}]}
            ]}"#;
        let document = Rpe.import(source.as_bytes()).unwrap().document;
        let exported = Rpe.export(&document, &ExportOptions::default()).unwrap();
        let encoded: Value = serde_json::from_slice(&exported.bytes).unwrap();
        let lines = &encoded["judgeLineList"];
        let keys = [
            &lines[0]["notes"][0]["startTime"],
            &encoded["BPMList"][0]["startTime"],
            &lines[1]["notes"][0]["startTime"],
            &lines[0]["notes"][1]["startTime"],
        ];
        let times = keys.map(phira_time);
        assert!(times.windows(2).all(|pair| pair[0] < pair[1]), "{times:?}");
        assert!(times.iter().all(|beat| beat.abs() < 1e-8));
    }

    fn phira_time(value: &Value) -> f64 {
        let (whole, n, d) = serde_json::from_value::<(i32, u32, u32)>(value.clone()).unwrap();
        assert!(n < d);
        f64::from(whole) + f64::from(n) / f64::from(d)
    }

    #[test]
    fn a_smaller_denominator_can_fit_between_adjacent_grid_points() {
        // The two crowded ranges need a successor after 1/u32::MAX and a predecessor before
        // 2/u32::MAX respectively. Neither range has a free point on the fine grid.
        let source = r#"{"META":{},"judgeLineList":[],"BPMList":[
            {"bpm":120,"startTime":[0,0,1]},
            {"bpm":121,"startTime":[0,1,4294967295]},
            {"bpm":122,"startTime":[0,2,8589934589]},
            {"bpm":123,"startTime":[0,1,4294967293]},
            {"bpm":124,"startTime":[0,1,2147483649]},
            {"bpm":125,"startTime":[0,3,6442450945]},
            {"bpm":126,"startTime":[0,2,4294967295]}]}"#;
        let document = Rpe.import(source.as_bytes()).unwrap().document;
        let exported = Rpe.export(&document, &ExportOptions::default()).unwrap();
        let encoded: Value = serde_json::from_slice(&exported.bytes).unwrap();
        let list = encoded["BPMList"].as_array().unwrap();
        assert_eq!(list[2]["startTime"], serde_json::json!([0, 1, 4294967294_u32]));
        assert_eq!(list[5]["startTime"], serde_json::json!([0, 1, 2147483648_u32]));
        assert!(
            list.windows(2)
                .all(|w| phira_time(&w[0]["startTime"]) < phira_time(&w[1]["startTime"]))
        );
        let back = Rpe.import(&exported.bytes).unwrap();
        assert!(back.diagnostics.is_empty());
        let original = document.charts[0].timing.tempo.changes();
        let restored = back.document.charts[0].timing.tempo.changes();
        assert_eq!(original.len(), restored.len());
        for (a, b) in original.iter().zip(restored) {
            assert_eq!(a.bpm, b.bpm);
            assert!(a.beat.checked_sub(b.beat).unwrap().abs() <= Rational::new(1, 3840).unwrap());
            if a.beat.denom() <= i128::from(u32::MAX) {
                assert_eq!(a.beat, b.beat);
            }
        }
        assert_eq!(
            Rpe.export(&back.document, &ExportOptions::default()).unwrap().bytes,
            exported.bytes
        );
    }

    #[test]
    fn impossible_tempo_gaps_and_unreadable_bpm_values_are_rejected() {
        // There is no positive triple smaller than 1/u32::MAX. The two exact keys must not move.
        let source = r#"{"META":{},"judgeLineList":[],"BPMList":[
            {"bpm":120,"startTime":[0,0,1]},{"bpm":180,"startTime":[0,1,4294967296]},
            {"bpm":240,"startTime":[0,1,4294967295]}]}"#;
        let mut document = Rpe.import(source.as_bytes()).unwrap().document;
        assert!(matches!(
            Rpe.export(&document, &ExportOptions::default()),
            Err(FormatError::Overflow(_))
        ));
        document.charts[0].timing.tempo = TempoMap::constant(Rational::new(1, i128::MAX).unwrap()).unwrap();
        assert!(matches!(
            Rpe.export(&document, &ExportOptions::default()),
            Err(FormatError::Overflow(_))
        ));
    }

    #[test]
    fn fine_rounding_still_advances_the_phira_clock_at_large_beats() {
        let source = r#"{"META":{},"BPMList":[{"bpm":120,"startTime":[0,0,1]}],
            "judgeLineList":[{"notes":[
                {"type":2,"startTime":[4194304,0,1],"endTime":[4194304,1,4294967296]},
                {"type":2,"startTime":[4194304,4294967295,4294967296],"endTime":[4194305,0,1]}
            ]}]}"#;
        let document = Rpe.import(source.as_bytes()).unwrap().document;
        let exported = Rpe.export(&document, &ExportOptions::default()).unwrap();
        let encoded: Value = serde_json::from_slice(&exported.bytes).unwrap();
        for note in encoded["judgeLineList"][0]["notes"].as_array().unwrap() {
            let duration = phira_time(&note["endTime"]) - phira_time(&note["startTime"]);
            assert!(duration > 0.0 && duration < 1e-8, "{note}");
        }
    }

    #[test]
    fn export_names_a_missing_or_unsuitable_chart() {
        let document = Rpe.import(SAMPLE.as_bytes()).unwrap().document;
        let unknown = ExportOptions {
            chart: Some("missing".into()),
        };
        assert!(matches!(
            Rpe.export(&document, &unknown),
            Err(FormatError::UnknownChart(id)) if id == "missing"
        ));
        let mut ring = document.clone();
        ring.charts[0].lines = None;
        let named = ExportOptions {
            chart: Some(ring.charts[0].id.clone()),
        };
        for options in [named, ExportOptions::default()] {
            assert!(matches!(
                Rpe.export(&ring, &options),
                Err(FormatError::NothingToExport(_))
            ));
        }
    }
}
