//! Keep only what the typed reader did not model. A JSON path is good for a warning but unsafe as a place to
//! write: the third note after an edit may have nothing to do with the third note before it.

use std::collections::HashMap;
use std::io::{self, Write};

use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::Value;

use crate::Document;
use crate::document::KnownDocument;

/// Data the current reader does not interpret, kept in memory beside the typed document. It has no field of its
/// own on disk. A new document starts with none. See [the compatibility rules](crate::compat).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct UnknownFields(Option<Box<Extra>>);

#[derive(Debug, Clone, PartialEq)]
enum Extra {
    // Only a missing field can add data. An absent parent (e.g. a removed playfield) must not be re-created.
    Field(Value),
    Object(Vec<(String, Extra)>),
    Array(HashMap<(Row, usize), Extra>),
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
enum Row {
    Named(String),
    Object(u64),
    LineNote(u64),
    Beat(String, Option<String>),
    Event(String, String),
    Control(String),
    Index(usize),
}

impl Row {
    fn at(index: usize, item: &Value) -> Self {
        // Use the normalized value the writer produces, e.g. "1/2" even if the file said "2/4".
        if let Some(id) = item.get("id").and_then(Value::as_str) {
            Self::Named(id.to_owned())
        } else if let Some(id) = item.get("id").and_then(Value::as_u64) {
            Self::Object(id)
        } else if let Some(beat) = item.get("beat").and_then(Value::as_str) {
            Self::Beat(
                beat.to_owned(),
                item.get("target").and_then(Value::as_str).map(str::to_owned),
            )
        } else if let (Some(start), Some(end)) = (item.get("start"), item.get("end")) {
            Self::Event(start.to_string(), end.to_string())
        } else if let Some(distance) = item.get("distance") {
            Self::Control(distance.to_string())
        } else {
            // Event layers and the parts of a slide are positional in URC 0.1.
            Self::Index(index)
        }
    }
}

/// Disambiguate repeated times in file order, including rows without any new fields.
#[derive(Default)]
struct Occurrences(HashMap<Row, usize>);

impl Occurrences {
    fn next(&mut self, row: Row) -> (Row, usize) {
        let count = self.0.entry(row.clone()).or_insert(0);
        *count += 1;
        (row, *count)
    }
}

impl Extra {
    fn collect(input: &Value, known: &Value, path: &str, fields: &mut Vec<String>) -> Option<Self> {
        if input == known {
            return None;
        }
        match (input, known) {
            (Value::Object(input), Value::Object(known)) => {
                let mut children = Vec::new();
                for (key, value) in input {
                    let name = if path.is_empty() {
                        key.clone()
                    } else {
                        format!("{path}.{key}")
                    };
                    let extra = match known.get(key) {
                        Some(child) => Self::collect(value, child, &name, fields),
                        // The writer omits these entire objects when none of the flags or curves it knows are set.
                        None if omitted_group(known, key) => {
                            Self::collect(value, &Value::Object(Default::default()), &name, fields)
                        }
                        None => {
                            // A new field itself can be false, null or empty. The diagnostic heuristic must never
                            // decide what survives a save.
                            if !super::is_omitted_default(key, value) {
                                fields.push(name);
                            }
                            Some(Self::Field(value.clone()))
                        }
                    };
                    if let Some(extra) = extra {
                        children.push((key.clone(), extra));
                    }
                }
                (!children.is_empty()).then_some(Self::Object(children))
            }
            (Value::Array(input), Value::Array(known)) if input.len() == known.len() => {
                let mut counts = Occurrences::default();
                let mut entries = HashMap::new();
                for (index, (before, after)) in input.iter().zip(known).enumerate() {
                    let key = counts.next(Row::at(index, after));
                    let Some(mut extra) = Self::collect(before, after, &format!("{path}[{index}]"), fields) else {
                        continue;
                    };
                    // Note IDs belong to the chart, not the line. Keep note fields at playfield scope so a
                    // note can move to a new line even when the original line is removed.
                    if let Row::Object(_) = key.0
                        && let Self::Object(children) = &mut extra
                        && let Some((_, Self::Array(notes))) = children.iter_mut().find(|(name, _)| name == "notes")
                    {
                        for ((row, nth), note) in notes.drain() {
                            if let Row::Object(id) = row {
                                entries.insert((Row::LineNote(id), nth), note);
                            }
                        }
                        children.retain(|(name, _)| name != "notes");
                        if children.is_empty() {
                            continue;
                        }
                    }
                    entries.insert(key, extra);
                }
                (!entries.is_empty()).then_some(Self::Array(entries))
            }
            // Differences in values such as "2/4" written back as "1/2" do not signal unknown fields.
            _ => None,
        }
    }

