//! Finding, reading and writing chart files in any supported format.

use std::fs;
use std::io::{self, Read, Seek, Write};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use clap::ValueEnum;
use urg_converter::Strategy;
use urg_core::Diagnostic;
use urg_format_ma2::Ma2;
use urg_format_pbc::Pbc;
use urg_format_pec::Pec;
use urg_format_pgr::Pgr;
use urg_format_rpe::Rpe;
use urg_format_simai::Simai;
use urg_urc::package::{self, DOCUMENT_FILE};
use urg_urc::source::SourcePolicy;
use urg_urc::{ChartFormat, Document, SourceMap};

use crate::output::{FileTarget, SourceFiles};
use crate::song::Song;

/// A chart format the tool reads and writes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum Format {
    /// URC: a `.urc` archive, a folder with `urc.json`, or a `urc.json` file.
    Urc,
    /// Simai: `maidata.txt`.
    Simai,
    /// maimai MA2 chart (`.ma2`).
    Ma2,
    /// Re:PhiEdit JSON.
    Rpe,
    /// PhiEdit text (`.pec`).
    Pec,
    /// Official Phigros JSON.
    Pgr,
    /// Phira binary chart (`.pbc`).
    Pbc,
    /// Phira chart package: a `.pez` archive, or a folder with `info.yml`, `info.txt` or `info.csv`.
    Pez,
    /// AstroDX level package: an `.adx` archive of Simai song folders.
    Adx,
}

impl Format {
    /// Whether charts written in this format keep ring notes.
    pub fn writes_ring(self) -> bool {
        matches!(self, Self::Urc | Self::Simai | Self::Ma2 | Self::Adx)
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Urc => "urc",
            Self::Simai => "simai",
            Self::Ma2 => "ma2",
            Self::Rpe => "rpe",
            Self::Pec => "pec",
            Self::Pgr => "pgr",
            Self::Pbc => "pbc",
            Self::Pez => "pez",
            Self::Adx => "adx",
        }
    }

    pub fn adapter(self) -> Option<&'static dyn ChartFormat> {
        match self {
            Self::Urc => None,
            Self::Simai => Some(&Simai),
            Self::Ma2 => Some(&Ma2),
            Self::Rpe => Some(&Rpe),
            Self::Pec => Some(&Pec),
            Self::Pgr => Some(&Pgr),
            Self::Pbc => Some(&Pbc),
            Self::Pez | Self::Adx => None,
        }
    }
}

/// The outer output format and, for Phira packages, the encoding of the single chart inside it.
#[derive(Debug, Clone, Copy, clap::Args)]
pub struct Destination {
    /// The format to write.
    #[arg(long)]
    pub to: Format,
    /// The chart format inside a Phira package. Requires `--to pez`. Defaults to RPE.
    #[arg(long, value_parser = pez_encodings())]
    pub pez_format: Option<urg_format_pez::ChartEncoding>,
}

impl Destination {
    /// The destination of commands that always write native URC.
    pub const URC: Self = Self {
        to: Format::Urc,
        pez_format: None,
    };

    /// Whether a single export goes to one file. An unpacked package is always a folder.
    pub fn writes_file(self, path: &Path) -> bool {
        match self.to {
            Format::Pez => has_extension(path, "pez"),
            Format::Adx => has_extension(path, "adx"),
            _ => extension_of(path)
                .is_some_and(|ext| ["urc", "json", "txt", "ma2", "pec", "pbc"].contains(&ext.as_str())),
        }
    }

    /// The file containing notes, relative to the song folder of an unpacked export.
    pub fn chart_file(self) -> &'static str {
        match self.to {
            Format::Urc => DOCUMENT_FILE,
            Format::Simai | Format::Adx => urg_format_simai::folder::CHART_FILE,
            Format::Ma2 => "chart.ma2",
            Format::Pec => "chart.pec",
            Format::Pbc => "chart.pbc",
            Format::Pez => self.pez_format.unwrap_or_default().chart_file(),
            Format::Rpe | Format::Pgr => "chart.json",
        }
    }
}

fn pez_encodings() -> impl clap::builder::TypedValueParser<Value = urg_format_pez::ChartEncoding> {
    use clap::builder::{PossibleValuesParser, TypedValueParser};
    use urg_format_pez::ChartEncoding;

    PossibleValuesParser::new(ChartEncoding::ALL.map(ChartEncoding::id))
        .try_map(|id: String| ChartEncoding::from_id(&id).ok_or("unknown Phira chart format"))
}

