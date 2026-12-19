//! Checks the hand-written code files against the contribution guide and `.editorconfig`: UTF-8 without a byte
//! order mark, LF line ends, no tabs, no trailing whitespace, a final newline and lines of at most 120 characters.

use urg_tests::{project_files, root};

/// The widest a code line may be, in characters, as `.editorconfig` sets it.
const MAX_LINE_LENGTH: usize = 120;

/// Extensions of the files whose style the guide sets.
const CODE: [&str; 19] = [
    "rs", "mjs", "js", "ts", "toml", "yml", "yaml", "wgsl", "glsl", "lua", "c", "cpp", "h", "py", "sh", "html", "css",
    "hbs", "cs",
];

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
fn style_scope_skips_private_files_and_build_products_only_in_their_own_locations() -> std::io::Result<()> {
    let workspace = tempfile::tempdir()?;
    let root = workspace.path();
    for name in [
        "temp/private.rs",
        "dist/bundle.js",
        "crates/wasm/examples/worker/pkg/urg_wasm.js",
        "schemas/generated.ts",
        "crates/example/temp/checked.rs",
        "tools/release.py",
        "crates/example/pkg/checked.js",
        "crates/example/dist/checked.ts",
        "crates/wasm/examples/worker/app.mjs",
    ] {
        let file = root.join(name);
        std::fs::create_dir_all(file.parent().expect("a folder"))?;
        std::fs::write(file, "")?;
    }
    let files = project_files(root, &CODE, &["schemas"])?;
    assert_eq!(
        files,
        [
            root.join("crates/example/dist/checked.ts"),
            root.join("crates/example/pkg/checked.js"),
            root.join("crates/example/temp/checked.rs"),
            root.join("crates/wasm/examples/worker/app.mjs"),
            root.join("tools/release.py"),
        ]
    );
    Ok(())
}

#[test]
fn code_files_keep_the_editorconfig_style() {
    let root = root();
    let files = project_files(&root, &CODE, &["schemas"]).expect("the workspace reads");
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
