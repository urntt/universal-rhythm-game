//! Reading and writing Simai charts (`maidata.txt`).
//!
//! A `maidata.txt` file holds song metadata and up to seven difficulties, each as `&inote_N=` note text. This
//! crate maps every difficulty to a URC chart with a ring playfield. The behavior follows the Simai language as
//! documented by its community and as read by MajSimai; `docs/compatibility/simai.md` lists what is supported.
//!
//! Round trips are semantic: exporting an imported file gives the same notes, timing and metadata, written in a
//! canonical layout.
//!
//! # Examples
//!
//! ```
//! use urg_format_simai::Simai;
//! use urg_urc::{ChartFormat, ExportOptions};
//!
//! let text = "&title=Example\n&inote_5=(120){4}1,2h[4:1],3-7[8:1],B2,E\n";
//! let imported = Simai.import(text.as_bytes())?;
//! assert!(imported.diagnostics.is_empty());
//! let chart = imported.document.chart("master").expect("&inote_5 is the master chart");
//! assert_eq!(chart.ring.as_ref().map(|ring| ring.notes.len()), Some(4));
//!
//! // Exporting writes the same notes back in a canonical layout.
//! let exported = Simai.export(&imported.document, &ExportOptions::default())?;
//! let again = Simai.import(&exported.bytes)?;
//! assert_eq!(again.document.charts, imported.document.charts);
//! # Ok::<(), urg_urc::FormatError>(())
//! ```

pub mod folder;
mod maidata;
mod parse;
pub mod text;
mod write;

use std::collections::{BTreeMap, BTreeSet};

use serde_json::{Map, Value};
use urg_core::{Diagnostic, Location, Rational, TempoMap, TextPosition};
use urg_urc::ring::RingPlayfield;
use urg_urc::text::Source;
use urg_urc::{
    Chart, ChartFormat, Document, ExportOptions, ExportOutput, FormatError, IdAllocator, ImportOutput, SourceMap,
    Timing,
};

pub use parse::{Comment, ParsedChart, Signature, parse_chart};
pub use write::{write_chart, write_chart_with_trailing_comments};

/// The format ID, also used as the extension namespace for Simai-only data.
pub const FORMAT_ID: &str = "simai";

/// The version of the data this crate stores in the `simai` extension namespace.
pub const EXTENSION_VERSION: u32 = 1;

/// The chart IDs and display names of difficulties 1 to 7.
pub const DIFFICULTIES: [(&str, &str); 7] = [
    ("easy", "Easy"),
    ("basic", "Basic"),
    ("advanced", "Advanced"),
    ("expert", "Expert"),
    ("master", "Master"),
    ("remaster", "Re:Master"),
    ("original", "Original"),
];

/// Commands this crate turns into URC fields. Everything else is kept and written back as is.
fn is_known(key: &str) -> bool {
    matches!(key, "title" | "artist" | "des" | "first" | "wholebpm")
        || ["inote_", "lv_", "des_", "first_"]
            .iter()
            .any(|prefix| key.strip_prefix(prefix).is_some_and(|n| n.parse::<u32>().is_ok()))
}

/// The Simai format adapter.
#[derive(Debug, Clone, Copy, Default)]
pub struct Simai;

fn chart_identity(index: u32) -> (String, String) {
    match usize::try_from(index)
        .ok()
        .and_then(|i| i.checked_sub(1))
        .and_then(|i| DIFFICULTIES.get(i))
    {
        Some((id, name)) => ((*id).to_owned(), (*name).to_owned()),
        None => (format!("inote_{index}"), String::new()),
    }
}

/// The text of `bytes`: UTF-16 when they start with its byte order mark, as MajSimai reads them (D364), UTF-8 when
/// they are valid UTF-8, and otherwise GBK or Shift-JIS as MajdataPlay picks them ([`urg_urc::text::read`], D368),
/// with a warning naming it. Bytes that are not valid in any of these are replaced, with a warning.
fn decode(bytes: &[u8], diagnostics: &mut Vec<Diagnostic>) -> String {
    let (text, source) = urg_urc::text::read(bytes);
    match source {
        Source::Utf8 | Source::Utf16 { is_valid: true } => {}
        Source::Utf16 { is_valid: false } => diagnostics.push(Diagnostic::warning(
            "simai.invalid_utf16",
            "the file is not valid UTF-16; invalid characters were replaced",
        )),
        Source::Legacy(encoding) => diagnostics.push(Diagnostic::warning(
            "simai.legacy_encoding",
            format!(
                "the file is not UTF-8; it was read as {} and is written back as UTF-8",
                encoding.name()
            ),
        )),
        Source::Invalid(error) => diagnostics.push(Diagnostic::warning(
            "simai.invalid_utf8",
            format!("the file is not valid UTF-8 ({error}); invalid bytes were replaced"),
        )),
    }
    text
}

fn push_line(out: &mut String, key: &str, value: &str) {
    out.push('&');
    out.push_str(key);
    out.push('=');
    // Preserve multi-line messages. An edited continuation that looks like a command must stay
    // inside the value, including when whitespace precedes its ampersand (see maidata::split).
    for (index, line) in value.split('\n').enumerate() {
        let line = line.strip_suffix('\r').unwrap_or(line);
        if index != 0 {
            out.push(if line.trim_start().starts_with('&') { ' ' } else { '\n' });
        }
        if line.contains('\r') {
            out.push_str(&line.replace('\r', " "));
        } else {
            out.push_str(line);
        }
    }
    out.push('\n');
}

fn decimal(value: Rational, diagnostics: &mut Vec<Diagnostic>) -> String {
    value.to_decimal_string().unwrap_or_else(|| {
        diagnostics.push(Diagnostic::warning(
            "simai.export.inexact_number",
            format!("offset {value} has no exact decimal form"),
        ));
        format!("{}", value.to_f64())
    })
}

fn chart_extension(chart: &Chart) -> Option<&Map<String, Value>> {
    chart.extensions.object(FORMAT_ID)
}

struct Values(BTreeMap<String, (String, TextPosition)>);

impl Values {
    fn get(&self, key: &str) -> Option<&str> {
        self.0
            .get(key)
            .map(|(value, _)| value.as_str())
            .filter(|value| !value.is_empty())
    }

