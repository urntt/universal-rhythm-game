//! Reading and writing URC documents on disk.
//!
//! A document can be stored three ways:
//!
//! - an unpacked folder holding `urc.json` and the resource files at the paths the document lists;
//! - a packed `.urc` file, which is a ZIP archive with the same layout;
//! - a bare `urc.json` file, when there are no resources to carry.

use std::fs;
use std::io::{self, Read, Seek, Write};
use std::path::{Path, PathBuf};

use thiserror::Error;
use urg_core::{Diagnostic, Location};

use crate::compat;
use crate::document::Document;
use crate::validate::check_relative_path;

/// The name of the document file inside a folder or archive.
pub const DOCUMENT_FILE: &str = "urc.json";

/// Amortize file writes for large media without allocating the declared size of an entry.
const EXTRACTION_BUFFER_SIZE: usize = 64 * 1024;

/// Limits that protect against archives that expand to more than a chart package plausibly needs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UnpackLimits {
    /// The most entries an archive may have.
    pub max_entries: usize,
    /// The most bytes one entry may expand to.
    pub max_entry_size: u64,
    /// The most bytes all entries together may expand to.
    pub max_total_size: u64,
}

impl Default for UnpackLimits {
    fn default() -> Self {
        Self {
            max_entries: 10_000,
            max_entry_size: 1 << 30,
            max_total_size: 4 << 30,
        }
    }
}

