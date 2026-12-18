//! Reading and writing the chart information file of a Phira package.
//!
//! Phira reads `info.yml` first, then the older `info.txt` and `info.csv` files that Phigros fan tools wrote.
//! All three become the same key-value map here, keyed by the camelCase names `info.yml` uses.

use serde_json::{Map, Value};
use urg_core::{Diagnostic, Location};
use urg_urc::FormatError;
use urg_urc::text::Source;

/// The information files Phira looks for, in the order it tries them.
pub const INFO_FILES: [&str; 3] = ["info.yml", "info.txt", "info.csv"];

/// The keys `info.txt` and `info.csv` use, and the `info.yml` key each one stands for.
const LEGACY_KEYS: [(&str, &str); 16] = [
    ("Name", "name"),
    ("Music", "music"),
    ("Song", "music"),
    ("Chart", "chart"),
    ("Image", "illustration"),
    ("Picture", "illustration"),
    ("Level", "level"),
    ("Illustrator", "illustrator"),
    ("Artist", "composer"),
    ("Composer", "composer"),
    ("Musician", "composer"),
    ("Charter", "charter"),
    ("Designer", "charter"),
    ("AspectRatio", "aspectRatio"),
    ("BackgroundDim", "backgroundDim"),
    ("Path", ""),
];

/// Legacy keys Phira ignores without a word.
const IGNORED_KEYS: [&str; 3] = ["LastEditTime", "Length", "EditTime"];

/// Legacy keys that hold numbers in `info.yml`.
const NUMBER_KEYS: [&str; 2] = ["aspectRatio", "backgroundDim"];

/// Parses an information file named `name`, which is one of [`INFO_FILES`].
///
/// # Errors
///
/// Returns an error when the file is not valid YAML, text or CSV of the expected shape.
pub fn parse(name: &str, bytes: &[u8], diagnostics: &mut Vec<Diagnostic>) -> Result<Map<String, Value>, FormatError> {
    let unreadable = |message: String| FormatError::Unreadable {
        message,
        location: Some(Location::Path(name.to_owned())),
    };
    let text = decode(name, bytes, diagnostics);
    let text = text.strip_prefix('\u{feff}').unwrap_or(&text);
    match name {
        "info.yml" => {
            if text.chars().all(char::is_whitespace) {
                return Ok(Map::new());
            }
            match serde_norway::from_str::<Value>(text) {
                Ok(Value::Object(map)) => Ok(map),
                Ok(Value::Null) => Ok(Map::new()),
                Ok(_) => Err(unreadable(format!("{name} is not a mapping of keys to values"))),
                Err(error) => Err(unreadable(format!("{name} is not valid YAML: {error}"))),
            }
        }
        "info.txt" => {
            let mut lines = text.lines();
            if lines.next().map(str::trim) != Some("#") {
                return Err(unreadable(format!("{name} does not start with a `#` line")));
            }
            let mut pairs = Vec::new();
            for (index, line) in lines.enumerate() {
                let line = line.trim();
                if line.is_empty() {
                    continue;
                }
                match line.split_once(':') {
                    Some((key, value)) => pairs.push((key.trim().to_owned(), value.trim().to_owned())),
                    None => diagnostics.push(
                        Diagnostic::warning("pez.invalid_info_line", "a line has no `Key: Value`; skipped")
                            .at(Location::Path(format!("{name}:{}", index + 2))),
                    ),
                }
            }
            Ok(legacy(name, pairs, diagnostics))
        }
        "info.csv" => {
            let records = parse_csv(text);
            let mut records = records
                .into_iter()
                .filter(|record| record.iter().any(|field| !field.is_empty()));
            let header = records
                .next()
                .ok_or_else(|| unreadable(format!("{name} has no header row")))?;
            // Phira uses the last record when there are several.
            let record = records
                .next_back()
                .ok_or_else(|| unreadable(format!("{name} has no record after the header")))?;
            let pairs = header.into_iter().zip(record).collect();
            Ok(legacy(name, pairs, diagnostics))
        }
        _ => Err(unreadable(format!("{name} is not a chart information file"))),
    }
}

