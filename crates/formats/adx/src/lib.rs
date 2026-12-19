//! Reading and writing AstroDX level packages (`.adx`).
//!
//! An `.adx` file is a zip archive renamed so that AstroDX installs it. It holds one or more level folders, each a
//! Simai song: `maidata.txt` with the charts, `track.mp3` or `track.ogg` with the audio, and optionally `bg.*` with
//! the cover and `pv.mp4` with a video. This crate finds the levels, reads one with [`urg_format_simai`] and
//! writes a document back as one level folder. `docs/compatibility/adx.md` lists what is supported.
//!
//! The crate does no file or archive input and output itself, so callers can read packages from a folder, a zip
//! archive or memory: [`import`] takes the list of file names and a function that reads one file, and [`export`]
//! returns the chart file and the names to give the resources inside the level folder.
//!
//! # Examples
//!
//! ```
//! use std::collections::BTreeMap;
//!
//! let files = BTreeMap::from([
//!     ("Song/maidata.txt".to_owned(), b"&title=Example\n&inote_5=(120)1,E\n".to_vec()),
//!     ("Song/track.ogg".to_owned(), Vec::new()),
//!     ("Song/bg.png".to_owned(), Vec::new()),
//! ]);
//! let names: Vec<String> = files.keys().cloned().collect();
//! let imported = urg_format_adx::import(&names, &mut |name| files.get(name).cloned(), None)?;
//! assert_eq!(imported.root, "Song/");
//! assert_eq!(imported.output.document.resources[0].path, "track.ogg");
//!
//! let exported = urg_format_adx::export(&imported.output.document, &Default::default())?;
//! assert_eq!(exported.folder, "Example");
//! assert_eq!(exported.resource_names["music"], "track.ogg");
//! # Ok::<(), urg_urc::FormatError>(())
//! ```

use std::collections::BTreeMap;
use std::path::Path;

use urg_core::{Diagnostic, Location};
use urg_format_simai::Simai;
use urg_format_simai::folder::{self, CHART_FILE};
use urg_urc::{ChartFormat, Document, ExportOptions, FormatError, ImportOutput, Resource, ResourceKind, source};

/// The format ID.
pub const FORMAT_ID: &str = "adx";

/// The audio file extensions AstroDX plays.
pub const AUDIO_EXTENSIONS: [&str; 2] = ["mp3", "ogg"];

/// The video file extension AstroDX plays.
pub const VIDEO_EXTENSION: &str = "mp4";

/// The level folder [`export`] uses when the title gives no usable name.
pub const DEFAULT_FOLDER: &str = "level";

/// The longest level folder name [`export`] makes, in characters.
const MAX_FOLDER_CHARS: usize = 100;

/// Folders that archivers add and that hold no levels.
const IGNORED_FOLDERS: [&str; 1] = ["__MACOSX/"];

/// A level read by [`import`].
#[derive(Debug, Clone)]
pub struct Imported {
    /// The document, its diagnostics and its source map. Resource paths are relative to [`Self::root`].
    pub output: ImportOutput,
    /// The level folder inside the package, such as `Song/`, or empty for the top level.
    pub root: String,
}

/// What [`export`] makes. The caller writes [`CHART_FILE`] and the resources into [`Self::folder`].
#[derive(Debug, Clone)]
pub struct Exported {
    /// The name of the level folder, made from the song title.
    pub folder: String,
    /// The contents of [`CHART_FILE`].
    pub maidata: Vec<u8>,
    /// The file name of each resource inside the level folder, by resource ID.
    pub resource_names: BTreeMap<String, String>,
    /// Problems found while writing.
    pub diagnostics: Vec<Diagnostic>,
}

/// Splits a path into its folder, with a trailing `/` or empty for the top level, and its file name.
fn split_path(name: &str) -> (&str, &str) {
    match name.rfind('/') {
        Some(at) => name.split_at(at + 1),
        None => ("", name),
    }
}

