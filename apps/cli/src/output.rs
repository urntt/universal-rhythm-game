//! Plan report and chart destinations before changing the filesystem.

use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::hash::BuildHasher;
use std::io::{ErrorKind, Write};
use std::path::{Component, Path, PathBuf};

use anyhow::{Context, Result, bail};
use tempfile::NamedTempFile;
use urg_urc::Document;

use crate::load::{Destination, Format, Loaded, is_stdio};

/// Resolve existing ancestors, including symlinks, even when an output does not exist yet.
/// Use the common case-insensitive spelling on Windows and macOS for names being planned.
pub fn path_key(path: &Path) -> Result<PathBuf> {
    let absolute = std::path::absolute(path)?;
    for ancestor in absolute.ancestors() {
        let mut key = match fs::canonicalize(ancestor) {
            Ok(key) => key,
            Err(error) if matches!(error.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory) => continue,
            Err(error) => return Err(error).with_context(|| format!("cannot resolve {}", path.display())),
        };
        for part in absolute.strip_prefix(ancestor)?.components() {
            match part {
                Component::ParentDir => {
                    key.pop();
                }
                Component::Normal(name) => key.push(name),
                _ => {}
            }
        }
        if cfg!(any(windows, target_os = "macos"))
            && let Some(name) = key.to_str()
        {
            return Ok(PathBuf::from(name.to_lowercase()));
        }
        return Ok(key);
    }
    bail!("cannot resolve {}", path.display())
}

/// Also count dangling symlinks as occupied when choosing names for a batch.
pub fn entry_exists(path: &Path) -> Result<bool> {
    match fs::symlink_metadata(path) {
        Ok(_) => Ok(true),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error).with_context(|| format!("cannot inspect {}", path.display())),
    }
}

/// Names a write must leave untouched. Keep paths rather than open handles for large libraries.
#[derive(Default)]
pub struct SourceFiles {
    names: BTreeMap<PathBuf, PathBuf>,
    by_identity: HashMap<u64, Vec<PathBuf>>,
}

impl SourceFiles {
    pub fn for_chart(loaded: &Loaded) -> Result<Self> {
        let mut files = Self::default();
        files.include(loaded)?;
        Ok(files)
    }

    pub fn include(&mut self, loaded: &Loaded) -> Result<()> {
        for file in &loaded.input_files {
            self.add(file)?;
        }
        if let Some(root) = &loaded.resource_root {
            for resource in &loaded.document.resources {
                if urg_urc::validate::check_relative_path(&resource.path).is_ok() {
                    self.add(&root.join(&resource.path))?;
                }
            }
        }
        Ok(())
    }

    pub fn add(&mut self, path: &Path) -> Result<()> {
        let key = path_key(path)?;
        if self.names.contains_key(&key) {
            return Ok(());
        }
        match fs::metadata(path) {
            Ok(metadata) if metadata.is_file() => {
                let id = self.identity(path, &metadata)?;
                self.by_identity.entry(id).or_default().push(path.to_owned());
            }
            Ok(_) => {}
            Err(error) if matches!(error.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory) => {}
            Err(error) => return Err(error).with_context(|| format!("cannot inspect input {}", path.display())),
        }
        // Missing references also matter: creating such a file could change a later conversion.
        self.names.insert(key, path.to_owned());
        Ok(())
    }

    // Index file identities, not file lengths. Many exports have exactly the same size. Never rely on
    // a hash for equality: verify every matching candidate with same-file before rejecting an output.
    #[cfg(unix)]
    fn identity(&self, _path: &Path, metadata: &fs::Metadata) -> Result<u64> {
        use std::os::unix::fs::MetadataExt;

        Ok(self.by_identity.hasher().hash_one((metadata.dev(), metadata.ino())))
    }

    #[cfg(not(unix))]
    fn identity(&self, path: &Path, _metadata: &fs::Metadata) -> Result<u64> {
        let handle =
            same_file::Handle::from_path(path).with_context(|| format!("cannot identify {}", path.display()))?;
        Ok(self.by_identity.hasher().hash_one(handle))
    }

    pub fn check(&self, target: &Path) -> Result<()> {
        self.check_key(target, &path_key(target)?)
    }