/// A document read from disk.
pub struct Loaded {
    pub document: Document,
    pub diagnostics: Vec<Diagnostic>,
    pub source_map: SourceMap,
    /// Chart and metadata files read from disk, including the selected files of folder inputs.
    pub input_files: Vec<PathBuf>,
    /// The folder resource paths are relative to, when the resources are plain files.
    pub resource_root: Option<PathBuf>,
    /// For a `.urc` archive, the archive itself.
    pub archive: Option<PathBuf>,
    pub format: Format,
    /// For an AstroDX package, every level folder in it, such as `Song/`, with `.` for the top level.
    pub levels: Vec<String>,
    /// For an AstroDX package, the level folder that was read.
    pub level: Option<String>,
    /// Keeps a `.urc` archive read from standard input on disk while `archive` points at it.
    _stdin_archive: Option<tempfile::TempPath>,
    /// Keeps the files of an extracted `.pez` or `.adx` archive on disk while `resource_root` points at them.
    _package: Option<tempfile::TempDir>,
}

/// A path's extension in lowercase. Windows and macOS ignore the case of file names, so `SONG.ADX` is an AstroDX
/// package like `song.adx`.
pub fn extension_of(path: &Path) -> Option<String> {
    path.extension()
        .and_then(|ext| ext.to_str())
        .map(str::to_ascii_lowercase)
}

