//! The same path checks apply to metadata-only inspection and loading selected play assets.

use std::collections::BTreeMap;
use std::io::{Read, Seek};

use crate::urs::{Limits, PackError};

#[derive(Default)]
pub(crate) struct Index {
    pub(crate) files: BTreeMap<String, usize>,
    pub(crate) skipped: Vec<String>,
    total: u64,
}

impl Index {
    pub(crate) fn add(
        &mut self,
        limits: Limits,
        index: usize,
        name: &str,
        size: u64,
        is_regular: bool,
    ) -> Result<(), PackError> {
        if index >= limits.max_files || size > limits.max_total_size - self.total {
            return Err(PackError::TooLarge);
        }
        self.total += size;
        let path = if is_regular {
            urg_archive::read_name(name).ok()
        } else {
            None
        };
        let Some(path) = path else {
            self.skipped.push(name.to_owned());
            return Ok(());
        };
        if self.files.contains_key(path.as_ref()) {
            return Err(PackError::ClashingFiles(path.to_string(), path.into_owned()));
        }
        self.files.insert(path.into_owned(), index);
        Ok(())
    }

    pub(crate) fn check(&self) -> Result<(), PackError> {
        if let Some((first, second)) = urg_archive::first_conflict(self.files.keys().map(String::as_str)) {
            return Err(PackError::ClashingFiles(first.to_owned(), second.to_owned()));
        }
        Ok(())
    }
}

pub(crate) fn open<R: Read + Seek>(reader: R, limits: Limits) -> Result<(Index, zip::ZipArchive<R>), PackError> {
    let mut archive = zip::ZipArchive::new(reader)?;
    if archive.len() > limits.max_files {
        return Err(PackError::TooLarge);
    }
    let mut entries = Index::default();
    for index in 0..archive.len() {
        let file = archive.by_index(index)?;
        if file.is_dir() || file.name().ends_with('\\') {
            continue;
        }
        // Read unmarked UTF-8 as written. Do not guess a legacy encoding for a packaged asset (D383).
        let raw = std::str::from_utf8(file.name_raw()).ok();
        entries.add(
            limits,
            index,
            raw.unwrap_or(file.name()),
            file.size(),
            raw.is_some() && !file.is_symlink(),
        )?;
    }
    entries.check()?;
    Ok((entries, archive))
}

pub(crate) fn bytes<R: Read + Seek>(
    archive: &mut zip::ZipArchive<R>,
    index: usize,
    limit: u64,
) -> Result<Vec<u8>, PackError> {
    let file = archive.by_index(index)?;
    if file.size() > limit {
        return Err(PackError::TooLarge);
    }
    // Check the actual byte count as well as the untrusted length in the central directory.
    let mut bytes = Vec::new();
    file.take(limit.saturating_add(1)).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > limit {
        return Err(PackError::TooLarge);
    }
    Ok(bytes)
}
