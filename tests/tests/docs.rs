//! Checks on the Markdown documents: every fenced code block names its language, as the contribution guide asks,
//! and every relative link points to a file that exists and, with `#`, to a heading or anchor in it.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("the workspace root")
        .to_path_buf()
}

/// Folders that hold no documents of the project's own.
const SKIPPED: [&str; 4] = ["target", ".git", "node_modules", "corpus"];

fn markdown_files(folder: &Path, out: &mut Vec<PathBuf>) {
    let mut entries: Vec<_> = std::fs::read_dir(folder)
        .expect("the folder reads")
        .map(|entry| entry.expect("the entry reads").path())
        .collect();
    entries.sort();
    for path in entries {
        let name = path.file_name().and_then(|name| name.to_str()).unwrap_or_default();
        if path.is_dir() {
            if !SKIPPED.contains(&name) {
                markdown_files(&path, out);
            }
        } else if path.extension().is_some_and(|extension| extension == "md") {
            out.push(path);
        }
    }
}

/// The text of a document with fenced code blocks and inline code blanked out, and the line of each fence that
/// opens a block without naming a language.
fn prose(text: &str) -> (Vec<String>, Vec<usize>) {
    let mut lines = Vec::new();
    let mut unnamed = Vec::new();
    let mut fence: Option<String> = None;
    for (index, line) in text.lines().enumerate() {
        let trimmed = line.trim_start();
        let marker: String = trimmed.chars().take_while(|c| *c == '`' || *c == '~').collect();
        let is_fence = marker.len() >= 3 && marker.chars().all(|c| c == marker.chars().next().unwrap_or('`'));
        match &fence {
            Some(open) => {
                if is_fence && marker.starts_with(open.as_str()) && trimmed[marker.len()..].trim().is_empty() {
                    fence = None;
                }
                lines.push(String::new());
            }
            None if is_fence => {
                if trimmed[marker.len()..].trim().is_empty() {
                    unnamed.push(index + 1);
                }
                fence = Some(marker);
                lines.push(String::new());
            }
            None => lines.push(without_inline_code(line)),
        }
    }
    (lines, unnamed)
}

fn without_inline_code(line: &str) -> String {
    let mut out = String::new();
    let mut rest = line;
    while let Some(start) = rest.find('`') {
        out.push_str(&rest[..start]);
        let ticks = rest[start..].chars().take_while(|c| *c == '`').count();
        let after = &rest[start + ticks..];
        match after.find(&"`".repeat(ticks)) {
            Some(end) => rest = &after[end + ticks..],
            None => {
                out.push_str(&rest[start..]);
                return out;
            }
        }
    }
    out.push_str(rest);
    out
}

/// The targets of the inline links `[text](target)` on a line, without a title.
fn links(line: &str) -> Vec<String> {
    let mut found = Vec::new();
    let mut rest = line;
    while let Some(at) = rest.find("](") {
        let after = &rest[at + 2..];
        let mut depth = 0;
        let mut end = None;
        for (index, c) in after.char_indices() {
            match c {
                '(' => depth += 1,
                ')' if depth == 0 => {
                    end = Some(index);
                    break;
                }
                ')' => depth -= 1,
                _ => {}
            }
        }
        let Some(end) = end else { break };
        let target = after[..end].split_whitespace().next().unwrap_or_default();
        found.push(target.trim_start_matches('<').trim_end_matches('>').to_owned());
        rest = &after[end..];
    }
    found
}

/// The anchor GitHub gives a heading: lower case, with punctuation other than `-` and `_` removed and spaces
/// turned into `-`.
fn slug(heading: &str) -> String {
    heading
        .trim()
        .to_lowercase()
        .chars()
        .filter_map(|c| match c {
            ' ' => Some('-'),
            '-' | '_' => Some(c),
            c if c.is_alphanumeric() => Some(c),
            _ => None,
        })
        .collect()
}

/// The heading text without the Markdown that GitHub drops from an anchor: links keep their text, and emphasis and
/// code marks go.
fn heading_text(heading: &str) -> String {
    let mut text = String::new();
    let mut rest = heading;
    while let Some(start) = rest.find('[') {
        let Some(middle) = rest[start..].find("](") else { break };
        let Some(end) = rest[start + middle..].find(')') else {
            break;
        };
        text.push_str(&rest[..start]);
        text.push_str(&rest[start + 1..start + middle]);
        rest = &rest[start + middle + end + 1..];
    }
    text.push_str(rest);
    text.replace(['*', '`'], "")
}