/// Errors from reading or writing a stored document.
#[derive(Debug, Error)]
pub enum PackageError {
    /// A file could not be read or written.
    #[error("{path}: {source}")]
    Io {
        /// The file.
        path: PathBuf,
        /// The underlying error.
        source: io::Error,
    },
    /// The archive is not a valid ZIP file.
    #[error("invalid archive: {0}")]
    Zip(#[from] zip::result::ZipError),
    /// The document JSON could not be read.
    #[error("invalid URC document: {0}")]
    Json(#[from] serde_json::Error),
    /// The folder or archive has no `urc.json`.
    #[error("no {DOCUMENT_FILE} found")]
    MissingDocument,
    /// An archive entry cannot be extracted as a portable relative file.
    #[error("archive entry `{0}` has an unsafe path or is a symbolic link")]
    UnsafeEntry(String),
    /// An archive is larger than [`UnpackLimits`] allow.
    #[error("archive exceeds the size limits: {0}")]
    TooLarge(String),
    /// Two archive entries would be the same file, or one would be a folder of the other, when extracted. Names
    /// that differ only in letter case count as the same, because they are on Windows and macOS (D377).
    #[error("archive entries `{0}` and `{1}` would be the same file")]
    ClashingEntries(String, String),
    /// The document changed after planning, or a custom plan asks to both reference and embed the same file.
    #[error("resource `{0}` shares a file with an external reference; update the packing plan")]
    ConflictingPlacement(String),
    /// The target folder exists and is not empty.
    #[error("{0} already exists and is not empty")]
    TargetNotEmpty(PathBuf),
    /// The output path would overwrite the source document or one of its resource files.
    #[error("the output would replace a source file at {0}; choose another path")]
    OutputIsSource(PathBuf),
}

fn io_error(path: &Path) -> impl FnOnce(io::Error) -> PackageError + '_ {
    move |source| PackageError::Io {
        path: path.to_owned(),
        source,
    }
}

/// A document read from storage, with warnings about what the reader did not interpret.
#[derive(Debug, Clone, PartialEq)]
pub struct Parsed {
    /// The document.
    pub document: Document,
    /// `urc.newer_version` and `urc.unknown_field` warnings; see [`compat`].
    pub diagnostics: Vec<Diagnostic>,
}

/// Parses a document from JSON bytes.
///
/// Unknown fields are kept for saving. [`parse_document_with_diagnostics`] also reports them.
///
/// # Errors
///
/// Returns [`PackageError::Json`] when the bytes are not a URC document.
pub fn parse_document(bytes: &[u8]) -> Result<Document, PackageError> {
    Ok(compat::read(bytes)?.0)
}

/// Parses a document from JSON bytes and reports a newer minor version and fields this crate does not know.
///
/// # Errors
///
/// Returns [`PackageError::Json`] when the bytes are not a URC document.
pub fn parse_document_with_diagnostics(bytes: &[u8]) -> Result<Parsed, PackageError> {
    let (document, fields) = compat::read(bytes)?;
    let mut diagnostics = compat::check_version(&document);
    diagnostics.extend(compat::diagnostics(&fields));
    Ok(Parsed { document, diagnostics })
}

/// Serializes a document as pretty-printed JSON with a trailing newline.
///
/// # Errors
///
/// Returns [`PackageError::Json`] when serialization fails, which only happens for non-finite numbers.
pub fn document_to_json(document: &Document) -> Result<Vec<u8>, PackageError> {
    let mut bytes = serde_json::to_vec_pretty(document)?;
    bytes.push(b'\n');
    Ok(bytes)
}

fn is_zip(path: &Path) -> Result<bool, PackageError> {
    let mut magic = [0_u8; 4];
    let mut file = fs::File::open(path).map_err(io_error(path))?;
    let read = file.read(&mut magic).map_err(io_error(path))?;
    Ok(read == 4 && magic == *b"PK\x03\x04")
}

/// Reads a document from a folder, a `.urc` archive or a `urc.json` file.
///
/// # Errors
///
/// Returns an error when the path cannot be read or holds no valid document.
pub fn read_document(path: &Path) -> Result<Document, PackageError> {
    read_document_with_diagnostics(path).map(|parsed| parsed.document)
}

/// Reads a document like [`read_document`] and reports unrecognized fields, like
/// [`parse_document_with_diagnostics`].
///
/// # Errors
///
/// Returns an error when the path cannot be read or holds no valid document.
pub fn read_document_with_diagnostics(path: &Path) -> Result<Parsed, PackageError> {
    if path.is_dir() {
        let file = path.join(DOCUMENT_FILE);
        if !file.is_file() {
            return Err(PackageError::MissingDocument);
        }
        return parse_document_with_diagnostics(&fs::read(&file).map_err(io_error(&file))?);
    }
    if is_zip(path)? {
        let file = fs::File::open(path).map_err(io_error(path))?;
        return read_archive_with_diagnostics(file, UnpackLimits::default()).map_err(|error| match error {
            PackageError::Io { source, .. } => PackageError::Io {
                path: path.to_owned(),
                source,
            },
            other => other,
        });
    }
    parse_document_with_diagnostics(&fs::read(path).map_err(io_error(path))?)
}

/// Reads the document of a `.urc` archive without unpacking its resources, for example from bytes in memory.
///
/// # Errors
///
/// Returns an error when the archive is invalid, has unsafe or conflicting paths, exceeds `limits`, or lacks a
/// readable `urc.json`. This checks the directory but only decompresses the document. Use [`inspect`] to verify
/// the contents of all resource files without extracting them.
pub fn read_archive<R: Read + Seek>(reader: R, limits: UnpackLimits) -> Result<Document, PackageError> {
    read_archive_with_diagnostics(reader, limits).map(|parsed| parsed.document)
}

/// Reads the document of a `.urc` archive like [`read_archive`] and reports unrecognized fields, like
/// [`parse_document_with_diagnostics`].
///
/// # Errors
///
/// Returns the errors of [`read_archive`].
pub fn read_archive_with_diagnostics<R: Read + Seek>(reader: R, limits: UnpackLimits) -> Result<Parsed, PackageError> {
    let (mut zip, plan) = plan_zip(zip::ZipArchive::new(reader)?, limits)?;
    parse_document_with_diagnostics(&document_bytes(&mut zip, &plan, limits)?)
}

/// Returns the folder that resource paths of a document at `path` are relative to, or `None` for an archive.
/// A bare filename resolves relative to `.`, so the result can be used to enumerate adjacent files.
pub fn resource_root(path: &Path) -> Option<PathBuf> {
    if path.is_dir() {
        Some(path.to_owned())
    } else if is_zip(path).unwrap_or(false) {
        None
    } else {
        Some(
            path.parent()
                .filter(|dir| !dir.as_os_str().is_empty())
                .unwrap_or(Path::new("."))
                .to_owned(),
        )
    }
}

/// Packs a document and the resources it lists into a `.urc` archive.
///
/// Resources are read from `resource_root`. A resource that is missing or has an unsafe path is left out of the
/// archive and reported as a warning, so one missing file does not stop the whole package.
///
/// # Errors
///
/// Returns an error if the output would replace a source file, entry names conflict or the archive cannot be written.
pub fn pack(document: &Document, resource_root: &Path, output: &Path) -> Result<Vec<Diagnostic>, PackageError> {
    pack_folder(document, resource_root, output, None)
}

/// Packs a folder with an optional resource plan. The old file stays in place until the entire replacement has
/// been written successfully, even if an output file already exists.
///
/// # Errors
///
/// Returns an error if `output` would replace an input file, entry names conflict, or the archive cannot be written
/// or moved into place.
pub fn pack_folder(
    document: &Document,
    resource_root: &Path,
    output: &Path,
    plan: Option<&crate::bundle::Plan>,
) -> Result<Vec<Diagnostic>, PackageError> {
    if output.try_exists().map_err(io_error(output))? {
        let destination = output.canonicalize().map_err(io_error(output))?;
        let resources = document
            .resources
            .iter()
            .map(|resource| resource.path.as_str())
            .filter(|path| check_relative_path(path).is_ok());
        for name in std::iter::once(DOCUMENT_FILE).chain(resources) {
            let source = resource_root.join(name);
            // A missing or unreadable resource is reported by the packing pass. Resolve existing aliases before
            // creating the replacement, including beside the package when a file is only referenced.
            if source.canonicalize().is_ok_and(|path| path == destination) {
                return Err(PackageError::OutputIsSource(output.to_owned()));
            }
        }
    }
    let parent = output.parent().unwrap_or_else(|| Path::new("."));
    let mut file = tempfile::NamedTempFile::new_in(parent).map_err(io_error(output))?;
    let diagnostics = match plan {
        Some(plan) => pack_planned(
            document,
            plan,
            |path| fs::read(resource_root.join(path)).map_err(|error| error.to_string()),
            file.as_file_mut(),
        )?,
        None => pack_to(document, resource_root, file.as_file_mut())?,
    };
    file.as_file_mut().flush().map_err(io_error(output))?;
    file.persist(output).map_err(|error| io_error(output)(error.error))?;
    Ok(diagnostics)
}

/// Like [`pack`], but writes the archive to any seekable writer.
///
/// # Errors
///
/// Returns an error if the entry names conflict or the archive cannot be written.
pub fn pack_to<W: Write + Seek>(
    document: &Document,
    resource_root: &Path,
    writer: W,
) -> Result<Vec<Diagnostic>, PackageError> {
    pack_with(
        document,
        |path| fs::read(resource_root.join(path)).map_err(|error| error.to_string()),
        writer,
    )
}

/// Like [`pack_to`], but takes each resource file from `read`, which gets a resource path and returns the bytes or
/// why there are none. Web pages use it to pack files held in memory.
///
/// Resources with unsafe paths are skipped with the warning `urc.pack.unsafe_path`, and those `read` cannot give
/// with `urc.pack.missing_resource`. A path that several resources share is written once.
///
/// # Errors
///
/// Returns an error if the entry names conflict or the archive cannot be written.
pub fn pack_with<W: Write + Seek, B: AsRef<[u8]>>(
    document: &Document,
    read: impl FnMut(&str) -> Result<B, String>,
    writer: W,
) -> Result<Vec<Diagnostic>, PackageError> {
    pack_selected(document, None, read, writer)
}

/// Like [`pack_with`], but carries only the resources `plan` embeds (D201). Resources kept as references stay in
/// the document with their paths, so the package opens them from next to it, and `read` is not asked for them.
/// The plan's warnings come first, as `urc.pack.embeds_not_distributable`, `urc.pack.kept_out`,
/// `urc.pack.shared_reference` and `urc.pack.unknown_resource`.
///
/// # Errors
///
/// Returns an error if the entry names conflict or the archive cannot be written.
pub fn pack_planned<W: Write + Seek, B: AsRef<[u8]>>(
    document: &Document,
    plan: &crate::bundle::Plan,
    read: impl FnMut(&str) -> Result<B, String>,
    writer: W,
) -> Result<Vec<Diagnostic>, PackageError> {
    use crate::bundle::Warning;
    let mut diagnostics: Vec<Diagnostic> = plan
        .warnings
        .iter()
        .map(|warning| match warning {
            Warning::EmbedsNotDistributable(id) => Diagnostic::warning(
                "urc.pack.embeds_not_distributable",
                format!("resource `{id}` may not be passed on as its rights stand, but the package carries it"),
            ),
            Warning::KeptOut(id) => Diagnostic::warning(
                "urc.pack.kept_out",
                format!("resource `{id}` may not be passed on, so the receiver has to provide it"),
            ),
            Warning::SharedReference(id) => Diagnostic::warning(
                "urc.pack.shared_reference",
                format!("resource `{id}` shares a file with an external reference and is kept outside the package"),
            ),
            Warning::UnknownResource(id) => {
                Diagnostic::warning("urc.pack.unknown_resource", format!("no resource has the ID `{id}`"))
            }
        })
        .collect();
    diagnostics.extend(pack_selected(document, Some(plan), read, writer)?);
    Ok(diagnostics)
}

/// Checks the paths that packing a document would use without opening resource files or creating an archive.
/// Unsafe paths are omitted at packing time with a warning. Multiple IDs may refer to the same exact file.
///
/// # Errors
///
/// Returns an error when two paths would collide, including the name reserved for `urc.json`.
pub fn check_pack(document: &Document, plan: Option<&crate::bundle::Plan>) -> Result<(), PackageError> {
    selected_resources(document, plan).map(|_| ())
}

fn selected_resources(document: &Document, plan: Option<&crate::bundle::Plan>) -> Result<Vec<usize>, PackageError> {
    let mut selected = Vec::new();
    let mut paths = std::collections::BTreeSet::new();
    let references = plan.map(|plan| plan.reference_paths(document)).unwrap_or_default();
    for (index, resource) in document.resources.iter().enumerate() {
        if plan.is_some_and(|plan| !plan.embeds(&resource.id)) {
            continue;
        }
        if !references.is_empty() && references.contains(&resource.path.to_lowercase()) {
            return Err(PackageError::ConflictingPlacement(resource.id.clone()));
        }
        // Keep invalid paths in the list for their per-resource warnings, in document order.
        if check_relative_path(&resource.path).is_err() || paths.insert(resource.path.as_str()) {
            selected.push(index);
        }
    }
    check_entry_names(std::iter::once(DOCUMENT_FILE).chain(paths))?;
    Ok(selected)
}

fn pack_selected<W: Write + Seek, B: AsRef<[u8]>>(
    document: &Document,
    plan: Option<&crate::bundle::Plan>,
    read: impl FnMut(&str) -> Result<B, String>,
    writer: W,
) -> Result<Vec<Diagnostic>, PackageError> {
    pack_resolved(document, plan, Some(writer), read, |name, bytes, target| {
        target.write_all(bytes.as_ref()).map_err(io_error(Path::new(name)))
    })
}

// Resolve before starting a ZIP member so an absent file can be skipped. Once copying starts, even a
// failure at EOF must abort the entire write. A dry run reads the same entries without recompressing them.
fn pack_resolved<W: Write + Seek, S>(
    document: &Document,
    plan: Option<&crate::bundle::Plan>,
    writer: Option<W>,
    mut resolve: impl FnMut(&str) -> Result<S, String>,
    mut copy: impl FnMut(&str, S, &mut dyn Write) -> Result<(), PackageError>,
) -> Result<Vec<Diagnostic>, PackageError> {
    let selected = selected_resources(document, plan)?;
    let json = document_to_json(document)?;
    let mut diagnostics = Vec::new();
    let mut zip = writer.map(zip::ZipWriter::new);
    let options = archive_options();
    if let Some(zip) = &mut zip {
        zip.start_file(DOCUMENT_FILE, options)?;
        zip.write_all(&json).map_err(io_error(Path::new(DOCUMENT_FILE)))?;
    }
    for index in selected {
        let resource = &document.resources[index];
        let location = Location::Path(format!("resources[{index}]"));
        if check_relative_path(&resource.path).is_err() {
            diagnostics.push(
                Diagnostic::warning(
                    "urc.pack.unsafe_path",
                    format!("skipped resource with unsafe path `{}`", resource.path),
                )
                .at(location),
            );
            continue;
        }
        let name = resource.path.as_str();
        match resolve(name) {
            Ok(source) => {
                if let Some(zip) = &mut zip {
                    zip.start_file(name, options)?;
                    copy(name, source, zip)?;
                } else {
                    copy(name, source, &mut io::sink())?;
                }
            }
            Err(error) => diagnostics.push(
                Diagnostic::warning(
                    "urc.pack.missing_resource",
                    format!("skipped resource `{}`: {error}", resource.path),
                )
                .at(location),
            ),
        }
    }
    if let Some(zip) = zip {
        zip.finish()?;
    }
    Ok(diagnostics)
}

/// Writes files into a zip archive in the given order, compressed, with `/` between folders in their names.
/// Collects the entries to check the names before writing. Pass borrowed byte slices to avoid keeping copies.
///
/// # Errors
///
/// Returns an error if the entry names conflict or the archive cannot be written.
pub fn write_entries<W, N, B>(entries: impl IntoIterator<Item = (N, B)>, writer: W) -> Result<(), PackageError>
where
    W: Write + Seek,
    N: AsRef<str>,
    B: AsRef<[u8]>,
{
    let entries: Vec<_> = entries.into_iter().collect();
    check_entry_names(entries.iter().map(|(name, _)| name.as_ref()))?;
    let mut zip = zip::ZipWriter::new(writer);
    let options = archive_options();
    for (name, bytes) in entries {
        let name = name.as_ref();
        zip.start_file(name, options)?;
        zip.write_all(bytes.as_ref()).map_err(io_error(Path::new(name)))?;
    }
    zip.finish()?;
    Ok(())
}

/// How [`pack_with`] and [`write_entries`] store files: compressed, readable by everyone after unpacking.
fn archive_options() -> zip::write::SimpleFileOptions {
    zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated)
        .unix_permissions(0o644)
}

