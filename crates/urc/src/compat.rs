//! Reading documents written for other minor versions, or edited by hand.
//!
//! A newer minor version only adds optional fields. A reader built for an older minor version reads the fields it
//! knows and reports the others, so a user learns that saving the document will drop them. The same check catches
//! misspelled field names in hand-edited files, which serde would otherwise drop without a word.

use serde_json::{Map, Value};
use urg_core::{Diagnostic, Location};

use crate::document::Document;
use crate::version::CURRENT_VERSION;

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
                 fields added since are ignored and will be dropped when the document is saved"
            ),
        )]
    } else {
        Vec::new()
    }
}

/// Returns the paths of fields in `input` that `document`, read from it, does not keep.
///
/// The check serializes `document` again and compares the two JSON trees. A field missing from the result is
/// unknown, unless its value is one the writer leaves out as a default: `null`, `false`, an empty string, array or
/// object, `"ring"` for `style` and `1` for `judge_area`. Extension data is kept as written, so it is never reported.
///
/// Paths look like `charts[0].ring.notes[3].lenght`.
pub fn unknown_fields(input: &Value, document: &Document) -> Vec<String> {
    let Ok(output) = serde_json::to_value(document) else {
        return Vec::new();
    };
    let mut fields = Vec::new();
    compare(input, &output, "", &mut fields);
    fields
}

/// Reports every field of `input` that `document` does not keep, as `urc.unknown_field` warnings.
///
/// At most [`MAX_REPORTED_FIELDS`] fields are reported with their path; one more warning counts the rest.
pub fn check_unknown_fields(input: &Value, document: &Document) -> Vec<Diagnostic> {
    let fields = unknown_fields(input, document);
    let mut diagnostics: Vec<Diagnostic> = fields
        .iter()
        .take(MAX_REPORTED_FIELDS)
        .map(|path| {
            let name = path.rsplit(['.', '[']).next().unwrap_or(path);
            Diagnostic::warning(
                "urc.unknown_field",
                format!("unknown field `{name}` is ignored and will be dropped when the document is saved"),
            )
            .at(Location::Path(path.clone()))
        })
        .collect();
    if fields.len() > MAX_REPORTED_FIELDS {
        diagnostics.push(Diagnostic::warning(
            "urc.unknown_field",
            format!("{} more unknown fields are ignored", fields.len() - MAX_REPORTED_FIELDS),
        ));
    }
    diagnostics
}

fn compare(input: &Value, output: &Value, path: &str, fields: &mut Vec<String>) {
    match (input, output) {
        (Value::Object(input), Value::Object(output)) => compare_objects(input, output, path, fields),
        (Value::Array(input), Value::Array(output)) if input.len() == output.len() => {
            for (index, (input, output)) in input.iter().zip(output).enumerate() {
                compare(input, output, &format!("{path}[{index}]"), fields);
            }
        }
        // Other differences are in values, such as `"2/4"` written back as `"1/2"`, not in which fields exist.
        _ => {}
    }
}

fn compare_objects(input: &Map<String, Value>, output: &Map<String, Value>, path: &str, fields: &mut Vec<String>) {
    for (key, value) in input {
        let child = if path.is_empty() {
            key.clone()
        } else {
            format!("{path}.{key}")
        };
        match output.get(key) {
            Some(written) => compare(value, written, &child, fields),
            None if is_omitted_default(key, value) => {}
            None => fields.push(child),
        }
    }
}

/// Whether the writer leaves `key` out when it holds `value`, which makes its absence no sign of an unknown field.
fn is_omitted_default(key: &str, value: &Value) -> bool {
    match value {
        Value::Null | Value::Bool(false) => true,
        Value::String(text) => text.is_empty() || (key == "style" && text == "ring"),
        Value::Array(items) => items.is_empty(),
        Value::Object(map) => map.is_empty(),
        Value::Number(number) => key == "judge_area" && number.as_f64() == Some(1.0),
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
    }
}
