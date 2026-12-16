//! Finding, reading and writing chart files in any supported format.

use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use clap::ValueEnum;
use urg_core::Diagnostic;
use urg_format_rpe::Rpe;
use urg_format_simai::Simai;
use urg_urc::package::{self, DOCUMENT_FILE};
use urg_urc::{ChartFormat, Document, Resource, ResourceKind, SourceMap};

/// A chart format the tool reads and writes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum Format {
    /// URC: a `.urc` archive, a folder with `urc.json`, or a `urc.json` file.
    Urc,
    /// Simai: `maidata.txt`.
    Simai,
    /// Re:PhiEdit JSON.
    Rpe,
}

impl Format {
    pub fn name(self) -> &'static str {
        match self {
            Self::Urc => "urc",
            Self::Simai => "simai",
            Self::Rpe => "rpe",
        }
    }

    pub fn adapter(self) -> Option<&'static dyn ChartFormat> {
        match self {
            Self::Urc => None,
            Self::Simai => Some(&Simai),
            Self::Rpe => Some(&Rpe),
        }
    }
}

/// A document read from disk.
pub struct Loaded {
    pub document: Document,
    pub diagnostics: Vec<Diagnostic>,
    pub source_map: SourceMap,
    /// The folder resource paths are relative to, when the resources are plain files.
    pub resource_root: Option<PathBuf>,
    /// For a `.urc` archive, the archive itself.
    pub archive: Option<PathBuf>,
    pub format: Format,
    /// Keeps a `.urc` archive read from standard input on disk while `archive` points at it.
    _stdin_archive: Option<tempfile::TempPath>,
}

/// Whether a path argument is `-`, which stands for standard input or standard output.
pub fn is_stdio(path: &Path) -> bool {
    path.as_os_str() == "-"
}

/// How messages name a path argument.
pub fn describe_path(path: &Path) -> String {
    if is_stdio(path) {
        "standard input".to_owned()
    } else {
        path.display().to_string()
    }
}

/// Reads a chart from standard input. There is no folder around it, so Simai and RPE charts get no resources; a
/// `.urc` archive keeps its own.
fn load_stdin(format: Option<Format>) -> Result<Loaded> {
    let mut bytes = Vec::new();
    std::io::stdin()
        .lock()
        .read_to_end(&mut bytes)
        .context("cannot read standard input")?;
    let format = format
        .or_else(|| detect_file(Path::new(""), &bytes))
        .context("cannot tell the format of standard input; pass --format")?;
    if format == Format::Urc {
        let loaded = if bytes.starts_with(b"PK\x03\x04") {
            // Resources are copied out of the archive by path, so it goes to a temporary file.
            let mut file = tempfile::Builder::new().suffix(".urc").tempfile()?;
            file.write_all(&bytes)?;
            file.flush()?;
            let path = file.into_temp_path();
            let parsed = package::read_document_with_diagnostics(&path).context("cannot read standard input")?;
            let mut loaded = stdin_loaded(parsed, format);
            loaded.archive = Some(path.to_path_buf());
            loaded._stdin_archive = Some(path);
            loaded
        } else {
            stdin_loaded(
                package::parse_document_with_diagnostics(&bytes).context("cannot read standard input")?,
                format,
            )
        };
        return Ok(loaded);
    }
    let adapter = format.adapter().context("no adapter")?;
    let output = adapter
        .import(&bytes)
        .with_context(|| format!("cannot read standard input as {}", adapter.name()))?;
    let mut loaded = stdin_loaded(
        package::Parsed {
            document: output.document,
            diagnostics: output.diagnostics,
        },
        format,
    );
    loaded.source_map = output.source_map;
    Ok(loaded)
}

fn stdin_loaded(parsed: package::Parsed, format: Format) -> Loaded {
    Loaded {
        document: parsed.document,
        diagnostics: parsed.diagnostics,
        source_map: SourceMap::new(),
        resource_root: None,
        archive: None,
        format,
        _stdin_archive: None,
    }
}

fn looks_like_urc(bytes: &[u8]) -> bool {
    let start = String::from_utf8_lossy(&bytes[..bytes.len().min(4096)]).into_owned();
    start.trim_start().starts_with('{') && start.contains("\"format\"") && start.contains("\"urc\"")
}

pub fn detect_file(path: &Path, bytes: &[u8]) -> Option<Format> {
    if bytes.starts_with(b"PK\x03\x04") || path.extension().is_some_and(|ext| ext == "urc") || looks_like_urc(bytes) {
        return Some(Format::Urc);
    }
    if Simai.detect(bytes) {
        return Some(Format::Simai);
    }
    if Rpe.detect(bytes) {
        return Some(Format::Rpe);
    }
    None
}

