//! Reading and writing Phira chart packages (`.pez`).
//!
//! A `.pez` file is a zip archive that holds one chart, its audio and cover, and an information file. Phira reads
//! `info.yml`, or the older `info.txt` or `info.csv`, and guesses the files when there is none. This crate follows
//! that order and maps the package to a URC document. It reads RPE charts with [`urg_format_rpe`], PEC charts
//! with [`urg_format_pec`], official Phigros charts with [`urg_format_pgr`] and Phira's binary charts with
//! [`urg_format_pbc`]. Information that URC has no field for is kept in the `pez` extension namespace and written
//! back on export.
//!
//! The crate does no file or archive input and output itself, so callers can read packages from a folder, a zip
//! archive or memory: [`import`] takes the list of file names and a function that reads one file, and [`export`]
//! returns the two files to write next to the resources. `docs/compatibility/pez.md` lists what is supported.
//!
//! # Examples
//!
//! ```
//! use std::collections::BTreeMap;
//!
//! let chart = r#"{"BPMList": [{"bpm": 120.0, "startTime": [0, 0, 1]}],
//!                 "META": {"RPEVersion": 150, "offset": 0}, "judgeLineList": []}"#;
//! let files = BTreeMap::from([
//!     ("Song/info.yml".to_owned(), b"name: Example\nmusic: song.ogg\noffset: 0.25\n".to_vec()),
//!     ("Song/chart.json".to_owned(), chart.as_bytes().to_vec()),
//!     ("Song/song.ogg".to_owned(), Vec::new()),
//! ]);
//! let names: Vec<String> = files.keys().cloned().collect();
//! let imported = urg_format_pez::import(&names, &mut |name| files.get(name).cloned())?;
//! assert_eq!(imported.root, "Song/");
//! assert_eq!(imported.output.document.metadata.title, "Example");
//! assert_eq!(imported.output.document.resources[0].path, "song.ogg");
//!
//! let exported = urg_format_pez::export(&imported.output.document, &Default::default())?;
//! assert!(String::from_utf8_lossy(&exported.info).contains("music: song.ogg"));
//! # Ok::<(), urg_urc::FormatError>(())
//! ```

pub mod extra;
pub mod info;
mod preroll;

use std::path::Path;

use serde_json::{Map, Value};
use urg_core::{Diagnostic, Location, Rational};
use urg_format_pbc::Pbc;
use urg_format_pec::Pec;
use urg_format_pgr::Pgr;
use urg_format_rpe::Rpe;
use urg_urc::{
    ChartFormat, Document, ExportOptions, Extensions, FormatError, ImportOutput, Resource, ResourceKind, source,
};

pub use info::INFO_FILES;

/// The format ID, also used as the extension namespace for Phira-only information.
pub const FORMAT_ID: &str = "pez";

/// The version of the data this crate stores in the `pez` extension namespace.
pub const EXTENSION_VERSION: u32 = 1;

/// The file name of the chart that [`export`] writes.
pub const CHART_FILE: &str = "chart.json";

/// How the chart inside a Phira package is encoded. The package itself stays a ZIP archive or folder.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum ChartEncoding {
    /// Re:PhiEdit JSON, the default for new packages.
    #[default]
    Rpe,
    /// PhiEdit text.
    Pec,
    /// Official Phigros JSON.
    Pgr,
    /// Phira binary.
    Pbc,
}

impl ChartEncoding {
    /// Supported values in the order used for the command-line and web interfaces.
    pub const ALL: [Self; 4] = [Self::Rpe, Self::Pec, Self::Pgr, Self::Pbc];

    /// Finds an encoding by the lowercase `format` value of Phira's information file.
    #[must_use]
    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|encoding| encoding.id() == id)
    }

    /// The value of `format` to write in the information file.
    #[must_use]
    pub fn id(self) -> &'static str {
        self.adapter().id()
    }

    /// The path of the encoded chart relative to the package root.
    #[must_use]
    pub const fn chart_file(self) -> &'static str {
        match self {
            Self::Rpe | Self::Pgr => CHART_FILE,
            Self::Pec => "chart.pec",
            Self::Pbc => "chart.pbc",
        }
    }

    fn adapter(self) -> &'static dyn ChartFormat {
        match self {
            Self::Rpe => &Rpe,
            Self::Pec => &Pec,
            Self::Pgr => &Pgr,
            Self::Pbc => &Pbc,
        }
    }

    /// Fixed-length formats need a compensating multiplier. PBC already stores the chart's own length,
    /// so it only needs the existing package multiplier, including when the chart has zero length.
    fn length_setting(self, document: &Document, chart: &urg_urc::Chart) -> f64 {
        let native = match self {
            Self::Rpe => urg_urc::line::DEFAULT_LINE_LENGTH,
            Self::Pec => urg_format_pec::LINE_LENGTH,
            Self::Pgr => urg_format_pgr::LINE_LENGTH,
            Self::Pbc => return line_length_setting(document).unwrap_or(DEFAULT_LINE_LENGTH_SETTING),
        };
        DEFAULT_LINE_LENGTH_SETTING * line_length(document, chart) / native
    }
}

/// The file name of the information file that [`export`] writes.
pub const INFO_FILE: &str = "info.yml";

/// Whether a Hold below a covering line is hidden only while all of it is below the line in `chart` of `document`
/// (D318), Phira's "hold partial cover" setting: as the package's information file set it, kept in the `pez`
/// extension of the document's metadata, or else as the chart's own PBC setting
/// ([`urg_format_pbc::has_partial_hold_cover`]) on a standalone chart. Package import records Phira's default of
/// false whenever omitting it would incorrectly expose a true setting from the binary chart.
#[must_use]
pub fn has_partial_hold_cover(document: &Document, chart: &urg_urc::Chart) -> bool {
    document
        .metadata
        .extensions
        .object(FORMAT_ID)
        .and_then(|info| info.get(urg_format_pbc::PARTIAL_HOLD_COVER_KEY))
        .and_then(Value::as_bool)
        .unwrap_or_else(|| urg_format_pbc::has_partial_hold_cover(chart))
}

/// The key of the information file that scales every judgment line of the package, Phira's `lineLength`: the line
/// reaches this many times the chart's own scale to each side of its center, 6 by default (D334).
pub const LINE_LENGTH_KEY: &str = "lineLength";

/// Phira's `lineLength` when the information file does not set it.
const DEFAULT_LINE_LENGTH_SETTING: f64 = 6.0;

/// The package's `lineLength` as its information file set it, kept in the `pez` extension of the document's
/// metadata, if it is a finite number.
fn line_length_setting(document: &Document) -> Option<f64> {
    document
        .metadata
        .extensions
        .object(FORMAT_ID)
        .and_then(|info| info.get(LINE_LENGTH_KEY))
        .and_then(Value::as_f64)
        .filter(|setting| setting.is_finite())
}

/// How long the judgment lines of `chart` in `document` are drawn without a texture, in canvas units before their
/// `scale_x` (D334): the chart's own [`LinePlayfield::line_length`], scaled by the package's `lineLength` over
/// Phira's default of 6 when the information file sets one. A chart without lines gets RPE's length.
///
/// [`LinePlayfield::line_length`]: urg_urc::line::LinePlayfield::line_length
#[must_use]
pub fn line_length(document: &Document, chart: &urg_urc::Chart) -> f64 {
    let own = chart
        .lines
        .as_ref()
        .map_or(urg_urc::line::DEFAULT_LINE_LENGTH, |playfield| playfield.line_length);
    line_length_setting(document).map_or(own, |setting| own * setting / DEFAULT_LINE_LENGTH_SETTING)
}

/// Whether the package's information file turns on Phira's `noteUniformScale` (D335), which makes a note's size
/// and size control scale its height as well as its width.
#[must_use]
pub fn has_uniform_note_scale(document: &Document) -> bool {
    document
        .metadata
        .extensions
        .object(FORMAT_ID)
        .and_then(|info| info.get("noteUniformScale"))
        .and_then(Value::as_bool)
        .unwrap_or(false)
}

/// The resource ID of the video Phira plays when a chart is unlocked.
pub const UNLOCK_VIDEO_ID: &str = "unlock_video";

/// Audio file extensions Phira looks for when a package has no information file.
const MUSIC_EXTENSIONS: [&str; 5] = ["mp3", "ogg", "wav", "flac", "aac"];

/// Image file extensions Phira looks for when a package has no information file.
const IMAGE_EXTENSIONS: [&str; 8] = ["png", "jpg", "jpeg", "bmp", "gif", "webp", "avif", "ppm"];

/// What Phira uses when an information file names no audio.
const DEFAULT_MUSIC: &str = "song.mp3";

/// What Phira uses when an information file names no cover.
const DEFAULT_ILLUSTRATION: &str = "background.png";

/// A package read by [`import`].
#[derive(Debug, Clone)]
pub struct Imported {
    /// The document, its diagnostics and its source map. Resource paths are relative to [`Self::root`].
    pub output: ImportOutput,
    /// The folder inside the package that holds the chart, such as `Song/`, or empty for the top level.
    pub root: String,
    /// The chart file, relative to [`Self::root`].
    pub chart_file: String,
}

/// The files [`export`] makes. The caller writes them next to the document's resources.
#[derive(Debug, Clone)]
pub struct Exported {
    /// The contents of [`INFO_FILE`].
    pub info: Vec<u8>,
    /// The chart bytes. Write them to [`ChartEncoding::chart_file`] using the selected encoding.
    pub chart: Vec<u8>,
    /// The ID of the chart that was written.
    pub chart_id: String,
    /// Other files the package holds next to the chart, by path, such as the noise areas Phira Pro reads for an RPE
    /// chart (D830).
    pub files: Vec<(String, Vec<u8>)>,
    /// Problems found while writing.
    pub diagnostics: Vec<Diagnostic>,
}

/// The folder inside a package that holds the chart: the only top-level folder when nothing else is at the top
/// level, as Phira does for archives, and the top level otherwise.
pub fn root_of(names: &[String]) -> String {
    let mut folders = names.iter().map(|name| name.split_once('/').map(|(folder, _)| folder));
    match folders.next() {
        Some(Some(first)) if folders.all(|folder| folder == Some(first)) => format!("{first}/"),
        _ => String::new(),
    }
}

/// Whether a list of file names looks like a Phira package: it has an information file at its root.
pub fn is_package(names: &[String]) -> bool {
    let root = root_of(names);
    INFO_FILES
        .iter()
        .any(|file| names.iter().any(|name| name.strip_prefix(&root) == Some(file)))
}

fn unreadable(message: impl Into<String>, file: &str) -> FormatError {
    FormatError::Unreadable {
        message: message.into(),
        location: Some(Location::Path(file.to_owned())),
    }
}

