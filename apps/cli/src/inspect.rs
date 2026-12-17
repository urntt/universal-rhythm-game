//! `urg inspect` (D215): reads a `.urs` resource pack, a `.urp` plugin package or plugin folder, or a `.urt`
//! template package without unpacking or running anything, and lists what is wrong with it.

use std::fmt::Display;
use std::path::Path;

use anyhow::{Context, Result, bail};
use serde::Serialize;
use serde_json::Value;

/// Which kind of package was read.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    /// A `.urs` resource pack.
    ResourcePack,
    /// A `.urp` plugin package or an unpacked plugin folder.
    Plugin,
    /// A `.urt` template package.
    Template,
}

impl Kind {
    fn label(self) -> &'static str {
        match self {
            Self::ResourcePack => "Resource pack",
            Self::Plugin => "Plugin",
            Self::Template => "Template package",
        }
    }
}

/// One problem, as a sentence and as the library describes it.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Finding {
    /// What is wrong, in words.
    pub message: String,
    /// The problem as JSON, with its `kind`.
    pub detail: Value,
}

/// What `urg inspect` found.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Inspection {
    /// The kind of package.
    pub kind: Kind,
    /// Its description file, as read.
    pub description: Value,
    /// How many files it holds, its description file included.
    pub files: usize,
    /// What is wrong with it; none for one that can be installed or imported.
    pub problems: Vec<Finding>,
}

fn findings<P: Display + Serialize>(problems: Vec<P>) -> Vec<Finding> {
    problems
        .into_iter()
        .map(|problem| Finding {
            message: problem.to_string(),
            detail: serde_json::to_value(&problem).unwrap_or(Value::Null),
        })
        .collect()
}

/// Which kind `path` holds: by its extension, or by the description file inside an archive or folder.
fn kind_of(path: &Path) -> Result<Kind> {
    if path.is_dir() {
        if path.join(urg_plugin::package::MANIFEST_FILE).is_file() {
            return Ok(Kind::Plugin);
        }
        bail!(
            "{} is a folder without plugin.json; only plugin folders can be inspected unpacked",
            path.display()
        );
    }
    let extension = path
        .extension()
        .and_then(|extension| extension.to_str())
        .map(str::to_ascii_lowercase);
    match extension.as_deref() {
        Some("urs") => return Ok(Kind::ResourcePack),
        Some("urp") => return Ok(Kind::Plugin),
        Some("urt") => return Ok(Kind::Template),
        _ => {}
    }
    let file = std::fs::File::open(path).with_context(|| format!("cannot open {}", path.display()))?;
    let archive = zip::ZipArchive::new(file).with_context(|| format!("{} is not a package", path.display()))?;
    let names: Vec<&str> = archive.file_names().collect();
    let found: Vec<Kind> = [
        (urg_resources::urs::DESCRIPTION_FILE, Kind::ResourcePack),
        (urg_plugin::package::MANIFEST_FILE, Kind::Plugin),
        (urg_editor::urt::DESCRIPTION_FILE, Kind::Template),
    ]
    .into_iter()
    .filter(|(file, _)| names.contains(file))
    .map(|(_, kind)| kind)
    .collect();
    match found.as_slice() {
        [kind] => Ok(*kind),
        [] => bail!("{} holds no pack.json, plugin.json or template.json", path.display()),
        _ => bail!(
            "{} holds more than one of pack.json, plugin.json and template.json",
            path.display()
        ),
    }
}

/// Reads the package at `path` and checks it.
pub fn inspect(path: &Path) -> Result<Inspection> {
    let kind = kind_of(path)?;
    let open = || std::fs::File::open(path).with_context(|| format!("cannot open {}", path.display()));
    let context = || format!("cannot read {}", path.display());
    Ok(match kind {
        Kind::ResourcePack => {
            let contents = urg_resources::urs::read_archive(open()?, urg_resources::urs::Limits::default())
                .with_context(context)?;
            Inspection {
                kind,
                description: serde_json::to_value(&contents.description)?,
                files: contents.files.len(),
                problems: findings(contents.check()),
            }
        }
        Kind::Plugin => {
            let limits = urg_plugin::package::Limits::default();
            let contents = if path.is_dir() {
                urg_plugin::package::read_folder(path, limits)
            } else {
                urg_plugin::package::read_archive(open()?, limits)
            }
            .with_context(context)?;
            Inspection {
                kind,
                description: serde_json::to_value(&contents.description)?,
                files: contents.files.len(),
                problems: findings(contents.check()),
            }
        }
        Kind::Template => {
            let contents = urg_editor::urt::read_archive(open()?, urg_urc::package::UnpackLimits::default())
                .with_context(context)?;
            Inspection {
                kind,
                description: serde_json::to_value(&contents.description)?,
                files: contents.files.len(),
                problems: findings(contents.check()),
            }
        }
    })
}

/// The inspection as text: a line naming the package, its file count, then one line for each problem.
pub fn render(inspection: &Inspection) -> String {
    let field = |name: &str| inspection.description[name].as_str().unwrap_or_default().to_owned();
    let mut line = format!("{} {}", inspection.kind.label(), field("id"));
    let name = field("name");
    if !name.is_empty() {
        line.push_str(&format!(" ({name})"));
    }
    let version = field("version");
    if !version.is_empty() {
        line.push_str(&format!(", version {version}"));
    }
    let author = field("author");
    if !author.is_empty() {
        line.push_str(&format!(", by {author}"));
    }
    let license = field("license");
    if !license.is_empty() {
        line.push_str(&format!(", {license}"));
    }
    let noun = if inspection.files == 1 { "file" } else { "files" };
    let mut text = format!("{line}\n{} {noun}\n", inspection.files);
    for problem in &inspection.problems {
        text.push_str(&format!("problem: {}\n", problem.message));
    }
    text
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use super::*;

    fn archive(path: &Path, files: &[(&str, &[u8])]) {
        let mut zip = zip::ZipWriter::new(std::fs::File::create(path).unwrap());
        for (name, bytes) in files {
            zip.start_file(*name, zip::write::SimpleFileOptions::default()).unwrap();
            zip.write_all(bytes).unwrap();
        }
        zip.finish().unwrap();
    }

    #[test]
    fn packages_are_told_apart_by_extension_or_contents() -> Result<()> {
        let folder = tempfile::tempdir()?;
        let pack = folder.path().join("skin.zip");
        archive(
            &pack,
            &[("pack.json", br#"{"id": "neon", "name": "Neon", "author": "A"}"#)],
        );
        let inspection = inspect(&pack)?;
        assert_eq!(inspection.kind, Kind::ResourcePack);
        assert!(inspection.problems.is_empty());
        assert_eq!(render(&inspection), "Resource pack neon (Neon), by A\n1 file\n");

        let plugin = folder.path().join("plugin");
        std::fs::create_dir(&plugin)?;
        std::fs::write(
            plugin.join("plugin.json"),
            r#"{"id": "p", "version": "1.0.0", "entries": [{"kind": "lua", "path": "main.lua"}]}"#,
        )?;
        let inspection = inspect(&plugin)?;
        assert_eq!(inspection.kind, Kind::Plugin);
        assert_eq!(inspection.problems[0].message, "entry main.lua is not in the package");
        assert_eq!(inspection.problems[0].detail["kind"], "missing_file");

        let both = folder.path().join("both.zip");
        archive(&both, &[("pack.json", b"{}"), ("template.json", b"{}")]);
        assert!(inspect(&both).is_err());
        assert!(inspect(folder.path()).is_err());
        Ok(())
    }
}
