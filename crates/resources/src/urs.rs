//! The `.urs` resource pack (D208), as VISION's skins and resource packs and native file formats describe it.
//!
//! A pack is a ZIP archive, or a folder with the same layout, whose `pack.json` ([`DESCRIPTION_FILE`]) is a
//! [`Description`]: who made it, under what licence, the [`Look`] of each skin [`Part`] it changes (an image or a
//! sound, its size, anchor, tint and opacity), where each [`Widget`] of the play screen goes and, optionally, an app
//! [`Theme`]. The skin editor reads a pack, edits a copy of its description and writes it back with
//! [`write_archive`]; which components it provides follows from what it describes ([`Description::pack`]), so a
//! player can apply all of it or a part.
//!
//! ```
//! use std::io::Cursor;
//! use urg_resources::conversion::Part;
//! use urg_resources::skin::Component;
//! use urg_resources::urs::{Description, Limits, Look, read_archive, write_archive};
//!
//! let mut description = Description::new("neon", "Neon");
//! description.parts.insert(Part::Tap, Look::image("notes/tap.png"));
//! let mut bytes = Cursor::new(Vec::new());
//! write_archive(&description, [("notes/tap.png", b"png".as_slice())], &mut bytes)?;
//!
//! let contents = read_archive(Cursor::new(bytes.into_inner()), Limits::default())?;
//! assert!(contents.check().is_empty());
//! assert!(contents.description.pack().provides.contains(&Component::Notes));
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::io::{Read, Seek, Write};

use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::colors::Rgb;
use crate::conversion::{MAX_FRAMES, Part};
use crate::skin::{Component, Pack};
use crate::theme::Theme;

/// The file in a pack that describes it.
pub const DESCRIPTION_FILE: &str = "pack.json";

/// The format version of `pack.json`.
pub const FORMAT_VERSION: u32 = 1;

/// The largest `pack.json` read, in bytes.
pub const MAX_DESCRIPTION_SIZE: u64 = 1 << 20;

/// The largest a part or widget may be scaled.
pub const MAX_SCALE: f64 = 8.0;

/// How much of a pack is read before it is refused, against archives built to exhaust memory.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Limits {
    /// The most files.
    pub max_files: usize,
    /// The most bytes all files together may take once unpacked.
    pub max_total_size: u64,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            max_files: 10_000,
            max_total_size: 1 << 30,
        }
    }
}

/// How one skin part looks or sounds.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Look {
    /// The image in the pack, for a part that is drawn.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image: Option<String>,
    /// The sound in the pack, for a part that is a sound.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sound: Option<String>,
    /// How many frames the image has side by side, 1 for a still image.
    #[serde(default = "one_frame")]
    pub frames: u32,
    /// How large it is drawn, 1 for the default size.
    #[serde(default = "one")]
    pub scale: f64,
    /// The point of the image placed on the note, from `[0, 0]` (top left) to `[1, 1]` (bottom right).
    #[serde(default = "middle")]
    pub anchor: [f64; 2],
    /// A color the image is multiplied by.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tint: Option<Rgb>,
    /// How opaque it is, from 0 to 1; for a sound, how loud.
    #[serde(default = "one")]
    pub opacity: f64,
}

fn one_frame() -> u32 {
    1
}

fn one() -> f64 {
    1.0
}

fn middle() -> [f64; 2] {
    [0.5, 0.5]
}

impl Look {
    /// The image at `path`, at the default size, anchored in its middle.
    pub fn image(path: &str) -> Self {
        Self {
            image: Some(path.to_owned()),
            sound: None,
            ..Self::sound("")
        }
    }

    /// The sound at `path`, at full volume.
    pub fn sound(path: &str) -> Self {
        Self {
            image: None,
            sound: Some(path.to_owned()),
            frames: 1,
            scale: 1.0,
            anchor: middle(),
            tint: None,
            opacity: 1.0,
        }
    }
}