    fn offset(&self, key: &str, diagnostics: &mut Vec<Diagnostic>) -> Option<Rational> {
        let (value, position) = self.0.get(key)?;
        if value.is_empty() {
            return None;
        }
        match Rational::parse_decimal(value) {
            Ok(offset) => Some(offset),
            Err(_) => {
                diagnostics.push(
                    Diagnostic::warning(
                        "simai.invalid_offset",
                        format!("`&{key}={value}` is not a number; ignored"),
                    )
                    .at(Location::Text {
                        section: None,
                        position: *position,
                    }),
                );
                None
            }
        }
    }
}

/// Where one chart will be written in a Simai file or an AstroDX level.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct ExportDifficulty<'a> {
    /// The existing URC chart ID.
    pub chart: &'a str,
    /// The number N of the written `&inote_N` field.
    pub number: u32,
    /// The chart ID a Simai reader will assign to this difficulty.
    pub read_id: String,
}

/// Plans the same difficulty assignments as [`Simai::export`], excluding charts the writer will skip.
/// The actual export still needs to encode each chart and report any approximations.
///
/// # Errors
///
/// Returns an error when the requested ID is missing or no selected chart has a ring playfield.
pub fn export_difficulties<'a>(
    document: &'a Document,
    options: &ExportOptions,
) -> Result<Vec<ExportDifficulty<'a>>, FormatError> {
    let chosen = choose_difficulties(document, options, &mut Vec::new())?;
    Ok(chosen
        .into_iter()
        .map(|(number, chart)| ExportDifficulty {
            chart: &chart.id,
            number,
            read_id: chart_identity(number).0,
        })
        .collect())
}

fn choose_difficulties<'a>(
    document: &'a Document,
    options: &ExportOptions,
    diagnostics: &mut Vec<Diagnostic>,
) -> Result<Vec<(u32, &'a Chart)>, FormatError> {
    let charts: Vec<&Chart> = match &options.chart {
        Some(id) => vec![
            document
                .chart(id)
                .ok_or_else(|| FormatError::UnknownChart(id.clone()))?,
        ],
        None => document.charts.iter().collect(),
    };
    let mut chosen: Vec<(u32, &Chart)> = Vec::new();
    let mut used = BTreeSet::new();
    let mut pending = Vec::new();
    for chart in charts {
        if chart.ring.is_none() {
            diagnostics.push(Diagnostic::info(
                "simai.export.no_ring",
                format!(
                    "chart `{}` has no ring playfield; convert it first to include it",
                    chart.id
                ),
            ));
            continue;
        }
        let wanted = chart_extension(chart)
            .and_then(|data| data.get("difficulty"))
            .and_then(Value::as_u64)
            .and_then(|n| u32::try_from(n).ok())
            .or_else(|| {
                DIFFICULTIES
                    .iter()
                    .position(|(id, _)| *id == chart.id)
                    .and_then(|i| u32::try_from(i + 1).ok())
            });
        match wanted {
            Some(index) if used.insert(index) => chosen.push((index, chart)),
            _ => pending.push(chart),
        }
    }
    for chart in pending {
        match (1..=7).find(|index| !used.contains(index)) {
            Some(index) => {
                used.insert(index);
                diagnostics.push(Diagnostic::info(
                    "simai.export.assigned_difficulty",
                    format!("chart `{}` is written as `&inote_{index}`", chart.id),
                ));
                chosen.push((index, chart));
            }
            None => diagnostics.push(Diagnostic::warning(
                "simai.export.too_many_charts",
                format!("chart `{}` skipped: all seven difficulties are used", chart.id),
            )),
        }
    }
    if chosen.is_empty() {
        return Err(FormatError::NothingToExport("no chart has a ring playfield".into()));
    }
    chosen.sort_by_key(|(index, _)| *index);
    Ok(chosen)
}

