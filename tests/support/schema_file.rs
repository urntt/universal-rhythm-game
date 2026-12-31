//! Writes a generated JSON Schema over its committed file, for the schema tests run with `URG_UPDATE_SCHEMA=1`.

use std::path::Path;

/// Whether the schema tests should rewrite the committed files instead of comparing them.
pub(crate) fn is_update() -> bool {
    std::env::var_os("URG_UPDATE_SCHEMA").is_some()
}

/// Writes `schema` to `path` with four-space indentation, as the EditorConfig asks for JSON files, and a final
/// newline, creating the folder if it is missing.
pub(crate) fn write(path: &Path, schema: &serde_json::Value) {
    let mut bytes = Vec::new();
    let formatter = serde_json::ser::PrettyFormatter::with_indent(b"    ");
    let mut serializer = serde_json::Serializer::with_formatter(&mut bytes, formatter);
    serde::Serialize::serialize(schema, &mut serializer).expect("the schema serializes");
    bytes.push(b'\n');
    std::fs::create_dir_all(path.parent().expect("the path has a folder")).expect("the folder exists");
    std::fs::write(path, bytes).expect("the schema file is writable");
}