/// The entries of an archive that passed every check, as `(index, relative path)` pairs.
type Plan = Vec<(usize, PathBuf)>;

/// Opens an archive and checks every entry against `limits` without extracting anything.
fn plan_entries(archive: &Path, limits: UnpackLimits) -> Result<(zip::ZipArchive<fs::File>, Plan), PackageError> {
    let file = fs::File::open(archive).map_err(io_error(archive))?;
    plan_zip(zip::ZipArchive::new(file)?, limits)
}

/// Checks every entry of an open archive against `limits` and lists the files in it.
fn plan_zip<R: Read + Seek>(
    mut zip: zip::ZipArchive<R>,
    limits: UnpackLimits,
) -> Result<(zip::ZipArchive<R>, Plan), PackageError> {
    if zip.len() > limits.max_entries {
        return Err(PackageError::TooLarge(format!("{} entries", zip.len())));
    }

    let names = entry_names(&mut zip)?;
    let mut plan = Vec::with_capacity(zip.len());
    let mut named = Vec::with_capacity(zip.len());
    let mut total: u64 = 0;
    for (index, name) in names.into_iter().enumerate() {
        let entry = zip.by_index(index)?;
        if entry.is_symlink() {
            return Err(PackageError::UnsafeEntry(name));
        }
        // Explicit root markers occur in archives made from ".". They do not name a file.
        if matches!(name.as_str(), "./" | ".\\") {
            continue;
        }
        let name = match urg_archive::read_name(&name) {
            Ok(std::borrow::Cow::Borrowed(_)) => name,
            Ok(std::borrow::Cow::Owned(normalized)) => normalized,
            Err(_) => return Err(PackageError::UnsafeEntry(name)),
        };
        if entry.is_dir() || name.ends_with('/') {
            continue;
        }
        let relative = PathBuf::from(&name);
        if entry.size() > limits.max_entry_size {
            return Err(PackageError::TooLarge(format!(
                "entry `{name}` is {} bytes",
                entry.size()
            )));
        }
        total = total.saturating_add(entry.size());
        if total > limits.max_total_size {
            return Err(PackageError::TooLarge(format!("{total} bytes in total")));
        }
        plan.push((index, relative));
        named.push(name);
    }
    if let Some((first, second)) = urg_archive::first_conflict(named.iter().map(String::as_str)) {
        return Err(PackageError::ClashingEntries(first.to_owned(), second.to_owned()));
    }
    Ok((zip, plan))
}

/// Refuses entries that would overwrite one another or need a file to also be a folder, compared without letter
/// case, so that an archive extracts the same on every system and a name finds one file (D377).
///
/// # Errors
///
/// Returns an error for an unsafe file name, a duplicate or a file used as a directory. Names must already use
/// `/` as their separator, as in a URC document. Directory entries are not files and must be omitted.
pub fn check_entry_names<'a>(names: impl IntoIterator<Item = &'a str>) -> Result<(), PackageError> {
    let names: Vec<_> = names.into_iter().collect();
    for &name in &names {
        if check_relative_path(name).is_err() {
            return Err(PackageError::UnsafeEntry(name.to_owned()));
        }
    }
    if let Some((first, second)) = urg_archive::first_conflict(names) {
        return Err(PackageError::ClashingEntries(first.to_owned(), second.to_owned()));
    }
    Ok(())
}

/// The name of every entry, in order. Zip archives mark names as UTF-8 with a flag, and the zip library reads
/// unmarked names as code page 437, but tools on Chinese and Japanese systems store them in the system's code page
/// and some mark UTF-8 names wrongly. So, as MajdataPlay does (GPL, behaviour only; D369), the names that are not
/// plain ASCII and that the library did not read as UTF-8, or whose bytes are not UTF-8, are read together as UTF-8
/// when they all are, else in the code page [`crate::text::pick_legacy`] picks for all of them, else as the library
/// read them. Tools on Windows, such as `Compress-Archive` in Windows PowerShell 5.1, write `\` between folders,
/// so it is read as `/`, as most unzip tools do (D372); a name that then leaves the target is still refused.
fn entry_names<R: Read + Seek>(zip: &mut zip::ZipArchive<R>) -> Result<Vec<String>, PackageError> {
    let mut names = Vec::with_capacity(zip.len());
    let mut raw = Vec::new();
    for index in 0..zip.len() {
        let entry = zip.by_index_raw(index)?;
        let bytes = entry.name_raw();
        if !bytes.is_ascii() && std::str::from_utf8(bytes).ok() != Some(entry.name()) {
            raw.push((index, bytes.to_vec()));
        }
        names.push(entry.name().to_owned());
    }
    if !raw.is_empty() {
        decode_names(&mut names, &raw);
    }
    Ok(names)
}

/// Reads the names in `raw`, by entry index, as UTF-8 or in a legacy code page, as [`entry_names`] describes.
fn decode_names(names: &mut [String], raw: &[(usize, Vec<u8>)]) {
    let texts = raw.iter().map(|(_, bytes)| bytes.as_slice());
    if texts.clone().all(|bytes| std::str::from_utf8(bytes).is_ok()) {
        for (index, bytes) in raw {
            names[*index] = String::from_utf8_lossy(bytes).into_owned();
        }
    } else if let Some(encoding) = crate::text::pick_legacy(texts) {
        for (index, bytes) in raw {
            if let Some(name) = encoding.decode(bytes) {
                names[*index] = name;
            }
        }
    }
}

/// Stream a planned entry, including through its end-of-stream integrity check. Requiring the true length to
/// match the planned one makes the archive-wide limit hold even when an entry declares the wrong size.
fn copy_entry<R: Read + Seek>(
    zip: &mut zip::ZipArchive<R>,
    index: usize,
    relative: &Path,
    limits: UnpackLimits,
    destination: &mut (impl Write + ?Sized),
) -> Result<u64, PackageError> {
    let entry = zip.by_index(index)?;
    let size = entry.size();
    if size > limits.max_entry_size {
        return Err(PackageError::TooLarge(format!(
            "entry `{}` is {size} bytes",
            relative.display()
        )));
    }
    let mut bounded = entry.take(size.saturating_add(1));
    let written = io::copy(&mut bounded, destination).map_err(io_error(relative))?;
    if written > size {
        return Err(PackageError::TooLarge(format!(
            "entry `{}` expands beyond its declared size",
            relative.display()
        )));
    }
    if written != size {
        return Err(io_error(relative)(io::Error::new(
            io::ErrorKind::UnexpectedEof,
            "archive entry is shorter than its declared size",
        )));
    }
    Ok(written)
}

