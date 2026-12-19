//! Checks on the Markdown documents: every fenced code block names its language, as the contribution guide asks,
//! and every relative link points to a file that exists and, with `#`, to a heading or anchor in it. The documents
//! written in Chinese and then in English must have the same shape in both languages.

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

fn markdown_files(folder: &Path, private: &Path, out: &mut Vec<PathBuf>) {
    let mut entries: Vec<_> = std::fs::read_dir(folder)
        .expect("the folder reads")
        .map(|entry| entry.expect("the entry reads"))
        .collect();
    entries.sort_by_key(|entry| entry.file_name());
    for entry in entries {
        let path = entry.path();
        if path == private {
            continue;
        }
        // Do not follow links out of the workspace or back into a skipped folder.
        let kind = entry.file_type().expect("the file type reads");
        let name = path.file_name().and_then(|name| name.to_str()).unwrap_or_default();
        if kind.is_dir() {
            if !SKIPPED.contains(&name) {
                markdown_files(&path, private, out);
            }
        } else if kind.is_file() && path.extension().is_some_and(|extension| extension == "md") {
            out.push(path);
        }
    }
}

fn project_documents(root: &Path) -> Vec<PathBuf> {
    let mut files = Vec::new();
    markdown_files(root, &root.join("temp"), &mut files);
    files
}

#[test]
fn the_private_folder_is_excluded_only_at_the_workspace_root() {
    let workspace = tempfile::tempdir().expect("a temporary workspace");
    let root = workspace.path();
    for name in ["temp/private.md", "docs/temp/example.md", "target/generated.md"] {
        let file = root.join(name);
        std::fs::create_dir_all(file.parent().expect("a folder")).expect("the folder is created");
        std::fs::write(file, "").expect("the file is created");
    }
    assert_eq!(project_documents(root), [root.join("docs/temp/example.md")]);
}