/// The level folders in a package: every folder that holds [`CHART_FILE`], in name order, with a trailing `/`, or
/// empty for the top level. The chart file is found in any ASCII case, as [`folder::chart_file`] does.
pub fn levels(names: &[String]) -> Vec<String> {
    let mut levels: Vec<String> = names
        .iter()
        .filter(|name| !IGNORED_FOLDERS.iter().any(|folder| name.starts_with(folder)))
        .filter_map(|name| {
            let (root, file) = split_path(name);
            file.eq_ignore_ascii_case(CHART_FILE).then(|| root.to_owned())
        })
        .collect();
    levels.sort();
    levels.dedup();
    levels
}

/// Whether a list of file names looks like an AstroDX package: some folder holds [`CHART_FILE`].
pub fn is_package(names: &[String]) -> bool {
    !levels(names).is_empty()
}

fn extension_of(path: &str) -> Option<String> {
    Path::new(path)
        .extension()
        .and_then(|ext| ext.to_str())
        .map(str::to_ascii_lowercase)
}

/// Whether AstroDX plays a resource: audio must be mp3 or ogg and video mp4. Other kinds always pass.
fn is_playable(resource: &Resource) -> bool {
    let ext = extension_of(&resource.path);
    match resource.kind {
        ResourceKind::Music => ext.as_deref().is_some_and(|ext| AUDIO_EXTENSIONS.contains(&ext)),
        ResourceKind::Video => ext.as_deref() == Some(VIDEO_EXTENSION),
        _ => true,
    }
}

/// How messages name a level folder: `.` stands for the top level.
fn shown(root: &str) -> &str {
    if root.is_empty() { "." } else { root }
}

/// Reads one level of an AstroDX package.
///
/// `names` lists every file in the package, with `/` between folders. `read` returns the contents of one of them,
/// or `None` when it cannot be read. `level` picks a level folder from [`levels`]; `None` reads the first and warns
/// with `adx.more_levels` when there are others. When its recorded files are unchanged, the original replaces the
/// level chart. Media are referenced by paths relative to [`Imported::root`].
///
/// # Errors
///
/// Returns an error when the package holds no level, `level` names none of them, `maidata.txt` cannot be read, or
/// the Simai reader fails.
pub fn import(
    names: &[String],
    read: &mut dyn FnMut(&str) -> Option<Vec<u8>>,
    level: Option<&str>,
) -> Result<Imported, FormatError> {
    import_with_policy(names, read, level, source::SourcePolicy::Restore)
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
    level: Option<&str>,
    policy: source::SourcePolicy,
) -> Result<Imported, FormatError> {
    let levels = levels(names);
    let root = match level {
        Some(wanted) => {
            let wanted = if wanted.is_empty() || wanted.ends_with('/') {
                wanted.to_owned()
            } else {
                format!("{wanted}/")
            };
            levels
                .iter()
                .find(|root| **root == wanted)
                .cloned()
                .ok_or_else(|| FormatError::Unreadable {
                    message: format!(
                        "the package has no level `{}`; it has {}",
                        shown(&wanted),
                        levels
                            .iter()
                            .map(|root| format!("`{}`", shown(root)))
                            .collect::<Vec<_>>()
                            .join(", ")
                    ),
                    location: None,
                })?
        }
        None => levels.first().cloned().ok_or_else(|| FormatError::Unreadable {
            message: format!("the package holds no {CHART_FILE}"),
            location: None,
        })?,
    };
    let files: Vec<&str> = names
        .iter()
        .filter_map(|name| name.strip_prefix(root.as_str()))
        .filter(|name| !name.is_empty() && !name.contains('/'))
        .collect();
    let chart = folder::chart_file(files.iter().copied()).unwrap_or(CHART_FILE);
    let chart_path = format!("{root}{chart}");
    let bytes = read(&chart_path).ok_or_else(|| FormatError::Unreadable {
        message: format!("cannot read {chart_path}"),
        location: Some(Location::Path(chart_path.clone())),
    })?;
    let mut output = Simai.import(&bytes)?;
    if level.is_none() && levels.len() > 1 {
        output.diagnostics.push(Diagnostic::warning(
            "adx.more_levels",
            format!(
                "the package holds {} levels; only `{}` is read",
                levels.len(),
                shown(&root)
            ),
        ));
    }
    let siblings: Vec<String> = files
        .iter()
        .filter(|name| **name != chart && **name != source::SOURCE_FILE)
        .map(|name| (*name).to_owned())
        .collect();
    folder::attach_resources(&mut output.document, &siblings, &mut output.diagnostics);
    for resource in &output.document.resources {
        if !is_playable(resource) {
            output.diagnostics.push(Diagnostic::warning(
                "adx.unsupported_file",
                format!("AstroDX does not play {}", resource.path),
            ));
        }
    }
    if policy == source::SourcePolicy::Restore
        && files.contains(&source::SOURCE_FILE)
        && let Some(stored) = read(&format!("{root}{}", source::SOURCE_FILE))
    {
        source::restore_import(&mut output, &stored, (chart, &bytes), None);
    }
    Ok(Imported { output, root })
}