/// The anchors of a document: one per heading, numbered from `-1` when a heading repeats, and each explicit
/// `id="…"` or `name="…"`.
fn anchors(lines: &[String]) -> BTreeSet<String> {
    let mut seen: BTreeMap<String, usize> = BTreeMap::new();
    let mut out = BTreeSet::new();
    for line in lines {
        let trimmed = line.trim_start();
        let hashes = trimmed.chars().take_while(|c| *c == '#').count();
        if (1..=6).contains(&hashes) && trimmed[hashes..].starts_with(' ') {
            let base = slug(&heading_text(trimmed[hashes..].trim().trim_end_matches('#')));
            let count = seen.entry(base.clone()).or_insert(0);
            out.insert(if *count == 0 {
                base.clone()
            } else {
                format!("{base}-{count}")
            });
            *count += 1;
        }
        for attribute in ["id=\"", "name=\""] {
            let mut rest = line.as_str();
            while let Some(at) = rest.find(attribute) {
                let after = &rest[at + attribute.len()..];
                if let Some(end) = after.find('"') {
                    out.insert(after[..end].to_owned());
                }
                rest = after;
            }
        }
    }
    out
}

fn percent_decoded(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%'
            && let Some(hex) = text.get(index + 1..index + 3)
            && let Ok(byte) = u8::from_str_radix(hex, 16)
        {
            out.push(byte);
            index += 3;
        } else {
            out.push(bytes[index]);
            index += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[test]
fn documents_name_code_languages_and_link_to_what_exists() {
    let root = root();
    let mut files = Vec::new();
    markdown_files(&root, &mut files);
    assert!(files.len() > 10, "too few documents found: {files:?}");

    let mut documents: BTreeMap<PathBuf, Vec<String>> = BTreeMap::new();
    let mut problems = Vec::new();
    for file in &files {
        let text = std::fs::read_to_string(file).expect("the document reads");
        let (lines, unnamed) = prose(&text);
        let shown = file.strip_prefix(&root).unwrap_or(file).display().to_string();
        for line in unnamed {
            problems.push(format!("{shown}:{line}: a fenced code block without a language"));
        }
        documents.insert(file.canonicalize().expect("the path resolves"), lines);
    }
    let mut anchor_cache: BTreeMap<PathBuf, BTreeSet<String>> = BTreeMap::new();
    for (file, lines) in &documents {
        let shown = file
            .strip_prefix(root.canonicalize().expect("the root resolves"))
            .unwrap_or(file)
            .display();
        for (index, line) in lines.iter().enumerate() {
            for target in links(line) {
                if target.is_empty() || target.contains("://") || target.starts_with("mailto:") {
                    continue;
                }
                let (path, anchor) = match target.split_once('#') {
                    Some((path, anchor)) => (path, Some(anchor)),
                    None => (target.as_str(), None),
                };
                let destination = if path.is_empty() {
                    file.clone()
                } else {
                    let joined = file.parent().expect("a folder").join(percent_decoded(path));
                    match joined.canonicalize() {
                        Ok(destination) => destination,
                        Err(_) => {
                            problems.push(format!("{shown}:{}: `{target}` points to a missing file", index + 1));
                            continue;
                        }
                    }
                };
                let Some(anchor) = anchor else { continue };
                let Some(target_lines) = documents.get(&destination) else {
                    continue;
                };
                let known = anchor_cache
                    .entry(destination.clone())
                    .or_insert_with(|| anchors(target_lines));
                let anchor = percent_decoded(anchor).to_lowercase();
                if !known.contains(&anchor) {
                    problems.push(format!("{shown}:{}: `{target}` names no heading there", index + 1));
                }
            }
        }
    }
    assert!(
        problems.is_empty(),
        "{} problem(s):\n{}",
        problems.len(),
        problems.join("\n")
    );
}

#[test]
fn headings_become_github_anchors() {
    assert_eq!(slug(&heading_text("M2 验收标准")), "m2-验收标准");
    assert_eq!(slug(&heading_text("Format, lint and test")), "format-lint-and-test");
    assert_eq!(slug(&heading_text("`urg convert` 的选项")), "urg-convert-的选项");
    assert_eq!(slug(&heading_text("[Simai](simai.md) 兼容")), "simai-兼容");
    let lines: Vec<String> = ["# A", "## A", "<a id=\"here\"></a>"].map(String::from).to_vec();
    assert_eq!(
        anchors(&lines),
        ["a", "a-1", "here"].map(String::from).into_iter().collect()
    );
}