/// Whether a path's extension is `extension`, without regard to ASCII case, as [`extension_of`] reads it.
pub fn has_extension(path: &Path, extension: &str) -> bool {
    extension_of(path).is_some_and(|ext| ext == extension)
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

const ARCHIVE_WRITE_BUFFER: usize = 64 * 1024;
const ZIP_SIGNATURE: &[u8] = b"PK\x03\x04";

/// Reads exactly the prefix needed to tell an archive from a chart, even through a short read on a pipe.
fn read_prefix(source: &mut impl Read) -> io::Result<Vec<u8>> {
    let mut prefix = Vec::with_capacity(ZIP_SIGNATURE.len());
    source.take(ZIP_SIGNATURE.len() as u64).read_to_end(&mut prefix)?;
    Ok(prefix)
}

/// Standard input has no folder for adjacent resources. A package keeps its own.
fn load_stream(
    mut source: impl Read,
    format: Option<Format>,
    level: Option<&str>,
    policy: SourcePolicy,
) -> Result<Loaded> {
    let mut bytes = read_prefix(&mut source)?;
    let is_archive = match format {
        Some(Format::Pez | Format::Adx) => true,
        None | Some(Format::Urc) => bytes == ZIP_SIGNATURE,
        _ => false,
    };
    if is_archive {
        // ZIP needs seeking. Write the header and stream the rest once, then probe this same file.
        let mut file = tempfile::NamedTempFile::new()?;
        {
            let mut writer = io::BufWriter::with_capacity(ARCHIVE_WRITE_BUFFER, file.as_file_mut());
            writer.write_all(&bytes)?;
            io::copy(&mut source, &mut writer)?;
            writer.flush()?;
        }
        let format = match format {
            Some(format) => format,
            None => archive_format(file.as_file_mut())?,
        };
        let path = file.into_temp_path();
        if format == Format::Pez {
            return load_pez(&path, policy);
        }
        if format == Format::Adx {
            return load_adx(&path, level, policy);
        }
        let parsed = package::read_document_with_diagnostics(&path)?;
        let mut loaded = stdin_loaded(parsed, format);
        loaded.archive = Some(path.to_path_buf());
        loaded._stdin_archive = Some(path);
        return Ok(loaded);
    }
    source.read_to_end(&mut bytes)?;
    let format = format
        .or_else(|| detect_chart(&bytes))
        .context("cannot tell the format of standard input; pass --format")?;
    if format == Format::Urc {
        return Ok(stdin_loaded(package::parse_document_with_diagnostics(&bytes)?, format));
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

/// A document made by `urg` itself, such as a stress chart, saved as if it had been read as URC.
pub fn generated(document: Document) -> Loaded {
    stdin_loaded(
        package::Parsed {
            document,
            diagnostics: Vec::new(),
        },
        Format::Urc,
    )
}

fn stdin_loaded(parsed: package::Parsed, format: Format) -> Loaded {
    Loaded {
        document: parsed.document,
        diagnostics: parsed.diagnostics,
        source_map: SourceMap::new(),
        input_files: Vec::new(),
        resource_root: None,
        archive: None,
        format,
        levels: Vec::new(),
        level: None,
        _stdin_archive: None,
        _package: None,
    }
}

fn looks_like_urc(bytes: &[u8]) -> bool {
    let start = String::from_utf8_lossy(&bytes[..bytes.len().min(4096)]).into_owned();
    start.trim_start().starts_with('{') && start.contains("\"format\"") && start.contains("\"urc\"")
}

/// A detected input. Reuse the bytes when identifying a loose chart required reading its contents.
struct Input {
    path: PathBuf,
    format: Format,
    bytes: Option<Vec<u8>>,
}

impl Input {
    fn at(path: impl Into<PathBuf>, format: Format) -> Self {
        Self {
            path: path.into(),
            format,
            bytes: None,
        }
    }

    fn chart(path: impl Into<PathBuf>, format: Format, bytes: Vec<u8>) -> Self {
        Self {
            path: path.into(),
            format,
            bytes: Some(bytes),
        }
    }
}

fn format_from_extension(path: &Path) -> Option<Format> {
    match extension_of(path).as_deref() {
        Some("pez") => Some(Format::Pez),
        Some("adx") => Some(Format::Adx),
        Some("pbc") => Some(Format::Pbc),
        Some("ma2") => Some(Format::Ma2),
        Some("urc") => Some(Format::Urc),
        _ => None,
    }
}

/// Inspect the central directory once. Prefer a native document to any embedded foreign package.
fn archive_format(reader: impl Read + Seek) -> Result<Format> {
    let archive = zip::ZipArchive::new(reader)?;
    if archive.len() > package::UnpackLimits::default().max_entries {
        bail!("too many entries in chart archive");
    }
    if archive.file_names().any(|name| name == DOCUMENT_FILE) {
        return Ok(Format::Urc);
    }
    let names: Vec<_> = archive.file_names().map(str::to_owned).collect();
    if urg_format_pez::is_package(&names) {
        return Ok(Format::Pez);
    }
    if urg_format_adx::is_package(&names) {
        return Ok(Format::Adx);
    }
    // A ZIP with no recognized package markers has historically reported the missing URC document.
    Ok(Format::Urc)
}

fn probe(path: &Path, mut reader: impl Read + Seek) -> Result<Option<Input>> {
    let mut bytes = read_prefix(&mut reader)?;
    if bytes == ZIP_SIGNATURE {
        return Ok(Some(Input::at(path, archive_format(reader)?)));
    }
    reader.read_to_end(&mut bytes)?;
    Ok(detect_chart(&bytes).map(|format| Input::chart(path, format, bytes)))
}

fn probe_file(path: &Path) -> Result<Option<Input>> {
    probe(path, fs::File::open(path)?)
}

/// Whether a JSON file found during a batch search looks like a supported chart.
pub fn is_chart_json(path: &Path) -> bool {
    matches!(
        probe_file(path),
        Ok(Some(Input {
            format: Format::Urc | Format::Rpe | Format::Pgr,
            ..
        }))
    )
}

fn detect_chart(bytes: &[u8]) -> Option<Format> {
    if looks_like_urc(bytes) {
        return Some(Format::Urc);
    }
    if Simai.detect(bytes) {
        return Some(Format::Simai);
    }
    if Ma2.detect(bytes) {
        return Some(Format::Ma2);
    }
    if Rpe.detect(bytes) {
        return Some(Format::Rpe);
    }
    if Pgr.detect(bytes) {
        return Some(Format::Pgr);
    }
    if Pec.detect(bytes) {
        return Some(Format::Pec);
    }
    if Pbc.detect(bytes) {
        return Some(Format::Pbc);
    }
    None
}

/// Picks the chart file inside a folder.
fn find_in_folder(folder: &Path) -> Result<Input> {
    if folder.join(DOCUMENT_FILE).is_file() {
        return Ok(Input::at(folder, Format::Urc));
    }
    if let Some(chart) = simai_chart_in(folder) {
        return Ok(Input::at(chart, Format::Simai));
    }
    if is_pez_folder(folder) {
        return Ok(Input::at(folder, Format::Pez));
    }
    let mut entries: Vec<PathBuf> = fs::read_dir(folder)
        .with_context(|| format!("cannot read {}", folder.display()))?
        .filter_map(|entry| entry.ok().map(|entry| entry.path()))
        .filter(|path| extension_of(path).is_some_and(|ext| ["json", "pec", "pbc", "ma2"].contains(&ext.as_str())))
        .collect();
    // JSON charts come first, then PEC charts, then Phira binary charts, then MA2 charts, each in name order.
    let rank = |path: &Path| match extension_of(path).as_deref() {
        Some("pec") => 1,
        Some("pbc") => 2,
        Some("ma2") => 3,
        _ => 0,
    };
    entries.sort_by_key(|path| (rank(path), path.clone()));
    for path in entries {
        let bytes = fs::read(&path).with_context(|| format!("cannot read {}", path.display()))?;
        if Rpe.detect(&bytes) {
            return Ok(Input::chart(path, Format::Rpe, bytes));
        }
        if Pgr.detect(&bytes) {
            return Ok(Input::chart(path, Format::Pgr, bytes));
        }
        if Pec.detect(&bytes) {
            return Ok(Input::chart(path, Format::Pec, bytes));
        }
        if Pbc.detect(&bytes) {
            return Ok(Input::chart(path, Format::Pbc, bytes));
        }
        if Ma2.detect(&bytes) {
            return Ok(Input::chart(path, Format::Ma2, bytes));
        }
    }
    if is_adx_folder(folder) {
        return Ok(Input::at(folder, Format::Adx));
    }
    bail!(
        "{} holds no urc.json, maidata.txt, Phira info file, RPE, official Phigros, PEC, Phira binary or MA2 chart, \
         and none of its folders holds maidata.txt",
        folder.display()
    )
}

/// Whether a folder is an unpacked AstroDX package: one of the folders directly inside it holds `maidata.txt`.
fn is_adx_folder(folder: &Path) -> bool {
    fs::read_dir(folder).into_iter().flatten().flatten().any(|entry| {
        entry.file_type().is_ok_and(|kind| kind.is_dir())
            && entry.file_name() != "__MACOSX"
            && simai_chart_in(&entry.path()).is_some()
    })
}

/// The Simai chart file in a folder: `maidata.txt` in any ASCII case, as [`urg_format_simai::folder::chart_file`]
/// picks it.
pub fn simai_chart_in(folder: &Path) -> Option<PathBuf> {
    let names: Vec<String> = fs::read_dir(folder)
        .ok()?
        .filter_map(|entry| {
            let entry = entry.ok()?;
            entry.path().is_file().then_some(())?;
            entry.file_name().into_string().ok()
        })
        .collect();
    let chart = urg_format_simai::folder::chart_file(names.iter().map(String::as_str))?;
    Some(folder.join(chart))
}

/// Whether a folder is an unpacked Phira package: it holds `info.yml`, `info.txt` or `info.csv`.
pub fn is_pez_folder(folder: &Path) -> bool {
    urg_format_pez::INFO_FILES
        .iter()
        .any(|file| folder.join(file).is_file())
}

/// The files under a folder, sorted, with `/` between folders, and the entries whose names are not valid UTF-8,
/// which chart formats cannot name and are left out.
struct FolderFiles {
    names: Vec<String>,
    unreadable: Vec<PathBuf>,
}

impl FolderFiles {
    /// A warning for each entry left out for its name.
    fn warnings(&self, folder: &Path) -> impl Iterator<Item = Diagnostic> {
        self.unreadable.iter().map(move |path| {
            let shown = path.strip_prefix(folder).unwrap_or(path).display().to_string();
            Diagnostic::warning(
                "cli.unreadable_name",
                format!("`{shown}` has a name that is not valid UTF-8; it is skipped"),
            )
        })
    }
}

/// Lists the files under `folder`. Links are not followed.
fn files_in(folder: &Path, recursive: bool) -> Result<FolderFiles> {
    fn walk(folder: &Path, prefix: &str, files: &mut FolderFiles, recursive: bool) -> Result<()> {
        for entry in fs::read_dir(folder).with_context(|| format!("cannot read {}", folder.display()))? {
            let entry = entry?;
            let Ok(name) = entry.file_name().into_string() else {
                files.unreadable.push(entry.path());
                continue;
            };
            let kind = entry.file_type()?;
            if recursive && kind.is_dir() {
                walk(&entry.path(), &format!("{prefix}{name}/"), files, recursive)?;
            } else if kind.is_file() {
                files.names.push(format!("{prefix}{name}"));
            }
        }
        Ok(())
    }
    let mut files = FolderFiles {
        names: Vec::new(),
        unreadable: Vec::new(),
    };
    walk(folder, "", &mut files, recursive)?;
    files.names.sort();
    files.unreadable.sort();
    Ok(files)
}

/// Reads a Phira package from a `.pez` archive or an unpacked folder.
fn load_pez(path: &Path, policy: SourcePolicy) -> Result<Loaded> {
    let (folder, temp) = unpacked(path)?;
    let files = files_in(&folder, true)?;
    let imported =
        urg_format_pez::import_with_policy(&files.names, &mut |name| fs::read(folder.join(name)).ok(), policy)
            .with_context(|| format!("cannot read {} as a Phira package", path.display()))?;
    let root = folder.join(&imported.root);
    let mut diagnostics = imported.output.diagnostics;
    diagnostics.extend(files.warnings(&folder));
    check_resources(&imported.output.document, &root, &mut diagnostics);
    let mut input_files = vec![root.join(&imported.chart_file), root.join(urg_urc::source::SOURCE_FILE)];
    input_files.extend(urg_format_pez::INFO_FILES.map(|name| root.join(name)));
    Ok(Loaded {
        document: imported.output.document,
        diagnostics,
        source_map: imported.output.source_map,
        input_files,
        resource_root: Some(root),
        archive: None,
        format: Format::Pez,
        levels: Vec::new(),
        level: None,
        _stdin_archive: None,
        _package: temp,
    })
}

/// Extracts a `.pez` or `.adx` archive to a temporary folder, or uses an unpacked folder as it is.
fn unpacked(path: &Path) -> Result<(PathBuf, Option<tempfile::TempDir>)> {
    if path.is_dir() {
        return Ok((path.to_owned(), None));
    }
    let temp = tempfile::tempdir()?;
    let folder = temp.path().join("package");
    package::extract(path, &folder, package::UnpackLimits::default())
        .with_context(|| format!("cannot extract {}", path.display()))?;
    Ok((folder, Some(temp)))
}

/// How the CLI names a level folder: the folder name with its trailing `/`, or `.` for the top level.
fn level_name(root: &str) -> String {
    if root.is_empty() {
        ".".to_owned()
    } else {
        root.to_owned()
    }
}

/// Reads one level of an AstroDX package from an `.adx` archive or an unpacked folder: the one `level` names, as
/// `Song`, `Song/` or `.` for the top level, or the first.
fn load_adx(path: &Path, level: Option<&str>, policy: SourcePolicy) -> Result<Loaded> {
    let (folder, temp) = unpacked(path)?;
    let files = files_in(&folder, true)?;
    let names = &files.names;
    let wanted = level.map(|level| if level == "." { "" } else { level });
    let imported =
        urg_format_adx::import_with_policy(names, &mut |name| fs::read(folder.join(name)).ok(), wanted, policy)
            .with_context(|| format!("cannot read {} as an AstroDX package", path.display()))?;
    let root = folder.join(&imported.root);
    let mut diagnostics = imported.output.diagnostics;
    diagnostics.extend(files.warnings(&folder));
    check_resources(&imported.output.document, &root, &mut diagnostics);
    Ok(Loaded {
        document: imported.output.document,
        diagnostics,
        source_map: imported.output.source_map,
        input_files: vec![
            simai_chart_in(&root).unwrap_or_else(|| root.join(urg_format_simai::folder::CHART_FILE)),
            root.join(urg_urc::source::SOURCE_FILE),
        ],
        resource_root: Some(root),
        archive: None,
        format: Format::Adx,
        levels: urg_format_adx::levels(names)
            .iter()
            .map(|root| level_name(root))
            .collect(),
        level: Some(level_name(&imported.root)),
        _stdin_archive: None,
        _package: temp,
    })
}

/// Adds the audio, cover and video files that Simai expects next to `maidata.txt`.
fn add_simai_resources(document: &mut Document, folder: &Path, diagnostics: &mut Vec<Diagnostic>) -> Result<()> {
    let files = files_in(folder, false)?;
    diagnostics.extend(files.warnings(folder));
    urg_format_simai::folder::attach_resources(document, &files.names, diagnostics);
    Ok(())
}

fn check_resources(document: &Document, root: &Path, diagnostics: &mut Vec<Diagnostic>) {
    for resource in &document.resources {
        if urg_urc::validate::check_relative_path(&resource.path).is_err() {
            continue;
        }
        let path = root.join(&resource.path);
        if !path.is_file() {
            diagnostics.push(Diagnostic::warning(
                "cli.missing_resource",
                format!(
                    "resource `{}` ({}) is missing; it is skipped",
                    resource.id, resource.path
                ),
            ));
        } else if let Some(format) = sniff_file(&path, &resource.path)
            && !urg_urc::media::fits(resource.kind, format)
        {
            diagnostics.push(Diagnostic::warning(
                "cli.resource_content",
                format!(
                    "resource `{}` ({}) holds {} data, which doesn't fit its use as {}",
                    resource.id,
                    resource.path,
                    format.describe(),
                    kind_name(resource.kind)
                ),
            ));
        }
    }
}

/// What the file at `path` holds, from its first bytes (D218), or `None` when it can't be read or isn't recognised.
fn sniff_file(path: &Path, name: &str) -> Option<urg_urc::media::Format> {
    use std::io::Read;
    let mut head = Vec::new();
    let length = u64::try_from(urg_urc::media::SNIFF_LENGTH).unwrap_or(u64::MAX);
    fs::File::open(path).ok()?.take(length).read_to_end(&mut head).ok()?;
    urg_urc::media::sniff(&head, name)
}

fn kind_name(kind: urg_urc::document::ResourceKind) -> &'static str {
    use urg_urc::document::ResourceKind;
    match kind {
        ResourceKind::Music => "music",
        ResourceKind::Illustration => "an illustration",
        ResourceKind::Video => "a video",
        ResourceKind::Hitsound => "a hit sound",
        ResourceKind::Texture => "a texture",
        ResourceKind::Other => "another file",
    }
}

/// Reads any supported chart from a file or folder.
pub fn load(path: &Path, format: Option<Format>) -> Result<Loaded> {
    load_level(path, format, None, SourcePolicy::Restore)
}

/// Reads the requested AstroDX level and applies the selected source policy to PEZ or ADX packages.
///
/// # Errors
///
/// Returns an error when `level` is given for anything but an AstroDX package, or names none of its levels, and
/// whenever [`load`] does.
pub fn load_level(path: &Path, format: Option<Format>, level: Option<&str>, policy: SourcePolicy) -> Result<Loaded> {
    let mut loaded = load_any(path, format, level, policy)?;
    if matches!(loaded.format, Format::Pez | Format::Adx) && !is_stdio(path) && path.is_file() {
        // The extracted files live under a temporary root. Protect the original archive as well.
        loaded.input_files.push(path.to_owned());
    }
    if level.is_some() && loaded.format != Format::Adx {
        bail!(
            "--level only applies to AstroDX packages, and {} is {}",
            describe_path(path),
            loaded.format.name()
        );
    }
    Ok(loaded)
}

fn load_any(path: &Path, format: Option<Format>, level: Option<&str>, policy: SourcePolicy) -> Result<Loaded> {
    if is_stdio(path) {
        return load_stream(io::stdin().lock(), format, level, policy).context("cannot read standard input");
    }
    let input = if path.is_dir() {
        find_in_folder(path)?
    } else if let Some(known) = format.or_else(|| format_from_extension(path)) {
        Input::at(path, known)
    } else {
        probe_file(path)
            .with_context(|| format!("cannot read {}", path.display()))?
            .with_context(|| format!("cannot tell the format of {}; pass --format", path.display()))?
    };
    let format = format.unwrap_or(input.format);
    let file = input.path;
    if format == Format::Pez {
        return load_pez(&file, policy);
    }
    if format == Format::Adx {
        return load_adx(&file, level, policy);
    }
    let folder = if file.is_dir() {
        file.clone()
    } else {
        file.parent()
            .filter(|dir| !dir.as_os_str().is_empty())
            .unwrap_or(Path::new("."))
            .to_owned()
    };

    if format == Format::Urc {
        let package::Parsed {
            document,
            mut diagnostics,
        } = match input.bytes {
            Some(bytes) => package::parse_document_with_diagnostics(&bytes),
            None => package::read_document_with_diagnostics(&file),
        }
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
            input_files: vec![if file.is_dir() { file.join(DOCUMENT_FILE) } else { file }],
            resource_root: root,
            archive,
            format,
            levels: Vec::new(),
            level: None,
            _stdin_archive: None,
            _package: None,
        });
    }

    let adapter = format.adapter().context("no adapter")?;
    let bytes = match input.bytes {
        Some(bytes) => bytes,
        None => fs::read(&file).with_context(|| format!("cannot read {}", file.display()))?,
    };
    let output = adapter
        .import(&bytes)
        .with_context(|| format!("cannot read {} as {}", file.display(), adapter.name()))?;
    let mut document = output.document;
    let mut diagnostics = output.diagnostics;
    if format == Format::Simai {
        add_simai_resources(&mut document, &folder, &mut diagnostics)?;
    }
    check_resources(&document, &folder, &mut diagnostics);
    Ok(Loaded {
        document,
        diagnostics,
        source_map: output.source_map,
        input_files: vec![file],
        resource_root: Some(folder),
        archive: None,
        format,
        levels: Vec::new(),
        level: None,
        _stdin_archive: None,
        _package: None,
    })
}