/// Makes a level folder name from a song title: characters that file systems refuse become `_`, and leading and
/// trailing spaces and dots are dropped.
pub fn folder_name(title: &str) -> String {
    let name: String = title
        .chars()
        .map(|c| {
            if c.is_control() || matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|') {
                '_'
            } else {
                c
            }
        })
        .take(MAX_FOLDER_CHARS)
        .collect();
    let name = name.trim_matches(|c: char| c.is_whitespace() || c == '.');
    if name.is_empty() {
        DEFAULT_FOLDER.to_owned()
    } else {
        name.to_owned()
    }
}

/// Writes a document as one AstroDX level.
///
/// Every chart with a ring playfield goes into `maidata.txt`, as [`Simai::export`] writes it; `options.chart`
/// writes only that chart. The first audio, cover and video are named `track`, `bg` and `pv`, as
/// [`folder::file_names`] says. A level without audio gives `adx.export.missing_music`, and audio or video that
/// AstroDX does not play gives `adx.export.unsupported_file`; the files are written anyway.
///
/// # Errors
///
/// Returns the errors of [`Simai::export`]: no chart with a ring playfield, or an unknown chart ID.
pub fn export(document: &Document, options: &ExportOptions) -> Result<Exported, FormatError> {
    let exported = Simai.export(document, options)?;
    let mut diagnostics = exported.diagnostics;
    let resource_names = folder::file_names(document, &mut diagnostics);
    if !document
        .resources
        .iter()
        .any(|resource| resource.kind == ResourceKind::Music)
    {
        diagnostics.push(Diagnostic::warning(
            "adx.export.missing_music",
            "the document has no audio; AstroDX needs a track.mp3 or track.ogg file in the level",
        ));
    }
    for resource in &document.resources {
        if !is_playable(resource) {
            diagnostics.push(Diagnostic::warning(
                "adx.export.unsupported_file",
                format!(
                    "AstroDX plays only mp3 or ogg audio and mp4 video; {} is written as it is",
                    resource.path
                ),
            ));
        }
        if resource_names.get(&resource.id).is_some_and(|name| name == CHART_FILE) {
            diagnostics.push(Diagnostic::warning(
                "adx.export.reserved_path",
                format!("resource `{}` is named {CHART_FILE}; it is replaced", resource.id),
            ));
        }
    }
    Ok(Exported {
        folder: folder_name(&document.metadata.title),
        maidata: exported.bytes,
        resource_names,
        diagnostics,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(list: &[&str]) -> Vec<String> {
        list.iter().map(|name| (*name).to_owned()).collect()
    }

    fn files(list: &[(&str, &str)]) -> BTreeMap<String, Vec<u8>> {
        list.iter()
            .map(|(name, text)| ((*name).to_owned(), text.as_bytes().to_vec()))
            .collect()
    }

    fn import_files(list: &[(&str, &str)], level: Option<&str>) -> Result<Imported, FormatError> {
        let files = files(list);
        let names: Vec<String> = files.keys().cloned().collect();
        import(&names, &mut |name| files.get(name).cloned(), level)
    }

    fn codes(diagnostics: &[Diagnostic]) -> Vec<&str> {
        diagnostics.iter().map(|diagnostic| diagnostic.code.as_str()).collect()
    }

    const CHART: &str = "&title=Song\n&inote_5=(120)1,E\n";

    #[test]
    fn as_written_reads_the_selected_level_without_opening_its_saved_source() -> Result<(), FormatError> {
        let names = ["A/maidata.txt", "B/maidata.txt", "B/urg-source.json"].map(str::to_owned);
        let mut requests = Vec::new();
        let imported = import_with_policy(
            &names,
            &mut |name| {
                requests.push(name.to_owned());
                (name == "B/maidata.txt").then(|| CHART.as_bytes().to_owned())
            },
            Some("B"),
            source::SourcePolicy::AsWritten,
        )?;
        assert_eq!(requests, ["B/maidata.txt"]);
        assert_eq!(imported.root, "B/");
        assert!(imported.output.document.resources.is_empty());
        Ok(())
    }

    #[test]
    fn finds_level_folders() {
        assert_eq!(
            levels(&names(&[
                "b/maidata.txt",
                "a/maidata.txt",
                "maidata.txt",
                "__MACOSX/a/maidata.txt",
                "x/notmaidata.txt",
                "a/track.mp3",
            ])),
            ["", "a/", "b/"]
        );
        assert!(!is_package(&names(&["info.yml", "chart.json"])));
    }

    #[test]
    fn reads_a_level_and_its_files() {
        let imported = import_files(
            &[
                ("Song/maidata.txt", CHART),
                ("Song/track.mp3", ""),
                ("Song/bg.jpg", ""),
                ("Song/pv.mp4", ""),
                ("Song/extra/track.ogg", ""),
                ("Other.txt", ""),
            ],
            None,
        )
        .expect("reads");
        assert_eq!(imported.root, "Song/");
        assert!(imported.output.diagnostics.is_empty());
        let paths: Vec<&str> = imported
            .output
            .document
            .resources
            .iter()
            .map(|resource| resource.path.as_str())
            .collect();
        assert_eq!(paths, ["track.mp3", "bg.jpg", "pv.mp4"]);
        assert_eq!(imported.output.document.charts[0].music.as_deref(), Some("music"));
    }

    #[test]
    fn reads_a_chart_file_named_in_another_case() {
        assert_eq!(
            levels(&names(&["B/Maidata.TXT", "a/MAIDATA.txt", "c/maidata.txt.bak"])),
            ["B/", "a/"]
        );
        let imported = import_files(&[("Song/MAIDATA.TXT", CHART), ("Song/Track.MP3", "")], None).expect("reads");
        assert_eq!(imported.root, "Song/");
        assert!(
            imported.output.diagnostics.is_empty(),
            "{:?}",
            imported.output.diagnostics
        );
        assert_eq!(imported.output.document.metadata.title, "Song");
        assert_eq!(imported.output.document.resources[0].path, "Track.MP3");
    }

    #[test]
    fn picks_a_level_and_warns_about_the_others() {
        let list = [
            ("A/maidata.txt", CHART),
            ("A/track.ogg", ""),
            ("B/maidata.txt", "&title=B\n&inote_5=E\n"),
        ];
        let first = import_files(&list, None).expect("reads");
        assert_eq!(first.root, "A/");
        assert_eq!(codes(&first.output.diagnostics), ["adx.more_levels"]);
        let second = import_files(&list, Some("B")).expect("reads");
        assert_eq!(second.root, "B/");
        assert_eq!(second.output.document.metadata.title, "B");
        assert_eq!(codes(&second.output.diagnostics), ["simai.missing_music"]);
        assert!(matches!(
            import_files(&list, Some("C")),
            Err(FormatError::Unreadable { .. })
        ));
        // The top level is shown as `.`, since an empty name would read as nothing.
        let Err(FormatError::Unreadable { message, .. }) = import_files(&list, Some("")) else {
            panic!("the package has no top-level chart");
        };
        assert_eq!(message, "the package has no level `.`; it has `A/`, `B/`");
    }

    #[test]
    fn unplayable_files_are_warnings() {
        let imported =
            import_files(&[("maidata.txt", CHART), ("track.wav", ""), ("pv.webm", "")], None).expect("reads");
        assert_eq!(imported.root, "");
        assert_eq!(
            codes(&imported.output.diagnostics),
            ["adx.unsupported_file", "adx.unsupported_file"]
        );
    }

    #[test]
    fn packages_without_levels_or_charts_are_errors() {
        assert!(matches!(
            import_files(&[("info.yml", "")], None),
            Err(FormatError::Unreadable { .. })
        ));
        let names = names(&["maidata.txt"]);
        assert!(matches!(
            import(&names, &mut |_| None, None),
            Err(FormatError::Unreadable { .. })
        ));
    }

    #[test]
    fn writes_a_level_folder() {
        let imported = import_files(&[("maidata.txt", CHART), ("track.mp3", ""), ("bg.png", "")], None).expect("reads");
        let exported = export(&imported.output.document, &ExportOptions::default()).expect("writes");
        assert_eq!(exported.folder, "Song");
        assert!(exported.diagnostics.is_empty());
        assert_eq!(exported.resource_names["music"], "track.mp3");
        assert_eq!(exported.resource_names["illustration"], "bg.png");
        // The resource links come from the folder, not from maidata.txt.
        let again = Simai.import(&exported.maidata).expect("reads back");
        let original = &imported.output.document.charts[0];
        assert_eq!(again.document.charts[0].ring, original.ring);
        assert_eq!(again.document.charts[0].timing, original.timing);
    }

    #[test]
    fn writing_warns_about_missing_and_unplayable_audio() {
        let mut document = import_files(&[("maidata.txt", CHART)], None)
            .expect("reads")
            .output
            .document;
        let exported = export(&document, &ExportOptions::default()).expect("writes");
        assert_eq!(codes(&exported.diagnostics), ["adx.export.missing_music"]);

        document.resources.push(Resource {
            rights: None,
            id: "music".into(),
            kind: ResourceKind::Music,
            path: "song.flac".into(),
            extensions: Default::default(),
        });
        let exported = export(&document, &ExportOptions::default()).expect("writes");
        assert_eq!(codes(&exported.diagnostics), ["adx.export.unsupported_file"]);
        assert_eq!(exported.resource_names["music"], "track.flac");
    }

    #[test]
    fn folder_names_are_safe() {
        assert_eq!(folder_name("A/B: C?"), "A_B_ C_");
        assert_eq!(folder_name(" ..hidden. "), "hidden");
        assert_eq!(folder_name("..."), DEFAULT_FOLDER);
        assert_eq!(folder_name(&"x".repeat(300)).chars().count(), MAX_FOLDER_CHARS);
    }

    #[test]
    fn stored_source_must_cover_the_selected_level_chart() {
        let stored = source::store(&Document::new(), None, &[("other.txt", b"old")]).unwrap();
        let stored = String::from_utf8(stored).unwrap();
        let imported = import_files(
            &[
                ("Song/maidata.txt", CHART),
                ("Song/other.txt", "old"),
                ("Song/urg-source.json", &stored),
            ],
            None,
        )
        .unwrap();
        assert_eq!(imported.output.document.metadata.title, "Song");
        assert!(codes(&imported.output.diagnostics).contains(&"urc.source.outdated"));
    }

    #[test]
    fn stored_source_uses_the_level_bytes_already_read() {
        let original = Document::new();
        let stored = source::store(&original, None, &[("MAIDATA.TXT", CHART.as_bytes())]).unwrap();
        let mut files = files(&[("Song/MAIDATA.TXT", CHART)]);
        files.insert("Song/urg-source.json".into(), stored);
        let names: Vec<_> = files.keys().cloned().collect();
        let imported = import(&names, &mut |name| files.remove(name), None).unwrap();
        assert_eq!(codes(&imported.output.diagnostics), ["urc.source.restored"]);
        assert_eq!(imported.output.document, original);
        assert!(files.is_empty());
    }

    #[test]
    fn stored_source_is_no_resource() {
        let mut original = Document::new();
        original.metadata.title = "Original".into();
        let stored = source::store(&original, None, &[(CHART_FILE, b"changed later")]).unwrap();
        let stored = String::from_utf8(stored).unwrap();
        let imported = import_files(&[("Song/maidata.txt", CHART), ("Song/urg-source.json", &stored)], None).unwrap();
        assert!(imported.output.document.resources.is_empty());
        assert_eq!(imported.output.document.metadata.title, "Song");
        assert_eq!(
            codes(&imported.output.diagnostics),
            ["simai.missing_music", "urc.source.outdated"]
        );
    }
}
