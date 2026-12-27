//! The original URC data that a chart package can carry next to a converted chart.
//!
//! A converted chart often cannot hold everything its source had. When a target player lets a package hold extra
//! files, URG can store the source document there as [`SOURCE_FILE`]. [`store`] records a SHA-256 hash of each
//! file URG wrote for the target chart, and [`restore`] gives the source back only while those files are unchanged,
//! so an edit made in another tool is never silently replaced by the older source.
//!
//! # Examples
//!
//! ```
//! use urg_urc::{Document, source};
//!
//! let mut original = Document::new();
//! original.metadata.title = "Example".into();
//! let chart = b"converted chart".to_vec();
//! let stored = source::store(&original, None, &[("chart.json", &chart)])?;
//!
//! // While the chart is unchanged, the original comes back.
//! let restored = source::restore(&stored, &mut |_| Some(chart.clone())).expect("the chart is unchanged");
//! assert_eq!(restored.document, original);
//!
//! // After another tool edits the chart, it does not.
//! let outdated = source::restore(&stored, &mut |_| Some(b"edited".to_vec())).unwrap_err();
//! assert_eq!(outdated.code, "urc.source.outdated");
//! # Ok::<(), urg_urc::package::PackageError>(())
//! ```

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use sha2::{Digest, Sha256};
use urg_core::{Diagnostic, Location};

use crate::Document;
use crate::adapter::{ImportOutput, SourceMap};
use crate::package::{self, PackageError, Parsed};

/// The name of the file that holds the original data, next to the converted chart in its package.
pub const SOURCE_FILE: &str = "urg-source.json";

/// Which document to return when a chart package also contains a saved URC source.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SourcePolicy {
    /// Restore the source if its recorded files are unchanged. Otherwise keep the package chart and warn.
    #[default]
    Restore,
    /// Read the chart as written for the target format, without trying to restore a stored source.
    AsWritten,
}

/// The value of the `format` field of [`SOURCE_FILE`].
const FORMAT: &str = "urg-source";

/// The version of [`SOURCE_FILE`] this module writes and reads.
const VERSION: u64 = 1;

/// Keep the field order and optional chart exactly as version 1 writes them. Serialization borrows
/// the original document so the file never needs a second, untyped copy of all the notes.
#[derive(Serialize, Deserialize)]
struct Snapshot<D> {
    format: String,
    version: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    chart: Option<String>,
    files: Map<String, Value>,
    document: D,
}