/// Picks the chart file inside a folder.
fn find_in_folder(folder: &Path) -> Result<(PathBuf, Format)> {
    if folder.join(DOCUMENT_FILE).is_file() {
        return Ok((folder.to_owned(), Format::Urc));
    }
    if folder.join("maidata.txt").is_file() {
        return Ok((folder.join("maidata.txt"), Format::Simai));
    }
    let mut entries: Vec<PathBuf> = fs::read_dir(folder)
        .with_context(|| format!("cannot read {}", folder.display()))?
        .filter_map(|entry| entry.ok().map(|entry| entry.path()))
        .filter(|path| path.extension().is_some_and(|ext| ext == "json"))
        .collect();
    entries.sort();
    for path in entries {
        let bytes = fs::read(&path).with_context(|| format!("cannot read {}", path.display()))?;
        if Rpe.detect(&bytes) {
            return Ok((path, Format::Rpe));
        }
    }
    bail!("{} holds no urc.json, maidata.txt or RPE chart", folder.display())
}

/// Adds the audio, cover and video files that Simai expects next to `maidata.txt`.
fn add_simai_resources(document: &mut Document, folder: &Path, diagnostics: &mut Vec<Diagnostic>) {
    let mut found = Vec::new();
    for (stem, id, kind) in [
        ("track", "music", ResourceKind::Music),
        ("bg", "illustration", ResourceKind::Illustration),
        ("pv", "video", ResourceKind::Video),
    ] {
        let mut names: Vec<String> = fs::read_dir(folder)
            .into_iter()
            .flatten()
            .filter_map(|entry| entry.ok()?.file_name().into_string().ok())
            .filter(|name| {
                Path::new(name).file_stem().is_some_and(|s| s == stem) && Path::new(name).extension().is_some()
            })
            .collect();
        names.sort();
        if let Some(name) = names.into_iter().next() {
            document.resources.push(Resource {
                id: id.into(),
                kind,
                path: name,
                extensions: Default::default(),
            });
            found.push((id, kind));
        } else if kind == ResourceKind::Music {
            diagnostics.push(Diagnostic::warning(
                "cli.missing_music",
                format!("no track.* audio file in {}", folder.display()),
            ));
        }
    }
    for chart in &mut document.charts {
        for (id, kind) in &found {
            match kind {
                ResourceKind::Music => chart.music = Some((*id).into()),
                ResourceKind::Illustration => chart.illustration = Some((*id).into()),
                _ => chart.video = Some((*id).into()),
            }
        }
    }
}

fn check_resources(document: &Document, root: &Path, diagnostics: &mut Vec<Diagnostic>) {
    for resource in &document.resources {
        if urg_urc::validate::check_relative_path(&resource.path).is_ok() && !root.join(&resource.path).is_file() {
            diagnostics.push(Diagnostic::warning(
                "cli.missing_resource",
                format!(
                    "resource `{}` ({}) is missing; it is skipped",
                    resource.id, resource.path
                ),
            ));
        }
    }
}

/// Reads any supported chart from a file or folder.
pub fn load(path: &Path, format: Option<Format>) -> Result<Loaded> {
    if is_stdio(path) {
        return load_stdin(format);
    }
    let (file, detected) = if path.is_dir() {
        find_in_folder(path)?
    } else {
        let bytes = fs::read(path).with_context(|| format!("cannot read {}", path.display()))?;
        let detected = format
            .or_else(|| detect_file(path, &bytes))
            .with_context(|| format!("cannot tell the format of {}; pass --format", path.display()))?;
        (path.to_owned(), detected)
    };
    let format = format.unwrap_or(detected);
    let folder = if file.is_dir() {
        file.clone()
    } else {
        file.parent().map_or_else(|| PathBuf::from("."), Path::to_owned)
    };

    if format == Format::Urc {
        let package::Parsed {
            document,
            mut diagnostics,
        } = package::read_document_with_diagnostics(&file)
            .with_context(|| format!("cannot read {}", file.display()))?;
        let root = package::resource_root(&file);
        if let Some(root) = &root {
            check_resources(&document, root, &mut diagnostics);
        }
        let archive = root.is_none().then(|| file.clone());
        return Ok(Loaded {
            document,
            diagnostics,
            source_map: SourceMap::new(),
            resource_root: root,
            archive,
            format,
            _stdin_archive: None,
        });
    }

    let adapter = format.adapter().context("no adapter")?;
    let bytes = fs::read(&file).with_context(|| format!("cannot read {}", file.display()))?;
    let output = adapter
        .import(&bytes)
        .with_context(|| format!("cannot read {} as {}", file.display(), adapter.name()))?;
    let mut document = output.document;
    let mut diagnostics = output.diagnostics;
    if format == Format::Simai {
        add_simai_resources(&mut document, &folder, &mut diagnostics);
    }
    check_resources(&document, &folder, &mut diagnostics);
    Ok(Loaded {
        document,
        diagnostics,
        source_map: output.source_map,
        resource_root: Some(folder),
        archive: None,
        format,
        _stdin_archive: None,
    })
}