/// Something shown on the play screen besides the notes.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Widget {
    /// The score.
    Score,
    /// The combo.
    Combo,
    /// The accuracy.
    Accuracy,
    /// How far into the song play is.
    Progress,
    /// The song's title and artist.
    Title,
    /// The difficulty and level.
    Level,
    /// The pause button.
    Pause,
}

/// A point of the screen or of a widget that placements are measured from.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Anchor {
    /// The top left corner.
    TopLeft,
    /// The middle of the top edge.
    Top,
    /// The top right corner.
    TopRight,
    /// The middle of the left edge.
    Left,
    /// The middle.
    #[default]
    Center,
    /// The middle of the right edge.
    Right,
    /// The bottom left corner.
    BottomLeft,
    /// The middle of the bottom edge.
    Bottom,
    /// The bottom right corner.
    BottomRight,
}

impl Anchor {
    /// Where it is, from `[0, 0]` (top left) to `[1, 1]` (bottom right).
    pub const fn point(self) -> [f64; 2] {
        match self {
            Self::TopLeft => [0.0, 0.0],
            Self::Top => [0.5, 0.0],
            Self::TopRight => [1.0, 0.0],
            Self::Left => [0.0, 0.5],
            Self::Center => [0.5, 0.5],
            Self::Right => [1.0, 0.5],
            Self::BottomLeft => [0.0, 1.0],
            Self::Bottom => [0.5, 1.0],
            Self::BottomRight => [1.0, 1.0],
        }
    }
}

/// Where a widget goes on the play screen, so that the layout fits any screen shape.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Placement {
    /// The point of the screen, and of the widget, it is placed at.
    #[serde(default)]
    pub anchor: Anchor,
    /// How far it is moved from there, as shares of the screen's shorter side, right and down; from -1 to 1.
    #[serde(default)]
    pub offset: [f64; 2],
    /// How large it is drawn, 1 for the default size.
    #[serde(default = "one")]
    pub scale: f64,
    /// Whether it is shown.
    #[serde(default = "shown")]
    pub is_shown: bool,
}

fn shown() -> bool {
    true
}

impl Placement {
    /// The widget at `anchor`, not moved, at the default size.
    pub const fn at(anchor: Anchor) -> Self {
        Self {
            anchor,
            offset: [0.0, 0.0],
            scale: 1.0,
            is_shown: true,
        }
    }

    /// Where its anchor point lands on a screen `width` by `height`, in the same unit.
    pub fn position(&self, width: f64, height: f64) -> [f64; 2] {
        let [x, y] = self.anchor.point();
        let unit = width.min(height);
        [x * width + self.offset[0] * unit, y * height + self.offset[1] * unit]
    }
}

/// What `pack.json` holds.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Description {
    /// The format version, [`FORMAT_VERSION`].
    #[serde(default = "format_version")]
    pub format: u32,
    /// A name that stays the same across versions.
    pub id: String,
    /// The name to show.
    pub name: String,
    /// Who made it.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub author: String,
    /// Its own version, as its maker numbers it.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub version: String,
    /// Its licence, as an SPDX expression or the maker's words.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub license: Option<String>,
    /// Where it came from and what was changed, for a pack made from another.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub based_on: String,
    /// The parts it changes.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    #[cfg_attr(feature = "schema", schemars(schema_with = "keyed_map::<Part, Look>"))]
    pub parts: BTreeMap<Part, Look>,
    /// Where the play screen's widgets go.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    #[cfg_attr(feature = "schema", schemars(schema_with = "keyed_map::<Widget, Placement>"))]
    pub hud: BTreeMap<Widget, Placement>,
    /// The app theme it brings.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub theme: Option<Theme>,
}

/// The schema of a map whose keys are only the names `K` allows, which schemars does not say by itself.
#[cfg(feature = "schema")]
fn keyed_map<K: schemars::JsonSchema, V: schemars::JsonSchema>(
    generator: &mut schemars::SchemaGenerator,
) -> schemars::Schema {
    schemars::json_schema!({
        "type": "object",
        "propertyNames": generator.subschema_for::<K>(),
        "additionalProperties": generator.subschema_for::<V>()
    })
}