/// Temporary typed pass only. Unknown fields are safe to omit *only* after the byte comparison.
#[derive(Serialize, Deserialize)]
#[serde(transparent)]
struct Typed(#[serde(with = "crate::document::KnownDocument")] Document);

fn canonical(stored: &[u8]) -> Result<Option<Snapshot<Typed>>, serde_json::Error> {
    let Ok(candidate) = serde_json::from_slice::<Snapshot<Typed>>(stored) else {
        return Ok(None);
    };
    if candidate.format == FORMAT
        && candidate.version == VERSION
        && !candidate.files.is_empty()
        && crate::compat::matches_writer(stored.trim_ascii(), &candidate)?
    {
        return Ok(Some(candidate));
    }
    Ok(None)
}

/// Returns the SHA-256 hash of `bytes` as lowercase hexadecimal.
pub fn sha256_hex(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

/// Hash successive byte slices as one file, using the same encoding as [`sha256_hex`].
///
/// # Errors
///
/// Stops at the first input error and returns it without producing a digest of the prefix.
pub fn try_sha256_hex<'a, E>(chunks: impl IntoIterator<Item = Result<&'a [u8], E>>) -> Result<String, E> {
    let mut digest = Sha256::new();
    for chunk in chunks {
        digest.update(chunk?);
    }
    Ok(format!("{:x}", digest.finalize()))
}

/// Makes the contents of [`SOURCE_FILE`]: `source`, the ID of the chart that was written, if the target holds one
/// chart, and the hash of each written file, given by its name relative to the folder that holds [`SOURCE_FILE`].
///
/// # Errors
///
/// Returns an error when a file name is not a portable relative path or the document cannot be serialized.
pub fn store(source: &Document, chart: Option<&str>, files: &[(&str, &[u8])]) -> Result<Vec<u8>, PackageError> {
    for &(name, _) in files {
        if crate::validate::check_relative_path(name).is_err() {
            return Err(PackageError::UnsafeEntry(name.to_owned()));
        }
    }
    let hashes = files
        .iter()
        .map(|(name, bytes)| ((*name).to_owned(), Value::String(sha256_hex(bytes))))
        .collect();
    let snapshot = Snapshot {
        format: FORMAT.to_owned(),
        version: VERSION,
        chart: chart.map(str::to_owned),
        files: hashes,
        document: source,
    };
    let mut bytes = serde_json::to_vec_pretty(&snapshot)?;
    bytes.push(b'\n');
    Ok(bytes)
}

/// Reads the contents of [`SOURCE_FILE`] and returns the original document when every file it recorded still has
/// the same hash. `read` gets a recorded file name and returns its contents. When the stored data names the chart
/// that was written, that chart comes first, so that tools that pick the first chart pick it again.
/// Use [`restore_import`] to bind the check to a specific chart selected by a package reader.
///
/// # Errors
///
/// Returns a warning to show instead: `urc.source.outdated` when a recorded file changed or is missing, and
/// `urc.source.invalid` when the stored data cannot be read.
pub fn restore(stored: &[u8], read: &mut dyn FnMut(&str) -> Option<Vec<u8>>) -> Result<Parsed, Diagnostic> {
    restore_checked(stored, None, &mut |name| read(name).map(|bytes| sha256_hex(&bytes)))
}

fn restore_checked(
    stored: &[u8],
    selected: Option<&str>,
    digest: &mut dyn FnMut(&str) -> Option<String>,
) -> Result<Parsed, Diagnostic> {
    let invalid = |why: String| {
        Diagnostic::warning(
            "urc.source.invalid",
            format!("cannot read the original URC data in {SOURCE_FILE} ({why}); the package is read as it is"),
        )
    };
    if let Some(saved) = canonical(stored).map_err(|error| invalid(error.to_string()))? {
        check_files(&saved.files, selected, digest)?;
        let document = saved.document.0;
        let diagnostics = crate::compat::check_version(&document);
        return Ok(restored(Parsed { document, diagnostics }, saved.chart.as_deref()));
    }
    // Other writers and newer fields still need the full preservation pass. Check hashes exactly
    // once, since a caller can be reading from a stream or consuming a map of named files.
    let value: Value = serde_json::from_slice(stored).map_err(|error| invalid(error.to_string()))?;
    if value.get("format").and_then(Value::as_str) != Some(FORMAT) {
        return Err(invalid(format!("its `format` is not `{FORMAT}`")));
    }
    match value.get("version").and_then(Value::as_u64) {
        Some(VERSION) => {}
        _ => return Err(invalid(format!("only version {VERSION} is supported"))),
    }
    let files = value
        .get("files")
        .and_then(Value::as_object)
        .filter(|files| !files.is_empty())
        .ok_or_else(|| invalid("it records no files".into()))?;
    check_files(files, selected, digest)?;
    let document = value
        .get("document")
        .ok_or_else(|| invalid("it holds no document".into()))?;
    let bytes = serde_json::to_vec(document).map_err(|error| invalid(error.to_string()))?;
    let chart = value.get("chart").and_then(Value::as_str).map(str::to_owned);
    drop(value);
    let parsed = package::parse_document_with_diagnostics(&bytes).map_err(|error| invalid(error.to_string()))?;
    Ok(restored(parsed, chart.as_deref()))
}

fn check_files(
    files: &Map<String, Value>,
    selected: Option<&str>,
    digest: &mut dyn FnMut(&str) -> Option<String>,
) -> Result<(), Diagnostic> {
    for name in files.keys() {
        if let Err(reason) = crate::validate::check_relative_path(name) {
            return Err(Diagnostic::warning(
                "urc.source.invalid",
                format!("invalid file name in {SOURCE_FILE} ({reason}); the package is read as it is"),
            ));
        }
    }
    if let Some(name) = selected
        && !files.contains_key(name)
    {
        return Err(Diagnostic::warning(
            "urc.source.outdated",
            format!("{SOURCE_FILE} does not record the selected chart `{name}`; the package is read as it is"),
        ));
    }
    for (name, hash) in files {
        let unchanged = digest(name).is_some_and(|actual| Some(actual.as_str()) == hash.as_str());
        if !unchanged {
            return Err(Diagnostic::warning(
                "urc.source.outdated",
                format!(
                    "`{name}` changed after URG wrote the package, so the original URC data in {SOURCE_FILE} is \
                     ignored; delete {SOURCE_FILE} to stop this warning"
                ),
            ));
        }
    }
    Ok(())
}

fn restored(mut parsed: Parsed, chart: Option<&str>) -> Parsed {
    if let Some(chart) = chart
        && let Some(index) = parsed
            .document
            .charts
            .iter()
            .position(|candidate| candidate.id == chart)
    {
        let written = parsed.document.charts.remove(index);
        parsed.document.charts.insert(0, written);
    }
    parsed.diagnostics.insert(
        0,
        Diagnostic::info(
            "urc.source.restored",
            format!("read the original URC data that URG stored in {SOURCE_FILE}; the converted chart is unchanged"),
        ),
    );
    parsed
}

/// Reads [`SOURCE_FILE`] in the package folder `folder` (empty, or ending in `/`) and, while the files it recorded
/// are unchanged, replaces `output` with the original document and the diagnostics of [`restore`]. Otherwise it adds
/// the warning that says why the stored data is not used. Nothing changes when the folder has no [`SOURCE_FILE`].
///
/// When the package can contain other charts, prefer [`restore_import`] with the selected chart's bytes.
pub fn restore_output(output: &mut ImportOutput, folder: &str, read: &mut dyn FnMut(&str) -> Option<Vec<u8>>) {
    let Some(stored) = read(&format!("{folder}{SOURCE_FILE}")) else {
        return;
    };
    apply_source(output, restore(&stored, &mut |name| read(&format!("{folder}{name}"))));
}

/// Tries to restore an original that the package directory lists next to the selected chart.
/// Call this only when [`SOURCE_FILE`] is present and restoration was requested. An entry that cannot
/// be read (for example, after a checksum failure) keeps the written chart and reports a warning.
/// `folder` is empty or ends with `/`, while `chart` and `info` use names relative to that folder.
pub fn restore_listed(
    output: &mut ImportOutput,
    folder: &str,
    read: &mut dyn FnMut(&str) -> Option<Vec<u8>>,
    chart: (&str, &[u8]),
    info: Option<(&str, &[u8])>,
) {
    if let Some(stored) = read(&format!("{folder}{SOURCE_FILE}")) {
        restore_import(output, &stored, chart, info);
    } else {
        output.diagnostics.push(
            Diagnostic::warning(
                "urc.source.invalid",
                format!("cannot read the listed {SOURCE_FILE}; the package is read as it is"),
            )
            .at(Location::Path(SOURCE_FILE.into())),
        );
    }
}

/// Restores a package source only when it records the selected chart and every recorded file matches
/// the bytes used for this import. Paths are relative to the folder containing [`SOURCE_FILE`].
///
/// Pass the chart and, if present, its information file exactly as read. Older sources may record
/// the chart alone. A different selection or an unverified file keeps the imported chart with a warning.
pub fn restore_import(output: &mut ImportOutput, stored: &[u8], chart: (&str, &[u8]), info: Option<(&str, &[u8])>) {
    let result = restore_checked(stored, Some(chart.0), &mut |name| {
        std::iter::once(chart)
            .chain(info)
            .find(|(path, _)| *path == name)
            .map(|(_, bytes)| sha256_hex(bytes))
    });
    apply_source(output, result);
}

fn apply_source(output: &mut ImportOutput, result: Result<Parsed, Diagnostic>) {
    match result {
        Ok(parsed) => {
            *output = ImportOutput {
                document: parsed.document,
                diagnostics: parsed.diagnostics,
                source_map: SourceMap::default(),
            };
        }
        Err(diagnostic) => output.diagnostics.push(diagnostic),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Chart;
    use urg_core::Rational;

    fn sample() -> Document {
        let mut document = Document::new();
        document.metadata.title = "Original".into();
        document.charts.push(Chart::new("easy", Rational::from(120)));
        document.charts.push(Chart::new("master", Rational::from(150)));
        document
    }

    #[test]
    fn writing_a_borrowed_document_keeps_the_version_one_bytes() {
        let mut source = sample();
        source.metadata.title = "星\\灯\n\"Á\"".into();
        let stored = store(
            &source,
            Some("master"),
            &[("chart.json", b"data"), ("info.yml", b"info")],
        )
        .unwrap();
        let previous = serde_json::json!({
            "format": "urg-source", "version": 1, "chart": "master",
            "files": {"chart.json": sha256_hex(b"data"), "info.yml": sha256_hex(b"info")},
            "document": serde_json::from_slice::<Value>(&package::document_to_json(&source).unwrap()).unwrap()
        });
        let mut bytes = serde_json::to_vec_pretty(&previous).unwrap();
        bytes.push(b'\n');
        assert_eq!(stored, bytes);
        assert!(canonical(&stored).unwrap().is_some());
        assert!(canonical(&serde_json::to_vec(&previous).unwrap()).unwrap().is_some());
    }

    #[test]
    fn an_exact_snapshot_still_warns_about_a_newer_version() {
        let mut source = sample();
        source.version.minor += 1;
        let stored = store(&source, None, &[("maidata.txt", b"x")]).unwrap();
        assert!(canonical(&stored).unwrap().is_some());
        let parsed = restore(&stored, &mut |_| Some(b"x".to_vec())).unwrap();
        let codes: Vec<_> = parsed.diagnostics.iter().map(|d| d.code.as_str()).collect();
        assert_eq!(codes, ["urc.source.restored", "urc.newer_version"]);
        assert_eq!(parsed.document, source);
    }

    #[test]
    fn new_fields_take_the_preservation_path_and_consume_each_file_once() {
        let stored = store(&sample(), Some("master"), &[("chart.json", b"test")]).unwrap();
        let mut tree: Value = serde_json::from_slice(&stored).unwrap();
        let future = serde_json::json!({"version": 2, "parts": [true, 5.0, "★"]});
        tree["document"]["charts"][1]["future"] = future.clone();
        let bytes = serde_json::to_vec_pretty(&tree).unwrap();
        assert!(canonical(&bytes).unwrap().is_none());
        let mut requests = Vec::new();
        let read = restore(&bytes, &mut |name| {
            requests.push(name.to_owned());
            Some(b"test".to_vec())
        })
        .unwrap();
        assert_eq!(requests, ["chart.json"]);
        assert_eq!(read.diagnostics[1].code, "urc.unknown_field");
        let again = store(&read.document, None, &[("chart.json", b"test")]).unwrap();
        let written: Value = serde_json::from_slice(&again).unwrap();
        assert_eq!(written["document"]["charts"][0]["future"], future);
        assert!(written["document"]["charts"][1].get("future").is_none());
        assert_eq!(restore(&bytes, &mut |_| None).unwrap_err().code, "urc.source.outdated");
    }

    #[test]
    fn hashes_match_known_values() {
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    #[test]
    fn hashing_chunks_requires_the_complete_stream() {
        let pieces = [Ok(b"a".as_slice()), Ok(b""), Ok(b"bc")];
        assert_eq!(try_sha256_hex::<()>(pieces), Ok(sha256_hex(b"abc")));
        assert_eq!(try_sha256_hex::<()>([]), Ok(sha256_hex(b"")));

        let mut chunks = [Ok(b"a".as_slice()), Err("stopped"), Ok(b"bc")].into_iter();
        assert_eq!(try_sha256_hex(&mut chunks), Err("stopped"));
        assert_eq!(chunks.next(), Some(Ok(b"bc".as_slice())));
    }

    #[test]
    fn the_written_chart_comes_first() {
        let stored = store(&sample(), Some("master"), &[("chart.json", b"x"), ("info.yml", b"y")]).unwrap();
        let mut read = |name: &str| {
            Some(if name == "chart.json" {
                b"x".to_vec()
            } else {
                b"y".to_vec()
            })
        };
        let parsed = restore(&stored, &mut read).unwrap();
        let ids: Vec<&str> = parsed.document.charts.iter().map(|chart| chart.id.as_str()).collect();
        assert_eq!(ids, ["master", "easy"]);
        assert_eq!(parsed.diagnostics[0].code, "urc.source.restored");
    }

    #[test]
    fn any_changed_or_missing_file_keeps_the_package() {
        let stored = store(&sample(), None, &[("chart.json", b"x"), ("info.yml", b"y")]).unwrap();
        let changed = restore(&stored, &mut |name| {
            Some(if name == "info.yml" {
                b"z".to_vec()
            } else {
                b"x".to_vec()
            })
        });
        assert!(changed.unwrap_err().message.contains("info.yml"));
        let missing = restore(&stored, &mut |name| (name == "chart.json").then(|| b"x".to_vec()));
        assert_eq!(missing.unwrap_err().code, "urc.source.outdated");
    }

    #[test]
    fn recorded_paths_are_checked_before_reading_or_writing() {
        assert!(matches!(
            store(&sample(), None, &[("../chart.json", b"x")]),
            Err(PackageError::UnsafeEntry(_))
        ));
        let saved = store(&sample(), None, &[("chart.json", b"x")]).unwrap();
        let stored = String::from_utf8(saved).unwrap().replace("chart.json", "../chart.json");
        let compact = serde_json::to_vec(&serde_json::from_str::<Value>(&stored).unwrap()).unwrap();
        for bytes in [stored.as_bytes(), &compact] {
            let mut requests = Vec::new();
            let result = restore(bytes, &mut |file| {
                requests.push(file.to_owned());
                Some(b"x".to_vec())
            });
            assert!(requests.is_empty());
            assert_eq!(result.unwrap_err().code, "urc.source.invalid");
        }
    }

    #[test]
    fn unreadable_data_is_reported() {
        // The hash of an empty file, which `read` returns for every name.
        let empty = sha256_hex(b"");
        let mut read = |_: &str| Some(Vec::new());
        for stored in [
            "not json".to_owned(),
            r#"{"format": "other"}"#.to_owned(),
            r#"{"format": "urg-source", "version": 2}"#.to_owned(),
            r#"{"format": "urg-source", "version": 1, "files": {}}"#.to_owned(),
            format!(r#"{{"format": "urg-source", "version": 1, "files": {{"a": "{empty}"}}}}"#),
            format!(r#"{{"format": "urg-source", "version": 1, "files": {{"a": "{empty}"}}, "document": 3}}"#),
        ] {
            assert_eq!(
                restore(stored.as_bytes(), &mut read).unwrap_err().code,
                "urc.source.invalid"
            );
        }
    }
}