    pub fn check_key(&self, target: &Path, key: &Path) -> Result<()> {
        let conflict =
            |source: &Path| anyhow::anyhow!("output {} conflicts with input {}", target.display(), source.display());
        for ancestor in key.ancestors() {
            if let Some(source) = self.names.get(ancestor) {
                return Err(conflict(source));
            }
        }
        // Paths sort component by component. A descendant, if any, immediately follows this key.
        if let Some((next, source)) = self.names.range(key.to_owned()..).next()
            && next.starts_with(key)
        {
            return Err(conflict(source));
        }
        let metadata = match fs::metadata(target) {
            Ok(metadata) if metadata.is_file() => metadata,
            Ok(_) => return Ok(()),
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(()),
            Err(error) => return Err(error).with_context(|| format!("cannot inspect {}", target.display())),
        };
        if let Some(candidates) = self.by_identity.get(&self.identity(target, &metadata)?) {
            for source in candidates {
                if same_file::is_same_file(target, source)? {
                    return Err(conflict(source));
                }
            }
        }
        Ok(())
    }
}

/// A regular file destination. Planning never writes or truncates a file.
pub struct FileTarget<'a> {
    path: &'a Path,
    key: PathBuf,
    existed: bool,
}

impl<'a> FileTarget<'a> {
    pub fn new(path: &'a Path) -> Result<Self> {
        let existed = entry_exists(path)?;
        if existed {
            let meta = fs::symlink_metadata(path)?;
            if !meta.is_file() || meta.permissions().readonly() {
                bail!("output {} must be a writable regular file", path.display());
            }
        }
        Ok(Self {
            path,
            key: path_key(path)?,
            existed,
        })
    }

    /// Check the selected chart, its container, metadata and referenced resources.
    pub fn check(path: &'a Path, loaded: &Loaded) -> Result<Self> {
        let output = Self::new(path)?;
        SourceFiles::for_chart(loaded)?.check_key(path, &output.key)?;
        Ok(output)
    }

    pub fn report(path: &'a Path, loaded: &Loaded) -> Result<Self> {
        Self::check(path, loaded).with_context(|| format!("cannot use report path {}", path.display()))
    }

    /// Files cannot be parents of one another. Existing hard links may have unrelated path names.
    pub fn distinct(&self, file: &Path) -> Result<()> {
        let key = path_key(file)?;
        if self.key.starts_with(&key)
            || key.starts_with(&self.key)
            || (self.existed && file.try_exists()? && same_file::is_same_file(self.path, file)?)
        {
            bail!("output {} conflicts with {}", self.path.display(), file.display());
        }
        Ok(())
    }

    /// A report may live alongside a song in the exported folder. Reserve the exact names the adapters write.
    pub fn check_report_output(
        &self,
        output: &Path,
        destination: Destination,
        document: &Document,
        keep_source: bool,
    ) -> Result<()> {
        if is_stdio(output) {
            return Ok(());
        }
        if destination.writes_file(output) {
            return self.distinct(output);
        }
        let folder = if destination.to == Format::Adx {
            output.join(urg_format_adx::folder_name(&document.metadata.title))
        } else {
            output.to_owned()
        };
        self.distinct(&folder.join(destination.chart_file()))?;
        if destination.to == Format::Pez {
            self.distinct(&folder.join(urg_format_pez::INFO_FILE))?;
        }
        if keep_source && matches!(destination.to, Format::Pez | Format::Adx) {
            self.distinct(&folder.join(urg_urc::source::SOURCE_FILE))?;
        }
        let names = if matches!(destination.to, Format::Simai | Format::Adx) {
            urg_format_simai::folder::file_names(document, &mut Vec::new())
        } else {
            Default::default()
        };
        for resource in &document.resources {
            if urg_urc::validate::check_relative_path(&resource.path).is_ok() {
                self.distinct(&folder.join(names.get(&resource.id).unwrap_or(&resource.path)))?;
            }
        }
        Ok(())
    }

    /// Stage beside the destination for a same-filesystem rename. Drop removes an unpublished file.
    pub fn stage(self, overwrite: bool) -> Result<PendingFile<'a>> {
        let parent = self
            .path
            .parent()
            .filter(|dir| !dir.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        fs::create_dir_all(parent).with_context(|| format!("cannot create output folder {}", parent.display()))?;
        let file =
            NamedTempFile::new_in(parent).with_context(|| format!("cannot stage output in {}", parent.display()))?;
        Ok(PendingFile {
            path: self.path,
            file,
            replace: overwrite && self.existed,
        })
    }
}

/// A staged output, ready for its contents.
pub struct PendingFile<'a> {
    pub path: &'a Path,
    file: NamedTempFile,
    replace: bool,
}

impl PendingFile<'_> {
    pub fn publish(self, bytes: &[u8]) -> Result<()> {
        self.publish_with(|file| Ok(file.write_all(bytes)?))
    }

    pub fn publish_with(mut self, write: impl FnOnce(&mut fs::File) -> Result<()>) -> Result<()> {
        write(self.file.as_file_mut()).with_context(|| format!("cannot write {}", self.path.display()))?;
        self.file.flush()?;
        let result = if self.replace {
            self.file.persist(self.path)
        } else {
            self.file.persist_noclobber(self.path)
        };
        result.with_context(|| format!("cannot publish {}", self.path.display()))?;
        Ok(())
    }
}

