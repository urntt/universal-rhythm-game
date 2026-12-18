//! Checks the hand-written code files against the contribution guide and `.editorconfig`: UTF-8 without a byte
//! order mark, LF line ends, no tabs, no trailing whitespace, a final newline and lines of at most 120 characters.

use std::path::{Path, PathBuf};

/// The widest a code line may be, in characters, as `.editorconfig` sets it.
const MAX_LINE_LENGTH: usize = 120;

/// Extensions of the files whose style the guide sets.
const CODE: [&str; 13] = [
    "rs", "mjs", "js", "ts", "toml", "yml", "yaml", "wgsl", "glsl", "lua", "c", "cpp", "h",
];

/// Folders that hold build output, fuzzing inputs or generated files.
const SKIPPED: [&str; 5] = ["target", ".git", "node_modules", "corpus", "schemas"];

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("the workspace root")
        .to_path_buf()
}

fn code_files(folder: &Path, out: &mut Vec<PathBuf>) {
    let mut entries: Vec<_> = std::fs::read_dir(folder)
        .expect("the folder reads")
        .map(|entry| entry.expect("the entry reads").path())
        .collect();
    entries.sort();
    for path in entries {
        let name = path.file_name().and_then(|name| name.to_str()).unwrap_or_default();
        if path.is_dir() {
            if !SKIPPED.contains(&name) {
                code_files(&path, out);
            }
        } else if path
            .extension()
            .and_then(|extension| extension.to_str())
            .is_some_and(|extension| CODE.contains(&extension))
        {
            out.push(path);
        }
    }
}

/// What is wrong with the style of one file's text, one entry per problem.
fn problems(text: &str) -> Vec<String> {
    let mut found = Vec::new();
    if text.starts_with('\u{feff}') {
        found.push("starts with a byte order mark".to_owned());
    }
    if !text.is_empty() && !text.ends_with('\n') {
        found.push("does not end with a newline".to_owned());
    }
    // `str::lines` would drop the CR of a CR LF end, so split on LF alone.
    let body = text.strip_suffix('\n').unwrap_or(text);
    for (index, line) in body.split('\n').enumerate().filter(|_| !text.is_empty()) {
        let number = index + 1;
        if line.ends_with('\r') {
            found.push(format!("line {number} ends with CR LF"));
        }
        let line = line.trim_end_matches('\r');
        if line.contains('\t') {
            found.push(format!("line {number} has a tab"));
        }
        if line.ends_with([' ', '\t']) {
            found.push(format!("line {number} has trailing whitespace"));
        }
        let length = line.chars().count();
        if length > MAX_LINE_LENGTH {
            found.push(format!("line {number} has {length} characters"));
        }
    }
    found
}

#[test]
fn code_files_keep_the_editorconfig_style() {
    let root = root();
    let mut files = Vec::new();
    code_files(&root, &mut files);
    assert!(
        files.len() > 50,
        "the walk should find the code files, found {}",
        files.len()
    );
    let mut failures = Vec::new();
    for path in files {
        let bytes = std::fs::read(&path).expect("the file reads");
        let shown = path.strip_prefix(&root).unwrap_or(&path).display().to_string();
        match String::from_utf8(bytes) {
            Ok(text) => failures.extend(problems(&text).into_iter().map(|problem| format!("{shown}: {problem}"))),
            Err(_) => failures.push(format!("{shown}: is not UTF-8")),
        }
    }
    assert!(failures.is_empty(), "style problems:\n{}", failures.join("\n"));
}

#[test]
fn problems_name_each_kind_of_fault() {
    assert!(problems("fn main() {}\n").is_empty());
    assert!(problems("").is_empty());
    let wide = format!("{}\n", "字".repeat(MAX_LINE_LENGTH));
    assert!(problems(&wide).is_empty(), "width counts characters, not bytes");
    let too_wide = format!("{}\n", "x".repeat(MAX_LINE_LENGTH + 1));
    assert_eq!(problems(&too_wide), ["line 1 has 121 characters"]);
    assert_eq!(problems("\u{feff}a\n"), ["starts with a byte order mark"]);
    assert_eq!(problems("a"), ["does not end with a newline"]);
    assert_eq!(problems("a\r\n"), ["line 1 ends with CR LF"]);
    assert_eq!(problems("\ta\n"), ["line 1 has a tab"]);
    assert_eq!(problems("a \n"), ["line 1 has trailing whitespace"]);
}