fn extension_of(name: &str) -> Option<String> {
    Path::new(name)
        .extension()
        .and_then(|ext| ext.to_str())
        .map(str::to_ascii_lowercase)
}

/// Takes a text value. Numbers count as text, because YAML reads `level: 13` as a number.
fn take_text(map: &mut Map<String, Value>, key: &str, diagnostics: &mut Vec<Diagnostic>) -> Option<String> {
    // The remaining fields are written back in order. Map::remove swaps in the last field
    // under preserve_order, so even an unchanged package can get different YAML on each save.
    match map.shift_remove(key)? {
        Value::String(text) => Some(text),
        Value::Number(number) => Some(number.to_string()),
        Value::Bool(value) => Some(value.to_string()),
        Value::Null => None,
        other => {
            diagnostics.push(
                Diagnostic::warning("pez.invalid_info_value", format!("`{key}` is not text; ignored"))
                    .at(Location::Path(key.to_owned())),
            );
            map.insert(key.to_owned(), other);
            None
        }
    }
}

/// Reads a Phira package.
///
/// `names` lists every file in the package, with `/` between folders. `read` returns the contents of one of them,
/// or `None` when it cannot be read. A stored source replaces the package chart only if it records the
/// selected chart and all recorded files still match. Media are referenced by paths relative to [`Imported::root`].
///
/// # Errors
///
/// Returns an error when the information file is broken, the chart is missing or not an RPE, PEC, PBC or official
/// Phigros chart, or the chart cannot be read at all.
pub fn import(names: &[String], read: &mut dyn FnMut(&str) -> Option<Vec<u8>>) -> Result<Imported, FormatError> {
    import_with_policy(names, read, source::SourcePolicy::Restore)
}

/// Like [`import`], with explicit control over restoration of the stored URC document.
/// Use [`source::SourcePolicy::AsWritten`] to inspect the chart delivered to the player.
///
/// # Errors
///
/// Returns the same errors as [`import`].
pub fn import_with_policy(
    names: &[String],
    read: &mut dyn FnMut(&str) -> Option<Vec<u8>>,
    policy: source::SourcePolicy,
) -> Result<Imported, FormatError> {
    import_with_missing(names, read, policy).map(|(imported, _)| imported)
}

/// Import as [`import_with_policy`] and return omitted media that a host may supply later.
///
/// Only safe relative paths with a missing-file warning are offered. An implicit absent cover, or a
/// declaration superseded by a restored URC document, is not a request for a replacement.
///
/// # Errors
///
/// Returns the same errors as [`import`].
pub fn import_with_missing(
    names: &[String],
    read: &mut dyn FnMut(&str) -> Option<Vec<u8>>,
    policy: source::SourcePolicy,
) -> Result<(Imported, Vec<Resource>), FormatError> {
    let root = root_of(names);
    let mut local: Vec<&str> = names.iter().filter_map(|name| name.strip_prefix(&root)).collect();
    local.sort_unstable();
    let mut diagnostics = Vec::new();

    let metadata = INFO_FILES
        .into_iter()
        .find(|file| local.contains(file))
        .map(|file| {
            read(&format!("{root}{file}"))
                .map(|bytes| (file, bytes))
                .ok_or_else(|| unreadable(format!("cannot read {file}"), file))
        })
        .transpose()?;
    let info_file = metadata.as_ref().map(|(name, bytes)| (*name, bytes.as_slice()));
    let mut info = match info_file {
        Some((file, bytes)) => info::parse(file, bytes, &mut diagnostics)?,
        None => Map::new(),
    };
    let from_file = info_file.is_some();
    let top_level = |extensions: &[&str]| {
        local
            .iter()
            .find(|name| {
                **name != source::SOURCE_FILE
                    && !name.contains('/')
                    && extension_of(name).is_some_and(|ext| extensions.contains(&ext.as_str()))
            })
            .map(|name| (*name).to_owned())
    };

    let chart_file = match take_text(&mut info, "chart", &mut diagnostics) {
        Some(file) => file,
        None if from_file => CHART_FILE.to_owned(),
        None => top_level(&["json", "pec", "pbc"]).ok_or_else(|| unreadable("the package holds no chart", &root))?,
    };
    let format = take_text(&mut info, "format", &mut diagnostics);
    if let Err(reason) = urg_urc::validate::check_relative_path(&chart_file) {
        return Err(unreadable(format!("invalid chart path ({reason})"), &chart_file));
    }
    if chart_file == source::SOURCE_FILE || INFO_FILES.contains(&chart_file.as_str()) {
        return Err(unreadable("the chart path names a package metadata file", &chart_file));
    }
    if !local.contains(&chart_file.as_str()) {
        return Err(unreadable(
            format!("the chart file `{chart_file}` is missing"),
            &chart_file,
        ));
    }
    let bytes = read(&format!("{root}{chart_file}"))
        .ok_or_else(|| unreadable(format!("the chart file `{chart_file}` is missing"), &chart_file))?;
    // Phira trusts the information file's format and otherwise looks at the chart itself.
    let reader: &dyn ChartFormat = match format.as_deref() {
        Some(format) => ChartEncoding::from_id(format)
            .ok_or_else(|| {
                unreadable(
                    format!("`{format}` is not a chart format Phira reads; it reads rpe, pec, pgr and pbc"),
                    &chart_file,
                )
            })?
            .adapter(),
        None if Rpe.detect(&bytes) => &Rpe,
        None if Pgr.detect(&bytes) => &Pgr,
        None if Pec.detect(&bytes) => &Pec,
        None if Pbc.detect(&bytes) => &Pbc,
        None => {
            return Err(unreadable(
                format!("`{chart_file}` is not an RPE, official Phigros, PEC or Phira binary chart"),
                &chart_file,
            ));
        }
    };
    if reader.id() == Rpe.id() && !Rpe.detect(&bytes) {
        return Err(unreadable(
            format!("`{chart_file}` is not an RPE chart, as the information file says"),
            &chart_file,
        ));
    }
    let mut output = reader.import(&bytes)?;
    output.diagnostics.append(&mut diagnostics);
    let diagnostics = &mut output.diagnostics;
    let document = &mut output.document;

    let [name, composer, illustrator, level, charter, unlock_video] =
        ["name", "composer", "illustrator", "level", "charter", "unlockVideo"]
            .map(|key| take_text(&mut info, key, diagnostics));
    // A difficulty that the level already says is written again on export, so it is not kept.
    if let Some(level) = &level
        && info.get("difficulty").and_then(Value::as_f64).is_some()
        && info.get("difficulty").and_then(Value::as_f64) == info::difficulty_of(level)
    {
        info.shift_remove("difficulty");
    }
    if let Some(name) = name {
        document.metadata.title = name;
    }
    if let Some(composer) = composer {
        document.metadata.artist = composer;
    }
    if let Some(illustrator) = illustrator {
        document.metadata.illustrator = illustrator;
    }
    match info.shift_remove("tags") {
        Some(Value::Array(tags)) => {
            document.metadata.tags = tags
                .into_iter()
                .filter_map(|tag| tag.as_str().map(str::to_owned))
                .collect();
        }
        Some(Value::Null) | None => {}
        Some(other) => {
            diagnostics.push(Diagnostic::warning(
                "pez.invalid_info_value",
                "`tags` is not a list; ignored",
            ));
            info.insert("tags".into(), other);
        }
    }
    let offset = match info.shift_remove("offset") {
        Some(Value::Number(number)) => number.as_f64(),
        Some(Value::Null) | None => None,
        Some(other) => {
            diagnostics.push(Diagnostic::warning(
                "pez.invalid_info_value",
                "`offset` is not a number; ignored",
            ));
            info.insert("offset".into(), other);
            None
        }
    };

    let illustration_given = info.get("illustration").is_some();
    let music = take_text(&mut info, "music", diagnostics);
    let illustration = take_text(&mut info, "illustration", diagnostics);
    let meta_path = |document: &Document, id: &str| {
        document
            .resource(id)
            .map(|resource| resource.path.clone())
            .filter(|path| local.contains(&path.as_str()))
    };
    let (music, illustration) = if from_file {
        (
            Some(music.unwrap_or_else(|| DEFAULT_MUSIC.to_owned())),
            Some(illustration.unwrap_or_else(|| DEFAULT_ILLUSTRATION.to_owned())),
        )
    } else {
        // Without an information file, Phira takes the files the RPE chart names, then any audio and image.
        (
            meta_path(document, "music").or_else(|| top_level(&MUSIC_EXTENSIONS)),
            meta_path(document, "illustration").or_else(|| top_level(&IMAGE_EXTENSIONS)),
        )
    };

    let Some(chart) = document.charts.first_mut() else {
        return Err(unreadable("the chart holds nothing", &chart_file));
    };
    if let Some(level) = level {
        chart.level = level;
    }
    if let Some(charter) = charter {
        chart.designer = charter;
    }
    if let Some(offset) = offset {
        // Phira adds the package offset, in seconds, to the chart's own offset.
        chart.timing.offset = Rational::from_f64_decimal(offset)
            .and_then(|offset| chart.timing.offset.checked_add(offset))
            .map_err(|error| FormatError::Overflow(format!("offset: {error}")))?;
    }

    let mut attach = Vec::new();
    let mut missing = Vec::new();
    for (id, kind, path, warn) in [
        ("music", ResourceKind::Music, music, true),
        (
            "illustration",
            ResourceKind::Illustration,
            illustration,
            illustration_given,
        ),
        (UNLOCK_VIDEO_ID, ResourceKind::Video, unlock_video, true),
    ] {
        document.resources.retain(|resource| resource.id != id);
        let Some(path) = path else {
            if id == "music" {
                diagnostics.push(Diagnostic::warning(
                    "pez.missing_music",
                    "the package holds no audio file",
                ));
            }
            continue;
        };
        let resource = Resource {
            rights: None,
            id: id.into(),
            kind,
            path,
            extensions: Extensions::new(),
        };
        let path = &resource.path;
        if !local.contains(&path.as_str()) {
            if warn {
                let mut issue = Diagnostic::warning(
                    "pez.missing_resource",
                    format!("the package has no file `{path}` for its {id}; it is skipped"),
                );
                if urg_urc::validate::check_relative_path(path).is_ok() {
                    issue = issue.at(Location::Path(path.clone()));
                    missing.push(resource);
                }
                diagnostics.push(issue);
            }
            continue;
        }
        document.resources.push(resource);
        attach.push(id);
    }
    attach_extra(document, &local, &root, read, diagnostics);
    attach_hitsounds(document, &local, diagnostics);
    attach_textures(document, &local, diagnostics);
    if let Some(chart) = document.charts.first_mut() {
        chart.music = attach.contains(&"music").then(|| "music".into());
        chart.illustration = attach.contains(&"illustration").then(|| "illustration".into());
    }
    // Phira applies the package setting after it decodes the chart, even when the field was omitted.
    // Preserve the standalone PBC value in the chart, and make the override explicit only when needed.
    if document
        .charts
        .first()
        .is_some_and(urg_format_pbc::has_partial_hold_cover)
    {
        info.entry(urg_format_pbc::PARTIAL_HOLD_COVER_KEY)
            .or_insert(false.into());
    }
    if !info.is_empty() {
        document
            .metadata
            .extensions
            .insert_object(FORMAT_ID, EXTENSION_VERSION, info);
    }
    if policy == source::SourcePolicy::Restore && local.contains(&source::SOURCE_FILE) {
        source::restore_listed(&mut output, &root, read, (&chart_file, &bytes), info_file);
        if output
            .diagnostics
            .iter()
            .any(|issue| issue.code == "urc.source.restored")
        {
            missing.clear();
        }
    }
    let imported = Imported {
        output,
        root,
        chart_file,
    };
    Ok((imported, missing))
}