/// The bytes of the resource at `path` in what `loaded` was read from, or `None` when the path is unsafe or there is
/// no such file. Images of a few megabytes are read whole.
pub fn resource_bytes(loaded: &Loaded, path: &str) -> Option<Vec<u8>> {
    urg_urc::validate::check_relative_path(path).ok()?;
    if let Some(archive) = &loaded.archive {
        return open_archive(archive).ok()?.read(path).ok();
    }
    fs::read(loaded.resource_root.as_ref()?.join(path)).ok()
}

/// Opens a `.urc` archive to read its files by the names [`package::unpack`] gives them, so that a resource is
/// found whatever code page the archive stored its name in (D371).
pub fn open_archive(path: &Path) -> Result<package::ArchiveFiles<fs::File>> {
    let file = fs::File::open(path).with_context(|| format!("cannot open {}", path.display()))?;
    package::ArchiveFiles::open(file, package::UnpackLimits::default())
        .with_context(|| format!("cannot read {}", path.display()))
}

/// Reports a request to keep source data in a format without a source entry.
pub fn source_not_kept() -> Diagnostic {
    Diagnostic::warning(
        "cli.source_not_kept",
        "only .pez and .adx packages can carry the original URC data; it is not written",
    )
}

/// A chart selected by its original ID and the name it will have in an exported song folder.
pub struct ChartFile {
    pub chart: Option<String>,
    pub name: String,
}