impl ChartFormat for Simai {
    fn id(&self) -> &'static str {
        FORMAT_ID
    }

    fn name(&self) -> &'static str {
        "Simai (maidata.txt)"
    }

    fn file_extensions(&self) -> &'static [&'static str] {
        &["txt"]
    }

    fn detect(&self, bytes: &[u8]) -> bool {
        let head = &bytes[..bytes.len().min(1 << 20)];
        match urg_urc::text::utf16_with_mark(head) {
            Some((text, _)) => text.contains("&inote_"),
            None => String::from_utf8_lossy(head).contains("&inote_"),
        }
    }

    fn import(&self, bytes: &[u8]) -> Result<ImportOutput, FormatError> {
        let mut diagnostics = Vec::new();
        let text = decode(bytes, &mut diagnostics);
        let commands = maidata::split(&text);
        if commands.is_empty() {
            return Err(FormatError::Unreadable {
                message: "no `&key=value` commands found".into(),
                location: None,
            });
        }

        let mut document = Document::new();
        let mut values = Values(BTreeMap::new());
        let mut preserved = Vec::new();
        let mut inotes = Vec::new();
        for command in &commands {
            if let Some(index) = command.key.strip_prefix("inote_").and_then(|n| n.parse::<u32>().ok()) {
                inotes.push((index, command));
            } else if is_known(&command.key) {
                values
                    .0
                    .insert(command.key.clone(), (command.value.trim().to_owned(), command.position));
            } else {
                preserved.push(Value::Array(vec![
                    Value::String(command.key.clone()),
                    Value::String(command.value.clone()),
                ]));
            }
        }
        document.metadata.title = values.get("title").unwrap_or_default().to_owned();
        document.metadata.artist = values.get("artist").unwrap_or_default().to_owned();
        document.metadata.display_bpm = values.get("wholebpm").map(str::to_owned);
        if !preserved.is_empty() {
            let mut data = Map::new();
            data.insert("commands".into(), Value::Array(preserved));
            document
                .metadata
                .extensions
                .insert_object(FORMAT_ID, EXTENSION_VERSION, data);
        }

        let global_offset = values.offset("first", &mut diagnostics).unwrap_or(Rational::ZERO);
        let fallback_bpm = values
            .get("wholebpm")
            .and_then(|value| Rational::parse_decimal(value).ok())
            .filter(|bpm| bpm.is_positive())
            .unwrap_or_else(|| Rational::from_integer(parse::FALLBACK_BPM));

        let mut source_map = SourceMap::new();
        let mut seen = BTreeSet::new();
        for (index, command) in inotes {
            if !seen.insert(index) {
                diagnostics.push(
                    Diagnostic::warning(
                        "simai.duplicate_difficulty",
                        format!("`&inote_{index}` appears twice; the later one is ignored"),
                    )
                    .at(Location::Text {
                        section: None,
                        position: command.position,
                    }),
                );
                continue;
            }
            let section = format!("inote_{index}");
            let mut ids = IdAllocator::new();
            let parsed = parse::parse_chart(&command.value, command.position, &section, &mut ids, fallback_bpm);
            diagnostics.extend(parsed.diagnostics);
            let tempo = if parsed.tempo.is_empty() {
                TempoMap::constant(fallback_bpm)
            } else {
                TempoMap::new(parsed.tempo)
            }
            .map_err(|error| FormatError::Unreadable {
                message: format!("invalid tempo in {section}: {error}"),
                location: Some(Location::Text {
                    section: Some(section.clone()),
                    position: command.position,
                }),
            })?;

            let (id, name) = chart_identity(index);
            let mut chart = Chart::new(id, Rational::ONE);
            chart.name = name;
            chart.level = values.get(&format!("lv_{index}")).unwrap_or_default().to_owned();
            chart.designer = values
                .get(&format!("des_{index}"))
                .or_else(|| values.get("des"))
                .unwrap_or_default()
                .to_owned();
            let offset = values
                .offset(&format!("first_{index}"), &mut diagnostics)
                .unwrap_or(global_offset);
            // `||s3/4` comments become the chart's own time signatures (D230).
            let meters = parsed.signatures.iter().map(|signature| signature.meter()).collect();
            chart.timing = Timing { offset, tempo, meters };

            let mut notes = parsed.notes;
            notes.sort_by_key(|(note, _)| note.beat);
            for (note, position) in &notes {
                source_map.insert(
                    chart.id.clone(),
                    note.id.0,
                    Location::Text {
                        section: Some(section.clone()),
                        position: *position,
                    },
                );
            }
            chart.ring = Some(RingPlayfield {
                notes: notes.into_iter().map(|(note, _)| note).collect(),
                speed_changes: parsed.speed_changes,
            });
            let mut data = Map::new();
            data.insert("difficulty".into(), Value::from(index));
            set_text_fields(&mut data, parsed.end_beat, parsed.comments, parsed.trailing_comments);
            chart.extensions.insert_object(FORMAT_ID, EXTENSION_VERSION, data);
            document.charts.push(chart);
        }
        Ok(ImportOutput {
            document,
            diagnostics,
            source_map,
        })
    }

    fn export(&self, document: &Document, options: &ExportOptions) -> Result<ExportOutput, FormatError> {
        let mut diagnostics = Vec::new();
        let chosen = choose_difficulties(document, options, &mut diagnostics)?;

        let mut out = String::new();
        let metadata = &document.metadata;
        push_line(&mut out, "title", &metadata.title);
        if !metadata.artist.is_empty() {
            push_line(&mut out, "artist", &metadata.artist);
        }
        if let Some(bpm) = &metadata.display_bpm {
            push_line(&mut out, "wholebpm", bpm);
        }
        let offsets: BTreeSet<Rational> = chosen.iter().map(|(_, chart)| chart.timing.offset).collect();
        let shared_offset = (offsets.len() == 1).then(|| chosen[0].1.timing.offset);
        if let Some(offset) = shared_offset {
            let text = decimal(offset, &mut diagnostics);
            push_line(&mut out, "first", &text);
        }
        let designers: BTreeSet<&str> = chosen.iter().map(|(_, chart)| chart.designer.as_str()).collect();
        let shared_designer = if designers.len() == 1 {
            designers.first().copied().filter(|d| !d.is_empty())
        } else {
            None
        };
        if let Some(designer) = shared_designer {
            push_line(&mut out, "des", designer);
        }
        if let Some(commands) = metadata
            .extensions
            .object(FORMAT_ID)
            .and_then(|data| data.get("commands"))
            .and_then(Value::as_array)
        {
            for command in commands {
                if let Some([Value::String(key), Value::String(value)]) = command.as_array().map(Vec::as_slice) {
                    push_line(&mut out, key, value);
                }
            }
        }
        for (index, chart) in &chosen {
            if !chart.level.is_empty() {
                push_line(&mut out, &format!("lv_{index}"), &chart.level);
            }
            if designers.len() > 1 && !chart.designer.is_empty() {
                push_line(&mut out, &format!("des_{index}"), &chart.designer);
            }
            if shared_offset.is_none() {
                let text = decimal(chart.timing.offset, &mut diagnostics);
                push_line(&mut out, &format!("first_{index}"), &text);
            }
        }
        for (index, chart) in &chosen {
            let Some(ring) = &chart.ring else { continue };
            let (text, chart_diagnostics) = note_text(chart, ring);
            if urg_core::diagnostics::has_errors(&chart_diagnostics) {
                return Err(FormatError::Overflow(chart.id.clone()));
            }
            diagnostics.extend(chart_diagnostics);
            push_line(&mut out, &format!("inote_{index}"), "");
            out.push_str(&text);
        }
        Ok(ExportOutput {
            bytes: out.into_bytes(),
            diagnostics,
        })
    }
}

/// Keep a full import and the editor's per-difficulty replacement on the same extension layout.
fn set_text_fields(
    data: &mut Map<String, Value>,
    end: Option<Rational>,
    comments: Vec<Comment>,
    trailing_comments: Vec<String>,
) {
    // Current signatures live in timing.meters. Remove the old fallback when the text is replaced.
    for key in ["end_beat", "comments", "trailing_comments", "signatures"] {
        data.remove(key);
    }
    if let Some(end) = end {
        data.insert("end_beat".into(), Value::String(end.to_string()));
    }
    if !comments.is_empty() {
        let entries = comments
            .into_iter()
            .map(|comment| serde_json::json!({ "beat": comment.beat.to_string(), "text": comment.text }))
            .collect();
        data.insert("comments".into(), Value::Array(entries));
    }
    if !trailing_comments.is_empty() {
        let entries = trailing_comments.into_iter().map(Value::String).collect();
        data.insert("trailing_comments".into(), Value::Array(entries));
    }
}