/// Keep a package's `extra.json`, and the shader files and videos it names, as resources, so a player can draw its
/// effects and an export writes them back (D796).
fn attach_extra(
    document: &mut Document,
    local: &[&str],
    root: &str,
    read: &mut dyn FnMut(&str) -> Option<Vec<u8>>,
    diagnostics: &mut Vec<Diagnostic>,
) {
    if !local.contains(&extra::FILE) {
        return;
    }
    let other = |id: String, path: &str| Resource {
        rights: None,
        id,
        kind: ResourceKind::Other,
        path: path.to_owned(),
        extensions: Extensions::new(),
    };
    document
        .resources
        .retain(|resource| !resource.id.starts_with(extra::RESOURCE_ID));
    document.resources.push(other(extra::RESOURCE_ID.into(), extra::FILE));
    let parsed = read(&format!("{root}{}", extra::FILE))
        .ok_or_else(|| unreadable("the file cannot be read", extra::FILE))
        .and_then(|bytes| extra::parse(&bytes));
    let parsed = match parsed {
        Ok(parsed) => parsed,
        Err(error) => {
            diagnostics.push(
                Diagnostic::warning(
                    "pez.extra.unreadable",
                    format!("the screen effects are not shown: {error}"),
                )
                .at(Location::Path(extra::FILE.into())),
            );
            return;
        }
    };
    let named = parsed
        .shader_files()
        .into_iter()
        .map(|path| (path, "shader"))
        .chain(parsed.videos.iter().map(|video| (video.path.as_str(), "video")));
    for (index, (path, what)) in named.enumerate() {
        if local.contains(&path) {
            document
                .resources
                .push(other(format!("{}_{index}", extra::RESOURCE_ID), path));
            let refused = match read(&format!("{root}{path}")) {
                Some(bytes) if what == "shader" => extra::shader::Program::prepare(&bytes).err(),
                _ => None,
            };
            if let Some(reason) = refused {
                diagnostics.push(
                    Diagnostic::warning(
                        "pez.extra.shader_refused",
                        format!("the effects that use `{path}` are not shown: {reason}"),
                    )
                    .at(Location::Path(path.to_owned())),
                );
            }
        } else {
            diagnostics.push(
                Diagnostic::warning(
                    "pez.extra.missing_file",
                    format!("the package has no {what} file `{path}` that `{}` names", extra::FILE),
                )
                .at(Location::Path(path.to_owned())),
            );
        }
    }
}

/// Keep the hit sound files that the notes name and the package holds as resources, so a player can play them and
/// an export writes them back (D816). Phira refuses a chart that names a file the package lacks; here the note
/// plays its usual sound, with a warning.
fn attach_hitsounds(document: &mut Document, local: &[&str], diagnostics: &mut Vec<Diagnostic>) {
    urg_format_rpe::declare_hitsounds(document);
    let (kept, missing): (Vec<_>, Vec<_>) = document
        .resources
        .drain(..)
        .partition(|resource| resource.kind != ResourceKind::Hitsound || local.contains(&resource.path.as_str()));
    document.resources = kept;
    for resource in missing {
        diagnostics.push(
            Diagnostic::warning(
                "pez.hitsound.missing_file",
                format!(
                    "the package has no hit sound `{}`; its notes play their usual sound",
                    resource.path
                ),
            )
            .at(Location::Path(resource.path)),
        );
    }
}

/// Keep the images that judgment lines are drawn with and the package holds as resources, so a player can draw
/// them and a conversion or export carries them along (D821). Phira refuses a chart that names a file the package
/// lacks; here the line is drawn without its image, with a warning.
fn attach_textures(document: &mut Document, local: &[&str], diagnostics: &mut Vec<Diagnostic>) {
    urg_format_rpe::declare_textures(document);
    let (kept, missing): (Vec<_>, Vec<_>) = document
        .resources
        .drain(..)
        .partition(|resource| resource.kind != ResourceKind::Texture || local.contains(&resource.path.as_str()));
    document.resources = kept;
    for resource in missing {
        diagnostics.push(
            Diagnostic::warning(
                "pez.texture.missing_file",
                format!(
                    "the package has no image `{}` for a judgment line; Phira cannot open the chart, and here the \
                     line is drawn without it",
                    resource.path
                ),
            )
            .at(Location::Path(resource.path)),
        );
    }
}

/// Preserve the part a standalone RPE file drops. Phira adds info.offset in seconds to the chart
/// offset. Never write back an old package offset, which is already included in the URC timing.
fn preserve_rpe_offset(
    offset: Rational,
    info: &mut Map<String, Value>,
    diagnostics: &mut Vec<Diagnostic>,
) -> Result<(), FormatError> {
    let (_, inner) = urg_format_rpe::fit_offset(offset)?;
    if inner == offset {
        return Ok(());
    }
    let remainder = offset
        .checked_sub(inner)
        .map_err(|error| FormatError::Overflow(format!("package offset: {error}")))?;
    let value = remainder.to_f64();
    // A very small decimal can have a denominator too large for Rational. Keep the original
    // rounding warning and the integer offset if the package would be impossible to read back.
    let Ok(stored) = Rational::from_f64_decimal(value).and_then(|part| inner.checked_add(part)) else {
        return Ok(());
    };
    info.insert("offset".into(), value.into());
    diagnostics.retain(|d| d.code != "rpe.export.offset_rounded");
    if stored != offset {
        diagnostics.push(Diagnostic::warning(
            "pez.export.offset_rounded",
            format!("the package offset remainder was rounded from {remainder} s to {value} s"),
        ));
    }
    Ok(())
}

// Phira 0.8.3 displays a bare Simai level such as "14" as "14 Lv.14", losing the name "Re:Master".
fn package_level(name: &str, level: &str) -> String {
    let name = name.trim();
    let value = level.trim();
    let number = value.strip_suffix('+').unwrap_or(value);
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    let numeric = digits(number) || number.split_once('.').is_some_and(|(a, b)| digits(a) && digits(b));
    if numeric && !name.is_empty() && name != value {
        format!("{name} Lv.{value}")
    } else {
        level.to_owned()
    }
}

/// Writes a document as the chart and information file of a Phira package.
///
/// The RPE chart holds the nearest integer millisecond. Only a nonzero remainder goes in the information file.
/// Resource paths stay as they are.
///
/// # Errors
///
/// Returns the errors of [`Rpe::export`]: no chart with a judgment line playfield, or an unknown chart ID.
pub fn export(document: &Document, options: &ExportOptions) -> Result<Exported, FormatError> {
    export_with_encoding(document, options, ChartEncoding::default())
}

/// Writes a Phira package's information file and chart in the chosen encoding.
///
/// Use [`ChartEncoding::chart_file`] for the chart path and [`INFO_FILE`] for the information file.
/// Pre-beat animations and beat-zero notes on converted ring charts may need an earlier origin
/// for Phira's frozen intro clock. The original document is never retimed.
/// The caller adds the resources. The offsets and the displayed judgment line length, including any original
/// package scaling, are each applied once. Diagnostics from the chart writer are kept for other differences.
///
/// # Errors
///
/// Returns the chart writer's error if there is no matching chart or its data cannot be encoded, or an
/// overflow if the line length cannot be represented by a finite multiplier.
pub fn export_with_encoding(
    document: &Document,
    options: &ExportOptions,
    encoding: ChartEncoding,
) -> Result<Exported, FormatError> {
    let chart = match &options.chart {
        Some(id) => document
            .chart(id)
            .ok_or_else(|| FormatError::UnknownChart(id.clone()))?,
        None => document
            .charts
            .iter()
            .find(|chart| chart.lines.is_some())
            .ok_or_else(|| FormatError::NothingToExport("no chart has a judgment line playfield".into()))?,
    };
    let (projected, lead_in) = preroll::project(document, chart, encoding)?;
    let exported = encoding.adapter().export(&projected, options)?;
    let mut diagnostics = exported.diagnostics;
    diagnostics.extend(lead_in);
    let setting = encoding.length_setting(document, chart);
    if !setting.is_finite() {
        return Err(FormatError::Overflow("package lineLength".into()));
    }
    // The package can express this difference, even when the bare chart cannot (D334).
    diagnostics.retain(|diagnostic| {
        !matches!(
            diagnostic.code.as_str(),
            "rpe.export.line_length" | "pec.export.line_length" | "pgr.export.line_length"
        )
    });
    if document.charts.len() > 1 {
        diagnostics.push(Diagnostic::warning(
            "pez.export.one_chart",
            format!("a .pez package holds one chart; only `{}` is written", chart.id),
        ));
    }
    let path_of = |id: Option<&str>| {
        id.and_then(|id| document.resource(id))
            .map(|resource| Value::String(resource.path.clone()))
    };
    for resource in &document.resources {
        if resource.path == encoding.chart_file() || INFO_FILES.contains(&resource.path.as_str()) {
            diagnostics.push(Diagnostic::warning(
                "pez.export.reserved_path",
                format!(
                    "resource `{}` has the name of a package file; it is replaced",
                    resource.path
                ),
            ));
        }
    }
    let saved = document
        .metadata
        .extensions
        .object(FORMAT_ID)
        .cloned()
        .unwrap_or_default();

    // The order Phira writes its fields in.
    let mut info = Map::new();
    info.insert("name".into(), document.metadata.title.clone().into());
    if let Some(difficulty) = saved.get("difficulty").cloned().or_else(|| {
        info::difficulty_of(&chart.level)
            .and_then(serde_json::Number::from_f64)
            .map(Value::Number)
    }) {
        info.insert("difficulty".into(), difficulty);
    }
    info.insert("level".into(), package_level(&chart.name, &chart.level).into());
    info.insert("charter".into(), chart.designer.clone().into());
    info.insert("composer".into(), document.metadata.artist.clone().into());
    info.insert("illustrator".into(), document.metadata.illustrator.clone().into());
    info.insert("chart".into(), encoding.chart_file().into());
    info.insert("format".into(), encoding.id().into());
    if encoding == ChartEncoding::Rpe {
        let written = projected
            .chart(&chart.id)
            .ok_or_else(|| FormatError::UnknownChart(chart.id.clone()))?;
        preserve_rpe_offset(written.timing.offset, &mut info, &mut diagnostics)?;
    }
    match path_of(chart.music.as_deref()) {
        Some(path) => {
            info.insert("music".into(), path);
        }
        None => diagnostics.push(Diagnostic::warning(
            "pez.export.no_music",
            "the chart has no audio; Phira cannot play the package",
        )),
    }
    if let Some(path) = path_of(chart.illustration.as_deref()) {
        info.insert("illustration".into(), path);
    }
    if let Some(path) = path_of(Some(UNLOCK_VIDEO_ID)) {
        info.insert("unlockVideo".into(), path);
    }
    if !document.metadata.tags.is_empty() {
        info.insert("tags".into(), document.metadata.tags.clone().into());
    }
    if let Some(setting) = Some(setting)
        .filter(|setting| (setting - DEFAULT_LINE_LENGTH_SETTING).abs() > 1e-9)
        .and_then(serde_json::Number::from_f64)
    {
        info.insert(LINE_LENGTH_KEY.into(), Value::Number(setting));
    }
    // A standalone binary chart needs an explicit opt-in as soon as it becomes a Phira package.
    if !saved.contains_key(urg_format_pbc::PARTIAL_HOLD_COVER_KEY) && urg_format_pbc::has_partial_hold_cover(chart) {
        info.insert(urg_format_pbc::PARTIAL_HOLD_COVER_KEY.into(), true.into());
    }
    for (key, value) in saved {
        if key != "offset" && key != LINE_LENGTH_KEY && !info.contains_key(&key) {
            info.insert(key, value);
        }
    }
    let files = noise_file(&projected, chart, encoding, &mut diagnostics)?;
    Ok(Exported {
        info: info::to_yaml(&info)?,
        chart: exported.bytes,
        chart_id: chart.id.clone(),
        diagnostics,
        files,
    })
}