#[test]
fn handoff_decisions_are_numbered_in_order_and_include_a_reason() {
    let docs = root().join("docs");
    let handoff = std::fs::read_to_string(docs.join("handoff.md")).expect("handoff");
    let mut volumes = BTreeMap::new();
    for path in project_documents(&docs.join("decisions")) {
        let name = path.file_stem().and_then(|name| name.to_str()).expect("UTF-8 name");
        if let Some((start, end)) = name.split_once('-')
            && let (Ok(start), Ok(end)) = (start.parse::<usize>(), end.parse::<usize>())
        {
            assert!(
                handoff.contains(&format!("](decisions/{name}.md)")),
                "missing link to {name}"
            );
            assert!(volumes.insert(start, (end, path)).is_none(), "duplicate volume {start}");
        }
    }
    assert!(!volumes.is_empty());
    let mut next = 1;
    for (start, (end, path)) in volumes {
        assert_eq!(start, next, "unexpected first decision in {}", path.display());
        let text = std::fs::read_to_string(&path).expect("decision volume");
        for entry in text.split("\n## ").skip(1) {
            let (heading, body) = entry.split_once('\n').expect("a decision and its body");
            assert_eq!(heading, format!("D{next}"), "in {}", path.display());
            assert!(next <= end, "{heading} is outside its volume");
            let (decision, reason) = body.split_once("\n**理由**").expect("decision with a reason");
            assert!(!decision.trim().is_empty(), "{heading} has no decision");
            let reason = reason.split("\n**记录时状态**").next().unwrap_or_default();
            assert!(!reason.trim().is_empty(), "{heading} has no reason");
            assert_eq!(body.matches("\n**理由**").count(), 1, "merged decision at {heading}");
            next += 1;
        }
        assert!(next > start, "empty volume {}", path.display());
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
    let files = project_documents(&root);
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

/// The documents that hold a Chinese text and then its English translation, split at these headings.
const BILINGUAL: [&str; 2] = ["README.md", "docs/user-guide.md"];
const CHINESE: &str = "## 中文";
const ENGLISH: &str = "## English";

/// What a translation must keep of one section: its heading level, how many paragraphs and list items or table rows
/// it has, the languages of its code blocks and the files it links to. Web links and anchors may be localized.
#[derive(Debug, Default, PartialEq)]
struct Shape {
    level: usize,
    blocks: usize,
    items: Vec<&'static str>,
    code: Vec<String>,
    files: Vec<String>,
}

/// The heading text of each section, beside the section's shape.
fn shapes(text: &str) -> Vec<(String, Shape)> {
    let mut sections = vec![(String::new(), Shape::default())];
    let (lines, _) = prose(text);
    let mut in_block = false;
    for (line, original) in lines.iter().zip(text.lines()) {
        let (_, shape) = sections.last_mut().expect("there is always a section");
        let fence = original.trim_start();
        if line.is_empty() && fence.starts_with("```") {
            let language = fence.trim_start_matches('`').trim();
            if !language.is_empty() {
                shape.code.push(language.to_owned());
            }
            in_block = false;
            continue;
        }
        let trimmed = line.trim_start();
        let hashes = trimmed.chars().take_while(|c| *c == '#').count();
        if (1..=6).contains(&hashes) && trimmed[hashes..].starts_with(' ') {
            sections.push((
                trimmed.to_owned(),
                Shape {
                    level: hashes,
                    ..Shape::default()
                },
            ));
            in_block = false;
            continue;
        }
        if trimmed.is_empty() {
            in_block = false;
            continue;
        }
        if !in_block {
            shape.blocks += 1;
            in_block = true;
        }
        let item = if trimmed.starts_with("- ") {
            Some("-")
        } else if trimmed.starts_with('|') {
            Some("|")
        } else if trimmed
            .split_once(". ")
            .is_some_and(|(number, _)| !number.is_empty() && number.chars().all(|c| c.is_ascii_digit()))
        {
            Some("1.")
        } else {
            None
        };
        shape.items.extend(item);
        for target in links(line) {
            let file = target.split('#').next().unwrap_or_default();
            if !file.is_empty() && !file.contains("://") && !file.starts_with("mailto:") {
                shape.files.push(file.to_owned());
            }
        }
    }
    sections
}

#[test]
fn translations_keep_the_shape_of_the_chinese_text() {
    let mut problems = Vec::new();
    for name in BILINGUAL {
        let text = std::fs::read_to_string(root().join(name)).expect("the document reads");
        let (Some(chinese), Some(english)) = (
            text.find(&format!("\n{CHINESE}\n")),
            text.find(&format!("\n{ENGLISH}\n")),
        ) else {
            problems.push(format!("{name} has no `{CHINESE}` and `{ENGLISH}` sections"));
            continue;
        };
        let chinese = shapes(&text[chinese + CHINESE.len() + 2..english]);
        let english = shapes(&text[english + ENGLISH.len() + 2..]);
        if chinese.len() != english.len() {
            problems.push(format!(
                "{name}: {} sections in Chinese, {} in English",
                chinese.len(),
                english.len()
            ));
        }
        for ((zh, zh_shape), (en, en_shape)) in chinese.iter().zip(&english) {
            if zh_shape != en_shape {
                problems.push(format!(
                    "{name}: `{zh}` and `{en}` differ: {zh_shape:?} against {en_shape:?}"
                ));
                break;
            }
        }
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

#[test]
fn shapes_count_blocks_items_code_and_files() {
    let text = "Intro with [a](a.md#x) and [web](https://example.com).\n\n## Part\n\n1. One\n2. Two\n\n\
                ```bash\nls # not a heading\n```\n";
    let sections = shapes(text);
    assert_eq!(sections.len(), 2);
    assert_eq!(
        sections[0].1,
        Shape {
            level: 0,
            blocks: 1,
            items: Vec::new(),
            code: Vec::new(),
            files: vec!["a.md".into()],
        }
    );
    assert_eq!(
        sections[1].1,
        Shape {
            level: 2,
            blocks: 1,
            items: vec!["1.", "1."],
            code: vec!["bash".into()],
            files: Vec::new(),
        }
    );
}