/// Writes the note text of a chart with its end mark, time signatures and comments.
fn note_text(chart: &Chart, ring: &RingPlayfield) -> (String, Vec<Diagnostic>) {
    let end = chart_extension(chart)
        .and_then(|data| data.get("end_beat"))
        .and_then(Value::as_str)
        .and_then(|text| text.parse::<Rational>().ok());
    let signatures = signatures_of(chart);
    let comments = chart_extension(chart)
        .and_then(|data| data.get("comments"))
        .map(comments_from)
        .unwrap_or_default();
    let trailing: Vec<_> = chart_extension(chart)
        .and_then(|data| data.get("trailing_comments"))
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(str::to_owned)
        .collect();
    write_chart_with_trailing_comments(
        &chart.id,
        &chart.timing.tempo,
        ring,
        end,
        &signatures,
        &comments,
        &trailing,
    )
}

/// The chart's time signatures. Files written before D230 kept them in the `signatures` extension field, which is
/// read when the chart has none of its own.
fn signatures_of(chart: &Chart) -> Vec<Signature> {
    if !chart.timing.meters.is_empty() {
        // A part of 0 cannot be written as a signature Simai reads back.
        return chart
            .timing
            .meters
            .iter()
            .filter(|meter| meter.numerator > 0 && meter.denominator > 0)
            .copied()
            .map(Signature::from)
            .collect();
    }
    chart_extension(chart)
        .and_then(|data| data.get("signatures"))
        .map(signatures_from)
        .unwrap_or_default()
}

/// Reads the `signatures` extension field, skipping entries that are not well formed.
fn signatures_from(value: &Value) -> Vec<Signature> {
    let part = |entry: &Value, key: &str| {
        entry
            .get(key)
            .and_then(Value::as_u64)
            .and_then(|value| u32::try_from(value).ok())
            .filter(|&value| value > 0)
    };
    value
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|entry| {
            Some(Signature {
                beat: entry.get("beat")?.as_str()?.parse().ok()?,
                numerator: part(entry, "numerator")?,
                denominator: part(entry, "denominator")?,
            })
        })
        .collect()
}