/// The file of noise areas that Phira Pro reads next to an RPE chart: the chart's file name with
/// `.blockAreaList.json` in place of `.json` (D830). Official charts hold their noise areas themselves.
pub fn noise_file_name(encoding: ChartEncoding) -> String {
    let chart = encoding.chart_file();
    let stem = chart.rsplit_once('.').map_or(chart, |(stem, _)| stem);
    format!("{stem}.{}.json", urg_urc::noise::LIST_KEY)
}

/// Writes the noise areas of the chart as it is written to the package next to an RPE chart, where Phira Pro reads
/// them, and drops the RPE writer's warning that left them out.
fn noise_file(
    projected: &Document,
    chart: &urg_urc::Chart,
    encoding: ChartEncoding,
    diagnostics: &mut Vec<Diagnostic>,
) -> Result<Vec<(String, Vec<u8>)>, FormatError> {
    let written = projected
        .chart(&chart.id)
        .ok_or_else(|| FormatError::UnknownChart(chart.id.clone()))?;
    let areas = urg_urc::noise::areas(written);
    let (ChartEncoding::Rpe, Some(field)) = (encoding, &written.lines) else {
        return Ok(Vec::new());
    };
    if areas.is_empty() {
        return Ok(Vec::new());
    }
    diagnostics.retain(|diagnostic| diagnostic.code != "rpe.export.noise_areas");
    let name = noise_file_name(encoding);
    if projected.resources.iter().any(|resource| resource.path == name) {
        diagnostics.push(Diagnostic::warning(
            "pez.export.reserved_path",
            format!("resource `{name}` has the name of a package file; it is replaced"),
        ));
    }
    let list = urg_urc::noise::official_list(
        &areas,
        field.canvas_width,
        field.canvas_height,
        written.timing.offset.to_f64(),
    );
    let mut bytes = serde_json::to_vec_pretty(&serde_json::json!({ urg_urc::noise::LIST_KEY: list }))
        .map_err(|error| FormatError::Overflow(error.to_string()))?;
    bytes.push(b'\n');
    Ok(vec![(name, bytes)])
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;

    const CHART: &str = r#"{"BPMList": [{"bpm": 120.0, "startTime": [0, 0, 1]}],
        "META": {"RPEVersion": 150, "offset": 100, "name": "Meta name", "song": "meta.ogg", "background": "meta.png"},
        "judgeLineList": [{"notes": [{"type": 1, "startTime": [1, 0, 1], "endTime": [1, 0, 1], "positionX": 0.0,
                                      "above": 1}]}]}"#;

    fn package(files: &[(&str, &[u8])]) -> Result<Imported, FormatError> {
        let files: BTreeMap<String, Vec<u8>> = files
            .iter()
            .map(|(name, bytes)| ((*name).to_owned(), bytes.to_vec()))
            .collect();
        let names: Vec<String> = files.keys().cloned().collect();
        import(&names, &mut |name| files.get(name).cloned())
    }

    fn codes(imported: &Imported) -> Vec<&str> {
        imported.output.diagnostics.iter().map(|d| d.code.as_str()).collect()
    }

    #[test]
    fn the_hit_sounds_the_notes_name_are_kept_as_resources() {
        let chart = r#"{"BPMList": [{"bpm": 120.0, "startTime": [0, 0, 1]}], "META": {"RPEVersion": 150},
            "judgeLineList": [{"notes": [
                {"type": 1, "startTime": [1, 0, 1], "endTime": [1, 0, 1], "positionX": 0.0, "above": 1,
                 "hitsound": "keys/c4.wav"},
                {"type": 4, "startTime": [2, 0, 1], "endTime": [2, 0, 1], "positionX": 0.0, "above": 1,
                 "hitsound": "tap.mp3"},
                {"type": 1, "startTime": [3, 0, 1], "endTime": [3, 0, 1], "positionX": 0.0, "above": 1,
                 "hitsound": "keys/c4.wav"},
                {"type": 1, "startTime": [4, 0, 1], "endTime": [4, 0, 1], "positionX": 0.0, "above": 1,
                 "hitsound": "gone.ogg"}]}]}"#;
        let imported = package(&[
            ("chart.json", chart.as_bytes()),
            ("info.yml", b"chart: chart.json\nmusic: meta.ogg\n"),
            ("meta.ogg", b"audio"),
            ("keys/c4.wav", b"sound"),
            // Phira plays its own Tap sound for this name, not the file.
            ("tap.mp3", b"ignored"),
        ])
        .unwrap();
        let document = &imported.output.document;
        let kept: Vec<_> = document
            .resources
            .iter()
            .filter(|resource| resource.kind == ResourceKind::Hitsound)
            .map(|resource| (resource.id.as_str(), resource.path.as_str()))
            .collect();
        assert_eq!(kept, [("hitsound_1", "keys/c4.wav")], "the IDs follow the sorted names");
        let missing: Vec<_> = imported
            .output
            .diagnostics
            .iter()
            .filter(|d| d.code == "pez.hitsound.missing_file")
            .map(|d| &d.location)
            .collect();
        assert_eq!(missing, [&Some(Location::Path("gone.ogg".into()))]);
        let notes = &document.charts[0].lines.as_ref().unwrap().lines[0].notes;
        assert_eq!(
            notes[3].hitsound.as_deref(),
            Some("gone.ogg"),
            "the note keeps the name for an export"
        );
    }

    #[test]
    fn the_images_the_lines_are_drawn_with_are_kept_as_resources() {
        let chart = r#"{"BPMList": [{"bpm": 120.0, "startTime": [0, 0, 1]}], "META": {"RPEVersion": 150},
            "judgeLineList": [{"notes": [], "Texture": "art/glow.png"}, {"notes": [], "Texture": "line.png"},
                              {"notes": [], "Texture": "art/glow.png"}, {"notes": [], "Texture": "gone.png"}]}"#;
        let imported = package(&[
            ("chart.json", chart.as_bytes()),
            ("info.yml", b"chart: chart.json\nmusic: meta.ogg\n"),
            ("meta.ogg", b"audio"),
            ("art/glow.png", b"image"),
        ])
        .unwrap();
        let document = &imported.output.document;
        let kept: Vec<_> = document
            .resources
            .iter()
            .filter(|resource| resource.kind == ResourceKind::Texture)
            .map(|resource| (resource.id.as_str(), resource.path.as_str()))
            .collect();
        assert_eq!(kept, [("texture_0", "art/glow.png")], "Phira's default line is no file");
        let missing: Vec<_> = imported
            .output
            .diagnostics
            .iter()
            .filter(|d| d.code == "pez.texture.missing_file")
            .map(|d| &d.location)
            .collect();
        assert_eq!(missing, [&Some(Location::Path("gone.png".into()))]);
        let lines = &document.charts[0].lines.as_ref().unwrap().lines;
        assert_eq!(
            lines[3].texture.as_deref(),
            Some("gone.png"),
            "the line keeps the name for an export"
        );
    }

    #[test]
    fn an_extra_file_and_the_files_it_names_are_kept_as_resources() {
        let extra = br#"{"bpm": 120, "effects": [
            {"start": [0, 0, 1], "end": [4, 0, 1], "shader": "/fx/wave.glsl"},
            {"start": [0, 0, 1], "end": [4, 0, 1], "shader": "pixel"}],
            "videos": [{"path": "clip.mp4", "time": [0, 0, 1]}]}"#;
        let imported = package(&[
            ("chart.json", CHART.as_bytes()),
            ("info.yml", b"chart: chart.json\nmusic: meta.ogg\n"),
            ("meta.ogg", b"audio"),
            ("extra.json", extra),
            ("fx/wave.glsl", b"void main() {}"),
        ])
        .unwrap();
        let document = &imported.output.document;
        let kept: Vec<_> = document
            .resources
            .iter()
            .filter(|resource| resource.id.starts_with(extra::RESOURCE_ID))
            .map(|resource| (resource.id.as_str(), resource.path.as_str(), resource.kind))
            .collect();
        assert_eq!(
            kept,
            [
                ("pez_extra", "extra.json", ResourceKind::Other),
                ("pez_extra_0", "fx/wave.glsl", ResourceKind::Other),
            ]
        );
        assert!(
            codes(&imported).contains(&"pez.extra.missing_file"),
            "the video is missing"
        );
        assert!(!codes(&imported).contains(&"pez.extra.shader_refused"));

        let refused = package(&[
            ("chart.json", CHART.as_bytes()),
            ("info.yml", b"chart: chart.json\nmusic: meta.ogg\n"),
            ("meta.ogg", b"audio"),
            ("extra.json", extra),
            ("fx/wave.glsl", b"uniform sampler2D noise;\nvoid main() {}"),
        ])
        .unwrap();
        let warning = refused
            .output
            .diagnostics
            .iter()
            .find(|d| d.code == "pez.extra.shader_refused")
            .expect("the shader reads a texture the player does not have");
        assert!(warning.message.contains("fx/wave.glsl") && warning.message.contains("`noise`"));

        let broken = package(&[
            ("chart.json", CHART.as_bytes()),
            ("info.yml", b"chart: chart.json\nmusic: meta.ogg\n"),
            ("meta.ogg", b"audio"),
            ("extra.json", b"{\"effects\": []}"),
        ])
        .unwrap();
        assert!(codes(&broken).contains(&"pez.extra.unreadable"));
        assert!(
            broken.output.document.resource(extra::RESOURCE_ID).is_some(),
            "kept for export"
        );
    }

    #[test]
    fn as_written_skips_the_saved_source_even_when_detecting_a_chart_by_extension() -> Result<(), FormatError> {
        let names = ["urg-source.json".to_owned(), "z-chart.json".to_owned()];
        let mut requests = Vec::new();
        let imported = import_with_policy(
            &names,
            &mut |name| {
                requests.push(name.to_owned());
                (name == "z-chart.json").then(|| CHART.as_bytes().to_owned())
            },
            source::SourcePolicy::AsWritten,
        )?;
        assert_eq!(requests, ["z-chart.json"]);
        assert_eq!(imported.chart_file, "z-chart.json");
        assert_eq!(imported.output.document.metadata.title, "Meta name");
        Ok(())
    }

    #[test]
    fn named_levels_keep_their_difficulty_without_rewriting_existing_labels() {
        assert_eq!(package_level("Re:Master", "14"), "Re:Master Lv.14");
        assert_eq!(package_level("Expert", "10+"), "Expert Lv.10+");
        assert_eq!(package_level("AT", "15.4"), "AT Lv.15.4");
        assert_eq!(package_level("", "14"), "14");
        assert_eq!(package_level("14", "14"), "14");
        assert_eq!(package_level("Master", "IN Lv.14"), "IN Lv.14");
        assert_eq!(package_level("Another", "SP ?"), "SP ?");
        assert_eq!(package_level("Hard", ""), "");
    }

    #[test]
    fn info_yml_overrides_the_chart_and_adds_its_offset() {
        let info = "name: Song\ncomposer: Artist\nlevel: IN Lv.13\ncharter: Me\nmusic: song.ogg\n\
                    illustration: cover.jpg\noffset: -0.05\npreviewStart: 30\ntags: [a, b]\nid: 7\n";
        let imported = package(&[
            ("info.yml", info.as_bytes()),
            ("chart.json", CHART.as_bytes()),
            ("song.ogg", b""),
            ("cover.jpg", b""),
        ])
        .unwrap();
        let document = &imported.output.document;
        assert_eq!(imported.root, "");
        assert_eq!(document.metadata.title, "Song");
        assert_eq!(document.metadata.artist, "Artist");
        assert_eq!(document.metadata.tags, ["a", "b"]);
        let chart = &document.charts[0];
        assert_eq!(chart.level, "IN Lv.13");
        assert_eq!(chart.designer, "Me");
        assert_eq!(chart.timing.offset, Rational::new(1, 20).unwrap());
        assert_eq!(document.resource("music").unwrap().path, "song.ogg");
        assert_eq!(document.resource("illustration").unwrap().path, "cover.jpg");
        assert_eq!(chart.music.as_deref(), Some("music"));
        let saved = document.metadata.extensions.object(FORMAT_ID).unwrap();
        assert_eq!(saved["previewStart"], 30);
        assert_eq!(saved["id"], 7);
        assert!(!saved.contains_key("offset") && !saved.contains_key("name"));
        assert!(codes(&imported).is_empty(), "{:?}", imported.output.diagnostics);
    }

    #[test]
    fn missing_info_falls_back_to_the_chart_and_found_files() {
        let imported = package(&[
            ("Pack/a.json", CHART.as_bytes()),
            ("Pack/meta.ogg", b""),
            ("Pack/z.png", b""),
        ])
        .unwrap();
        let document = &imported.output.document;
        assert_eq!(imported.root, "Pack/");
        assert_eq!(imported.chart_file, "a.json");
        assert_eq!(document.metadata.title, "Meta name");
        assert_eq!(document.resource("music").unwrap().path, "meta.ogg");
        // The chart names `meta.png`, which is missing, so any image is used.
        assert_eq!(document.resource("illustration").unwrap().path, "z.png");
        assert!(document.metadata.extensions.is_empty());
    }

    #[test]
    fn default_and_missing_files_are_reported() {
        let imported = package(&[("info.yml", b"name: Song\n"), ("chart.json", CHART.as_bytes())]).unwrap();
        assert_eq!(codes(&imported), ["pez.missing_resource"]);
        assert!(imported.output.document.resources.is_empty());
        assert_eq!(imported.output.document.charts[0].music, None);
        let imported = package(&[("chart.json", CHART.as_bytes())]).unwrap();
        assert_eq!(codes(&imported), ["pez.missing_music"]);
    }

    #[test]
    fn legacy_info_files_are_read() {
        let text = "#\nName: Old\nSong: song.ogg\nChart: c.json\nLevel: HD Lv.9\n";
        let imported = package(&[
            ("info.txt", text.as_bytes()),
            ("c.json", CHART.as_bytes()),
            ("song.ogg", b""),
        ])
        .unwrap();
        let document = &imported.output.document;
        assert_eq!(document.metadata.title, "Old");
        assert!(
            document.metadata.extensions.is_empty(),
            "the difficulty follows from the level"
        );
        let exported = export(document, &ExportOptions::default()).unwrap();
        assert!(String::from_utf8_lossy(&exported.info).contains("difficulty: 9.0"));
        let csv = "Chart,Music,Name\nc.json,song.ogg,From CSV\n";
        let imported = package(&[
            ("info.csv", csv.as_bytes()),
            ("c.json", CHART.as_bytes()),
            ("song.ogg", b""),
        ])
        .unwrap();
        assert_eq!(imported.output.document.metadata.title, "From CSV");
    }

    #[test]
    fn reads_pec_charts() {
        let pec = b"150\nbp 0.00 120.00\nn1 0 1.00 0 1 0\n";
        let imported = package(&[("chart.pec", pec), ("song.ogg", b"")]).unwrap();
        let chart = &imported.output.document.charts[0];
        assert_eq!(chart.lines.as_ref().unwrap().lines[0].notes.len(), 1);
        assert_eq!(chart.timing.offset, Rational::ZERO);
        assert_eq!(imported.chart_file, "chart.pec");
        let info = b"chart: c.pec\nformat: pec\noffset: 0.5\n";
        let imported = package(&[
            ("info.yml", info),
            ("c.pec", pec),
            ("song.mp3", b""),
            ("background.png", b""),
        ])
        .unwrap();
        assert_eq!(
            imported.output.document.charts[0].timing.offset,
            Rational::new(1, 2).unwrap()
        );
        let exported = export(&imported.output.document, &ExportOptions::default()).unwrap();
        assert!(String::from_utf8_lossy(&exported.info).contains("format: rpe"));
    }

    #[test]
    fn reads_official_phigros_charts() {
        let official = br#"{"formatVersion": 3, "offset": 0.25, "judgeLineList": [{"bpm": 100,
            "notesAbove": [{"type": 1, "time": 32, "positionX": 0, "speed": 1}]}]}"#;
        let imported = package(&[("info.yml", b"chart: c.json\n"), ("c.json", official)]).unwrap();
        let chart = &imported.output.document.charts[0];
        assert_eq!(chart.lines.as_ref().unwrap().lines[0].notes.len(), 1);
        assert_eq!(chart.timing.offset, Rational::new(1, 4).unwrap());
        let imported = package(&[("info.yml", b"chart: c.json\nformat: pgr\n"), ("c.json", official)]).unwrap();
        assert_eq!(
            imported.output.document.charts[0].timing.tempo.changes()[0].bpm,
            Rational::from_integer(100)
        );
    }

    #[test]
    fn reads_phira_binary_charts() {
        let pbc = include_bytes!("../../../../tests/samples/pbc/features/chart.pbc");
        for info in [&b"chart: c.pbc\nformat: pbc\n"[..], b"chart: c.pbc\n"] {
            let imported = package(&[("info.yml", info), ("c.pbc", pbc)]).unwrap();
            let chart = &imported.output.document.charts[0];
            assert_eq!(chart.lines.as_ref().unwrap().lines.len(), 3);
            assert_eq!(chart.timing.offset, Rational::new(1, 4).unwrap());
        }
        let imported = package(&[("chart.pbc", pbc)]).unwrap();
        assert_eq!(
            imported.output.document.charts[0].lines.as_ref().unwrap().lines.len(),
            3
        );
    }

    #[test]
    fn other_chart_formats_are_refused() {
        let error = package(&[("info.yml", b"format: osu\n"), ("chart.json", CHART.as_bytes())]).unwrap_err();
        assert!(error.to_string().contains("`osu` is not a chart format"), "{error}");
        let error = package(&[("info.yml", b"format: pbc\n"), ("chart.json", CHART.as_bytes())]).unwrap_err();
        assert!(error.to_string().contains("is not a valid easing"), "{error}");
        let error = package(&[
            ("info.yml", b"format: rpe\nchart: c.pec\n"),
            ("c.pec", b"0\nbp 0 120\n"),
        ])
        .unwrap_err();
        assert!(error.to_string().contains("not an RPE chart"), "{error}");
        let error = package(&[("info.yml", b"format: pec\n"), ("chart.json", CHART.as_bytes())]).unwrap_err();
        assert!(error.to_string().contains("offset"), "{error}");
        let pbc = b"\x00\x01binary";
        let error = package(&[("info.yml", b"chart: c.pbc\n"), ("c.pbc", pbc)]).unwrap_err();
        assert!(error.to_string().contains("Phira binary chart"), "{error}");
        let error = package(&[("info.yml", b"name: x\n")]).unwrap_err();
        assert!(error.to_string().contains("missing"), "{error}");
        assert!(package(&[("song.ogg", b"")]).is_err());
    }

    #[test]
    fn export_writes_info_that_reads_back_the_same() {
        let info = "name: Song\nlevel: IN Lv.13\nmusic: song.ogg\noffset: 0.5\npreviewStart: 30\n\
                    unlockVideo: unlock.mp4\nholdPartialCover: true\nnoteUniformScale: true\n";
        let imported = package(&[
            ("info.yml", info.as_bytes()),
            ("chart.json", CHART.as_bytes()),
            ("song.ogg", b""),
            ("unlock.mp4", b""),
        ])
        .unwrap();
        let document = &imported.output.document;
        assert!(has_partial_hold_cover(document, &document.charts[0]));
        assert!(has_uniform_note_scale(document));
        let exported = export(&imported.output.document, &ExportOptions::default()).unwrap();
        let yaml = String::from_utf8(exported.info.clone()).unwrap();
        assert!(yaml.starts_with("name: Song\ndifficulty: 13.0\n"), "{yaml}");
        assert!(!yaml.contains("offset"), "{yaml}");
        assert!(yaml.contains("unlockVideo: unlock.mp4"), "{yaml}");
        let again = package(&[
            ("info.yml", &exported.info),
            ("chart.json", &exported.chart),
            ("song.ogg", b""),
            ("unlock.mp4", b""),
        ])
        .unwrap();
        let (first, second) = (&imported.output.document, &again.output.document);
        assert_eq!(second.metadata, first.metadata);
        assert_eq!(second.resources, first.resources);
        assert_eq!(second.charts[0].timing, first.charts[0].timing);
        assert!(exported.diagnostics.is_empty(), "{:?}", exported.diagnostics);
    }

    #[test]
    fn repeated_exports_preserve_the_order_of_extra_package_settings() {
        let info = b"chart: chart.pec\nformat: pec\nmusic: song.ogg\nlevel: IN Lv.14\ndifficulty: 14.0\n\
                     previewStart: 0\ntags: [regular]\npreviewEnd: 1\noffset: 0.25\naspectRatio: 2\n";
        let rewrite = |info: &[u8], chart: &[u8]| {
            let imported = package(&[(INFO_FILE, info), ("chart.pec", chart), ("song.ogg", b"")]).unwrap();
            export_with_encoding(&imported.output.document, &ExportOptions::default(), ChartEncoding::Pec).unwrap()
        };
        let first = rewrite(info, b"150\nbp 0 120\nn1 0 1 0 1 0\n");
        let second = rewrite(&first.info, &first.chart);
        let yaml = std::str::from_utf8(&first.info).unwrap();
        assert_eq!(yaml, std::str::from_utf8(&second.info).unwrap());
        assert!(
            yaml.ends_with("previewStart: 0\npreviewEnd: 1\naspectRatio: 2\n"),
            "{yaml}"
        );
        assert_eq!(first.chart, second.chart);
    }

    #[test]
    fn the_information_files_line_length_scales_the_lines_and_carries_their_own_length() {
        let imported = package(&[
            ("info.yml", b"music: song.ogg\nlineLength: 3\n"),
            ("chart.json", CHART.as_bytes()),
            ("song.ogg", b""),
        ])
        .unwrap();
        let document = &imported.output.document;
        assert_eq!(line_length(document, &document.charts[0]), 2000.0);
        assert!(!has_uniform_note_scale(document));
        let exported = export(document, &ExportOptions::default()).unwrap();
        let yaml = String::from_utf8(exported.info).unwrap();
        assert!(yaml.contains("lineLength: 3"), "{yaml}");

        // Official lines are longer than RPE's; written as RPE, the information file keeps their length.
        let official = br#"{"formatVersion": 3, "offset": 0, "judgeLineList": [{"bpm": 120,
            "judgeLineMoveEvents": [], "judgeLineRotateEvents": [], "judgeLineDisappearEvents": [],
            "speedEvents": [], "notesAbove": [], "notesBelow": []}]}"#;
        let imported = package(&[
            ("info.yml", b"music: song.ogg\nchart: c.json\nformat: pgr\n"),
            ("c.json", official),
            ("song.ogg", b""),
        ])
        .unwrap();
        let document = &imported.output.document;
        assert_eq!(line_length(document, &document.charts[0]), 5175.0);
        let exported = export(document, &ExportOptions::default()).unwrap();
        let codes: Vec<_> = exported.diagnostics.iter().map(|d| d.code.as_str()).collect();
        assert!(!codes.contains(&"rpe.export.line_length"), "{codes:?}");
        assert!(String::from_utf8_lossy(&exported.info).contains("lineLength: 7.7625"));
        let again = package(&[
            ("info.yml", &exported.info),
            ("chart.json", &exported.chart),
            ("song.ogg", b""),
        ])
        .unwrap();
        let document = &again.output.document;
        assert!((line_length(document, &document.charts[0]) - 5175.0).abs() < 1e-9);
    }

    #[test]
    fn package_settings_override_binary_hold_cover_even_when_the_default_is_implicit() {
        let mut document = package(&[(CHART_FILE, CHART.as_bytes())]).unwrap().output.document;
        let mut settings = Map::new();
        settings.insert(urg_format_pbc::PARTIAL_HOLD_COVER_KEY.into(), true.into());
        document.charts[0].extensions.insert_object(
            urg_format_pbc::FORMAT_ID,
            urg_format_pbc::EXTENSION_VERSION,
            settings,
        );
        let bytes = Pbc.export(&document, &ExportOptions::default()).unwrap().bytes;
        for (field, expected) in [
            ("", false),
            ("holdPartialCover: false\n", false),
            ("holdPartialCover: true\n", true),
        ] {
            let info = format!("chart: chart.pbc\nformat: pbc\n{field}");
            let imported = package(&[(INFO_FILE, info.as_bytes()), ("chart.pbc", &bytes)]).unwrap();
            let document = &imported.output.document;
            let chart = &document.charts[0];
            assert!(
                urg_format_pbc::has_partial_hold_cover(chart),
                "the original binary setting is retained"
            );
            assert_eq!(has_partial_hold_cover(document, chart), expected, "{info}");
            let exported = export(document, &ExportOptions::default()).unwrap();
            let yaml = std::str::from_utf8(&exported.info).unwrap();
            assert!(yaml.contains(&format!("holdPartialCover: {expected}")), "{yaml}");
        }
        let inferred = package(&[("chart.pbc", &bytes)]).unwrap().output.document;
        assert!(!has_partial_hold_cover(&inferred, &inferred.charts[0]));
        let exported = export(&document, &ExportOptions::default()).unwrap();
        let info = std::str::from_utf8(&exported.info).unwrap();
        assert!(info.contains("holdPartialCover: true"), "{info}");
    }

    #[test]
    fn rpe_packages_retain_submillisecond_offsets_once_even_across_repeated_exports() {
        let input = package(&[
            (INFO_FILE, b"offset: -0.1015\nmusic: song.ogg\n"),
            (CHART_FILE, CHART.as_bytes()),
            ("song.ogg", b"music"),
        ])
        .unwrap();
        let mut document = input.output.document;
        assert_eq!(document.charts[0].timing.offset, Rational::new(-3, 2000).unwrap());
        for (micros, millis, remainder) in [
            (-1500, -1, -500),
            (-1501, -2, 499),
            (-499, 0, -499),
            (125, 0, 125),
            (500, 1, -500),
            (1001, 1, 1),
            (122_000, 122, 0),
        ] {
            let expected = Rational::new(micros, 1_000_000).unwrap();
            document.charts[0].timing.offset = expected;
            for _ in 0..3 {
                let options = ExportOptions::default();
                let exported = export(&document, &options).unwrap();
                let standalone = Rpe.export(&document, &options).unwrap();
                assert_eq!(exported.chart, standalone.bytes);
                let json: Value = serde_json::from_slice(&exported.chart).unwrap();
                assert_eq!(json["META"]["offset"].as_i64(), Some(millis));
                let info = info::parse(INFO_FILE, &exported.info, &mut Vec::new()).unwrap();
                if remainder == 0 {
                    assert!(!info.contains_key("offset"));
                } else {
                    let stored = Rational::from_f64_decimal(info["offset"].as_f64().unwrap()).unwrap();
                    assert_eq!(stored, Rational::new(remainder, 1_000_000).unwrap());
                }
                assert!(!exported.diagnostics.iter().any(|d| d.code.ends_with("offset_rounded")));
                document = package(&[
                    (INFO_FILE, &exported.info),
                    (CHART_FILE, &exported.chart),
                    ("song.ogg", b"music"),
                ])
                .unwrap()
                .output
                .document;
                assert_eq!(document.charts[0].timing.offset, expected);
            }
        }
    }

    #[test]
    fn a_remainder_smaller_than_the_readable_decimal_range_keeps_the_integer_warning() {
        let mut document = package(&[(INFO_FILE, b"format: rpe\n"), (CHART_FILE, CHART.as_bytes())])
            .unwrap()
            .output
            .document;
        let tiny = Rational::new(1, 3 * 10_i128.pow(28)).unwrap();
        assert!(Rational::from_f64_decimal(tiny.to_f64()).is_err());
        document.charts[0].timing.offset = tiny;
        let written = export(&document, &ExportOptions::default()).unwrap();
        assert!(
            written
                .diagnostics
                .iter()
                .any(|d| d.code == "rpe.export.offset_rounded")
        );
        let info = info::parse(INFO_FILE, &written.info, &mut Vec::new()).unwrap();
        assert!(!info.contains_key("offset"));
        let again = package(&[(INFO_FILE, &written.info), (CHART_FILE, &written.chart)]).unwrap();
        assert_eq!(again.output.document.charts[0].timing.offset, Rational::ZERO);
    }

    #[test]
    fn a_recurring_offset_remainder_is_reported_with_the_package_precision() {
        let mut document = package(&[(INFO_FILE, b"format: rpe\n"), (CHART_FILE, CHART.as_bytes())])
            .unwrap()
            .output
            .document;
        let offset = Rational::new(1, 3).unwrap();
        document.charts[0].timing.offset = offset;
        let written = export(&document, &ExportOptions::default()).unwrap();
        assert!(
            written
                .diagnostics
                .iter()
                .any(|d| d.code == "pez.export.offset_rounded")
        );
        assert!(
            !written
                .diagnostics
                .iter()
                .any(|d| d.code == "rpe.export.offset_rounded")
        );
        let again = package(&[(INFO_FILE, &written.info), (CHART_FILE, &written.chart)]).unwrap();
        let result = again.output.document.charts[0].timing.offset;
        assert_ne!(result, offset);
        assert!((result.to_f64() - offset.to_f64()).abs() < 1e-12);
        let stable = export(&again.output.document, &ExportOptions::default()).unwrap();
        assert_eq!(stable.info, written.info);
    }

    #[test]
    fn indexed_writers_reject_an_unreadable_line_count_only_on_the_selected_chart() {
        let mut document = Pec.import(b"150\nbp 0 120\nn1 9999 1 0 1 0\n").unwrap().document;
        // Move the only note from the last readable line to the first unreadable one.
        let lines = &mut document.charts[0].lines.as_mut().unwrap().lines;
        let mut extra = lines[0].clone();
        extra.id = urg_urc::ObjectId(10_002);
        lines.insert(0, extra);
        let mut small = Rpe.import(CHART.as_bytes()).unwrap().document.charts.remove(0);
        small.id = "small".into();
        document.charts.push(small);

        for encoding in [ChartEncoding::Pec, ChartEncoding::Pgr] {
            let result = export_with_encoding(&document, &ExportOptions::default(), encoding);
            let Err(FormatError::Overflow(message)) = result else {
                panic!("{encoding:?} must not write a chart it cannot read back");
            };
            assert!(message.contains("10001") && message.contains("10000"), "{message}");
            let options = ExportOptions {
                chart: Some("small".into()),
            };
            let output = export_with_encoding(&document, &options, encoding).unwrap();
            let back = encoding.adapter().import(&output.chart).unwrap();
            assert_eq!(back.document.charts[0].lines.as_ref().unwrap().lines[0].notes.len(), 1);
        }
    }

    #[test]
    fn a_positive_offset_cannot_settle_beat_zero_during_the_song_intro() {
        let mut document = package(&[(CHART_FILE, CHART.as_bytes())]).unwrap().output.document;
        let mut chosen = document.charts[0].clone();
        chosen.id = "chosen".into();
        chosen.ring = Some(Default::default());
        chosen.timing.offset = Rational::new(1, 2).unwrap();
        let line = &mut chosen.lines.as_mut().unwrap().lines[0];
        let mut first = line.notes[0].clone();
        first.end_beat = Rational::ZERO;
        first.beat = Rational::ZERO;
        first.id = urg_urc::ObjectId(100);
        line.notes.insert(0, first);
        document.charts.push(chosen);
        let options = ExportOptions {
            chart: Some("chosen".into()),
        };
        let before = document.clone();
        for encoding in ChartEncoding::ALL {
            let output = export_with_encoding(&document, &options, encoding).unwrap();
            let files = [
                (INFO_FILE, output.info.as_slice()),
                (encoding.chart_file(), output.chart.as_slice()),
            ];
            let restored = package(&files).unwrap().output.document;
            let chart = &restored.charts[0];
            let notes = &chart.lines.as_ref().unwrap().lines[0].notes;
            assert_eq!(notes.len(), 2);
            for (note, song_time) in notes.iter().zip([Rational::new(1, 2).unwrap(), Rational::ONE]) {
                assert!(note.beat.is_positive(), "{encoding:?}: judged as soon as Phira starts");
                assert_eq!(
                    chart.timing.audio_seconds_at(note.beat).unwrap(),
                    song_time,
                    "{encoding:?}"
                );
            }
            assert_eq!(chart.timing.offset, Rational::ZERO);
            assert!(output.diagnostics.iter().any(|d| d.code == "pez.export.lead_in"));
            let again = export_with_encoding(&restored, &ExportOptions::default(), encoding).unwrap();
            assert!(!again.diagnostics.iter().any(|d| d.code == "pez.export.lead_in"));
            assert_eq!(document, before);
        }
    }

    fn opening_hold() -> Document {
        let mut document = package(&[(CHART_FILE, CHART.as_bytes())]).unwrap().output.document;
        let chart = &mut document.charts[0];
        chart.ring = Some(Default::default());
        chart.timing.offset = Rational::new(1001, 2000).unwrap();
        let note = &mut chart.lines.as_mut().unwrap().lines[0].notes[0];
        note.beat = Rational::ZERO;
        note.end_beat = Rational::from(2);
        note.kind = urg_urc::line::LineNoteKind::Hold;
        document
    }

    #[test]
    fn lead_in_keeps_the_fractional_offset_and_every_event_on_the_song_clock() {
        use urg_core::{TempoChange, TempoMap};
        use urg_urc::line::{Event, EventLayer};

        let mut document = opening_hold();
        let chart = &mut document.charts[0];
        let mut changes = chart.timing.tempo.changes().to_vec();
        changes.push(TempoChange {
            beat: Rational::ONE,
            bpm: Rational::from(60),
        });
        chart.timing.tempo = TempoMap::new(changes).unwrap();
        let line = &mut chart.lines.as_mut().unwrap().lines[0];
        let event: Event =
            serde_json::from_str(r#"{"start":"1/2","end":2,"from":0.0,"to":1.0,"easing":{"curve":"linear"}}"#).unwrap();
        let layer = EventLayer {
            move_x: vec![event.clone()],
            move_y: vec![event.clone()],
            rotate: vec![event.clone()],
            speed: vec![event.clone()],
            alpha: vec![event.clone()],
        };
        line.layers = vec![layer.clone()];
        line.judge_layers = Some(vec![layer]);
        line.extended.incline = vec![event.clone()];
        line.extended.scale_x = vec![event.clone()];
        line.extended.scale_y = vec![event.clone()];
        line.extended.color = vec![event.clone()];
        line.extended.text = vec![event];

        let source = &document.charts[0];
        let (copy, _) = preroll::project(&document, source, ChartEncoding::Pbc).unwrap();
        let written = &copy.charts[0];
        let time = &written.timing;
        let line = &written.lines.as_ref().unwrap().lines[0];
        let offset = source.timing.offset;
        let tail = source.timing.audio_seconds_at(Rational::from(2)).unwrap();
        assert_eq!(time.offset, Rational::new(-1, 2000).unwrap());
        assert_eq!(time.audio_seconds_at(line.notes[0].beat), Ok(offset));
        assert_eq!(time.audio_seconds_at(line.notes[0].end_beat), Ok(tail));
        assert_eq!(time.tempo.changes()[0].beat, Rational::ZERO);
        let change = time.tempo.changes()[1];
        assert_eq!(
            time.audio_seconds_at(change.beat),
            source.timing.audio_seconds_at(Rational::ONE)
        );
        assert_eq!(line.events().count(), 15);
        for event in line.events() {
            assert_eq!(
                time.audio_seconds_at(event.start),
                source.timing.audio_seconds_at(Rational::new(1, 2).unwrap())
            );
            assert_eq!(time.audio_seconds_at(event.end), Ok(tail));
        }
    }

    #[test]
    fn a_retimed_rpe_speed_ramp_stays_flat_through_the_intro() {
        let mut document = opening_hold();
        let chart = &mut document.charts[0];
        chart.timing.offset = Rational::new(1, 2).unwrap();
        let line = &mut chart.lines.as_mut().unwrap().lines[0];
        line.layers = serde_json::from_str(
            r#"[{"speed":[{"start":0,"end":1,"from":1.0,"to":3.0,"easing":{"curve":"linear"}}]}]"#,
        )
        .unwrap();
        let output = export(&document, &ExportOptions::default()).unwrap();
        let written = package(&[(INFO_FILE, &output.info), (CHART_FILE, &output.chart)])
            .unwrap()
            .output
            .document;
        let speed = &written.charts[0].lines.as_ref().unwrap().lines[0].layers[0].speed;
        assert_eq!(speed.len(), 2);
        assert_eq!((speed[0].start, speed[0].end), (Rational::ZERO, Rational::ONE));
        assert_eq!(speed[0].from, speed[0].to);
        assert_eq!(speed[0].to, speed[1].from);
        assert_eq!((speed[1].start, speed[1].end), (Rational::ONE, Rational::from(2)));
        assert_ne!(speed[1].from, speed[1].to);
    }

    #[test]
    fn lead_in_and_package_offset_remainder_apply_once_across_multiple_exports() {
        let mut document = opening_hold();
        let original = document.charts[0].timing.clone();
        for pass in 0..2 {
            let output = export(&document, &ExportOptions::default()).unwrap();
            assert_eq!(
                output.diagnostics.iter().any(|d| d.code == "pez.export.lead_in"),
                pass == 0
            );
            assert!(!output.diagnostics.iter().any(|d| d.code.ends_with(".offset_rounded")));
            document = package(&[(INFO_FILE, &output.info), (CHART_FILE, &output.chart)])
                .unwrap()
                .output
                .document;
            let chart = &document.charts[0];
            let note = &chart.lines.as_ref().unwrap().lines[0].notes[0];
            assert_eq!(chart.timing.offset, Rational::new(-1, 2000).unwrap());
            assert_eq!(chart.timing.audio_seconds_at(note.beat), Ok(original.offset));
            assert_eq!(
                chart.timing.audio_seconds_at(note.end_beat),
                original.audio_seconds_at(Rational::from(2))
            );
        }
    }

    #[test]
    fn a_native_or_independently_timed_chart_keeps_its_beats_with_a_warning() {
        for case in ["native", "factor", "gif", "expression", "tempo"] {
            let mut document = opening_hold();
            let chart = &mut document.charts[0];
            let line = &mut chart.lines.as_mut().unwrap().lines[0];
            match case {
                "native" => chart.ring = None,
                "factor" => line.bpm_factor = 2.0,
                "gif" => line.extended.gif = Some(Vec::new()),
                "expression" => {
                    line.extended.scale_x = serde_json::from_str(
                        r#"[{"start":0,"end":1,"from":0.0,"to":1.0,"easing":{"curve":"linear","expression":"b"}}]"#,
                    )
                    .unwrap()
                }
                _ => chart
                    .extensions
                    .insert("rpe", 1, serde_json::json!({"tempo": {"1": {"label": "a"}}})),
            }
            let (checked, warning) = preroll::project(&document, &document.charts[0], ChartEncoding::Rpe).unwrap();
            assert!(matches!(checked, std::borrow::Cow::Borrowed(_)));
            assert_eq!(warning.unwrap().code, "pez.export.early_start", "{case}");
        }
    }

    #[test]
    fn fake_notes_and_offsets_without_an_intro_need_no_lead_in() {
        for (fake, offset) in [(true, 1), (false, 0), (false, -1)] {
            let mut document = opening_hold();
            let chart = &mut document.charts[0];
            chart.timing.offset = Rational::from(offset);
            chart.lines.as_mut().unwrap().lines[0].notes[0].is_fake = fake;
            let original = Rpe.export(&document, &ExportOptions::default()).unwrap();
            let output = export(&document, &ExportOptions::default()).unwrap();
            assert_eq!(output.chart, original.bytes);
            assert!(
                !output
                    .diagnostics
                    .iter()
                    .any(|d| matches!(d.code.as_str(), "pez.export.early_start" | "pez.export.lead_in"))
            );
        }
    }

    #[test]
    fn all_package_encodings_keep_one_combined_offset_and_the_displayed_line_length() {
        let imported = package(&[
            (
                "info.yml",
                b"music: song.ogg\noffset: 0.15\nlineLength: 3\npreviewStart: 12\n",
            ),
            (CHART_FILE, CHART.as_bytes()),
            ("song.ogg", b"music"),
        ])
        .unwrap();
        let document = &imported.output.document;
        let options = ExportOptions::default();
        for (encoding, expected_file) in [
            (ChartEncoding::Rpe, "chart.json"),
            (ChartEncoding::Pec, "chart.pec"),
            (ChartEncoding::Pgr, "chart.json"),
            (ChartEncoding::Pbc, "chart.pbc"),
        ] {
            let exported = export_with_encoding(document, &options, encoding).unwrap();
            assert_eq!(encoding.chart_file(), expected_file);
            assert_eq!(ChartEncoding::from_id(encoding.id()), Some(encoding));
            let info = std::str::from_utf8(&exported.info).unwrap();
            assert!(info.contains(&format!("format: {}\n", encoding.id())), "{info}");
            assert!(info.contains(&format!("chart: {expected_file}\n")), "{info}");
            assert!(info.contains("previewStart: 12"), "{info}");
            assert!(!info.contains("offset:"), "{info}");
            assert!(!exported.diagnostics.iter().any(|d| d.code.ends_with(".line_length")));
            assert!(encoding.adapter().detect(&exported.chart), "{encoding:?}");
            let again = package(&[
                (INFO_FILE, &exported.info),
                (expected_file, &exported.chart),
                ("song.ogg", b"music"),
            ])
            .unwrap();
            assert_eq!(again.chart_file, expected_file);
            let second = &again.output.document;
            let chart = &second.charts[0];
            assert_eq!(chart.timing.offset, Rational::new(1, 4).unwrap(), "{encoding:?}");
            assert_eq!(chart.lines.as_ref().unwrap().lines[0].notes.len(), 1);
            assert!((line_length(second, chart) - 2000.0).abs() < 0.001, "{encoding:?}");
            assert_eq!(second.resources, document.resources);
            let exact = encoding.adapter().export(document, &options).unwrap();
            assert_eq!(exported.chart, exact.bytes);
            assert_eq!(
                exported.diagnostics,
                exact
                    .diagnostics
                    .into_iter()
                    .filter(|d| !d.code.ends_with(".line_length"))
                    .collect::<Vec<_>>()
            );
        }
        assert_eq!(ChartEncoding::from_id("simai"), None);
        let default = export(document, &options).unwrap();
        let rpe = export_with_encoding(document, &options, ChartEncoding::Rpe).unwrap();
        assert_eq!((default.chart, default.info), (rpe.chart, rpe.info));
    }

    #[test]
    fn binary_chart_length_and_package_scale_stay_separate() {
        let mut document = package(&[(INFO_FILE, b"lineLength: 4.5\n"), (CHART_FILE, CHART.as_bytes())])
            .unwrap()
            .output
            .document;
        let encoding = ChartEncoding::Pbc;
        for length in [0.0, 5192.0] {
            document.charts[0].lines.as_mut().unwrap().line_length = length;
            let options = ExportOptions::default();
            let exported = export_with_encoding(&document, &options, encoding).unwrap();
            let again = package(&[(INFO_FILE, &exported.info), (encoding.chart_file(), &exported.chart)]).unwrap();
            let second = &again.output.document;
            assert_eq!(line_length_setting(second), Some(4.5));
            assert!((line_length(second, &second.charts[0]) - length * 0.75).abs() < 0.001);
        }
        document.charts[0].lines.as_mut().unwrap().line_length = f64::MAX;
        assert!(matches!(
            export(&document, &ExportOptions::default()),
            Err(FormatError::Overflow(_))
        ));
    }

    #[test]
    fn a_reserved_file_depends_on_the_selected_chart_format() {
        let mut document = package(&[("chart.json", CHART.as_bytes()), ("meta.ogg", b"")])
            .unwrap()
            .output
            .document;
        document.resources[0].path = "chart.pec".into();
        let options = ExportOptions::default();
        for encoding in ChartEncoding::ALL {
            let output = export_with_encoding(&document, &options, encoding).unwrap();
            assert_eq!(
                output.diagnostics.iter().any(|d| d.code == "pez.export.reserved_path"),
                encoding == ChartEncoding::Pec,
            );
        }
    }

    #[test]
    fn a_standalone_binary_charts_hold_cover_is_kept_in_the_information_file() {
        let mut document = package(&[(CHART_FILE, CHART.as_bytes())]).unwrap().output.document;
        let mut settings = Map::new();
        settings.insert(urg_format_pbc::PARTIAL_HOLD_COVER_KEY.into(), true.into());
        document.charts[0].extensions.insert_object(
            urg_format_pbc::FORMAT_ID,
            urg_format_pbc::EXTENSION_VERSION,
            settings,
        );
        for encoding in ChartEncoding::ALL {
            let output = export_with_encoding(&document, &ExportOptions::default(), encoding).unwrap();
            let info = std::str::from_utf8(&output.info).unwrap();
            assert!(info.contains("holdPartialCover: true"), "{info}");
        }
    }

    #[test]
    fn odd_values_are_kept_or_reported_and_still_read_back() {
        let info = "name: 'yes'\nlevel: 13\nchart: [1]\nformat: rpe\ntags: 5\noffset: x\n'a: b': ~\n";
        let imported = package(&[("info.yml", info.as_bytes()), ("chart.json", CHART.as_bytes())]).unwrap();
        let document = &imported.output.document;
        assert!(!has_partial_hold_cover(document, &document.charts[0]));
        assert_eq!(document.metadata.title, "yes");
        assert_eq!(document.charts[0].level, "13");
        assert_eq!(document.charts[0].timing.offset, Rational::new(1, 10).unwrap());
        let exported = export(document, &ExportOptions::default()).unwrap();
        let again = package(&[("info.yml", &exported.info), ("chart.json", &exported.chart)]).unwrap();
        assert_eq!(again.output.document.metadata.title, "yes");
        assert_eq!(again.output.document.charts[0].level, "13");
    }

    #[test]
    fn export_reports_what_a_package_cannot_hold() {
        let mut document = package(&[("chart.json", CHART.as_bytes())]).unwrap().output.document;
        let mut second = document.charts[0].clone();
        second.id = "second".into();
        document.charts.push(second);
        let exported = export(&document, &ExportOptions::default()).unwrap();
        let codes: Vec<&str> = exported.diagnostics.iter().map(|d| d.code.as_str()).collect();
        assert_eq!(codes, ["pez.export.one_chart", "pez.export.no_music"]);
        assert!(export(&Document::new(), &ExportOptions::default()).is_err());
    }

    #[test]
    fn package_roots_and_detection() {
        let names = |list: &[&str]| list.iter().map(|name| (*name).to_owned()).collect::<Vec<_>>();
        assert_eq!(root_of(&names(&["a/info.yml", "a/b/c.png"])), "a/");
        assert_eq!(root_of(&names(&["a/info.yml", "b/info.yml"])), "");
        assert_eq!(root_of(&names(&["a/info.yml", "x.png"])), "");
        assert!(is_package(&names(&["a/info.txt", "a/chart.json"])));
        assert!(!is_package(&names(&["urc.json"])));
    }

    #[test]
    fn stored_source_must_cover_the_selected_chart() {
        let stored = source::store(&Document::new(), None, &[(CHART_FILE, CHART.as_bytes())]).unwrap();
        let imported = package(&[
            (INFO_FILE, b"chart: alternate.json\n"),
            (CHART_FILE, CHART.as_bytes()),
            ("alternate.json", CHART.replace("Meta name", "New choice").as_bytes()),
            (source::SOURCE_FILE, &stored),
        ])
        .unwrap();
        assert_eq!(imported.chart_file, "alternate.json");
        assert_eq!(imported.output.document.metadata.title, "New choice");
        assert!(codes(&imported).contains(&"urc.source.outdated"));
    }

    #[test]
    fn stored_source_uses_the_chart_and_info_bytes_already_read() {
        let original = Document::new();
        let chart = "charts/hard.json";
        let info = b"chart: charts/hard.json\n";
        let stored = source::store(&original, None, &[(chart, CHART.as_bytes()), (INFO_FILE, info)]).unwrap();
        let mut files = BTreeMap::from([
            (format!("song/{INFO_FILE}"), info.to_vec()),
            (format!("song/{chart}"), CHART.as_bytes().to_vec()),
            (format!("song/{}", source::SOURCE_FILE), stored),
        ]);
        let names: Vec<_> = files.keys().cloned().collect();
        let (_, missing) = import_with_missing(
            &names,
            &mut |name| files.get(name).cloned(),
            source::SourcePolicy::AsWritten,
        )
        .unwrap();
        assert_eq!(missing.len(), 1);
        assert_eq!(missing[0].path, DEFAULT_MUSIC);
        let (imported, missing) =
            import_with_missing(&names, &mut |name| files.remove(name), source::SourcePolicy::Restore).unwrap();
        assert!(
            missing.is_empty(),
            "restored documents replace the package media declarations"
        );
        assert_eq!(codes(&imported), ["urc.source.restored"]);
        assert_eq!(imported.output.document, original);
        assert!(files.is_empty());
    }

    #[test]
    fn chart_selection_is_checked_before_calling_the_reader() {
        let names = [
            INFO_FILE.to_owned(),
            CHART_FILE.to_owned(),
            source::SOURCE_FILE.to_owned(),
        ];
        for path in ["../chart.json", "missing.json", source::SOURCE_FILE, INFO_FILE] {
            let mut requests = Vec::new();
            let result = import(&names, &mut |file| {
                requests.push(file.to_owned());
                (file == INFO_FILE).then(|| format!("chart: {path}\n").into_bytes())
            });
            assert!(result.is_err());
            assert_eq!(requests, [INFO_FILE]);
        }
    }

    #[test]
    fn stored_source_replaces_an_unchanged_chart() {
        let mut original = Document::new();
        original.metadata.title = "Original".into();
        let stored = source::store(&original, None, &[(CHART_FILE, CHART.as_bytes())]).unwrap();
        let imported = package(&[
            ("info.yml", b"chart: chart.json\n"),
            (CHART_FILE, CHART.as_bytes()),
            (source::SOURCE_FILE, &stored),
        ])
        .unwrap();
        assert_eq!(imported.output.document, original);
        assert_eq!(codes(&imported), ["urc.source.restored"]);

        let edited = format!("{CHART}\n");
        let imported = package(&[
            ("info.yml", b"chart: chart.json\n"),
            (CHART_FILE, edited.as_bytes()),
            (source::SOURCE_FILE, &stored),
        ])
        .unwrap();
        assert_eq!(imported.output.document.metadata.title, "Meta name");
        assert!(codes(&imported).contains(&"urc.source.outdated"));
    }
}