fn read_entry<R: Read + Seek>(
    zip: &mut zip::ZipArchive<R>,
    index: usize,
    relative: &Path,
    limits: UnpackLimits,
) -> Result<Vec<u8>, PackageError> {
    let mut bytes = Vec::new();
    copy_entry(zip, index, relative, limits, &mut bytes)?;
    Ok(bytes)
}

fn document_bytes<R: Read + Seek>(
    zip: &mut zip::ZipArchive<R>,
    plan: &Plan,
    limits: UnpackLimits,
) -> Result<Vec<u8>, PackageError> {
    let (index, relative) = plan
        .iter()
        .find(|(_, relative)| relative == Path::new(DOCUMENT_FILE))
        .ok_or(PackageError::MissingDocument)?;
    read_entry(zip, *index, relative, limits)
}

/// Checks the document, paths, limits and integrity of all entries without writing anything.
/// Resource data is streamed to a sink, so inspection does not need to hold a whole song or video in memory.
///
/// # Errors
///
/// Returns an error for an invalid, unsafe or oversized archive, including damaged resource data.
pub fn inspect(archive: &Path, limits: UnpackLimits) -> Result<Document, PackageError> {
    let (mut zip, plan) = plan_entries(archive, limits)?;
    let document = parse_document(&document_bytes(&mut zip, &plan, limits)?)?;
    for (index, relative) in plan {
        if relative != Path::new(DOCUMENT_FILE) {
            copy_entry(&mut zip, index, &relative, limits, &mut io::sink())?;
        }
    }
    Ok(document)
}

/// Unpacks a `.urc` archive into `target`, which must not exist or be an empty folder.
///
/// Checks every entry and parses the document before publishing the files. Extra entries the document does not
/// list are still extracted, so that tools can carry additional files.
///
/// # Errors
///
/// Returns an error when the archive is invalid, unsafe or too large, or the files cannot be written.
pub fn unpack(archive: &Path, target: &Path, limits: UnpackLimits) -> Result<Document, PackageError> {
    check_target(target)?;
    let (mut zip, plan) = plan_entries(archive, limits)?;
    let bytes = document_bytes(&mut zip, &plan, limits)?;
    let document = parse_document(&bytes)?;
    extract_files(&mut zip, plan, target, limits, Some(&bytes))?;
    Ok(document)
}

/// Extracts every file of any zip archive into `target`, with the same path and size checks as [`unpack`]. Other
/// chart packages, such as Phira's `.pez`, are zip archives too. Returns the files with `/` between folders.
///
/// # Errors
///
/// Returns an error when `target` is not empty, the archive fails its checks or files cannot be written.
/// Invalid archives leave the destination untouched.
pub fn extract(archive: &Path, target: &Path, limits: UnpackLimits) -> Result<Vec<String>, PackageError> {
    check_target(target)?;
    let (mut zip, plan) = plan_entries(archive, limits)?;
    extract_files(&mut zip, plan, target, limits, None)
}

fn check_target(target: &Path) -> Result<(), PackageError> {
    if target.try_exists().map_err(io_error(target))? {
        let mut entries = fs::read_dir(target).map_err(io_error(target))?;
        if entries.next().transpose().map_err(io_error(target))?.is_some() {
            return Err(PackageError::TargetNotEmpty(target.to_owned()));
        }
    }
    Ok(())
}

fn archive_path(relative: &Path) -> String {
    relative
        .components()
        .map(|part| part.as_os_str().to_string_lossy())
        .collect::<Vec<_>>()
        .join("/")
}