fn format_version() -> u32 {
    FORMAT_VERSION
}

impl Description {
    /// A pack that changes nothing yet.
    pub fn new(id: &str, name: &str) -> Self {
        Self {
            format: FORMAT_VERSION,
            id: id.to_owned(),
            name: name.to_owned(),
            author: String::new(),
            version: String::new(),
            license: None,
            based_on: String::new(),
            parts: BTreeMap::new(),
            hud: BTreeMap::new(),
            theme: None,
        }
    }

    /// The components it provides, for skin presets: those of its parts, the HUD when it places a widget and the
    /// theme when it has one.
    pub fn pack(&self) -> Pack {
        let parts = self.parts.keys().map(|part| part.component());
        let hud = (!self.hud.is_empty()).then_some(Component::Hud);
        let theme = self.theme.is_some().then_some(Component::Theme);
        Pack::new(parts.chain(hud).chain(theme))
    }

    /// A copy to edit, under a new ID and name, that keeps who made the original and its licence and says where it
    /// came from, as VISION asks when a skin is imported and edited.
    pub fn copy_as(&self, id: &str, name: &str) -> Self {
        let mut copy = self.clone();
        copy.id = id.to_owned();
        copy.name = name.to_owned();
        copy.version = String::new();
        let origin = if self.version.is_empty() {
            format!("{} ({})", self.name, self.id)
        } else {
            format!("{} {} ({})", self.name, self.version, self.id)
        };
        copy.based_on = if self.based_on.is_empty() {
            origin
        } else {
            format!("{origin}, based on {}", self.based_on)
        };
        copy
    }
}

/// What a pack holds, read without unpacking it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Contents {
    /// Its `pack.json`.
    pub description: Description,
    /// Every file, sorted, with `/` between folders; `pack.json` included.
    pub files: BTreeSet<String>,
    /// Files left out because their path leaves the pack.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub skipped: Vec<String>,
}

/// Something wrong with a pack.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Error)]
#[serde(rename_all = "snake_case", tag = "kind")]
pub enum Problem {
    /// It is newer than this reads.
    #[error("pack format {format} is newer than this version reads")]
    Format {
        /// Its format version.
        format: u32,
    },
    /// The ID or the name is empty.
    #[error("the pack has no ID or no name")]
    Name,
    /// A part's image or sound is not in the pack.
    #[error("{path} is not in the pack")]
    MissingFile {
        /// The path.
        path: String,
    },
    /// A sound part has an image, a drawn part has a sound, or a part has neither.
    #[error("part `{}` needs an image if it is drawn, or a sound if it is a sound, and not both", key(.part))]
    WrongKind {
        /// The part.
        part: Part,
    },
    /// A part's frames, scale, anchor or opacity is out of range.
    #[error("part `{}` has frames, a scale, an anchor or an opacity out of range", key(.part))]
    Look {
        /// The part.
        part: Part,
    },
    /// A widget's offset or scale is out of range.
    #[error("widget `{}` has an offset or a scale out of range", key(.widget))]
    Placement {
        /// The widget.
        widget: Widget,
    },
    /// The theme has settings out of range.
    #[error("the theme has settings out of range")]
    Theme,
    /// A file was left out because its path leaves the pack.
    #[error("{path} was left out because its path leaves the pack")]
    Skipped {
        /// Its path.
        path: String,
    },
}

/// The name `pack.json` gives a part or a widget.
fn key<T: Serialize>(value: &T) -> String {
    serde_json::to_value(value)
        .ok()
        .and_then(|value| value.as_str().map(str::to_owned))
        .unwrap_or_default()
}