/// The text of an information file. Phira reads one that is not UTF-8 in the code page it guesses, and one that
/// starts with a UTF-16 byte order mark as UTF-16; this reads them the same way, picking GBK or Shift-JIS as
/// [`urg_urc::text::read`] does (D375).
fn decode(name: &str, bytes: &[u8], diagnostics: &mut Vec<Diagnostic>) -> String {
    let (text, source) = urg_urc::text::read(bytes);
    let message = match source {
        Source::Utf8 | Source::Utf16 { is_valid: true } => return text,
        Source::Legacy(encoding) => Diagnostic::warning(
            "pez.legacy_encoding",
            format!("{name} is not UTF-8; it was read as {}", encoding.name()),
        ),
        Source::Utf16 { is_valid: false } => Diagnostic::warning(
            "pez.invalid_info_text",
            format!("{name} is not valid UTF-16; invalid characters were replaced"),
        ),
        Source::Invalid(error) => Diagnostic::warning(
            "pez.invalid_info_text",
            format!("{name} is not valid UTF-8 ({error}); invalid bytes were replaced"),
        ),
    };
    diagnostics.push(message.at(Location::Path(name.to_owned())));
    text
}

/// Maps the keys of `info.txt` or `info.csv` to `info.yml` keys.
fn legacy(name: &str, pairs: Vec<(String, String)>, diagnostics: &mut Vec<Diagnostic>) -> Map<String, Value> {
    let mut map = Map::new();
    for (key, value) in pairs {
        let key = key.trim();
        let Some(&(_, target)) = LEGACY_KEYS.iter().find(|(legacy, _)| *legacy == key) else {
            if !IGNORED_KEYS.contains(&key) {
                diagnostics.push(
                    Diagnostic::warning("pez.ignored_info_key", format!("`{key}` has no meaning here; ignored"))
                        .at(Location::Path(name.to_owned())),
                );
            }
            continue;
        };
        if target.is_empty() {
            continue;
        }
        let value = if NUMBER_KEYS.contains(&target) {
            match value.trim().parse::<f64>().ok().and_then(serde_json::Number::from_f64) {
                Some(number) => Value::Number(number),
                None => {
                    diagnostics.push(
                        Diagnostic::warning("pez.invalid_info_value", format!("`{key}` is not a number; ignored"))
                            .at(Location::Path(name.to_owned())),
                    );
                    continue;
                }
            }
        } else {
            Value::String(value)
        };
        map.insert(target.to_owned(), value);
    }
    if let Some(level) = map.get("level").and_then(Value::as_str)
        && let Some(difficulty) = difficulty_of(level)
    {
        map.insert("difficulty".into(), difficulty.into());
    }
    map
}

/// Reads the number at the end of a level text, such as `13` in `IN Lv.13`, the way Phira derives a difficulty
/// from the level of a legacy information file.
pub fn difficulty_of(level: &str) -> Option<f64> {
    let start = level
        .char_indices()
        .rev()
        .take_while(|(_, c)| c.is_ascii_digit() || *c == '.')
        .last()
        .map(|(index, _)| index)?;
    let number = level[start..].trim_start_matches('.');
    number.parse::<f64>().ok().filter(|value| value.is_finite())
}

/// Splits CSV text into records, following RFC 4180 quoting.
fn parse_csv(text: &str) -> Vec<Vec<String>> {
    let mut records = Vec::new();
    let mut record = Vec::new();
    let mut field = String::new();
    let mut quoted = false;
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if quoted {
            match c {
                '"' if chars.peek() == Some(&'"') => {
                    field.push('"');
                    chars.next();
                }
                '"' => quoted = false,
                _ => field.push(c),
            }
            continue;
        }
        match c {
            '"' if field.is_empty() => quoted = true,
            ',' => record.push(std::mem::take(&mut field)),
            '\r' => {}
            '\n' => {
                record.push(std::mem::take(&mut field));
                records.push(std::mem::take(&mut record));
            }
            _ => field.push(c),
        }
    }
    if !field.is_empty() || !record.is_empty() {
        record.push(field);
        records.push(record);
    }
    records
}

