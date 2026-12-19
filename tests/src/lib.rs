//! Shared helpers for the integration tests in this directory.

use std::io;
use std::path::{Path, PathBuf};

/// Returns the workspace root of the integration tests.
pub fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("the workspace root")
        .to_path_buf()
}

/// Collects hand-written files in stable order without following links or reading private and generated folders.
/// Root-relative exclusions match the project layout. A nested source directory named `temp` is still checked.
///
/// # Errors
///
/// Returns an I/O error if a directory or its entries cannot be read.
pub fn project_files(root: &Path, extensions: &[&str], skip_folders: &[&str]) -> io::Result<Vec<PathBuf>> {
    let excluded = ["temp", "dist", "crates/wasm/examples/worker/pkg"].map(|path| root.join(path));
    let mut files = Vec::new();
    visit(root, extensions, skip_folders, &excluded, &mut files)?;
    Ok(files)
}

fn visit(
    folder: &Path,
    extensions: &[&str],
    skip_folders: &[&str],
    excluded: &[PathBuf],
    files: &mut Vec<PathBuf>,
) -> io::Result<()> {
    let mut entries = std::fs::read_dir(folder)?.collect::<io::Result<Vec<_>>>()?;
    entries.sort_by_key(|entry| entry.file_name());
    for entry in entries {
        let path = entry.path();
        if excluded.contains(&path) {
            continue;
        }
        let kind = entry.file_type()?;
        if kind.is_dir() {
            let name = path.file_name().and_then(|name| name.to_str()).unwrap_or_default();
            if ![".git", "target", "node_modules", "corpus"].contains(&name) && !skip_folders.contains(&name) {
                visit(&path, extensions, skip_folders, excluded, files)?;
            }
        } else if kind.is_file()
            && path
                .extension()
                .and_then(|ext| ext.to_str())
                .is_some_and(|ext| extensions.contains(&ext))
        {
            files.push(path);
        }
    }
    Ok(())
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn links_cannot_reenter_the_workspace_or_expose_skipped_files() -> io::Result<()> {
        use std::os::unix::fs::symlink;

        let workspace = tempfile::tempdir()?;
        let root = workspace.path();
        std::fs::create_dir(root.join("temp"))?;
        std::fs::write(root.join("temp/example.rs"), "")?;
        symlink(root, root.join("loop"))?;
        symlink(root.join("temp"), root.join("alias"))?;
        symlink(root.join("temp/example.rs"), root.join("alias.rs"))?;
        assert!(project_files(root, &["rs"], &[])?.is_empty());
        Ok(())
    }
}
