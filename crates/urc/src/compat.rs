//! Reading documents written for other minor versions, or edited by hand.
//!
//! A newer minor version only adds optional fields. A reader built for an older minor version reads the fields it
//! knows, reports the others and puts them back when saving. The same check catches misspelled field names in
//! hand-edited files.

mod preserve;

use serde_json::Value;
use urg_core::{Diagnostic, Location};

use crate::document::Document;
use crate::version::CURRENT_VERSION;

pub use preserve::UnknownFields;
pub(crate) use preserve::{matches_writer, read};

/// The most `urc.unknown_field` diagnostics reported one by one. The rest are counted in one more diagnostic, so a
/// large file from a newer version does not bury every other problem.
pub const MAX_REPORTED_FIELDS: usize = 20;

/// Warns with `urc.newer_version` when `document` was written for a newer minor version than this crate reads.
///
/// A different major version is an error that [`validate`](crate::validate()) reports instead.
pub fn check_version(document: &Document) -> Vec<Diagnostic> {
    let version = document.version;
    if version.major == CURRENT_VERSION.major && version.minor > CURRENT_VERSION.minor {
        vec![Diagnostic::warning(
            "urc.newer_version",
            format!(
                "the document is for URC {version}, newer than URC {CURRENT_VERSION}; \
                 fields added since are kept but do not affect playback"
            ),
        )]
    } else {
        Vec::new()
    }
}

/// Returns the paths of fields in `input` that `document`, read from it, does not interpret.
///
/// The check compares the input with the known fields of the document. It does not report omitted defaults or
/// the contents of extension data.
///
/// Paths look like `charts[0].ring.notes[3].lenght`.
pub fn unknown_fields(input: &Value, document: &Document) -> Vec<String> {
    preserve::paths(input, document)
}

/// Reports fields of `input` that `document` does not interpret as `urc.unknown_field` warnings.
///
/// At most [`MAX_REPORTED_FIELDS`] fields are reported with their path; one more warning counts the rest.
pub fn check_unknown_fields(input: &Value, document: &Document) -> Vec<Diagnostic> {
    diagnostics(&unknown_fields(input, document))
}

pub(crate) fn diagnostics(fields: &[String]) -> Vec<Diagnostic> {
    let mut diagnostics: Vec<Diagnostic> = fields
        .iter()
        .take(MAX_REPORTED_FIELDS)
        .map(|path| {
            let name = path.rsplit(['.', '[']).next().unwrap_or(path);
            Diagnostic::warning(
                "urc.unknown_field",
                format!("unknown field `{name}` is kept but not interpreted"),
            )
            .at(Location::Path(path.clone()))
        })
        .collect();
    if fields.len() > MAX_REPORTED_FIELDS {
        diagnostics.push(Diagnostic::warning(
            "urc.unknown_field",
            format!(
                "{} more unknown fields are kept but not interpreted",
                fields.len() - MAX_REPORTED_FIELDS
            ),
        ));
    }
    diagnostics
}