/// Writes an `info.yml` file.
///
/// # Errors
///
/// Returns an error when the map cannot be written as YAML, which does not happen for JSON values.
pub fn to_yaml(map: &Map<String, Value>) -> Result<Vec<u8>, FormatError> {
    serde_norway::to_string(map)
        .map(String::into_bytes)
        .map_err(|error| FormatError::NothingToExport(format!("cannot write info.yml: {error}")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn yaml_info_reads_as_a_map() {
        let mut diagnostics = Vec::new();
        let map = parse(
            "info.yml",
            b"name: Song\nlevel: IN Lv.13\noffset: 0.05\n",
            &mut diagnostics,
        )
        .unwrap();
        assert_eq!(map["name"], "Song");
        assert_eq!(map["offset"], 0.05);
        assert!(diagnostics.is_empty());
        assert!(parse("info.yml", b"", &mut diagnostics).unwrap().is_empty());
        assert!(parse("info.yml", b"- a list", &mut diagnostics).is_err());
        assert!(parse("info.yml", b"name: [unclosed", &mut diagnostics).is_err());
    }

    #[test]
    fn text_info_maps_legacy_keys_and_derives_the_difficulty() {
        let mut diagnostics = Vec::new();
        let text = "\u{feff}#\nName: Song\nSong: song.ogg\nPicture: cover.jpg\nLevel: IN Lv.13.5\nDesigner: A\n\
                    Composer: B\nAspectRatio: 1.5\nPath: 1234\nLength: 90\nNoteScale: 1\nbroken line\n";
        let map = parse("info.txt", text.as_bytes(), &mut diagnostics).unwrap();
        assert_eq!(map["name"], "Song");
        assert_eq!(map["music"], "song.ogg");
        assert_eq!(map["illustration"], "cover.jpg");
        assert_eq!(map["charter"], "A");
        assert_eq!(map["composer"], "B");
        assert_eq!(map["aspectRatio"], 1.5);
        assert_eq!(map["difficulty"], 13.5);
        assert!(!map.contains_key("Path"));
        let codes: Vec<&str> = diagnostics.iter().map(|d| d.code.as_str()).collect();
        assert_eq!(codes, ["pez.invalid_info_line", "pez.ignored_info_key"]);
        assert!(parse("info.txt", b"Name: Song\n", &mut diagnostics).is_err());
    }

    #[test]
    fn csv_info_uses_the_last_record() {
        let mut diagnostics = Vec::new();
        let csv = "Chart,Music,Image,Name,Level\r\nold.json,old.ogg,old.png,Old,EZ Lv.1\r\n\
                   chart.json,song.ogg,bg.png,\"Song, \"\"live\"\"\",HD Lv.9\r\n";
        let map = parse("info.csv", csv.as_bytes(), &mut diagnostics).unwrap();
        assert_eq!(map["chart"], "chart.json");
        assert_eq!(map["name"], "Song, \"live\"");
        assert_eq!(map["difficulty"], 9.0);
        assert!(parse("info.csv", b"Chart,Music\n", &mut diagnostics).is_err());
    }

    #[test]
    fn info_files_saved_in_legacy_code_pages_or_utf16_are_read() {
        // 天空之城 in GBK.
        let gbk = [204, 236, 191, 213, 214, 174, 179, 199];
        let codes = |diagnostics: &[Diagnostic]| diagnostics.iter().map(|d| d.code.clone()).collect::<Vec<_>>();
        for (name, before) in [
            ("info.yml", &b"name: "[..]),
            ("info.txt", b"#\nName: "),
            ("info.csv", b"Name\n"),
        ] {
            let mut diagnostics = Vec::new();
            let map = parse(name, &[before, &gbk[..], b"\n"].concat(), &mut diagnostics).unwrap();
            assert_eq!(map["name"], "天空之城", "{name}");
            assert_eq!(codes(&diagnostics), ["pez.legacy_encoding"], "{name}");
        }
        let utf16: Vec<u8> = [0xff, 0xfe]
            .into_iter()
            .chain("name: 曲\n".encode_utf16().flat_map(u16::to_le_bytes))
            .collect();
        let mut diagnostics = Vec::new();
        assert_eq!(parse("info.yml", &utf16, &mut diagnostics).unwrap()["name"], "曲");
        assert!(diagnostics.is_empty());
        let mut diagnostics = Vec::new();
        let map = parse("info.yml", b"\xef\xbb\xbfname: Song\n", &mut diagnostics).unwrap();
        assert_eq!(map["name"], "Song");
        let map = parse("info.yml", b"name: S\xff\xff\n", &mut diagnostics).unwrap();
        assert_eq!(map["name"], "S\u{fffd}\u{fffd}");
        assert_eq!(codes(&diagnostics), ["pez.invalid_info_text"]);
    }

    #[test]
    fn info_files_of_the_wrong_shape_are_refused_and_odd_lines_are_skipped() {
        let codes = |diagnostics: &[Diagnostic]| diagnostics.iter().map(|d| d.code.clone()).collect::<Vec<_>>();
        assert!(parse("info.yml", b"~\n", &mut Vec::new()).unwrap().is_empty());
        for (name, text) in [
            ("info.yml", &b"- a list\n"[..]),
            ("info.yml", b"name: [unclosed\n"),
            ("info.txt", b"Name: no header\n"),
            ("info.csv", b"\n,\n"),
            ("info.csv", b"Name\n"),
            ("info.json", b"{}"),
        ] {
            assert!(
                matches!(parse(name, text, &mut Vec::new()), Err(FormatError::Unreadable { .. })),
                "{name}: {}",
                String::from_utf8_lossy(text)
            );
        }
        let mut diagnostics = Vec::new();
        let map = parse(
            "info.txt",
            b"#\n\nName: Song\nno colon\nAspectRatio: wide\n",
            &mut diagnostics,
        )
        .unwrap();
        assert_eq!(map.len(), 1);
        assert_eq!(map["name"], "Song");
        assert_eq!(codes(&diagnostics), ["pez.invalid_info_line", "pez.invalid_info_value"]);
        // A last record with no line break after it is read.
        let map = parse("info.csv", b"Name,BackgroundDim\nSong,0.5", &mut Vec::new()).unwrap();
        assert_eq!(map["backgroundDim"], 0.5);
        // A lone surrogate in UTF-16 is replaced.
        let utf16: Vec<u8> = [0xff, 0xfe, b'a', 0, b':', 0, b' ', 0, b'b', 0, 0x00, 0xd8, b'\n', 0].to_vec();
        let mut diagnostics = Vec::new();
        assert_eq!(parse("info.yml", &utf16, &mut diagnostics).unwrap()["a"], "b\u{fffd}");
        assert_eq!(codes(&diagnostics), ["pez.invalid_info_text"]);
    }

    #[test]
    fn difficulty_comes_from_the_trailing_number() {
        assert_eq!(difficulty_of("IN Lv.13"), Some(13.0));
        assert_eq!(difficulty_of("15.7"), Some(15.7));
        assert_eq!(difficulty_of("SP Lv.?"), None);
        assert_eq!(difficulty_of(""), None);
    }

    #[test]
    fn yaml_written_here_reads_back() {
        let mut map = Map::new();
        map.insert("name".into(), "Song: \"quoted\"\n".into());
        map.insert("difficulty".into(), 13.0.into());
        map.insert("tags".into(), Value::Array(vec!["a".into()]));
        let yaml = to_yaml(&map).unwrap();
        assert_eq!(parse("info.yml", &yaml, &mut Vec::new()).unwrap(), map);
    }
}