    fn restore(&self, known: &mut Value) {
        match (self, known) {
            (Self::Object(children), Value::Object(object)) => {
                let reserved = implicit_note_option(object);
                for (key, extra) in children {
                    if let Self::Field(value) = extra {
                        // Some keys are unknown for one ring note kind but known for another. After an edit,
                        // even a default left out by the writer must win over a new field of the old kind.
                        if reserved != Some(key.as_str()) {
                            object.entry(key).or_insert_with(|| value.clone());
                        }
                    } else if omitted_group(object, key) {
                        extra.restore(object.entry(key).or_insert_with(|| Value::Object(Default::default())));
                    } else if let Some(child) = object.get_mut(key) {
                        extra.restore(child);
                    }
                }
            }
            (Self::Array(entries), Value::Array(items)) => {
                let mut counts = Occurrences::default();
                for (index, item) in items.iter_mut().enumerate() {
                    let key = counts.next(Row::at(index, item));
                    if let Row::Object(_) = key.0
                        && let Some(notes) = item.get_mut("notes").and_then(Value::as_array_mut)
                    {
                        for note in notes {
                            if let Some(id) = note.get("id").and_then(Value::as_u64)
                                && let Some(extra) = entries.get(&counts.next(Row::LineNote(id)))
                            {
                                extra.restore(note);
                            }
                        }
                    }
                    if let Some(extra) = entries.get(&key) {
                        extra.restore(item);
                    }
                }
            }
            _ => {}
        }
    }
}

fn implicit_note_option(parent: &serde_json::Map<String, Value>) -> Option<&'static str> {
    match parent.get("type")?.as_str()? {
        "tap" => Some("style"),
        "touch" | "touch_hold" => Some("firework"),
        _ => None,
    }
}

fn omitted_group(parent: &serde_json::Map<String, Value>, key: &str) -> bool {
    match key {
        "modifiers" => parent.contains_key("type") || parent.contains_key("segments"),
        "controls" => parent.contains_key("bpm_factor"),
        _ => false,
    }
}

fn capture(mut doc: Document, input: &Value) -> Result<(Document, Vec<String>), serde_json::Error> {
    let known = KnownDocument::serialize(&doc, serde_json::value::Serializer)?;
    let mut fields = Vec::new();
    doc.unknown_fields = UnknownFields(Extra::collect(input, &known, "", &mut fields).map(Box::new));
    Ok((doc, fields))
}

pub(super) fn paths(input: &Value, doc: &Document) -> Vec<String> {
    let mut fields = Vec::new();
    if let Ok(known) = KnownDocument::serialize(doc, serde_json::value::Serializer) {
        Extra::collect(input, &known, "", &mut fields);
    }
    fields
}

pub(crate) fn read(bytes: &[u8]) -> Result<(Document, Vec<String>), serde_json::Error> {
    // Take the typed path first for precise errors, including duplicate fields, line and column.
    let mut reader = serde_json::Deserializer::from_slice(bytes);
    let doc = KnownDocument::deserialize(&mut reader)?;
    reader.end()?;
    // A byte-for-byte match with the typed writer proves no fields were ignored, even in flattened enums.
    // Most files come from this writer. Only other layouts need two JSON trees to compare field by field.
    if matches_writer(bytes.trim_ascii(), &doc)? {
        return Ok((doc, Vec::new()));
    }
    capture(doc, &serde_json::from_slice(bytes)?)
}

/// Compare bounded chunks to avoid allocating another copy of a possibly very large file. A mismatch stops
/// serialization as soon as the next chunk is flushed.
pub(crate) fn matches_writer(input: &[u8], doc: &impl Serialize) -> Result<bool, serde_json::Error> {
    struct Compare<'a>(&'a [u8]);
    impl Write for Compare<'_> {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            self.0 = self.0.strip_prefix(bytes).ok_or(io::ErrorKind::InvalidData)?;
            Ok(bytes.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    let mut writer = io::BufWriter::new(Compare(input));
    let result = if input.starts_with(b"{\n") {
        serde_json::to_writer_pretty(&mut writer, doc)
    } else {
        serde_json::to_writer(&mut writer, doc)
    };
    match result.and_then(|()| writer.flush().map_err(serde_json::Error::io)) {
        Ok(()) => Ok(writer.get_ref().0.is_empty()),
        Err(error) if error.io_error_kind() == Some(io::ErrorKind::InvalidData) => Ok(false),
        Err(error) => Err(error),
    }
}

impl<'de> Deserialize<'de> for Document {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let input = Value::deserialize(deserializer)?;
        let doc = KnownDocument::deserialize(&input).map_err(serde::de::Error::custom)?;
        let (doc, _) = capture(doc, &input).map_err(serde::de::Error::custom)?;
        Ok(doc)
    }
}

impl Serialize for Document {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let Some(extra) = &self.unknown_fields.0 else {
            return KnownDocument::serialize(self, serializer);
        };
        let mut known =
            KnownDocument::serialize(self, serde_json::value::Serializer).map_err(serde::ser::Error::custom)?;
        extra.restore(&mut known);
        known.serialize(serializer)
    }
}