/// Export exactly the selected charts and one set of resources, without inferring a file from a folder suffix.
/// Dry runs check all names and run each adapter without writing.
pub fn plan_chart_folder(
    loaded: &Loaded,
    strategy: Strategy,
    document: &Document,
    format: Format,
    dry_run: bool,
    charts: Vec<ChartFile>,
    diagnostics: &mut Vec<Diagnostic>,
) -> Result<Song> {
    let adapter = format.adapter().context("no adapter for a chart folder")?;
    let names = if format == Format::Simai {
        urg_format_simai::folder::file_names(document, diagnostics)
    } else {
        Default::default()
    };
    let mut generated = Vec::with_capacity(charts.len());
    for ChartFile { chart, name } in charts {
        let exported = adapter.export(document, &urg_urc::ExportOptions { chart })?;
        strategy.check_export(&exported.diagnostics)?;
        diagnostics.extend(exported.diagnostics);
        generated.push((name, if dry_run { Vec::new() } else { exported.bytes }));
    }
    Song::plan(loaded, document, generated, &names, diagnostics)
}

/// Options shared by file, folder and archive writers. Only conversions can request strict encoding.
#[derive(Default)]
pub struct WriteOptions {
    pub chart: Option<String>,
    pub source: Option<Document>,
    pub strategy: Strategy,
}

