//! Plan report and chart destinations before changing the filesystem.

use std::fs;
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

/// A report whose inputs have already been checked. Creating this value never writes files.
pub struct ReportPath<'a> {
    path: &'a Path,
    key: PathBuf,
    existed: bool,
}

impl<'a> ReportPath<'a> {
    /// Check actual source files, including a folder's selected chart and any audio or artwork it references.
    pub fn check(path: &'a Path, input: &Path, loaded: &Loaded) -> Result<Self> {
        let existed = entry_exists(path)?;
        if existed && !fs::symlink_metadata(path)?.is_file() {
            bail!("report path {} must be a regular file", path.display());
        }
        let report = Self {
            path,
            key: path_key(path)?,
            existed,
        };
        if !is_stdio(input) && !input.is_dir() {
            report.distinct(input)?;
        }
        for file in &loaded.input_files {
            report.distinct(file)?;
        }
        if let Some(root) = &loaded.resource_root {
            for resource in &loaded.document.resources {
                if urg_urc::validate::check_relative_path(&resource.path).is_ok() {
                    report.distinct(&root.join(&resource.path))?;
                }
            }
        }
        Ok(report)
    }

    /// Files cannot be parents of one another. Existing hard links may have unrelated path names.
    fn distinct(&self, file: &Path) -> Result<()> {
        let key = path_key(file)?;
        if self.key.starts_with(&key)
            || key.starts_with(&self.key)
            || (self.existed && file.try_exists()? && same_file::is_same_file(self.path, file)?)
        {
            bail!(
                "report {} conflicts with chart or resource {}",
                self.path.display(),
                file.display()
            );
        }
        Ok(())
    }

    /// A report may live alongside a song in the exported folder. Reserve the exact names the adapters write.
    pub fn check_output(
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

    /// Check the report folder is writable before saving the chart. The temporary file is dropped on error.
    pub fn stage(self, overwrite: bool) -> Result<PendingReport<'a>> {
        let parent = self
            .path
            .parent()
            .filter(|dir| !dir.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        fs::create_dir_all(parent).with_context(|| format!("cannot create report folder {}", parent.display()))?;
        let file =
            NamedTempFile::new_in(parent).with_context(|| format!("cannot stage report in {}", parent.display()))?;
        Ok(PendingReport {
            path: self.path,
            file,
            replace: overwrite && self.existed,
        })
    }
}

/// A report is published only after all conversion diagnostics are available.
pub struct PendingReport<'a> {
    pub path: &'a Path,
    file: NamedTempFile,
    replace: bool,
}

impl PendingReport<'_> {
    pub fn publish(mut self, bytes: &[u8]) -> Result<()> {
        self.file.write_all(bytes)?;
        self.file.flush()?;
        let result = if self.replace {
            self.file.persist(self.path)
        } else {
            self.file.persist_noclobber(self.path)
        };
        result.with_context(|| format!("cannot write report {}", self.path.display()))?;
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
        let pending = ReportPath {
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
        let pending = ReportPath {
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
