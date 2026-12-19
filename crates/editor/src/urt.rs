//! The `.urt` template package (D214), VISION's file for notes, animations, effects, line groups and presentation
//! sections that charters share and reuse.
//!
//! A package is a ZIP archive whose `template.json` ([`DESCRIPTION_FILE`]) is a [`Description`]: who made it, under
//! what licence, and one [`Item`], which is a presentation [`Template`] with parameters (D196), a [`NoteTemplate`]
//! built from basic interactions (D206) or a [`Clip`] of notes and judgment lines copied from a chart (D172's
//! clipboard). Textures and sounds the item uses sit beside it in the package. [`read_archive`] reads the description
//! and lists the files without unpacking the rest, refusing unsafe or oversized archives as `.urc` packages are
//! refused; [`Contents::check`] lists what is wrong; [`write_archive`] writes a package.
//!
//! ```
//! use std::io::Cursor;
//!
//! use urg_editor::clipboard::Clip;
//! use urg_editor::urt::{Description, Item, read_archive, write_archive};
//! use urg_urc::package::UnpackLimits;
//!
//! let description = Description::new("intro", "Intro", Item::Clip(Clip::default()));
//! let mut bytes = Cursor::new(Vec::new());
//! write_archive(&description, [("art/flash.png", b"png".as_slice())], &mut bytes)?;
//!
//! let contents = read_archive(Cursor::new(bytes.into_inner()), UnpackLimits::default())?;
//! assert!(contents.check().is_empty());
//! assert!(contents.files.contains("art/flash.png"));
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```

use std::collections::BTreeSet;
use std::io::{Read, Seek, Write};

use serde::{Deserialize, Serialize};
use thiserror::Error;
use urg_urc::package::{ArchiveFiles, PackageError, UnpackLimits};

use crate::clipboard::Clip;
use crate::notes::NoteTemplate;
use crate::templates::{Kind, Template, is_asset_path};

/// The file in a package that describes it.
pub const DESCRIPTION_FILE: &str = "template.json";

/// The format version of `template.json`.
pub const FORMAT_VERSION: u32 = 1;

/// The largest `template.json` read, in bytes.
pub const MAX_DESCRIPTION_SIZE: u64 = 8 << 20;

/// What a package holds.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "kind", content = "body")]
pub enum Item {
    /// A presentation template with parameters, such as a chorus's line animation.
    Presentation(Template),
    /// A new kind of note built from basic interactions.
    Note(NoteTemplate),
    /// Notes and judgment lines copied from a chart, pasted as they are.
    Clip(Clip),
}

/// What `template.json` holds.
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
    /// Where it came from and what was changed, for a template made from another.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub based_on: String,
    /// What it holds.
    pub item: Item,
}

fn format_version() -> u32 {
    FORMAT_VERSION
}

impl Description {
    /// A package of `item` with nothing else said about it yet.
    pub fn new(id: &str, name: &str, item: Item) -> Self {
        Self {
            format: FORMAT_VERSION,
            id: id.to_owned(),
            name: name.to_owned(),
            author: String::new(),
            version: String::new(),
            license: None,
            based_on: String::new(),
            item,
        }
    }

    /// The files the item names: the defaults of a presentation template's texture and sound parameters.
    pub fn files_used(&self) -> BTreeSet<String> {
        let Item::Presentation(template) = &self.item else {
            return BTreeSet::new();
        };
        template
            .params
            .iter()
            .filter_map(|param| match &param.kind {
                Kind::Texture { default } | Kind::Sound { default } if !default.is_empty() => Some(default.clone()),
                _ => None,
            })
            .collect()
    }
}

/// A package as read: its description and the files beside it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Contents {
    /// Its `template.json`.
    pub description: Description,
    /// Every file, sorted, with `/` between folders; `template.json` included.
    pub files: BTreeSet<String>,
}

/// Something wrong with a package.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Error)]
#[serde(rename_all = "snake_case", tag = "kind")]
pub enum Problem {
    /// It is newer than this reads.
    #[error("template package format {format} is newer than this version reads")]
    Format {
        /// Its format version.
        format: u32,
    },
    /// The ID or the name is empty.
    #[error("the template package has no ID or no name")]
    Name,
    /// A file the item names is not in the package, or is not a path inside it.
    #[error("{path} is not in the package")]
    MissingFile {
        /// The path.
        path: String,
    },
    /// The presentation template has a problem.
    #[error("{problem}")]
    Presentation {
        /// The problem.
        problem: crate::templates::Problem,
    },
    /// The note template has a problem.
    #[error("{problem}")]
    Note {
        /// The problem.
        problem: crate::notes::Problem,
    },
}

/// Errors from reading or writing a package.
#[derive(Debug, Error)]
pub enum UrtError {
    /// The archive is invalid, unsafe or too large.
    #[error("invalid template package: {0}")]
    Archive(#[from] PackageError),
    /// The archive could not be written.
    #[error("cannot write the template package: {0}")]
    Zip(#[from] zip::result::ZipError),
    /// A file could not be written.
    #[error("cannot write the template package: {0}")]
    Io(#[from] std::io::Error),
    /// There is no `template.json`.
    #[error("the template package has no template.json")]
    NoDescription,
    /// `template.json` is larger than [`MAX_DESCRIPTION_SIZE`].
    #[error("template.json is larger than {MAX_DESCRIPTION_SIZE} bytes")]
    DescriptionSize,
    /// `template.json` is not a description.
    #[error("invalid template.json: {0}")]
    Description(#[from] serde_json::Error),
    /// A file to write has a path that is not inside the package, or is `template.json`.
    #[error("cannot put {0:?} in a template package")]
    Path(String),
}

/// Reads a `.urt` package without unpacking it, refusing archives that are invalid, unsafe or larger than `limits`
/// as `.urc` packages are refused.
///
/// # Errors
///
/// [`UrtError`] when the archive cannot be read, or its `template.json` is missing, too large or not a description.
pub fn read_archive<R: Read + Seek>(reader: R, limits: UnpackLimits) -> Result<Contents, UrtError> {
    let mut archive = ArchiveFiles::open(reader, limits)?;
    let files: BTreeSet<String> = archive.names().into_iter().collect();
    if !files.contains(DESCRIPTION_FILE) {
        return Err(UrtError::NoDescription);
    }
    let bytes = match archive.read_limited(DESCRIPTION_FILE, MAX_DESCRIPTION_SIZE) {
        Err(PackageError::TooLarge(_)) => return Err(UrtError::DescriptionSize),
        result => result?,
    };
    Ok(Contents {
        description: serde_json::from_slice(&bytes)?,
        files,
    })
}

/// Writes a package: `template.json` first, then `files` as `(path, bytes)` with `/` between folders.
///
/// # Errors
///
/// Returns an error before writing for an oversized description, paths that collide or a path that is
/// invalid or reserved for `template.json`. Also reports any failure while writing the archive.
pub fn write_archive<W, N, B>(
    description: &Description,
    files: impl IntoIterator<Item = (N, B)>,
    writer: W,
) -> Result<(), UrtError>
where
    W: Write + Seek,
    N: AsRef<str>,
    B: AsRef<[u8]>,
{
    let files: Vec<_> = files.into_iter().collect();
    for (name, _) in &files {
        if name.as_ref() == DESCRIPTION_FILE || !is_asset_path(name.as_ref()) {
            return Err(UrtError::Path(name.as_ref().to_owned()));
        }
    }
    let names = std::iter::once(DESCRIPTION_FILE).chain(files.iter().map(|(name, _)| name.as_ref()));
    urg_urc::package::check_entry_names(names)?;
    let json = serde_json::to_vec_pretty(description)?;
    if json.len() as u64 > MAX_DESCRIPTION_SIZE {
        return Err(UrtError::DescriptionSize);
    }
    let options = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    let mut zip = zip::ZipWriter::new(writer);
    zip.start_file(DESCRIPTION_FILE, options)?;
    zip.write_all(&json)?;
    for (name, bytes) in files {
        zip.start_file(name.as_ref(), options)?;
        zip.write_all(bytes.as_ref())?;
    }
    zip.finish()?;
    Ok(())
}

impl Contents {
    /// Everything wrong with the package: its format and names, then the item's own problems, then the files it
    /// names that are missing. None for one that can be imported.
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
        match &description.item {
            Item::Presentation(template) => problems.extend(
                template
                    .check()
                    .into_iter()
                    .map(|problem| Problem::Presentation { problem }),
            ),
            Item::Note(template) => {
                problems.extend(template.check().into_iter().map(|problem| Problem::Note { problem }));
            }
            Item::Clip(_) => {}
        }
        for path in description.files_used() {
            if !is_asset_path(&path) || path == DESCRIPTION_FILE || !self.files.contains(&path) {
                problems.push(Problem::MissingFile { path });
            }
        }
        problems
    }
}

#[cfg(test)]
mod tests;