/// Writes a document in `format` to `output`. A path ending in `.urc`, `.json` or `.txt` is a single file; `-` is
/// standard output, which gets the same text as a single file; anything else is a folder that also receives the
/// resources.
pub fn save(
    loaded: &Loaded,
    document: &Document,
    destination: Destination,
    output: &Path,
    write: WriteOptions,
) -> Result<Vec<Diagnostic>> {
    let format = destination.to;
    if format == Format::Pez {
        return save_pez(
            loaded,
            document,
            output,
            write,
            destination.pez_format.unwrap_or_default(),
            false,
        );
    }
    if format == Format::Adx {
        return save_adx(loaded, document, output, write, false);
    }
    let WriteOptions { chart, strategy, .. } = write;
    let options = urg_urc::ExportOptions { chart };
    let urc = (format == Format::Urc)
        .then(|| options.urc_document(document))
        .transpose()?;
    let document = urc.as_deref().unwrap_or(document);
    let mut diagnostics = Vec::new();
    if is_stdio(output) {
        let bytes = match format.adapter() {
            None => package::document_to_json(document)?,
            Some(adapter) => {
                let exported = adapter.export(document, &options)?;
                strategy.check_export(&exported.diagnostics)?;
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
    let is_file = destination.writes_file(output);
    match format {
        Format::Urc => {
            if has_extension(output, "urc") {
                FileTarget::check(output, loaded)?;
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
                FileTarget::check(output, loaded)?
                    .stage(true)?
                    .publish(&package::document_to_json(document)?)?;
            } else {
                let generated = vec![(DOCUMENT_FILE.to_owned(), package::document_to_json(document)?)];
                Song::plan(loaded, document, generated, &Default::default(), &mut diagnostics)?.folder(
                    &SourceFiles::for_chart(loaded)?,
                    output,
                    false,
                )?;
            }
        }
        Format::Pez | Format::Adx => unreachable!("written by save_pez and save_adx"),
        Format::Simai | Format::Ma2 | Format::Rpe | Format::Pec | Format::Pgr | Format::Pbc => {
            if is_file {
                let adapter = format.adapter().context("no adapter")?;
                let exported = adapter.export(document, &options)?;
                strategy.check_export(&exported.diagnostics)?;
                diagnostics.extend(exported.diagnostics);
                FileTarget::check(output, loaded)?
                    .stage(true)?
                    .publish(&exported.bytes)?;
            } else {
                let file = ChartFile {
                    chart: options.chart,
                    name: destination.chart_file().to_owned(),
                };
                plan_chart_folder(loaded, strategy, document, format, false, vec![file], &mut diagnostics)?.folder(
                    &SourceFiles::for_chart(loaded)?,
                    output,
                    false,
                )?;
            }
        }
    }
    Ok(diagnostics)
}

/// Export a Phira package, either as an archive or as loose files.
pub fn save_pez(
    loaded: &Loaded,
    document: &Document,
    output: &Path,
    write: WriteOptions,
    encoding: urg_format_pez::ChartEncoding,
    dry_run: bool,
) -> Result<Vec<Diagnostic>> {
    let WriteOptions {
        chart,
        source,
        strategy,
    } = write;
    let exported = urg_format_pez::export_with_encoding(document, &urg_urc::ExportOptions { chart }, encoding)?;
    strategy.check_export(&exported.diagnostics)?;
    let mut diagnostics = exported.diagnostics;
    let mut generated = vec![
        (encoding.chart_file().to_owned(), exported.chart),
        (urg_format_pez::INFO_FILE.to_owned(), exported.info),
    ];
    if let Some(source) = source {
        let stored = stored_source(
            source,
            document,
            |resource| resource.path.clone(),
            Some(&exported.chart_id),
            &generated,
        )?;
        generated.push((urg_urc::source::SOURCE_FILE.to_owned(), stored));
    }
    let song = Song::plan(loaded, document, generated, &Default::default(), &mut diagnostics)?;
    if is_stdio(output) || has_extension(output, "pez") {
        song.archive(loaded, output, "", dry_run)?;
    } else {
        song.folder(&SourceFiles::for_chart(loaded)?, output, dry_run)?;
    }
    Ok(diagnostics)
}

/// Export an AstroDX package. All files share the level folder, inside or outside a ZIP.
pub fn save_adx(
    loaded: &Loaded,
    document: &Document,
    output: &Path,
    write: WriteOptions,
    dry_run: bool,
) -> Result<Vec<Diagnostic>> {
    let WriteOptions {
        chart,
        source,
        strategy,
    } = write;
    let exported = urg_format_adx::export(document, &urg_urc::ExportOptions { chart })?;
    strategy.check_export(&exported.diagnostics)?;
    let mut diagnostics = exported.diagnostics;
    let mut generated = vec![(urg_format_simai::folder::CHART_FILE.to_owned(), exported.maidata)];
    if let Some(source) = source {
        let stored = stored_source(
            source,
            document,
            |resource| {
                exported
                    .resource_names
                    .get(&resource.id)
                    .unwrap_or(&resource.path)
                    .clone()
            },
            None,
            &generated,
        )?;
        generated.push((urg_urc::source::SOURCE_FILE.to_owned(), stored));
    }
    let song = Song::plan(loaded, document, generated, &exported.resource_names, &mut diagnostics)?;
    if is_stdio(output) || has_extension(output, "adx") {
        song.archive(loaded, output, &format!("{}/", exported.folder), dry_run)?;
    } else {
        song.folder(
            &SourceFiles::for_chart(loaded)?,
            &output.join(&exported.folder),
            dry_run,
        )?;
    }
    Ok(diagnostics)
}

/// Makes the original URC data for a package: `source` with each resource pointing where the package holds it,
/// that is where `path_of` put the resource of the same ID in the written `document`, and the hashes of `files`.
fn stored_source(
    mut source: Document,
    document: &Document,
    path_of: impl Fn(&urg_urc::Resource) -> String,
    chart: Option<&str>,
    files: &[(String, Vec<u8>)],
) -> Result<Vec<u8>> {
    for resource in &mut source.resources {
        if let Some(written) = document.resource(&resource.id) {
            resource.path = path_of(written);
        }
    }
    let files: Vec<_> = files
        .iter()
        .map(|(name, bytes)| (name.as_str(), bytes.as_slice()))
        .collect();
    Ok(urg_urc::source::store(&source, chart, &files)?)
}

#[cfg(test)]
mod tests {
    use std::io::{Cursor, SeekFrom};

    use super::*;

    fn archive(names: &[&str], media_size: usize) -> Result<Vec<u8>> {
        let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
        let options = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
        for name in names {
            zip.start_file(*name, options)?;
            if *name == DOCUMENT_FILE {
                zip.write_all(&package::document_to_json(&Document::new())?)?;
            }
        }
        zip.start_file("music.ogg", options)?;
        zip.write_all(&vec![1; media_size])?;
        Ok(zip.finish()?.into_inner())
    }

    struct Meter {
        source: Cursor<Vec<u8>>,
        count: usize,
    }

    impl Read for Meter {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            let read = self.source.read(buf)?;
            self.count += read;
            Ok(read)
        }
    }

    impl Seek for Meter {
        fn seek(&mut self, pos: SeekFrom) -> io::Result<u64> {
            self.source.seek(pos)
        }
    }

    #[test]
    fn probing_an_archive_does_not_load_its_media_and_preserves_format_precedence() -> Result<()> {
        for (names, format) in [
            (vec![DOCUMENT_FILE, "info.yml", "maidata.txt"], Format::Urc),
            (vec!["info.yml", "maidata.txt"], Format::Pez),
            (vec!["Song/maidata.txt"], Format::Adx),
            (vec!["unknown"], Format::Urc),
        ] {
            let mut meter = Meter {
                source: Cursor::new(archive(&names, 1 << 20)?),
                count: 0,
            };
            let input = probe(Path::new("renamed.zip"), &mut meter)?.context("package")?;
            assert_eq!(input.format, format);
            assert!(input.bytes.is_none());
            // ZIP can scan for the directory across a 64 KiB comment. A full read of this 1 MiB entry is a bug.
            assert!(meter.count < 256 * 1024, "read {} bytes", meter.count);
        }
        Ok(())
    }

    #[test]
    fn stream_keeps_its_archive_only_while_the_document_needs_it() -> Result<()> {
        let bytes = archive(&[DOCUMENT_FILE], 256 * 1024)?;
        for format in [None, Some(Format::Urc)] {
            let fragmented = bytes[..1].chain(&bytes[1..3]).chain(&bytes[3..]);
            let loaded = load_stream(fragmented, format, None, SourcePolicy::Restore)?;
            assert_eq!(loaded.format, Format::Urc);
            let path = loaded.archive.clone().context("archive path")?;
            assert_eq!(fs::read(&path)?, bytes);
            assert_eq!(
                resource_bytes(&loaded, "music.ogg").context("missing media")?.len(),
                256 * 1024
            );
            drop(loaded);
            assert!(!path.exists());
        }
        Ok(())
    }

    #[test]
    fn probing_a_loose_chart_keeps_its_prefix_and_the_original_bytes() -> Result<()> {
        let bytes = b"&inote_1=(120){4}1,2,E";
        let input = probe(Path::new("untitled"), Cursor::new(bytes))?.context("chart")?;
        assert_eq!(input.format, Format::Simai);
        assert_eq!(input.bytes.as_deref(), Some(bytes.as_slice()));
        assert!(probe(Path::new("short"), Cursor::new(b"PK"))?.is_none());
        assert!(probe(Path::new("broken"), Cursor::new(ZIP_SIGNATURE)).is_err());
        assert!(load_stream(ZIP_SIGNATURE, None, None, SourcePolicy::Restore).is_err());
        assert!(load_stream(&b""[..], None, None, SourcePolicy::Restore).is_err());
        Ok(())
    }
}
