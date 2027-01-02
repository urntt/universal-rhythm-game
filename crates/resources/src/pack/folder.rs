//! Assemble a portable installation from one unpacked skin, without traversing arbitrary manifest paths.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::io::{Cursor, Write};

use super::{Error, Format, Index, MAX_ASSET_SIZE, MAX_DESCRIPTION_SIZE, PLAY_LIMITS, Pack, PackError, detect};

struct Listing {
    names: BTreeMap<String, usize>,
    sizes: Vec<u64>,
    format: Format,
}

struct Entry {
    name: String,
    source: usize,
    size: u64,
}

/// Collect only play assets and credits from a folder. The same folder always produces the same
/// installation bytes across hosts, regardless of selection order, timestamps or enclosing paths.
/// Callers supply file contents by the index of an already selected regular file, never by a name
/// supplied by the pack. The first request, if needed, is for the manifest alone.
pub struct Folder {
    listing: Option<Listing>,
    pending: VecDeque<Entry>,
    archive: zip::ZipWriter<Cursor<Vec<u8>>>,
    remaining: u64,
}

fn credit(name: &str) -> bool {
    let (stem, extension) = name.rsplit_once('.').unwrap_or((name, ""));
    matches!(
        stem.to_ascii_lowercase().as_str(),
        "license" | "licence" | "copying" | "notice" | "credits"
    ) && matches!(extension.to_ascii_lowercase().as_str(), "" | "md" | "txt")
}

fn media(name: &str, audio: bool) -> bool {
    let Some((_, extension)) = name.rsplit_once('.') else {
        return false;
    };
    let suffix = extension.to_ascii_lowercase();
    if audio {
        matches!(
            suffix.as_str(),
            "ogg"
                | "opus"
                | "oga"
                | "wav"
                | "wave"
                | "flac"
                | "mp3"
                | "mp2"
                | "m4a"
                | "aac"
                | "aif"
                | "aiff"
                | "caf"
                | "mka"
                | "webm"
                | "mp4"
        )
    } else {
        matches!(suffix.as_str(), "png" | "jpg" | "jpeg" | "webp" | "gif")
    }
}

impl Folder {
    /// Inspect names and declared sizes relative to one selected directory. The display name is
    /// used only by manifestless MajdataPlay folders. Do not pass an absolute path or include links.
    ///
    /// # Errors
    ///
    /// Rejects duplicate paths, ambiguous roots, unsupported layouts and excessive sizes.
    pub fn new(label: &str, files: impl IntoIterator<Item = (String, u64)>) -> Result<Self, Error> {
        let mut index = Index::default();
        let mut sizes = Vec::new();
        for (i, (path, size)) in files.into_iter().enumerate() {
            // Unrelated project files are not part of the installed size. Check the selected
            // bytes below before asking the host to open any corresponding file.
            let regular = urg_archive::check_path(&path).is_ok();
            index.add(PLAY_LIMITS, i, &path, 0, regular)?;
            sizes.push(size);
        }
        index.check()?;
        let (root, format) = detect(&index)?;
        let names: BTreeMap<String, usize> = index
            .files
            .iter()
            .filter_map(|(key, &i)| key.strip_prefix(root).map(|path| (path.to_owned(), i)))
            .collect();
        let mut result = Self {
            listing: Some(Listing { names, sizes, format }),
            pending: VecDeque::new(),
            archive: zip::ZipWriter::new(Cursor::new(Vec::new())),
            remaining: PLAY_LIMITS.max_total_size,
        };
        if let Some(name) = format.manifest() {
            let source = *index.files.get(&format!("{root}{name}")).ok_or(Error::Unknown)?;
            let size = result.listing.as_ref().ok_or(Error::Incomplete)?.sizes[source];
            result.request(name.to_owned(), source, size, MAX_DESCRIPTION_SIZE)?;
        } else {
            let folder = if root.is_empty() {
                label
            } else {
                root.trim_end_matches('/')
            };
            if folder.contains('/') || urg_archive::check_path(folder).is_err() {
                return Err(Error::Description);
            }
            result.select(&format!("{folder}/"), &[])?;
        }
        Ok(result)
    }

    fn request(&mut self, name: String, source: usize, size: u64, limit: u64) -> Result<(), Error> {
        if name.len() > u16::MAX as usize || size > limit || size > self.remaining {
            return Err(PackError::TooLarge.into());
        }
        self.remaining -= size;
        self.pending.push_back(Entry { name, source, size });
        Ok(())
    }

    fn select(&mut self, prefix: &str, description: &[u8]) -> Result<(), Error> {
        let listing = self.listing.take().ok_or(Error::Incomplete)?;
        let names = listing.names.iter().map(|(name, &i)| (name.as_str(), i)).collect();
        let pack = Pack::describe(listing.format, &names, prefix, description)?;
        let used: BTreeSet<_> = pack
            .entries
            .values()
            .flatten()
            .filter_map(|asset| {
                let path = asset.path().ok()?;
                media(path, asset.look.sound.is_some()).then_some(path)
            })
            .collect();
        for (path, source) in listing.names {
            let limit = if used.contains(path.as_str()) {
                MAX_ASSET_SIZE
            } else if credit(&path) {
                MAX_DESCRIPTION_SIZE
            } else {
                continue;
            };
            self.request(format!("{prefix}{path}"), source, listing.sizes[source], limit)?;
        }
        Ok(())
    }

    /// The original file index needed next. No unrecognised file is requested.
    pub fn next_file(&self) -> Option<usize> {
        self.pending.front().map(|file| file.source)
    }

    /// Append the requested file. Discard this collector on error.
    ///
    /// # Errors
    ///
    /// Rejects a changed size, damaged description, oversized installation or ZIP write error.
    pub fn append(&mut self, bytes: &[u8]) -> Result<(), Error> {
        let entry = self.pending.pop_front().ok_or(Error::Incomplete)?;
        if entry.size != bytes.len() as u64 {
            return Err(Error::Incomplete);
        }
        if self.listing.is_some() {
            self.select("", bytes)?;
        }
        // Store media unchanged. A fixed date and sorted paths make the resulting digest portable.
        let options = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Stored)
            .last_modified_time(zip::DateTime::default());
        self.archive.start_file(entry.name, options).map_err(PackError::from)?;
        self.archive.write_all(bytes).map_err(PackError::from)?;
        Ok(())
    }

    /// Return a self-contained installation for the regular archive import path.
    ///
    /// # Errors
    ///
    /// Fails on missing files or if the completed archive exceeds the player's installation limit.
    pub fn finish(self) -> Result<Vec<u8>, Error> {
        if self.listing.is_some() || !self.pending.is_empty() {
            return Err(Error::Incomplete);
        }
        let data = self.archive.finish().map_err(PackError::from)?.into_inner();
        if data.len() as u64 > PLAY_LIMITS.max_total_size {
            return Err(PackError::TooLarge.into());
        }
        Ok(data)
    }
}