/// Only the selected root may itself be an alias. Planned subdirectories must be ordinary directories.
/// Walk from the root down so an invalid or linked parent is rejected before probing anything below it.
pub fn check_parents(root: &Path, file: &Path) -> Result<()> {
    let relative = file
        .strip_prefix(root)
        .with_context(|| format!("{} is outside the output folder", file.display()))?;
    if relative.as_os_str().is_empty() || relative.components().any(|part| !matches!(part, Component::Normal(_))) {
        bail!("{} is not a path inside the output folder", file.display());
    }
    let mut folder = root.to_owned();
    for part in relative.parent().unwrap_or(Path::new("")).components() {
        folder.push(part);
        match fs::symlink_metadata(&folder) {
            Ok(meta) if meta.is_dir() && !meta.is_symlink() => {}
            Ok(_) => bail!("{} must be a directory inside the output folder", folder.display()),
            Err(error) if error.kind() == ErrorKind::NotFound => break,
            Err(error) => return Err(error).with_context(|| format!("cannot inspect {}", folder.display())),
        }
    }
    Ok(())
}

/// A folder overlay keeps existing files outside the plan and does not follow links below the selected root.
/// All names must already be portable, distinct and free of file/directory conflicts.
pub struct FolderPlan<'a> {
    root: &'a Path,
    existing: bool,
    files: Vec<(String, bool)>,
}

impl<'a> FolderPlan<'a> {
    pub fn new(root: &'a Path) -> Result<Self> {
        let existing = entry_exists(root)?;
        if existing && !fs::symlink_metadata(root)?.is_dir() {
            bail!("output folder {} is not a directory", root.display());
        }
        Ok(Self {
            root,
            existing,
            files: Vec::new(),
        })
    }

    /// Check where a file would go before any previous result has been changed.
    pub fn add(&mut self, name: &str) -> Result<()> {
        let path = self.root.join(name);
        check_parents(self.root, &path)?;
        let target = FileTarget::new(&path)?;
        self.files.push((name.to_owned(), target.existed));
        Ok(())
    }

    /// Use the destination filesystem for staging. No resource data ever needs to be copied a second time.
    pub fn stage(&self) -> Result<tempfile::TempDir> {
        let parent = if self.existing {
            self.root
        } else {
            self.root
                .parent()
                .filter(|path| !path.as_os_str().is_empty())
                .unwrap_or(Path::new("."))
        };
        fs::create_dir_all(parent).with_context(|| format!("cannot create {}", parent.display()))?;
        tempfile::tempdir_in(parent).with_context(|| format!("cannot stage files in {}", parent.display()))
    }

    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.files.iter().map(|(name, _)| name.as_str())
    }

    /// Publish only a complete, verified tree. Existing folders are overlaid file by file to preserve other data.
    pub fn publish(self, staged: &Path) -> Result<()> {
        if !self.existing {
            if entry_exists(self.root)? {
                bail!("{} appeared during export", self.root.display());
            }
            return fs::rename(staged, self.root).with_context(|| format!("cannot publish {}", self.root.display()));
        }
        for (name, replace) in self.files {
            let target = self.root.join(&name);
            if let Some(parent) = target.parent() {
                fs::create_dir_all(parent).with_context(|| format!("cannot create {}", parent.display()))?;
            }
            let file = tempfile::TempPath::try_from_path(staged.join(name))?;
            let result = if replace {
                file.persist(&target)
            } else {
                file.persist_noclobber(&target)
            };
            result.with_context(|| format!("cannot publish {}", target.display()))?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_unexpected_file_appearing_during_conversion_is_preserved() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("report.json");
        let pending = FileTarget {
            path: &path,
            key: path_key(&path)?,
            existed: false,
        }
        .stage(true)?;
        fs::write(&path, b"another writer")?;
        assert!(pending.publish(b"report").is_err());
        assert_eq!(fs::read(&path)?, b"another writer");
        assert_eq!(fs::read_dir(dir.path())?.count(), 1);
        Ok(())
    }

    #[test]
    fn dropping_a_staged_report_on_failure_keeps_the_old_report() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("report.html");
        fs::write(&path, b"previous report")?;
        let pending = FileTarget {
            path: &path,
            key: path_key(&path)?,
            existed: true,
        }
        .stage(true)?;
        drop(pending);
        assert_eq!(fs::read(&path)?, b"previous report");
        assert_eq!(fs::read_dir(dir.path())?.count(), 1);
        Ok(())
    }
}