/// Reads the `comments` extension field, skipping entries that are not well formed.
fn comments_from(value: &Value) -> Vec<Comment> {
    value
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|entry| {
            Some(Comment {
                beat: entry.get("beat")?.as_str()?.parse().ok()?,
                text: entry.get("text")?.as_str()?.to_owned(),
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = "&title=Test Song\n&artist=Someone\n&first=0.25\n&des=Alice\n&demo_seek=10\n\
&lv_4=10\n&lv_5=13+\n&des_5=Bob\n\
&inote_4=(150){4}1,2/3,4h[4:1],{8}5-1[8:1],B1f,C,\n,E\n\
&inote_5=(150){8}1bx,2$,3`4`5,1-5[8:1]*-3[160#2],2q7-4[3##8:3],(180)\n{4}<HS*1.5>Ch[#1.5],1V35b[4:1],E\n";

    fn round_trip(text: &str) -> (Document, Document) {
        let first = Simai.import(text.as_bytes()).unwrap();
        assert!(first.diagnostics.is_empty(), "{:?}", first.diagnostics);
        let exported = Simai.export(&first.document, &ExportOptions::default()).unwrap();
        assert!(exported.diagnostics.is_empty(), "{:?}", exported.diagnostics);
        let text = String::from_utf8(exported.bytes).unwrap();
        let second = Simai.import(text.as_bytes()).unwrap();
        assert!(second.diagnostics.is_empty(), "{:?}\n{text}", second.diagnostics);
        (first.document, second.document)
    }

    #[test]
    fn imports_metadata_and_difficulties() {
        let output = Simai.import(SAMPLE.as_bytes()).unwrap();
        let document = output.document;
        assert_eq!(document.metadata.title, "Test Song");
        assert_eq!(document.charts.len(), 2);
        let expert = &document.charts[0];
        assert_eq!(
            (expert.id.as_str(), expert.name.as_str(), expert.level.as_str()),
            ("expert", "Expert", "10")
        );
        assert_eq!(expert.designer, "Alice");
        assert_eq!(document.charts[1].designer, "Bob");
        assert_eq!(expert.timing.offset, Rational::new(1, 4).unwrap());
        assert_eq!(output.source_map.len(), 7 + 9);
    }

    #[test]
    fn reads_utf16_with_its_byte_order_mark() {
        let text = "&title=星\n&inote_5=(120){4}1,2,E\n";
        let units = || text.encode_utf16();
        let little: Vec<u8> = [0xff, 0xfe]
            .into_iter()
            .chain(units().flat_map(u16::to_le_bytes))
            .collect();
        let big: Vec<u8> = [0xfe, 0xff]
            .into_iter()
            .chain(units().flat_map(u16::to_be_bytes))
            .collect();
        for bytes in [little, big] {
            assert!(Simai.detect(&bytes));
            let output = Simai.import(&bytes).unwrap();
            assert!(output.diagnostics.is_empty(), "{:?}", output.diagnostics);
            assert_eq!(output.document.metadata.title, "星");
            assert_eq!(output.document.charts[0].ring.as_ref().unwrap().notes.len(), 2);
        }
        // A lone surrogate and an odd byte at the end are replaced, with a warning.
        let mut broken = vec![0xff, 0xfe];
        broken.extend(units().flat_map(u16::to_le_bytes));
        broken.extend([0x00, 0xd8, 0x41]);
        let output = Simai.import(&broken).unwrap();
        assert_eq!(output.diagnostics[0].code, "simai.invalid_utf16");
    }

    #[test]
    fn reads_gbk_and_shift_jis_as_majdataplay_does() {
        let read = |title: &[u8]| {
            let mut bytes = b"&title=".to_vec();
            bytes.extend_from_slice(title);
            bytes.extend_from_slice(b"\n&inote_5=(120){4}1,2,E\n");
            let output = Simai.import(&bytes).unwrap();
            let messages: Vec<String> = output.diagnostics.iter().map(|d| d.message.clone()).collect();
            (output.document.metadata.title, messages)
        };
        // 天空之城 in GBK, which Shift-JIS cannot read.
        let (title, messages) = read(&[204, 236, 191, 213, 214, 174, 179, 199]);
        assert_eq!(title, "天空之城");
        assert!(messages[0].contains("GBK"), "{messages:?}");
        // 星空の歌 in Shift-JIS, which GBK also reads, but as other characters; the kana decide.
        let (title, messages) = read(&[144, 175, 139, 243, 130, 204, 137, 204]);
        assert_eq!(title, "星空の歌");
        assert!(messages[0].contains("Shift-JIS"), "{messages:?}");
        // Half-width katakana are rare in Japanese titles and common in GBK read as Shift-JIS, so GBK wins.
        let (title, _) = read(&[130, 204, 177, 178]);
        assert_ne!(title, "のｱｲ");
        // Bytes that neither code page reads are replaced as invalid UTF-8.
        let output = Simai.import(b"&title=\xff\xff\n&inote_5=(120)1,E\n").unwrap();
        assert_eq!(output.diagnostics[0].code, "simai.invalid_utf8");
    }

    #[test]
    fn describes_itself() {
        assert_eq!(
            (Simai.id(), Simai.name(), Simai.file_extensions()),
            ("simai", "Simai (maidata.txt)", &["txt"][..])
        );
    }

    #[test]
    fn whole_bpm_starts_a_chart_without_its_own() {
        let output = Simai.import(b"&title=T\n&wholebpm=180\n&inote_1={4}1,2,E\n").unwrap();
        let tempo = &output.document.charts[0].timing.tempo;
        assert_eq!(tempo.changes()[0].bpm, Rational::from_integer(180));
        assert_eq!(
            output.diagnostics[0].message,
            "notes come before the first `(bpm)`; assuming 180 BPM"
        );
        // A difficulty with no notes and no `(bpm)` gets it too.
        let output = Simai.import(b"&title=T\n&wholebpm=90\n&inote_1=E\n").unwrap();
        assert_eq!(
            output.document.charts[0].timing.tempo.changes()[0].bpm,
            Rational::from_integer(90)
        );
        let output = Simai.import(b"&title=T\n&wholebpm=fast\n&inote_1={4}1,2,E\n").unwrap();
        let tempo = &output.document.charts[0].timing.tempo;
        assert_eq!(tempo.changes()[0].bpm, Rational::from_integer(120));
    }

    #[test]
    fn the_whole_bpm_and_offsets_of_each_difficulty_are_written_back() {
        let text =
            b"&title=T\n&wholebpm=180\n&first_2=0.5\n&first_5=1.25\n&inote_2=(180){4}1,E\n&inote_5=(180){4}2,E\n";
        let first = Simai.import(text).unwrap().document;
        let offsets: Vec<Rational> = first.charts.iter().map(|chart| chart.timing.offset).collect();
        assert_eq!(offsets, [Rational::new(1, 2).unwrap(), Rational::new(5, 4).unwrap()]);
        let exported = Simai.export(&first, &ExportOptions::default()).unwrap();
        let written = String::from_utf8(exported.bytes).unwrap();
        for line in ["&wholebpm=180\n", "&first_2=0.5\n", "&first_5=1.25\n"] {
            assert!(written.contains(line), "{line} missing from {written}");
        }
        assert!(!written.contains("&first="), "{written}");
        let second = Simai.import(written.as_bytes()).unwrap().document;
        assert_eq!(second.metadata.display_bpm.as_deref(), Some("180"));
        let offsets_again: Vec<Rational> = second.charts.iter().map(|chart| chart.timing.offset).collect();
        assert_eq!(offsets_again, offsets);
    }

    #[test]
    fn difficulty_plan_uses_the_writer_order_reserved_slots_and_selected_id() -> Result<(), FormatError> {
        let mut document = Simai.import(SAMPLE.as_bytes())?.document;
        let mut extra = document.charts[0].clone();
        extra.id = "story".to_owned();
        // Reserve difficulty 4 for the first chart. A duplicate request must use a free slot.
        document.charts.push(extra);
        document.charts[1].id = "easy".to_owned();
        let options = ExportOptions::default();
        let plan = export_difficulties(&document, &options)?;
        let written = Simai.export(&document, &options)?;
        let read = Simai.import(&written.bytes)?;
        assert_eq!(
            plan.iter()
                .map(|slot| (slot.chart, slot.number, slot.read_id.as_str()))
                .collect::<Vec<_>>(),
            [("story", 1, "easy"), ("expert", 4, "expert"), ("easy", 5, "master")]
        );
        for slot in plan {
            let original = document.chart(slot.chart).expect("source chart");
            let decoded = read.document.chart(&slot.read_id).expect("assigned chart");
            assert_eq!(decoded.level, original.level);
        }
        let selected = ExportOptions {
            chart: Some("story".into()),
        };
        let plan = export_difficulties(&document, &selected)?;
        assert_eq!(plan.len(), 1);
        assert_eq!(plan[0].read_id, "expert");
        assert!(
            export_difficulties(
                &document,
                &ExportOptions {
                    chart: Some("missing".into())
                }
            )
            .is_err()
        );
        assert!(export_difficulties(&Document::new(), &options).is_err());
        Ok(())
    }

    #[test]
    fn charts_beyond_seven_difficulties_are_skipped() {
        let mut document = Simai.import(b"&title=T\n&inote_1=(120){4}1,E\n").unwrap().document;
        let chart = document.charts[0].clone();
        document.charts = (0..8)
            .map(|index| {
                let mut chart = chart.clone();
                chart.id = format!("extra{index}");
                chart.extensions = urg_urc::Extensions::new();
                chart
            })
            .collect();
        let exported = Simai.export(&document, &ExportOptions::default()).unwrap();
        let codes: Vec<&str> = exported.diagnostics.iter().map(|d| d.code.as_str()).collect();
        assert_eq!(
            codes
                .iter()
                .filter(|code| **code == "simai.export.assigned_difficulty")
                .count(),
            7
        );
        assert_eq!(codes.last(), Some(&"simai.export.too_many_charts"));
        let plan = export_difficulties(&document, &ExportOptions::default()).expect("seven written charts");
        assert_eq!(plan.len(), 7);
        assert!(plan.iter().all(|slot| slot.chart != "extra7"));
        let text = String::from_utf8(exported.bytes).unwrap();
        assert!(text.contains("&inote_7=") && !text.contains("&inote_8="), "{text}");
    }

    #[test]
    fn multiline_messages_retain_line_breaks_and_repeated_commands() {
        let text = "&title=Song\r\n&smsg=first\r\n  next\r\n\r\nlast\r\n&smsg=again\r\n&inote_2=(120){4}1,E\r\n";
        let (original, written) = round_trip(text);
        assert_eq!(written.metadata.extensions, original.metadata.extensions);
    }

    #[test]
    fn edited_multiline_fields_cannot_add_a_difficulty() {
        let mut document = Simai.import(SAMPLE.as_bytes()).unwrap().document;
        document.metadata.title = "Song\r\n  &inote_1=(150){4}2,E\nnew line".into();
        let bytes = Simai.export(&document, &ExportOptions::default()).unwrap().bytes;
        let written = Simai.import(&bytes).unwrap().document;
        assert_eq!(written.charts.len(), 2);
        assert!(written.metadata.title.ends_with("\nnew line"));
    }

    #[test]
    fn semantic_round_trip() {
        let (first, second) = round_trip(SAMPLE);
        assert_eq!(first, second);
    }

    #[test]
    fn ignore_speed_marks_on_slide_tracks_survive_a_round_trip() {
        let text = "&inote_1=(120){4}1c-5[8:1]*-3c[8:1],E\n";
        let document = Simai.import(text.as_bytes()).unwrap().document;
        let exported = Simai.export(&document, &ExportOptions::default()).unwrap();
        let written = String::from_utf8(exported.bytes).unwrap();
        assert!(written.contains("1c-5[8:1]*-3c[8:1]"), "{written}");
        let (first, second) = round_trip(text);
        assert_eq!(first, second);
    }

    #[test]
    fn slide_code_survives_a_round_trip() {
        let text = "&inote_1=(120){4}1A357K1[2:1],1B3Q05K6[2:1],2-4A6K8[8:1],3CK3b[4:1],E\n";
        let document = Simai.import(text.as_bytes()).unwrap().document;
        let exported = Simai.export(&document, &ExportOptions::default()).unwrap();
        let written = String::from_utf8(exported.bytes).unwrap();
        for slide in ["1A357K1[2:1]", "1B3Q05K6[2:1]", "2-4A6K8[8:1]", "3CK3b[4:1]"] {
            assert!(written.contains(slide), "{slide} in {written}");
        }
        let (first, second) = round_trip(text);
        assert_eq!(first, second);
    }

    #[test]
    fn time_signatures_survive_a_round_trip() {
        let text = "&inote_1=(120){4}||s3/4\n1,2,3,{8}4,||s5/8\n5,,6,E\n";
        let document = Simai.import(text.as_bytes()).unwrap().document;
        let exported = Simai.export(&document, &ExportOptions::default()).unwrap();
        let written = String::from_utf8(exported.bytes).unwrap();
        assert!(written.contains("||s3/4\n(120)"), "{written}");
        assert!(written.contains("||s5/8\n"), "{written}");
        let (first, second) = round_trip(text);
        assert_eq!(first, second);
    }

    #[test]
    fn the_end_marker_never_joins_a_note_moved_to_its_beat() {
        let mut doc = Simai.import(b"&inote_4=(120){4}1,E").expect("import").document;
        doc.charts[0].ring.as_mut().expect("ring").notes[0].beat = Rational::ONE;
        let result = Simai.export(&doc, &ExportOptions::default()).expect("export");
        let written = String::from_utf8(result.bytes).expect("UTF-8");
        let read = Simai.import(written.as_bytes()).expect("read back");
        assert_eq!(read.document.charts[0].ring, doc.charts[0].ring, "{written}");
        assert!(
            result
                .diagnostics
                .iter()
                .any(|item| item.code == "simai.export.end_moved")
        );
        assert!(read.diagnostics.is_empty(), "{:?}", read.diagnostics);
        assert_eq!(
            chart_extension(&read.document.charts[0]).expect("extension")["end_beat"],
            "2"
        );
    }

    #[test]
    fn trailing_comments_stay_after_the_end_marker_and_with_their_difficulty() {
        let input = "&inote_4=(120){4}E3,1,E || first, / and || pipes  \r\n  ||s3/4\r\n||\r\n\
                     &inote_5=(130){4}B2,E\n|| 尾声 🎶\n";
        let (doc, reread) = round_trip(input);
        assert_eq!(doc, reread);
        let chart = &doc.charts[0];
        assert!(chart.timing.meters.is_empty());
        assert_eq!(chart.ring.as_ref().expect("ring").notes.len(), 2);
        let data = chart_extension(chart).expect("extension");
        assert_eq!(data["end_beat"], "2");
        assert_eq!(
            data["trailing_comments"],
            serde_json::json!([" first, / and || pipes", "s3/4", ""])
        );
        let output = text::chart_text(&doc.charts[1]).expect("chart");
        assert!(output.text.ends_with("E\n|| 尾声 🎶\n"), "{}", output.text);
        let edited = text::apply_chart_text(chart, "(130){4}2,E || new\n").expect("edit");
        assert!(edited.diagnostics.is_empty());
        let new_data = chart_extension(&edited.chart).expect("extension");
        assert_eq!(new_data["trailing_comments"], serde_json::json!([" new"]));
        let removed = text::apply_chart_text(&edited.chart, "(130){4}3,E").expect("remove");
        assert!(
            chart_extension(&removed.chart)
                .expect("extension")
                .get("trailing_comments")
                .is_none()
        );
    }

    #[test]
    fn trailing_comments_keep_only_marked_text_when_ignored_tokens_follow_the_end() {
        let input = "&inote_1=(120){4}1,E,2,3,|| credit\nignored\n||another";
        let read = Simai.import(input.as_bytes()).expect("import");
        let chart = &read.document.charts[0];
        let output = text::chart_text(chart).expect("chart");
        assert_eq!(output.text, "(120){4}1,E\n|| credit\n||another\n");
        assert_eq!(read.diagnostics.len(), 1);
        assert_eq!(read.diagnostics[0].code, "simai.text_after_end");
        assert!(
            text::apply_chart_text(chart, &output.text)
                .expect("reread")
                .diagnostics
                .is_empty()
        );
    }

    #[test]
    fn trailing_comments_in_edited_extensions_cannot_insert_commands_or_signatures() {
        let mut doc = Simai.import(b"&inote_4=(120){4}1,2,").expect("import").document;
        let chart = &mut doc.charts[0];
        let mut data = chart_extension(chart).cloned().expect("extension");
        data.insert(
            "trailing_comments".into(),
            serde_json::json!(["s7/8", "name\r\n&inote_5=(240){4}1,E", null, ""]),
        );
        chart.extensions.insert_object(FORMAT_ID, EXTENSION_VERSION, data);
        let exported = Simai.export(&doc, &ExportOptions::default()).expect("writes");
        assert_eq!(exported.diagnostics.len(), 1);
        assert_eq!(exported.diagnostics[0].code, "simai.export.end_added");
        let again = Simai.import(&exported.bytes).expect("reads");
        assert!(again.diagnostics.is_empty());
        assert_eq!(again.document.charts.len(), 1);
        assert!(again.document.charts[0].timing.meters.is_empty());
        assert_eq!(again.document.charts[0].ring, doc.charts[0].ring);
        let second = Simai.export(&again.document, &ExportOptions::default()).expect("again");
        assert!(second.diagnostics.is_empty());
        assert_eq!(second.bytes, exported.bytes);
    }

    #[test]
    fn an_end_mark_before_moved_notes_goes_after_them() {
        let mut document = Simai.import(b"&inote_1=(120){4}1,2,3,4,E\n").unwrap().document;
        let chart = &mut document.charts[0];
        chart.timing.meters.push(urg_urc::meter::Meter {
            beat: Rational::from(6),
            numerator: 3,
            denominator: 4,
        });
        // An edit moved the last tap from beat 3 to beat 6, past the end mark at beat 4.
        chart.ring.as_mut().unwrap().notes[3].beat = Rational::from(6);
        let exported = Simai.export(&document, &ExportOptions::default()).unwrap();
        assert!(
            exported
                .diagnostics
                .iter()
                .any(|diagnostic| diagnostic.code == "simai.export.end_moved")
        );
        let written = String::from_utf8(exported.bytes).unwrap();
        let reread = &Simai.import(written.as_bytes()).unwrap().document.charts[0];
        let beats: Vec<_> = reread
            .ring
            .as_ref()
            .unwrap()
            .notes
            .iter()
            .map(|note| note.beat)
            .collect();
        assert_eq!(beats, [0, 1, 2, 6].map(Rational::from), "{written}");
        assert_eq!(
            reread.timing.meters.len(),
            1,
            "the signature after the old end is kept: {written}"
        );
        let end = chart_extension(reread)
            .and_then(|data| data.get("end_beat"))
            .and_then(Value::as_str);
        assert!(
            end.is_some_and(|end| end.parse::<Rational>().unwrap() > Rational::from(6)),
            "{written}"
        );
    }

    #[test]
    fn time_signatures_become_the_charts_own_meters() {
        let text = "&inote_1=(120){4}||s3/4\n1,2,3,{8}4,||s5/8\n5,,6,E\n";
        let chart = &Simai.import(text.as_bytes()).unwrap().document.charts[0];
        let meters: Vec<(String, u32, u32)> = chart
            .timing
            .meters
            .iter()
            .map(|meter| (meter.beat.to_string(), meter.numerator, meter.denominator))
            .collect();
        assert_eq!(meters, [("0".to_owned(), 3, 4), ("7/2".to_owned(), 5, 8)]);
        assert!(chart_extension(chart).is_none_or(|data| !data.contains_key("signatures")));
        assert_eq!(chart.timing.bar_position(Rational::from(3)).unwrap().bar, 1);
    }

    #[test]
    fn signatures_kept_in_the_extension_by_older_files_are_still_written() {
        let mut document = Simai.import(b"&inote_1=(120){4}1,2,3,4,E\n").unwrap().document;
        let mut data = chart_extension(&document.charts[0]).cloned().unwrap_or_default();
        data.insert(
            "signatures".into(),
            serde_json::json!([{ "beat": "2", "numerator": 3, "denominator": 4 }]),
        );
        document.charts[0]
            .extensions
            .insert_object(FORMAT_ID, EXTENSION_VERSION, data);
        let written = String::from_utf8(Simai.export(&document, &ExportOptions::default()).unwrap().bytes).unwrap();
        assert!(written.contains("||s3/4\n3"), "{written}");
    }

    #[test]
    fn comments_are_written_back_at_their_beats() {
        let text = "&inote_1=(120){4}|| intro\n1,2,||chorus starts\n3,4, ||  two spaces\n5,E\n";
        let document = Simai.import(text.as_bytes()).unwrap().document;
        let exported = Simai.export(&document, &ExportOptions::default()).unwrap();
        let written = String::from_utf8(exported.bytes).unwrap();
        assert!(written.contains("|| intro\n(120)"), "{written}");
        assert!(written.contains("||chorus starts\n3"), "{written}");
        assert!(written.contains("||  two spaces\n5"), "{written}");
        let (first, second) = round_trip(text);
        assert_eq!(first, second);
    }

    #[test]
    fn section_labels_survive_signature_repair_and_a_second_export() {
        let input = "&inote_1=(120){4}||s5/8\n1,||sabi\n2,||s7/8 verse\n3,E\n";
        let first = Simai.import(input.as_bytes()).unwrap();
        let result = Simai.export(&first.document, &ExportOptions::default()).unwrap();
        let text = String::from_utf8(result.bytes).unwrap();
        assert!(text.contains("||sabi\n"), "{text}");
        assert!(text.contains("||s7/4\n|| s7/8 verse\n"), "{text}");
        let second = Simai.import(text.as_bytes()).unwrap();
        assert!(second.diagnostics.is_empty(), "{:?}", second.diagnostics);
        assert_eq!(first.document, second.document);
        let again = Simai.export(&second.document, &ExportOptions::default()).unwrap();
        assert_eq!(again.bytes, text.as_bytes());
    }

    #[test]
    fn a_comment_is_never_written_as_a_signature_or_across_lines() {
        let mut document = Simai.import(b"&inote_1=(120){4}1,2,E\n").unwrap().document;
        let comments = serde_json::json!([
            { "beat": "1", "text": "see the chorus" },
            { "beat": "1", "text": "s6/8" },
            { "beat": "1", "text": "two\nlines" },
            { "beat": "-1", "text": "before the chart" },
            { "beat": "x", "text": "unreadable beat" },
        ]);
        let mut data = chart_extension(&document.charts[0]).cloned().unwrap_or_default();
        data.insert("comments".into(), comments);
        document.charts[0]
            .extensions
            .insert_object(FORMAT_ID, EXTENSION_VERSION, data);
        let written = String::from_utf8(Simai.export(&document, &ExportOptions::default()).unwrap().bytes).unwrap();
        assert!(
            written.contains("||see the chorus\n|| s6/8\n||two lines\n2"),
            "{written}"
        );
        assert!(
            !written.contains("before") && !written.contains("unreadable"),
            "{written}"
        );
        let read = Simai.import(written.as_bytes()).unwrap();
        assert!(
            read.diagnostics
                .iter()
                .all(|diagnostic| diagnostic.code != "simai.invalid_signature")
        );
    }

    #[test]
    fn fine_divisions_do_not_stretch_later_gaps() {
        let text = "&inote_1=(120){4}1,{1000000}2,{4}3,4,E\n";
        let document = Simai.import(text.as_bytes()).unwrap().document;
        let exported = Simai.export(&document, &ExportOptions::default()).unwrap();
        assert!(
            exported.bytes.len() < 200,
            "{}",
            String::from_utf8_lossy(&exported.bytes)
        );
    }

    #[test]
    fn a_note_far_in_the_future_is_refused_instead_of_written() {
        let text = "&inote_1=(120){1}1,{#100000000}2,E\n";
        let document = Simai.import(text.as_bytes()).unwrap().document;
        assert!(matches!(
            Simai.export(&document, &ExportOptions::default()),
            Err(FormatError::Overflow(_))
        ));
    }

    #[test]
    fn a_fine_time_far_from_the_last_note_is_rounded_instead_of_filling_the_chart_with_commas() {
        let text = "&inote_1=(120){4}1,2,E\n";
        let mut document = Simai.import(text.as_bytes()).unwrap().document;
        let ring = document.charts[0].ring.as_mut().unwrap();
        // Exact, this needs a {6543720} division and more than a million commas.
        ring.notes[1].beat = Rational::new(3_000_001, 1_635_930).unwrap();
        let exported = Simai.export(&document, &ExportOptions::default()).unwrap();
        let written = String::from_utf8(exported.bytes).unwrap();
        assert!(
            exported.diagnostics.iter().any(|d| d.code == "simai.export.rounded"),
            "{:?}",
            exported.diagnostics
        );
        assert!(written.len() < 2000, "{written}");
        let back = Simai.import(written.as_bytes()).unwrap().document;
        let beat = back.charts[0].ring.as_ref().unwrap().notes[1].beat;
        let error = beat.checked_sub(Rational::new(3_000_001, 1_635_930).unwrap()).unwrap();
        assert!(error.abs() <= Rational::new(1, 768).unwrap(), "{beat}");
    }

    #[test]
    fn a_denominator_too_large_to_quadruple_is_rounded() {
        let text = "&inote_1=(120){4}1,2h[4:1],3,E\n";
        let mut document = Simai.import(text.as_bytes()).unwrap().document;
        let ring = document.charts[0].ring.as_mut().unwrap();
        // Four times this denominator does not fit in an i128.
        let tiny = Rational::new(1, i128::MAX / 3).unwrap();
        ring.notes[1].beat = ring.notes[1].beat.checked_add(tiny).unwrap();
        if let urg_urc::ring::RingNoteKind::Hold { duration, .. } = &mut ring.notes[1].kind {
            *duration = urg_core::Span::Beats(Rational::ONE.checked_add(tiny).unwrap());
        }
        let exported = Simai.export(&document, &ExportOptions::default()).unwrap();
        assert!(
            exported.diagnostics.iter().any(|d| d.code == "simai.export.rounded"),
            "{:?}",
            exported.diagnostics
        );
        let back = Simai.import(&exported.bytes).unwrap().document;
        let notes = &back.charts[0].ring.as_ref().unwrap().notes;
        assert_eq!(
            notes[1].beat,
            Rational::ONE,
            "{}",
            String::from_utf8_lossy(&exported.bytes)
        );
    }

    #[test]
    fn numbers_beyond_majsimai_are_rounded() {
        let text = "&inote_1=(120){4}1,2h[4:1],3,E\n";
        let mut document = Simai.import(text.as_bytes()).unwrap().document;
        let ring = document.charts[0].ring.as_mut().unwrap();
        // 3000000019 is prime and above i32::MAX, so no division MajSimai can read lands on these.
        let odd = Rational::new(1, 3_000_000_019).unwrap();
        ring.notes[1].beat = ring.notes[1].beat.checked_add(odd).unwrap();
        if let urg_urc::ring::RingNoteKind::Hold { duration, .. } = &mut ring.notes[1].kind {
            *duration = urg_core::Span::Beats(Rational::ONE.checked_add(odd).unwrap());
        }
        let exported = Simai.export(&document, &ExportOptions::default()).unwrap();
        let written = String::from_utf8(exported.bytes).unwrap();
        assert!(
            exported.diagnostics.iter().any(|d| d.code == "simai.export.rounded"),
            "{:?}",
            exported.diagnostics
        );
        let numbers_fit = written
            .split(|c: char| !c.is_ascii_digit())
            .filter(|digits| !digits.is_empty())
            .all(|digits| digits.parse::<i64>().is_ok_and(|n| n <= i64::from(i32::MAX)));
        assert!(numbers_fit, "{written}");
        let back = Simai.import(written.as_bytes()).unwrap().document;
        let beats: Vec<Rational> = back.charts[0]
            .ring
            .as_ref()
            .unwrap()
            .notes
            .iter()
            .map(|n| n.beat)
            .collect();
        assert_eq!(
            beats,
            [Rational::ZERO, Rational::ONE, Rational::from_integer(2)],
            "{written}"
        );
    }
}