/// A bad checksum may only surface when the last file reaches EOF. Stage on the same volume as the target,
/// then move the finished tree into place without a second copy or a second decompression pass.
fn extract_files<R: Read + Seek>(
    zip: &mut zip::ZipArchive<R>,
    plan: Plan,
    target: &Path,
    limits: UnpackLimits,
    document: Option<&[u8]>,
) -> Result<Vec<String>, PackageError> {
    let parent = target
        .parent()
        .filter(|path| !path.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(parent).map_err(io_error(parent))?;
    let work = tempfile::tempdir_in(parent).map_err(io_error(parent))?;
    let mut names = Vec::with_capacity(plan.len());
    for (index, relative) in plan {
        let destination = work.path().join(&relative);
        if let Some(parent) = destination.parent() {
            fs::create_dir_all(parent).map_err(io_error(&relative))?;
        }
        let mut file = fs::File::create_new(&destination).map_err(io_error(&relative))?;
        if let Some(bytes) = document.filter(|_| relative == Path::new(DOCUMENT_FILE)) {
            file.write_all(bytes).map_err(io_error(&relative))?;
        } else {
            let mut output = io::BufWriter::with_capacity(EXTRACTION_BUFFER_SIZE, file);
            copy_entry(zip, index, &relative, limits, &mut output)?;
            output.flush().map_err(io_error(&relative))?;
        }
        names.push(archive_path(&relative));
    }
    check_target(target)?;
    if target.try_exists().map_err(io_error(target))? {
        // Keep an existing empty directory and its permissions. Windows cannot rename a directory over it.
        for entry in fs::read_dir(work.path()).map_err(io_error(target))? {
            let entry = entry.map_err(io_error(target))?;
            let destination = target.join(entry.file_name());
            fs::rename(entry.path(), &destination).map_err(io_error(&destination))?;
        }
    } else {
        fs::rename(work.path(), target).map_err(io_error(target))?;
        let _ = work.keep();
    }
    Ok(names)
}

/// The files of any zip archive, such as a `.pez` or `.adx` package held in memory, checked like [`extract`] checks
/// them but read one at a time.
#[derive(Debug)]
pub struct ArchiveFiles<R> {
    zip: zip::ZipArchive<R>,
    files: Vec<(String, usize, PathBuf)>,
    limits: UnpackLimits,
}

impl<R: Read + Seek> ArchiveFiles<R> {
    /// Opens an archive and checks every entry, without reading any.
    ///
    /// # Errors
    ///
    /// Returns an error when the archive is invalid, unsafe or too large, as [`extract`] would.
    pub fn open(reader: R, limits: UnpackLimits) -> Result<Self, PackageError> {
        let (zip, plan) = plan_zip(zip::ZipArchive::new(reader)?, limits)?;
        let files = plan
            .into_iter()
            .map(|(index, relative)| (archive_path(&relative), index, relative))
            .collect();
        Ok(Self { zip, files, limits })
    }

    /// The files in the archive, with `/` between folders, in the order the archive stores them.
    pub fn names(&self) -> Vec<String> {
        self.files.iter().map(|(name, _, _)| name.clone()).collect()
    }

    /// Check each file through EOF and return its name and verified length in archive order.
    /// The uncompressed bytes are discarded. Read individual files later with [`Self::copy_to`].
    ///
    /// # Errors
    ///
    /// Returns an error for any unreadable, oversized or damaged entry, including unreferenced files.
    pub fn verify(&mut self) -> Result<Vec<(&str, u64)>, PackageError> {
        let mut checked = Vec::with_capacity(self.files.len());
        for (name, index, path) in &self.files {
            let size = copy_entry(&mut self.zip, *index, path, self.limits, &mut io::sink())?;
            checked.push((name.as_str(), size));
        }
        Ok(checked)
    }

    /// Restrict this reader to one folder. Names, extraction paths and resource lookups become relative
    /// to that folder. An empty name keeps the archive root. A trailing slash is optional.
    /// All original paths and size limits have already been checked by [`Self::open`].
    ///
    /// # Errors
    ///
    /// Returns [`PackageError::UnsafeEntry`] for an unsafe folder path.
    pub fn in_folder(mut self, folder: &str) -> Result<Self, PackageError> {
        if folder.is_empty() {
            return Ok(self);
        }
        let folder = folder.strip_suffix('/').unwrap_or(folder);
        check_relative_path(folder).map_err(|_| PackageError::UnsafeEntry(folder.to_owned()))?;
        let prefix = format!("{folder}/");
        self.files.retain_mut(|(name, _, relative)| {
            if !name.starts_with(&prefix) {
                return false;
            }
            name.drain(..prefix.len());
            *relative = PathBuf::from(name.as_str());
            true
        });
        Ok(self)
    }

    /// Pack a new document with just the resources it references in this archive. The document replaces
    /// the old manifest. Each selected file is streamed once, without extracting to a temporary directory.
    /// Stage the destination until the call succeeds because a checksum failure can occur at EOF.
    ///
    /// # Errors
    ///
    /// Returns the errors of [`pack_with`] and [`Self::copy_to`]. An absent resource gives a warning.
    pub fn repack<W: Write + Seek>(&mut self, document: &Document, writer: W) -> Result<Vec<Diagnostic>, PackageError> {
        self.repack_to(document, Some(writer))
    }

    /// Check a repack, including the bytes of all selected entries, without creating an output file.
    ///
    /// # Errors
    ///
    /// Returns the input and document errors of [`Self::repack`].
    pub fn check_repack(&mut self, document: &Document) -> Result<Vec<Diagnostic>, PackageError> {
        self.repack_to(document, None::<io::Cursor<Vec<u8>>>)
    }

    fn repack_to<W: Write + Seek>(
        &mut self,
        document: &Document,
        writer: Option<W>,
    ) -> Result<Vec<Diagnostic>, PackageError> {
        let entries: std::collections::BTreeMap<_, _> = self
            .files
            .iter()
            .map(|(name, index, path)| (name.as_str(), (*index, path.as_path())))
            .collect();
        pack_resolved(
            document,
            None,
            writer,
            |name| entries.get(name).copied().ok_or_else(|| "not found".to_owned()),
            |_, (index, path), target| copy_entry(&mut self.zip, index, path, self.limits, target).map(|_| ()),
        )
    }

    /// Extract the inspected archive to a new or empty directory, including unreferenced assets.
    ///
    /// This consumes the open reader. Hosts holding a package in memory can extract the exact bytes
    /// they previewed without creating another archive or reopening a possibly changed source file.
    /// Entries are streamed to a staging directory and checked before publishing any of them.
    ///
    /// # Errors
    ///
    /// Returns an error if the target is not empty, reading an entry fails or the files cannot be written.
    pub fn extract_to(self, target: &Path) -> Result<Vec<String>, PackageError> {
        check_target(target)?;
        let Self { mut zip, files, limits } = self;
        let plan = files.into_iter().map(|(_, index, path)| (index, path)).collect();
        extract_files(&mut zip, plan, target, limits, None)
    }

    /// Reads one file by the name [`Self::names`] gives it.
    ///
    /// # Errors
    ///
    /// Returns [`PackageError::Io`] for a name the archive does not hold, and an error when the file cannot be
    /// read or expands beyond `limits.max_entry_size`.
    pub fn read(&mut self, name: &str) -> Result<Vec<u8>, PackageError> {
        self.read_limited(name, self.limits.max_entry_size)
    }

    /// Read at most `max_bytes` for media type detection. A prefix does not verify the entire entry.
    /// For validation or export use [`Self::copy_to`] or [`Self::read`].
    ///
    /// # Errors
    ///
    /// Returns an error for a missing entry or an unreadable prefix.
    pub fn read_prefix(&mut self, name: &str, max_bytes: usize) -> Result<Vec<u8>, PackageError> {
        let index = self.index(name)?;
        let entry = self.zip.by_index(index)?;
        let length = entry.size().min(u64::try_from(max_bytes).unwrap_or(u64::MAX));
        let mut head = Vec::new();
        entry
            .take(length)
            .read_to_end(&mut head)
            .map_err(io_error(Path::new(name)))?;
        Ok(head)
    }

    /// Streams an entry to a writer without allocating a buffer as large as the resource.
    /// The declared length, actual length and ZIP checksum are checked. Stage the destination until this returns
    /// successfully, since the last read can fail after some bytes have reached the writer.
    ///
    /// # Errors
    ///
    /// Returns the errors of [`Self::read`] and any write error, with the entry name as context.
    pub fn copy_to(&mut self, name: &str, destination: &mut impl Write) -> Result<(), PackageError> {
        self.copy_limited(name, self.limits.max_entry_size, destination)
    }

    /// Reads a file with a tighter size limit, for instance a manifest in an archive of large media files.
    /// The declared length is checked before allocating space or decompressing the file.
    ///
    /// # Errors
    ///
    /// Returns the errors of [`Self::read`], or [`PackageError::TooLarge`] for an entry larger than `max_bytes`.
    pub fn read_limited(&mut self, name: &str, max_bytes: u64) -> Result<Vec<u8>, PackageError> {
        let mut bytes = Vec::new();
        self.copy_limited(name, max_bytes, &mut bytes)?;
        Ok(bytes)
    }

    fn index(&self, name: &str) -> Result<usize, PackageError> {
        self.files
            .iter()
            .find(|(file, _, _)| file == name)
            .map(|(_, index, _)| *index)
            .ok_or_else(|| PackageError::Io {
                path: PathBuf::from(name),
                source: io::Error::from(io::ErrorKind::NotFound),
            })
    }

    fn copy_limited(&mut self, name: &str, max_bytes: u64, destination: &mut impl Write) -> Result<(), PackageError> {
        let index = self.index(name)?;
        let limits = UnpackLimits {
            max_entry_size: self.limits.max_entry_size.min(max_bytes),
            ..self.limits
        };
        copy_entry(&mut self.zip, index, Path::new(name), limits, destination).map(|_| ())
    }
}

/// Writes a document as `urc.json` inside `folder`, creating the folder if needed.
///
/// # Errors
///
/// Returns an error when the file cannot be written.
pub fn write_folder(document: &Document, folder: &Path) -> Result<(), PackageError> {
    fs::create_dir_all(folder).map_err(io_error(folder))?;
    let file = folder.join(DOCUMENT_FILE);
    fs::write(&file, document_to_json(document)?).map_err(io_error(&file))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::document::{Resource, ResourceKind};
    use crate::extension::Extensions;

    #[test]
    fn bare_document_names_have_a_usable_resource_root() {
        assert_eq!(
            resource_root(Path::new("single-test-chart.json")),
            Some(PathBuf::from("."))
        );
        assert_eq!(resource_root(Path::new("song/urc.json")), Some(PathBuf::from("song")));
    }

    fn sample() -> Document {
        let mut document = Document::new();
        document.metadata.title = "Test".into();
        document.resources = vec![
            Resource {
                rights: None,
                id: "music".into(),
                kind: ResourceKind::Music,
                path: "audio/song.ogg".into(),
                extensions: Extensions::new(),
            },
            Resource {
                rights: None,
                id: "cover".into(),
                kind: ResourceKind::Illustration,
                path: "cover.png".into(),
                extensions: Extensions::new(),
            },
        ];
        document
    }

    #[test]
    fn pack_and_unpack_round_trip() {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("source");
        fs::create_dir_all(source.join("audio")).unwrap();
        fs::write(source.join("audio/song.ogg"), b"not really audio").unwrap();
        let document = sample();
        write_folder(&document, &source).unwrap();

        let archive = dir.path().join("song.urc");
        let diagnostics = pack(&document, &source, &archive).unwrap();
        assert_eq!(diagnostics.len(), 1);
        assert_eq!(diagnostics[0].code, "urc.pack.missing_resource");
        assert_eq!(read_document(&archive).unwrap(), document);

        let target = dir.path().join("out");
        assert_eq!(inspect(&archive, UnpackLimits::default()).unwrap(), document);
        assert!(!target.exists(), "inspecting writes nothing");
        let unpacked = unpack(&archive, &target, UnpackLimits::default()).unwrap();
        assert_eq!(unpacked, document);
        assert_eq!(fs::read(target.join("audio/song.ogg")).unwrap(), b"not really audio");
        assert_eq!(read_document(&target).unwrap(), document);
        assert!(matches!(
            unpack(&archive, &target, UnpackLimits::default()),
            Err(PackageError::TargetNotEmpty(_))
        ));
    }

    #[test]
    fn planned_packages_leave_references_out() {
        let document = sample();
        let choices = std::collections::BTreeMap::from([("music".to_owned(), crate::bundle::Placement::Reference)]);
        let plan = crate::bundle::plan(&document, &choices, false);
        let mut asked = Vec::new();
        let mut archive = io::Cursor::new(Vec::new());
        let diagnostics = pack_planned(
            &document,
            &plan,
            |path| {
                asked.push(path.to_owned());
                Ok::<_, String>(b"png".to_vec())
            },
            &mut archive,
        )
        .unwrap();
        // Neither resource has rights, so the package warns about the cover it carries and the music it leaves.
        let codes: Vec<&str> = diagnostics.iter().map(|d| d.code.as_str()).collect();
        assert_eq!(codes, ["urc.pack.kept_out", "urc.pack.embeds_not_distributable"]);
        assert_eq!(asked, ["cover.png"]);
        let mut files = ArchiveFiles::open(io::Cursor::new(archive.into_inner()), UnpackLimits::default()).unwrap();
        assert_eq!(files.names(), [DOCUMENT_FILE, "cover.png"]);
        // The reference keeps its path in the document.
        let packed = parse_document(&files.read(DOCUMENT_FILE).unwrap()).unwrap();
        assert_eq!(packed.resource("music").unwrap().path, "audio/song.ogg");
    }

    /// A zip archive whose entry names are `names`, stored as raw bytes without the UTF-8 flag.
    fn raw_named_archive(names: &[&[u8]]) -> Vec<u8> {
        let placeholders: Vec<String> = (0..names.len())
            .map(|index| {
                let mut name = vec![b'A' + u8::try_from(index).unwrap(); names[index].len()];
                if let Some(slash) = names[index].iter().position(|&byte| byte == b'/') {
                    name[slash] = b'/';
                }
                String::from_utf8(name).unwrap()
            })
            .collect();
        let mut writer = zip::ZipWriter::new(io::Cursor::new(Vec::new()));
        for name in &placeholders {
            writer
                .start_file(name.as_str(), zip::write::SimpleFileOptions::default())
                .unwrap();
            writer.write_all(b"data").unwrap();
        }
        let mut bytes = writer.finish().unwrap().into_inner();
        for (placeholder, name) in placeholders.iter().zip(names) {
            let placeholder = placeholder.as_bytes();
            let mut at = 0;
            while let Some(found) = bytes[at..]
                .windows(placeholder.len())
                .position(|window| window == placeholder)
            {
                let start = at + found;
                bytes[start..start + name.len()].copy_from_slice(name);
                at = start + name.len();
            }
        }
        bytes
    }

    #[test]
    fn entry_names_in_legacy_code_pages_or_unmarked_utf8_are_read_as_such() {
        let open = |names: &[&[u8]]| {
            ArchiveFiles::open(io::Cursor::new(raw_named_archive(names)), UnpackLimits::default()).unwrap()
        };
        // 天空之城 in GBK.
        let mut files = open(&[b"\xcc\xec\xbf\xd5\xd6\xae\xb3\xc7/maidata.txt", b"plain.txt"]);
        assert_eq!(files.names(), ["天空之城/maidata.txt", "plain.txt"]);
        assert_eq!(files.read("天空之城/maidata.txt").unwrap(), b"data");
        // ソング in Shift-JIS: its first character ends in the byte of `\`, which the library would read as one.
        let files = open(&[b"\x83\x5c\x83\x93\x83\x4f.ogg"]);
        assert_eq!(files.names(), ["ソング.ogg"]);
        // UTF-8 without the flag.
        let files = open(&[b"\xe6\x98\x9f.png"]);
        assert_eq!(files.names(), ["星.png"]);
    }

    #[test]
    fn backslashes_between_folders_are_read_as_slashes() {
        let mut zip = zip::ZipWriter::new(io::Cursor::new(Vec::new()));
        let options = zip::write::SimpleFileOptions::default();
        zip.start_file("Song\\", options).unwrap();
        zip.start_file("Song\\res\\maidata.txt", options).unwrap();
        zip.write_all(b"data").unwrap();
        let bytes = zip.finish().unwrap().into_inner();
        let mut files = ArchiveFiles::open(io::Cursor::new(&bytes), UnpackLimits::default()).unwrap();
        assert_eq!(files.names(), ["Song/res/maidata.txt"]);
        assert_eq!(files.read("Song/res/maidata.txt").unwrap(), b"data");

        let mut zip = zip::ZipWriter::new(io::Cursor::new(Vec::new()));
        zip.start_file("..\\escape.txt", options).unwrap();
        let evil = zip.finish().unwrap().into_inner();
        assert!(matches!(
            ArchiveFiles::open(io::Cursor::new(&evil), UnpackLimits::default()),
            Err(PackageError::UnsafeEntry(_))
        ));
    }

    #[test]
    fn entries_that_would_be_the_same_file_are_refused_before_anything_is_written() {
        let options = zip::write::SimpleFileOptions::default();
        for (first, second) in [
            ("a\\b.txt", "a/b.txt"),
            ("c", "c/d"),
            ("e/f", "E"),
            ("Song.mp3", "song.MP3"),
        ] {
            let mut zip = zip::ZipWriter::new(io::Cursor::new(Vec::new()));
            zip.start_file("keep.txt", options).unwrap();
            zip.start_file(first, options).unwrap();
            zip.start_file(second, options).unwrap();
            let bytes = zip.finish().unwrap().into_inner();
            let error = ArchiveFiles::open(io::Cursor::new(&bytes), UnpackLimits::default()).unwrap_err();
            assert!(
                matches!(error, PackageError::ClashingEntries(..)),
                "{first}, {second}: {error}"
            );
            let dir = tempfile::tempdir().unwrap();
            let archive = dir.path().join("clash.zip");
            fs::write(&archive, &bytes).unwrap();
            let target = dir.path().join("out");
            assert!(matches!(
                extract(&archive, &target, UnpackLimits::default()),
                Err(PackageError::ClashingEntries(..))
            ));
            assert!(!target.exists(), "{first}, {second}");
        }
    }

    #[test]
    fn rejects_entries_outside_the_target() {
        let dir = tempfile::tempdir().unwrap();
        let archive = dir.path().join("evil.urc");
        let mut zip = zip::ZipWriter::new(fs::File::create(&archive).unwrap());
        let options = zip::write::SimpleFileOptions::default();
        zip.start_file(DOCUMENT_FILE, options).unwrap();
        zip.write_all(&document_to_json(&Document::new()).unwrap()).unwrap();
        zip.start_file("../escape.txt", options).unwrap();
        zip.write_all(b"x").unwrap();
        zip.finish().unwrap();

        let target = dir.path().join("out");
        assert!(matches!(
            inspect(&archive, UnpackLimits::default()),
            Err(PackageError::UnsafeEntry(_))
        ));
        assert!(matches!(
            unpack(&archive, &target, UnpackLimits::default()),
            Err(PackageError::UnsafeEntry(_))
        ));
        assert!(matches!(
            extract(&archive, &target, UnpackLimits::default()),
            Err(PackageError::UnsafeEntry(_))
        ));
        assert!(!dir.path().join("escape.txt").exists());
    }

    #[test]
    fn extracts_archives_without_a_document() {
        let dir = tempfile::tempdir().unwrap();
        let archive = dir.path().join("song.pez");
        let mut zip = zip::ZipWriter::new(fs::File::create(&archive).unwrap());
        let options = zip::write::SimpleFileOptions::default();
        zip.add_directory("Song/", options).unwrap();
        zip.start_file("Song/info.yml", options).unwrap();
        zip.write_all(b"name: x").unwrap();
        zip.start_file("Song/res/song.ogg", options).unwrap();
        zip.finish().unwrap();

        let target = dir.path().join("out");
        assert!(matches!(
            unpack(&archive, &target, UnpackLimits::default()),
            Err(PackageError::MissingDocument)
        ));
        assert!(!target.exists());
        let names = extract(&archive, &target, UnpackLimits::default()).unwrap();
        assert_eq!(names, ["Song/info.yml", "Song/res/song.ogg"]);
        assert_eq!(fs::read(target.join("Song/info.yml")).unwrap(), b"name: x");
        assert!(matches!(
            extract(&archive, &target, UnpackLimits::default()),
            Err(PackageError::TargetNotEmpty(_))
        ));
    }

    #[test]
    fn extraction_from_the_inspected_reader_checks_the_last_file_before_publishing()
    -> Result<(), Box<dyn std::error::Error>> {
        let dir = tempfile::tempdir()?;
        let mut zip = zip::ZipWriter::new(io::Cursor::new(Vec::new()));
        let options = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
        zip.start_file("Song/info.yml", options)?;
        zip.write_all(b"name: test")?;
        zip.start_file("Song/assets/track.ogg", options)?;
        zip.write_all(b"last resource")?;
        let mut bytes = zip.finish()?.into_inner();

        let target = dir.path().join("output");
        let limits = UnpackLimits::default();
        let mut files = ArchiveFiles::open(io::Cursor::new(&bytes), limits)?;
        let names = files.names();
        assert_eq!(files.read(&names[1])?, b"last resource");
        assert_eq!(files.extract_to(&target)?, names);
        assert_eq!(fs::read(target.join(&names[0]))?, b"name: test");
        assert_eq!(fs::read(target.join(&names[1]))?, b"last resource");
        fs::write(target.join(&names[0]), b"retained")?;
        let files = ArchiveFiles::open(io::Cursor::new(&bytes), limits)?;
        assert!(matches!(
            files.extract_to(&target),
            Err(PackageError::TargetNotEmpty(_))
        ));
        assert_eq!(fs::read(target.join(&names[0]))?, b"retained");

        let offset = bytes
            .windows(13)
            .position(|b| b == b"last resource")
            .ok_or("test data not stored")?;
        bytes[offset] ^= 1;
        let empty = dir.path().join("empty");
        fs::create_dir(&empty)?;
        for destination in [&empty, &dir.path().join("absent")] {
            let files = ArchiveFiles::open(io::Cursor::new(&bytes), limits)?;
            assert!(files.extract_to(destination).is_err());
            assert!(!destination.join("Song").exists());
        }
        assert!(!dir.path().join("absent").exists());
        assert_eq!(fs::read_dir(empty)?.count(), 0);
        assert_eq!(fs::read_dir(dir.path())?.count(), 2);
        Ok(())
    }

    #[test]
    fn repacking_uses_current_paths_and_the_same_diagnostics_as_a_dry_run() -> Result<(), PackageError> {
        let mut zip = zip::ZipWriter::new(io::Cursor::new(Vec::new()));
        let options = zip::write::SimpleFileOptions::default();
        zip.start_file(DOCUMENT_FILE, options)?;
        zip.write_all(&document_to_json(&sample())?)
            .map_err(io_error(Path::new(DOCUMENT_FILE)))?;
        zip.start_file("audio\\song.ogg", options)?;
        zip.write_all(b"track").map_err(io_error(Path::new("audio/song.ogg")))?;
        zip.start_file("cover.png", options)?;
        let mut source = ArchiveFiles::open(zip.finish()?, UnpackLimits::default())?;

        let mut document = sample();
        document.metadata.title = "Updated".to_owned();
        document.resources[1].path = "missing.png".to_owned();
        let mut alias = document.resources[0].clone();
        alias.id = "second".to_owned();
        document.resources.push(alias);
        let mut unsafe_path = document.resources[1].clone();
        unsafe_path.id = "unsafe".to_owned();
        unsafe_path.path = "../cover.png".to_owned();
        document.resources.push(unsafe_path);
        let check = source.check_repack(&document)?;
        let mut output = io::Cursor::new(Vec::new());
        let written = source.repack(&document, &mut output)?;
        assert_eq!(check, written);
        assert_eq!(check.len(), 2);
        assert_eq!(check[0].code, "urc.pack.missing_resource");
        assert_eq!(check[0].location, Some(Location::Path("resources[1]".to_owned())));
        assert_eq!(check[1].code, "urc.pack.unsafe_path");
        let mut files = ArchiveFiles::open(output, UnpackLimits::default())?;
        assert_eq!(files.names(), [DOCUMENT_FILE, "audio/song.ogg"]);
        assert_eq!(files.read("audio/song.ogg")?, b"track");
        assert_eq!(parse_document(&files.read(DOCUMENT_FILE)?)?, document);
        Ok(())
    }

    #[test]
    fn a_selected_folder_keeps_media_reads_and_extraction_relative_to_the_song()
    -> Result<(), Box<dyn std::error::Error>> {
        let mut input = io::Cursor::new(Vec::new());
        write_entries(
            [
                ("Set/AB/audio/music.ogg", b"other".as_slice()),
                ("Set/A/audio/music.ogg", b"selected".as_slice()),
                ("audio/music.ogg", b"root".as_slice()),
            ],
            &mut input,
        )?;
        let open = || ArchiveFiles::open(io::Cursor::new(input.get_ref()), UnpackLimits::default());
        let music = "audio/music.ogg";
        let limits = UnpackLimits {
            max_total_size: 9,
            ..UnpackLimits::default()
        };
        assert!(matches!(
            ArchiveFiles::open(io::Cursor::new(input.get_ref()), limits),
            Err(PackageError::TooLarge(_))
        ));
        assert_eq!(open()?.in_folder("")?.read(music)?, b"root");
        for folder in ["Set/A", "Set/A/"] {
            let mut song = open()?.in_folder(folder)?;
            assert_eq!(song.names(), [music]);
            assert_eq!(song.verify()?, [(music, 8)]);
            assert!(song.read_prefix(music, 0)?.is_empty());
            assert_eq!(song.read_prefix(music, 3)?, b"sel");
            assert_eq!(song.read_prefix(music, usize::MAX)?, b"selected");
            assert!(song.read_prefix("Set/AB/audio/music.ogg", 1).is_err());
            let dir = tempfile::tempdir()?;
            assert_eq!(song.extract_to(dir.path())?, [music]);
            assert_eq!(fs::read(dir.path().join(music))?, b"selected");
        }
        assert!(open()?.in_folder("Set/C")?.names().is_empty());
        for invalid in ["/", "Set/../A", "/Set/A", "Set//"] {
            assert!(matches!(open()?.in_folder(invalid), Err(PackageError::UnsafeEntry(_))));
        }
        Ok(())
    }

    #[test]
    fn verification_checks_the_last_entry_before_returning_a_list() -> Result<(), PackageError> {
        let mut zip = zip::ZipWriter::new(io::Cursor::new(Vec::new()));
        let options = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
        for (name, data) in [
            ("Z/song.txt", "chart"),
            ("A/song.txt", "second"),
            ("empty", ""),
            ("extra.bin", "unused bytes"),
        ] {
            zip.start_file(name, options)?;
            zip.write_all(data.as_bytes()).map_err(io_error(Path::new(name)))?;
        }
        let mut bytes = zip.finish()?.into_inner();
        let open = |bytes: &[u8]| ArchiveFiles::open(io::Cursor::new(bytes.to_owned()), UnpackLimits::default());
        let mut archive = open(&bytes)?;
        assert_eq!(
            archive.verify()?,
            [("Z/song.txt", 5), ("A/song.txt", 6), ("empty", 0), ("extra.bin", 12)]
        );
        assert_eq!(archive.read("A/song.txt")?, b"second");
        let index = bytes
            .windows(12)
            .position(|s| s == b"unused bytes")
            .expect("stored bytes");
        bytes[index] ^= 1;
        let mut broken = open(&bytes)?;
        assert!(broken.verify().unwrap_err().to_string().contains("extra.bin"));
        assert_eq!(broken.read("Z/song.txt")?, b"chart");
        Ok(())
    }

    #[test]
    fn archive_files_are_checked_and_read_one_at_a_time() {
        let mut zip = zip::ZipWriter::new(io::Cursor::new(Vec::new()));
        let options = zip::write::SimpleFileOptions::default();
        zip.add_directory("Song/", options).unwrap();
        zip.start_file("Song/info.yml", options).unwrap();
        zip.write_all(b"name: x").unwrap();
        zip.start_file("Song/res/song.ogg", options).unwrap();
        zip.write_all(b"audio").unwrap();
        let bytes = zip.finish().unwrap().into_inner();

        let mut files = ArchiveFiles::open(io::Cursor::new(&bytes), UnpackLimits::default()).unwrap();
        assert_eq!(files.names(), ["Song/info.yml", "Song/res/song.ogg"]);
        assert_eq!(files.read("Song/res/song.ogg").unwrap(), b"audio");
        let mut song = Vec::new();
        files.copy_to("Song/res/song.ogg", &mut song).unwrap();
        assert_eq!(song, b"audio");
        let full = files.copy_to("Song/res/song.ogg", &mut &mut [0_u8; 2][..]).unwrap_err();
        assert!(matches!(&full, PackageError::Io { source, .. } if source.kind() == io::ErrorKind::WriteZero));
        assert!(full.to_string().contains("song.ogg"));
        assert!(matches!(
            files.copy_to("missing", &mut io::sink()),
            Err(PackageError::Io { source, .. }) if source.kind() == io::ErrorKind::NotFound
        ));
        assert!(matches!(files.read("Song/"), Err(PackageError::Io { .. })));
        let tight = UnpackLimits {
            max_entries: 1,
            ..UnpackLimits::default()
        };
        assert!(matches!(
            ArchiveFiles::open(io::Cursor::new(&bytes), tight),
            Err(PackageError::TooLarge(_))
        ));

        let mut zip = zip::ZipWriter::new(io::Cursor::new(Vec::new()));
        zip.start_file("../escape.txt", options).unwrap();
        let evil = zip.finish().unwrap().into_inner();
        assert!(matches!(
            ArchiveFiles::open(io::Cursor::new(&evil), UnpackLimits::default()),
            Err(PackageError::UnsafeEntry(_))
        ));
    }

    #[test]
    fn enforces_size_limits() {
        let dir = tempfile::tempdir().unwrap();
        let archive = dir.path().join("big.urc");
        pack(&Document::new(), dir.path(), &archive).unwrap();
        let limits = UnpackLimits {
            max_entry_size: 4,
            ..UnpackLimits::default()
        };
        assert!(matches!(inspect(&archive, limits), Err(PackageError::TooLarge(_))));
        assert!(matches!(
            unpack(&archive, &dir.path().join("out"), limits),
            Err(PackageError::TooLarge(_))
        ));
    }

    #[test]
    fn packing_never_replaces_its_source_document_or_media() {
        let dir = tempfile::tempdir().unwrap();
        let document = sample();
        let root = dir.path();
        fs::create_dir_all(root.join("audio")).unwrap();
        for name in [DOCUMENT_FILE, "audio/song.ogg", "cover.png"] {
            let path = root.join(name);
            fs::write(&path, b"source").unwrap();
            assert!(pack(&document, root, &path).is_err(), "{name}");
            assert_eq!(fs::read(&path).unwrap(), b"source");
        }
        let archive = root.join("song.urc");
        fs::write(&archive, b"previous").unwrap();
        pack(&document, root, &archive).unwrap();
        assert_eq!(read_document(&archive).unwrap(), document);
    }

    #[test]
    fn packing_rejects_collisions_before_reading_or_overwriting() {
        let dir = tempfile::tempdir().unwrap();
        let output = dir.path().join("out.urc");
        for (a, b) in [
            ("urc.json", "bg.png"),
            ("URC.JSON", "bg.png"),
            ("urc.json/photo", "bg.png"),
            ("audio.ogg", "Audio.OGG"),
            ("folder/image.jpg", "Folder"),
            ("a", "a/b.png"),
        ] {
            let mut document = sample();
            document.resources[0].path = a.into();
            document.resources[1].path = b.into();
            let mut asked = Vec::new();
            let mut sink = io::Cursor::new(Vec::new());
            let result = pack_with(
                &document,
                |name| {
                    asked.push(name.to_owned());
                    Ok::<_, String>(b"test")
                },
                &mut sink,
            );
            assert!(
                matches!(result, Err(PackageError::ClashingEntries(..))),
                "{a} and {b}: {result:?}"
            );
            assert!(asked.is_empty());
            assert!(sink.into_inner().is_empty());
            fs::write(&output, b"previous").unwrap();
            assert!(matches!(
                pack(&document, dir.path(), &output),
                Err(PackageError::ClashingEntries(..))
            ));
            assert_eq!(fs::read(&output).unwrap(), b"previous");
        }
    }

    #[test]
    fn a_reference_is_never_embedded_through_an_alias() {
        for alias in ["audio/song.ogg", "Audio/Song.OGG"] {
            let mut document = sample();
            document.resources[1].path = alias.into();
            let choices = std::collections::BTreeMap::from([("music".to_owned(), crate::bundle::Placement::Reference)]);
            let plan = crate::bundle::plan(&document, &choices, false);
            let mut asked = Vec::new();
            let mut archive = io::Cursor::new(Vec::new());
            let warnings = pack_planned(
                &document,
                &plan,
                |name| {
                    asked.push(name.to_owned());
                    Ok::<_, String>(b"audio")
                },
                &mut archive,
            )
            .unwrap();
            assert!(asked.is_empty(), "requested {asked:?}");
            assert_eq!(plan.references().len(), 2);
            assert!(warnings.iter().any(|d| d.code == "urc.pack.shared_reference"));
            let files = ArchiveFiles::open(archive, UnpackLimits::default()).unwrap();
            assert_eq!(files.names(), [DOCUMENT_FILE]);
        }
    }

    #[test]
    fn a_stale_plan_cannot_reintroduce_a_reference() {
        let mut document = sample();
        let choices = std::collections::BTreeMap::from([("music".to_owned(), crate::bundle::Placement::Reference)]);
        let plan = crate::bundle::plan(&document, &choices, false);
        document.resources[1].path = document.resources[0].path.clone();
        let mut archive = io::Cursor::new(Vec::new());
        let result = pack_planned(&document, &plan, |_| Ok(b"audio"), &mut archive);
        assert!(result.is_err());
        assert!(archive.into_inner().is_empty());
    }

    #[test]
    fn raw_archives_check_all_names_before_writing() {
        for (a, b) in [
            ("safe", "../other"),
            ("image.png", "image.png"),
            ("Music", "music/song.ogg"),
            ("folder\\image.png", "other"),
            ("cover.png", "bad\0name"),
        ] {
            let mut sink = io::Cursor::new(Vec::new());
            let result = write_entries([(a, b"one"), (b, b"two")], &mut sink);
            assert!(
                matches!(
                    result,
                    Err(PackageError::UnsafeEntry(_) | PackageError::ClashingEntries(..))
                ),
                "{a} and {b}: {result:?}"
            );
            assert!(sink.into_inner().is_empty());
        }
    }

    #[test]
    fn packing_skips_unsafe_and_repeated_resources() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("cover.png"), b"png").unwrap();
        let mut document = sample();
        let mut unsafe_resource = document.resources[1].clone();
        unsafe_resource.id = "escape".into();
        unsafe_resource.path = "../outside.png".into();
        let mut repeated = document.resources[1].clone();
        repeated.id = "again".into();
        document.resources.push(unsafe_resource);
        document.resources.push(repeated);

        let archive = dir.path().join("song.urc");
        let diagnostics = pack(&document, dir.path(), &archive).unwrap();
        let codes: Vec<&str> = diagnostics.iter().map(|d| d.code.as_str()).collect();
        assert_eq!(codes, ["urc.pack.missing_resource", "urc.pack.unsafe_path"]);
        let names = extract(&archive, &dir.path().join("out"), UnpackLimits::default()).unwrap();
        assert_eq!(names, [DOCUMENT_FILE, "cover.png"]);
        let parsed = read_document_with_diagnostics(&archive).unwrap();
        assert_eq!(parsed.document, document);
    }

    #[test]
    fn reading_reports_missing_and_oversized_documents() {
        let dir = tempfile::tempdir().unwrap();
        assert!(matches!(
            read_document_with_diagnostics(dir.path()),
            Err(PackageError::MissingDocument)
        ));

        let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        zip.start_file("other.txt", zip::write::SimpleFileOptions::default())
            .unwrap();
        let bytes = zip.finish().unwrap().into_inner();
        assert!(matches!(
            read_archive(std::io::Cursor::new(&bytes), UnpackLimits::default()),
            Err(PackageError::MissingDocument)
        ));

        let mut packed = std::io::Cursor::new(Vec::new());
        pack_to(&Document::new(), dir.path(), &mut packed).unwrap();
        let limits = UnpackLimits {
            max_entry_size: 4,
            ..UnpackLimits::default()
        };
        packed.set_position(0);
        assert!(matches!(read_archive(packed, limits), Err(PackageError::TooLarge(_))));
    }

    #[test]
    fn rejects_symbolic_links() {
        let dir = tempfile::tempdir().unwrap();
        let archive = dir.path().join("link.urc");
        let mut zip = zip::ZipWriter::new(fs::File::create(&archive).unwrap());
        let options = zip::write::SimpleFileOptions::default();
        zip.start_file(DOCUMENT_FILE, options).unwrap();
        zip.write_all(&document_to_json(&Document::new()).unwrap()).unwrap();
        zip.add_symlink("secret", "/etc/passwd", options).unwrap();
        zip.finish().unwrap();
        assert!(matches!(
            unpack(&archive, &dir.path().join("out"), UnpackLimits::default()),
            Err(PackageError::UnsafeEntry(name)) if name == "secret"
        ));
    }
}