/// Whether the writer leaves `key` out when it holds `value`, which makes its absence no sign of an unknown field.
fn is_omitted_default(key: &str, value: &Value) -> bool {
    match value {
        Value::Null | Value::Bool(false) => true,
        Value::String(text) => {
            text.is_empty()
                || matches!(
                    (key, text.as_str()),
                    ("style", "ring") | ("offset_axes", "parent") | ("curve", "linear")
                )
        }
        Value::Array(items) => items.is_empty(),
        Value::Object(map) => map.is_empty(),
        Value::Number(number) => match key {
            "judge_area" => number.as_f64() == Some(1.0),
            "line_length" => number.as_f64() == Some(crate::line::DEFAULT_LINE_LENGTH),
            _ => false,
        },
        Value::Bool(true) => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fields(text: &str) -> Vec<String> {
        let input: Value = serde_json::from_str(text).unwrap();
        let document: Document = serde_json::from_str(text).unwrap();
        unknown_fields(&input, &document)
    }

    #[test]
    fn written_documents_have_no_unknown_fields() {
        let text = r#"{"format":"urc","version":"0.1","metadata":{"title":"Song"},"charts":[]}"#;
        let document: Document = serde_json::from_str(text).unwrap();
        let written = serde_json::to_value(&document).unwrap();
        assert!(unknown_fields(&written, &document).is_empty());
    }

    #[test]
    fn misspelled_and_newer_fields_are_reported_with_paths() {
        let found = fields(
            r#"{"format":"urc","version":"0.2","metadata":{"title":"Song","subtitle":"x"},
                "charts":[{"id":"a","timing":{"tempo":[{"beat":"0","bpm":"120"}]},"difficulty_color":"red",
                "ring":{"notes":[{"id":1,"beat":"0","type":"tap","key":1,"lenght":"1"}]}}],"cover":{}}"#,
        );
        assert_eq!(
            found,
            [
                "metadata.subtitle",
                "charts[0].difficulty_color",
                "charts[0].ring.notes[0].lenght"
            ]
        );
    }

    #[test]
    fn defaults_the_writer_omits_are_not_reported() {
        let found = fields(
            r#"{"format":"urc","version":"0.1","metadata":{"title":"","tags":[]},"resources":[],
                "charts":[],"extensions":{}}"#,
        );
        assert!(found.is_empty(), "{found:?}");
    }

    #[test]
    fn version_specific_defaults_are_not_false_positives() {
        for (key, value) in [
            ("line_length", serde_json::json!(crate::line::DEFAULT_LINE_LENGTH)),
            ("offset_axes", serde_json::json!("parent")),
            ("curve", serde_json::json!("linear")),
            ("judge_area", serde_json::json!(1.0)),
            ("style", serde_json::json!("ring")),
        ] {
            assert!(is_omitted_default(key, &value), "{key}");
        }
    }

    #[test]
    fn a_new_note_kind_never_receives_an_unrecognized_field_as_a_known_option() {
        let input = br#"{"format":"urc","version":"0.2","charts":[{"id":"a",
            "timing":{"tempo":[{"beat":"0","bpm":"120"}]},
            "ring":{"notes":[{"id":1,"beat":"0","type":"tap","key":1,"firework":"blue","trail":2}]}}]}"#;
        let mut doc = crate::package::parse_document(input).unwrap();
        let tap = &mut doc.charts[0].ring.as_mut().unwrap().notes[0];
        tap.kind = crate::ring::RingNoteKind::Touch {
            area: crate::ring::TouchArea::CENTER,
            firework: false,
        };
        let bytes = crate::package::document_to_json(&doc).unwrap();
        let saved = crate::package::parse_document(&bytes).expect("the new Touch is readable");
        assert_eq!(saved.charts, doc.charts);
        assert_eq!(
            serde_json::to_value(&saved).unwrap()["charts"][0]["ring"]["notes"][0]["trail"],
            2
        );
    }

    #[test]
    fn extension_data_and_unusual_names_round_trip_without_becoming_paths() {
        let input = serde_json::json!({
            "format": "urc", "version": "0.1", "metadata": {}, "charts": [],
            "a.b[0]": {"id": 0, "notes": [1, 2, 3]},
            "空": null, "empty": [], "unknown": false, "x/y~": 0,
            "extensions": {"a.b": {"version": 1, "data": {"tempo": [{"id": 1, "x": 5}]}, "f": 5}}
        });
        let doc: Document = serde_json::from_value(input.clone()).unwrap();
        assert_eq!(serde_json::to_value(&doc).unwrap(), input);
        assert_eq!(unknown_fields(&input, &doc), ["a.b[0]", "x/y~", "extensions.a.b.f"]);
    }

    #[test]
    fn parsing_preserves_error_locations_and_rejects_trailing_input() {
        use crate::package::{PackageError, parse_document};
        let error = parse_document(b"{\n  \"format\": \"urc\",\n  \"version\": 1\n}").unwrap_err();
        assert!(matches!(error, PackageError::Json(error) if error.line() == 3 && error.column() > 0));
        assert!(parse_document(br#"{"format":"urc","version":"0.1"} {}"#).is_err());
        assert!(parse_document(br#"{"format":"urc","version":"0.1","version":"0.2"}"#).is_err());
    }

    #[test]
    fn only_newer_minor_versions_are_reported() {
        let version = |text: &str| {
            let document: Document =
                serde_json::from_str(&format!(r#"{{"format":"urc","version":"{text}","charts":[]}}"#)).unwrap();
            check_version(&document)
                .into_iter()
                .map(|diagnostic| diagnostic.code)
                .collect::<Vec<_>>()
        };
        assert_eq!(version("0.2"), ["urc.newer_version"]);
        assert!(version("0.1").is_empty());
        assert!(version("0.0").is_empty());
        assert!(version("1.0").is_empty());
    }

    #[test]
    fn long_lists_are_capped() {
        let extra: Vec<String> = (0..MAX_REPORTED_FIELDS + 5)
            .map(|index| format!(r#""extra{index}":1"#))
            .collect();
        let text = format!(r#"{{"format":"urc","version":"0.1","charts":[],{}}}"#, extra.join(","));
        let input: Value = serde_json::from_str(&text).unwrap();
        let document: Document = serde_json::from_str(&text).unwrap();
        let diagnostics = check_unknown_fields(&input, &document);
        assert_eq!(diagnostics.len(), MAX_REPORTED_FIELDS + 1);
        assert_eq!(diagnostics[0].location, Some(Location::Path("extra0".into())));
        assert!(diagnostics[MAX_REPORTED_FIELDS].message.starts_with("5 more"));
        let last = format!("extra{}", MAX_REPORTED_FIELDS + 4);
        assert_eq!(serde_json::to_value(&document).unwrap()[last], 1);
    }
}