/// Errors from reading or writing a pack.
#[derive(Debug, Error)]
pub enum PackError {
    /// The archive could not be read or written.
    #[error("cannot read the resource pack: {0}")]
    Zip(#[from] zip::result::ZipError),
    /// A file could not be read or written.
    #[error("cannot read the resource pack: {0}")]
    Io(#[from] std::io::Error),
    /// There is no `pack.json`.
    #[error("the resource pack has no pack.json")]
    NoDescription,
    /// `pack.json` is larger than [`MAX_DESCRIPTION_SIZE`].
    #[error("pack.json is larger than {MAX_DESCRIPTION_SIZE} bytes")]
    DescriptionSize,
    /// `pack.json` is not a description.
    #[error("invalid pack.json: {0}")]
    Description(#[from] serde_json::Error),
    /// The pack has more files or bytes than [`Limits`] allow.
    #[error("the resource pack is larger than allowed")]
    TooLarge,
    /// Two files would be the same file when the pack is extracted, or one would be a folder of the other; names
    /// that differ only in letter case count as the same (D379).
    #[error("`{0}` and `{1}` would be the same file in the resource pack")]
    ClashingFiles(String, String),
    /// A file to write has a path that is empty, leaves the pack or is `pack.json`.
    #[error("cannot put {0:?} in a resource pack")]
    Path(String),
}

/// Reads a `.urs` pack without unpacking it.
///
/// # Errors
///
/// [`PackError`] when the archive cannot be read, is larger than `limits` allow, or its `pack.json` is missing, too
/// large or not a description.
pub fn read_archive<R: Read + Seek>(reader: R, limits: Limits) -> Result<Contents, PackError> {
    let mut archive = zip::ZipArchive::new(reader)?;
    if archive.len() > limits.max_files {
        return Err(PackError::TooLarge);
    }
    let mut files = BTreeSet::new();
    let mut skipped = Vec::new();
    let mut names: Vec<String> = Vec::new();
    let mut total: u64 = 0;
    let mut description = None;
    for index in 0..archive.len() {
        let mut file = archive.by_index(index)?;
        if file.is_dir() || file.name().ends_with('\\') {
            continue;
        }
        total = total.saturating_add(file.size());
        if total > limits.max_total_size {
            return Err(PackError::TooLarge);
        }
        let Some(path) = std::str::from_utf8(file.name_raw()).ok().and_then(archive_name) else {
            skipped.push(file.name().to_owned());
            continue;
        };
        names.push(path.clone());
        if path == DESCRIPTION_FILE {
            let mut bytes = Vec::new();
            (&mut file).take(MAX_DESCRIPTION_SIZE + 1).read_to_end(&mut bytes)?;
            if bytes.len() as u64 > MAX_DESCRIPTION_SIZE {
                return Err(PackError::DescriptionSize);
            }
            description = Some(serde_json::from_slice(&bytes)?);
        }
        files.insert(path);
    }
    if let Some((first, second)) = clash(names.iter().map(String::as_str)) {
        return Err(PackError::ClashingFiles(first, second));
    }
    Ok(Contents {
        description: description.ok_or(PackError::NoDescription)?,
        files,
        skipped,
    })
}

/// The name of an archive entry with `/` between folders, or `None` when it is empty, absolute, or has an empty,
/// `.` or `..` part. Callers pass the entry's bytes read as UTF-8 whether or not the archive marks them as UTF-8, as
/// most tools write them, where the zip library would read an unmarked name as code page 437; a name that is not
/// UTF-8 is skipped rather than guessed (D383). Windows tools may write `\` between folders, which reads as `/` on
/// every system, as it does in chart packages (D372, D379).
fn archive_name(raw: &str) -> Option<String> {
    let name = raw.replace('\\', "/");
    let is_absolute = name.starts_with('/') || name.as_bytes().get(1) == Some(&b':');
    let is_bad_part = name
        .split('/')
        .any(|part| part.is_empty() || part == "." || part == "..");
    (!is_absolute && !is_bad_part).then_some(name)
}

/// The first two names that would be the same file when the archive is extracted, or one of which would be a folder
/// of the other, compared without letter case as Windows and macOS do (D377, D379).
fn clash<'a>(names: impl IntoIterator<Item = &'a str>) -> Option<(String, String)> {
    let mut files: HashMap<String, &str> = HashMap::new();
    let mut folders: HashMap<String, &str> = HashMap::new();
    for name in names {
        let folded = name.to_lowercase();
        let mut end = 0;
        while let Some(slash) = folded[end..].find('/') {
            end += slash;
            if let Some(file) = files.get(&folded[..end]) {
                return Some(((*file).to_owned(), name.to_owned()));
            }
            folders.entry(folded[..end].to_owned()).or_insert(name);
            end += 1;
        }
        if let Some(other) = files.get(&folded).or_else(|| folders.get(&folded)) {
            return Some(((*other).to_owned(), name.to_owned()));
        }
        files.insert(folded, name);
    }
    None
}

/// Writes a pack: `pack.json` first, then `files` as `(path, bytes)` with `/` between folders.
///
/// # Errors
///
/// [`PackError::Path`] for a file whose path is empty, leaves the pack or is `pack.json`, and other [`PackError`]s
/// when writing fails.
pub fn write_archive<W, N, B>(
    description: &Description,
    files: impl IntoIterator<Item = (N, B)>,
    writer: W,
) -> Result<(), PackError>
where
    W: Write + Seek,
    N: AsRef<str>,
    B: AsRef<[u8]>,
{
    let options = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    let mut zip = zip::ZipWriter::new(writer);
    zip.start_file(DESCRIPTION_FILE, options)?;
    zip.write_all(&serde_json::to_vec_pretty(description)?)?;
    for (name, bytes) in files {
        let name = name.as_ref();
        let is_bad = name == DESCRIPTION_FILE
            || name.is_empty()
            || name.starts_with('/')
            || name.contains('\\')
            || name
                .split('/')
                .any(|part| part.is_empty() || part == "." || part == "..");
        if is_bad {
            return Err(PackError::Path(name.to_owned()));
        }
        zip.start_file(name, options)?;
        zip.write_all(bytes.as_ref())?;
    }
    zip.finish()?;
    Ok(())
}

impl Contents {
    /// Everything wrong with the pack, in the order of its description and then the skipped files; none for one
    /// that can be installed and edited.
    pub fn check(&self) -> Vec<Problem> {
        let description = &self.description;
        let mut problems = Vec::new();
        if description.format > FORMAT_VERSION {
            problems.push(Problem::Format {
                format: description.format,
            });
        }
        if description.id.trim().is_empty() || description.name.trim().is_empty() {
            problems.push(Problem::Name);
        }
        for (&part, look) in &description.parts {
            for path in look.image.iter().chain(&look.sound) {
                if !self.files.contains(path) {
                    problems.push(Problem::MissingFile { path: path.clone() });
                }
            }
            let fits = if part.is_sound() {
                look.image.is_none() && look.sound.is_some()
            } else {
                look.sound.is_none() && look.image.is_some()
            };
            if !fits {
                problems.push(Problem::WrongKind { part });
            }
            let is_share = |value: f64| (0.0..=1.0).contains(&value);
            let in_range = (1..=MAX_FRAMES).contains(&look.frames)
                && look.scale > 0.0
                && look.scale <= MAX_SCALE
                && look.anchor.iter().all(|&value| is_share(value))
                && is_share(look.opacity);
            if !in_range {
                problems.push(Problem::Look { part });
            }
        }
        for (&widget, placement) in &description.hud {
            let in_range = placement.offset.iter().all(|value| (-1.0..=1.0).contains(value))
                && placement.scale > 0.0
                && placement.scale <= MAX_SCALE;
            if !in_range {
                problems.push(Problem::Placement { widget });
            }
        }
        if description
            .theme
            .as_ref()
            .is_some_and(|theme| !theme.check().is_empty())
        {
            problems.push(Problem::Theme);
        }
        problems.extend(self.skipped.iter().map(|path| Problem::Skipped { path: path.clone() }));
        problems
    }
}

#[cfg(test)]
mod tests;
