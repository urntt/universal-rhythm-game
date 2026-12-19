//! Prepare a song's generated files and resources together, for a folder, a ZIP file or a dry run.

use std::collections::{BTreeMap, HashSet};
use std::fs::{self, File};
use std::io::{self, Seek, Write};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use urg_core::Diagnostic;
use urg_urc::{Document, package};

use crate::load::{Loaded, is_stdio, open_archive};
use crate::output::{FileTarget, FolderPlan, path_key};

/// A resource stays on disk or in its original archive until the receiving writer is ready.
enum Content {
    Generated(Vec<u8>),
    File(PathBuf),
    Archived(String),
}

pub struct Song {
    files: BTreeMap<String, Content>,
    archive: Option<package::ArchiveFiles<File>>,
}

impl Song {
    /// Resolve names once, before creating temporary output. A missing reference is a warning.
    /// A corrupt file that is present in an archive is a read error, even during a dry run.
    pub fn plan(
        loaded: &Loaded,
        document: &Document,
        generated: Vec<(String, Vec<u8>)>,
        names: &BTreeMap<String, String>,
        diagnostics: &mut Vec<Diagnostic>,
    ) -> Result<Self> {
        let mut resources = BTreeMap::new();
        for resource in &document.resources {
            if urg_urc::validate::check_relative_path(&resource.path).is_err() {
                diagnostics.push(Diagnostic::warning(
                    "cli.unsafe_resource",
                    format!("skipped resource with unsafe path `{}`", resource.path),
                ));
                continue;
            }
            let name = names.get(&resource.id).unwrap_or(&resource.path).as_str();
            if let Some(previous) = resources.insert(name, resource.path.as_str())
                && previous != resource.path
            {
                bail!(
                    "resources `{previous}` and `{}` would both be written to `{name}`",
                    resource.path
                );
            }
        }
        let chart_names = generated.iter().map(|(name, _)| name.as_str());
        package::check_entry_names(chart_names.chain(resources.keys().copied()))?;
        let mut files: BTreeMap<_, _> = generated
            .into_iter()
            .map(|(name, bytes)| (name, Content::Generated(bytes)))
            .collect();
        let archive = loaded.archive.as_deref().map(open_archive).transpose()?;
        let entries = archive
            .as_ref()
            .map(|zip| zip.names().into_iter().collect::<HashSet<_>>());
        for (name, path) in resources {
            let content = if let Some(root) = &loaded.resource_root {
                let file = root.join(path);
                if !file.try_exists()? || !file.is_file() {
                    // The loader has already reported the missing file.
                    continue;
                }
                Content::File(file)
            } else if entries.as_ref().is_some_and(|entries| entries.contains(path)) {
                Content::Archived(path.to_owned())
            } else {
                diagnostics.push(Diagnostic::warning(
                    "cli.missing_resource",
                    format!("resource `{path}` was not copied: not found"),
                ));
                continue;
            };
            files.insert(name.to_owned(), content);
        }
        Ok(Self { files, archive })
    }

    fn copy(&mut self, name: &str, writer: &mut impl Write) -> Result<()> {
        match &self.files[name] {
            Content::Generated(bytes) => writer.write_all(bytes)?,
            Content::File(path) => {
                let mut file = File::open(path).with_context(|| format!("cannot open {}", path.display()))?;
                io::copy(&mut file, writer).with_context(|| format!("cannot copy {}", path.display()))?;
            }
            Content::Archived(path) => {
                self.archive
                    .as_mut()
                    .context("missing source archive")?
                    .copy_to(path, writer)?;
            }
        }
        Ok(())
    }

    fn inspect(&mut self) -> Result<()> {
        let names: Vec<_> = self.files.keys().cloned().collect();
        for name in names {
            self.copy(&name, &mut io::sink())?;
        }
        Ok(())
    }

    /// Check the entire output tree, then stage and verify every file before replacing the first one.
    pub fn folder(mut self, loaded: &Loaded, folder: &Path, dry_run: bool) -> Result<()> {
        let mut plan = FolderPlan::new(folder)?;
        let mut inputs = HashSet::new();
        for path in &loaded.input_files {
            inputs.insert(path_key(path)?);
        }
        if let Some(root) = &loaded.resource_root {
            for resource in &loaded.document.resources {
                if urg_urc::validate::check_relative_path(&resource.path).is_ok() {
                    inputs.insert(path_key(&root.join(&resource.path))?);
                }
            }
        }
        for (name, content) in &self.files {
            let target = folder.join(name);
            let key = path_key(&target)?;
            if let Content::File(source) = content
                && key == path_key(source)?
                && target.try_exists()?
                && same_file::is_same_file(source, &target)?
            {
                // The new chart can refer to the original music in place.
                continue;
            }
            if inputs.contains(&key) {
                bail!("output {} conflicts with a source file", target.display());
            }
            if matches!(content, Content::Generated(_)) && target.try_exists()? {
                FileTarget::check(&target, loaded)?;
            }
            plan.add(name)?;
        }
        if dry_run {
            return self.inspect();
        }
        let temp = plan.stage()?;
        let staged = temp.path().join("song");
        fs::create_dir(&staged)?;
        for name in plan.names() {
            let target = staged.join(name);
            if let Some(parent) = target.parent() {
                fs::create_dir_all(parent)?;
            }
            let mut file = File::create(&target).with_context(|| format!("cannot stage {name}"))?;
            self.copy(name, &mut file)?;
            file.flush()?;
        }
        plan.publish(&staged)
    }

    /// ZIP output streams resources directly into the archive, without first extracting a second copy.
    pub fn archive(mut self, loaded: &Loaded, output: &Path, prefix: &str, dry_run: bool) -> Result<()> {
        let files: Vec<_> = self
            .files
            .keys()
            .map(|name| (format!("{prefix}{name}"), name.clone()))
            .collect();
        package::check_entry_names(files.iter().map(|(path, _)| path.as_str()))?;
        if dry_run {
            FileTarget::check(output, loaded)?;
            return self.inspect();
        }
        let mut write = |file: &mut File| -> Result<()> {
            let options = zip::write::SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Deflated)
                .unix_permissions(0o644);
            let mut zip = zip::ZipWriter::new(file);
            for (path, name) in &files {
                zip.start_file(path.as_str(), options)?;
                self.copy(name, &mut zip)?;
            }
            zip.finish()?;
            Ok(())
        };
        if is_stdio(output) {
            // The ZIP writer needs a seekable output, and stdout must not see an incomplete archive.
            let mut file = tempfile::tempfile()?;
            write(&mut file)?;
            file.rewind()?;
            let mut stdout = io::stdout().lock();
            io::copy(&mut file, &mut stdout)
                .and_then(|_| stdout.flush())
                .context("cannot write to standard output")?;
        } else {
            FileTarget::check(output, loaded)?.stage(true)?.publish_with(write)?;
        }
        Ok(())
    }
}