/// Copies the resources a document lists from `loaded` into `folder`, renaming them where `rename` says.
fn copy_resources(
    loaded: &Loaded,
    document: &Document,
    folder: &Path,
    rename: impl Fn(&Resource) -> String,
    diagnostics: &mut Vec<Diagnostic>,
) -> Result<()> {
    let mut archive = match &loaded.archive {
        Some(path) => Some(zip::ZipArchive::new(fs::File::open(path)?)?),
        None => None,
    };
    for resource in &document.resources {
        if urg_urc::validate::check_relative_path(&resource.path).is_err() {
            diagnostics.push(Diagnostic::warning(
                "cli.unsafe_resource",
                format!("skipped resource with unsafe path `{}`", resource.path),
            ));
            continue;
        }
        let target_name = rename(resource);
        let target = folder.join(&target_name);
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent)?;
        }
        let copied = if let Some(archive) = archive.as_mut() {
            match archive.by_name(&resource.path) {
                Ok(mut entry) => {
                    let mut out = fs::File::create(&target)?;
                    std::io::copy(&mut entry, &mut out)?;
                    true
                }
                Err(_) => false,
            }
        } else if let Some(root) = &loaded.resource_root {
            let source = root.join(&resource.path);
            if source.is_file() {
                if fs::canonicalize(&source).ok() != fs::canonicalize(&target).ok() {
                    fs::copy(&source, &target).with_context(|| format!("cannot copy {}", source.display()))?;
                }
                true
            } else {
                // `load` has already reported this resource as missing.
                continue;
            }
        } else {
            false
        };
        if !copied {
            diagnostics.push(Diagnostic::warning(
                "cli.missing_resource",
                format!("resource `{}` was not copied: not found", resource.path),
            ));
        }
    }
    Ok(())
}

fn extension_of(path: &str) -> String {
    Path::new(path)
        .extension()
        .map(|ext| format!(".{}", ext.to_string_lossy()))
        .unwrap_or_default()
}

/// Writes a document in `format` to `output`. A path ending in `.urc`, `.json` or `.txt` is a single file; `-` is
/// standard output, which gets the same text as a single file; anything else is a folder that also receives the
/// resources.
pub fn save(
    loaded: &Loaded,
    document: &Document,
    format: Format,
    output: &Path,
    chart: Option<String>,
) -> Result<Vec<Diagnostic>> {
    let mut diagnostics = Vec::new();
    if is_stdio(output) {
        let bytes = match format.adapter() {
            None => package::document_to_json(document)?,
            Some(adapter) => {
                let exported = adapter.export(document, &urg_urc::ExportOptions { chart })?;
                diagnostics.extend(exported.diagnostics);
                exported.bytes
            }
        };
        if !document.resources.is_empty() {
            diagnostics.push(Diagnostic::warning(
                "cli.resources_not_written",
                format!(
                    "{} resource(s) are not written to standard output; write to a folder to keep them",
                    document.resources.len()
                ),
            ));
        }
        let mut stdout = std::io::stdout().lock();
        stdout
            .write_all(&bytes)
            .and_then(|()| stdout.flush())
            .context("cannot write to standard output")?;
        return Ok(diagnostics);
    }
    let is_file = output
        .extension()
        .is_some_and(|ext| ["urc", "json", "txt"].iter().any(|e| ext == *e));
    match format {
        Format::Urc => {
            if output.extension().is_some_and(|ext| ext == "urc") {
                if let Some(archive) = &loaded.archive {
                    // Unpack resources to a temporary folder first so they can be packed again.
                    let temp = tempfile::tempdir()?;
                    let unpacked = temp.path().join("unpacked");
                    package::unpack(archive, &unpacked, package::UnpackLimits::default())?;
                    diagnostics.extend(package::pack(document, &unpacked, output)?);
                } else {
                    let root = loaded.resource_root.clone().unwrap_or_else(|| PathBuf::from("."));
                    diagnostics.extend(package::pack(document, &root, output)?);
                }
            } else if is_file {
                fs::write(output, package::document_to_json(document)?)?;
            } else {
                package::write_folder(document, output)?;
                copy_resources(loaded, document, output, |r| r.path.clone(), &mut diagnostics)?;
            }
        }
        Format::Simai | Format::Rpe => {
            let adapter = format.adapter().context("no adapter")?;
            let exported = adapter.export(document, &urg_urc::ExportOptions { chart })?;
            diagnostics.extend(exported.diagnostics);
            if is_file {
                fs::write(output, &exported.bytes).with_context(|| format!("cannot write {}", output.display()))?;
            } else {
                fs::create_dir_all(output)?;
                let name = if format == Format::Simai {
                    "maidata.txt"
                } else {
                    "chart.json"
                };
                fs::write(output.join(name), &exported.bytes)?;
                let simai = format == Format::Simai;
                copy_resources(
                    loaded,
                    document,
                    output,
                    |resource| match (simai, resource.kind) {
                        (true, ResourceKind::Music) => format!("track{}", extension_of(&resource.path)),
                        (true, ResourceKind::Illustration) => format!("bg{}", extension_of(&resource.path)),
                        (true, ResourceKind::Video) => format!("pv{}", extension_of(&resource.path)),
                        _ => resource.path.clone(),
                    },
                    &mut diagnostics,
                )?;
            }
        }
    }
    Ok(diagnostics)
}
