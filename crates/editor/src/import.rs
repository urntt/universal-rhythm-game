//! Bringing a chart from another project, or copying a difficulty within this one (D265), as VISION's project and
//! difficulty management describes it: "可以复制已有难度来创建新难度，也可以从其他工程导入谱面".
//!
//! [`import`] plans the import as [`Edit`]s for [`Project::apply`](crate::Project::apply), so it is one undoable step:
//! a [`SetResource`](Edit::SetResource) for each resource the chart needs that the project does not have yet, then
//! an [`AddChart`](Edit::AddChart). The chart keeps its object IDs, so its notes and lines can be matched with the
//! source. It takes the ID asked for, or its own, with `-2`, `-3` and so on added when the project already uses it.
//!
//! Where the files are decides what counts as a resource the project already has, given as [`Files`]:
//!
//! - [`Files::Shared`]: the source document sits in the same folder as the project, as when copying a difficulty
//!   or importing from a copy of the project. A resource of the same kind and path is the same file, so the chart
//!   uses the project's resource, preferring the one with the same ID. A resource the project lacks is added with
//!   its path unchanged, and no file is copied.
//! - [`Files::Separate`]: the source has a folder of its own. A path in it may name another file in the project, so
//!   no resource is taken as the same and every file the chart uses is copied: each resource it names, and each
//!   line texture. A file keeps its path when the project has nothing there, and otherwise goes under
//!   `imported/<chart>/`, numbered when that is taken too. Paths that differ only in case count as the same place,
//!   as they do on Windows and macOS. [`Import::files`] lists the copies for the host to make
//!   before applying the edits, and line textures are rewritten to their new paths.
//!
//! [`extract`] goes the other way (D266): it makes a document of one chart, with the song information and only the
//! resources the chart uses, for sharing a single difficulty.
//!
//! A resource that keeps its ID keeps it; one whose ID the project uses for something else gets `-2`, `-3` and so
//! on, and [`Import::resources`] says which ID each of the chart's resources ended up with.
//!
//! ```
//! use urg_core::Rational;
//! use urg_editor::import::{Files, import};
//! use urg_editor::Project;
//! use urg_urc::{Chart, Document};
//!
//! let mut document = Document::new();
//! document.charts.push(Chart::new("master", Rational::from(120)));
//! let mut project = Project::new(document);
//!
//! let copy = import(project.document(), project.document(), "master", Some("re-master"), Files::Shared)?;
//! assert!(copy.files.is_empty());
//! project.apply("Copy difficulty", copy.edits)?;
//! assert!(project.document().chart("re-master").is_some());
//!
//! let again = import(project.document(), project.document(), "master", Some("re-master"), Files::Shared)?;
//! assert_eq!(again.chart, "re-master-2");
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```

use std::collections::{BTreeMap, HashSet};

use serde::{Deserialize, Serialize};
use thiserror::Error;
use urg_urc::{Document, Resource};

use crate::Edit;

/// Where the source document's files are, relative to the project's.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Files {
    /// In the same folder: a resource of the same kind and path is the same file.
    Shared,
    /// In a folder of their own: every file the chart uses is copied in.
    Separate,
}

/// A planned import.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Import {
    /// The ID the chart gets in the project.
    pub chart: String,
    /// The edits that add the resources and the chart, in order, to apply as one step.
    pub edits: Vec<Edit>,
    /// The files to copy from the source folder into the project's, before applying the edits. Empty with
    /// [`Files::Shared`].
    pub files: Vec<FileCopy>,
    /// The ID each resource the chart uses has in the source and in the project, in the order the chart names them.
    pub resources: Vec<Renamed>,
}

/// One file to copy.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileCopy {
    /// The path in the source folder.
    pub from: String,
    /// The path in the project's folder.
    pub to: String,
}

/// An ID in the source and the one it has in the project, which may be the same.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Renamed {
    /// The ID in the source document.
    pub from: String,
    /// The ID in the project.
    pub to: String,
}

/// Why an import cannot be planned.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum ImportError {
    /// The source has no chart with this ID.
    #[error("the source has no chart `{0}`")]
    ChartNotFound(String),
    /// The chart names a resource the source does not have.
    #[error("chart `{chart}` uses resource `{resource}`, which the source does not have")]
    ResourceNotFound {
        /// The chart ID in the source.
        chart: String,
        /// The resource ID.
        resource: String,
    },
    /// The chart ID asked for is empty.
    #[error("the chart needs an ID")]
    EmptyId,
}

/// Plans bringing chart `chart` of `source` into `project`, as `id` or under its own ID.
///
/// `source` may be the project's own document, to copy a difficulty. Nothing in either document changes: apply
/// [`Import::edits`] after copying [`Import::files`].
///
/// # Errors
///
/// Returns [`ImportError`] when the chart is missing, names a resource the source lacks, or `id` is empty.
pub fn import(
    project: &Document,
    source: &Document,
    chart: &str,
    id: Option<&str>,
    files: Files,
) -> Result<Import, ImportError> {
    let original = source
        .chart(chart)
        .ok_or_else(|| ImportError::ChartNotFound(chart.into()))?;
    let wanted = id.unwrap_or(&original.id);
    if wanted.is_empty() {
        return Err(ImportError::EmptyId);
    }
    let mut copy = original.clone();
    copy.id = numbered(wanted, |candidate| project.chart(candidate).is_some());

    let mut plan = Plan::new(project, files, &copy.id);
    let mut edits = Vec::new();
    let mut resources: Vec<Renamed> = Vec::new();
    for link in [&mut copy.music, &mut copy.illustration, &mut copy.video]
        .into_iter()
        .flatten()
    {
        if let Some(done) = resources.iter().find(|renamed| renamed.from == *link) {
            link.clone_from(&done.to);
            continue;
        }
        let resource = source
            .resources
            .iter()
            .find(|resource| resource.id == *link)
            .ok_or_else(|| ImportError::ResourceNotFound {
                chart: original.id.clone(),
                resource: link.clone(),
            })?;
        let to = match plan.existing(resource) {
            Some(existing) => existing,
            None => {
                let mut added = resource.clone();
                added.id = plan.resource_id(&resource.id);
                added.path = plan.path(&resource.path);
                let added_id = added.id.clone();
                edits.push(Edit::SetResource(added));
                added_id
            }
        };
        resources.push(Renamed {
            from: link.clone(),
            to: to.clone(),
        });
        *link = to;
    }
    if files == Files::Separate
        && let Some(playfield) = copy.lines.as_mut()
    {
        for line in &mut playfield.lines {
            if let Some(texture) = line.texture.as_mut() {
                *texture = plan.path(texture);
            }
        }
    }
    edits.push(Edit::AddChart(Box::new(copy.clone())));
    Ok(Import {
        chart: copy.id,
        edits,
        files: plan.copies,
        resources,
    })
}

/// A new document holding only chart `chart` of `source` (D266): the same song information and format version, the
/// resources the chart uses under the same IDs and paths, and no document extension data, which may belong to the
/// other charts. Returns it with the files it uses, resources and line textures, each at the same path, for the host
/// to copy.
///
/// # Errors
///
/// Returns [`ImportError`] when the chart is missing or names a resource the source lacks.
pub fn extract(source: &Document, chart: &str) -> Result<(Document, Vec<FileCopy>), ImportError> {
    let mut document = Document::new();
    document.version = source.version;
    document.metadata = source.metadata.clone();
    let plan = import(&document, source, chart, None, Files::Separate)?;
    for edit in plan.edits {
        match edit {
            Edit::SetResource(resource) => document.resources.push(resource),
            Edit::AddChart(chart) => document.charts.push(*chart),
            _ => unreachable!("an import plans only resources and a chart"),
        }
    }
    Ok((document, plan.files))
}

/// What a path is compared by when files are copied: in lower case, since Windows and macOS keep two names that
/// differ only in case as one file (D358).
fn path_key(path: &str) -> String {
    path.to_lowercase()
}

/// The IDs and paths taken so far, in the project and by this import.
struct Plan<'a> {
    project: &'a Document,
    files: Files,
    folder: String,
    ids: HashSet<String>,
    /// The paths taken, by [`path_key`].
    paths: HashSet<String>,
    /// Source paths already given a project path, so that a file named twice is copied once.
    moved: BTreeMap<String, String>,
    copies: Vec<FileCopy>,
}

impl<'a> Plan<'a> {
    fn new(project: &'a Document, files: Files, chart: &str) -> Self {
        let mut paths: HashSet<String> = project
            .resources
            .iter()
            .map(|resource| path_key(&resource.path))
            .collect();
        for chart in &project.charts {
            for line in chart.lines.iter().flat_map(|playfield| &playfield.lines) {
                paths.extend(line.texture.as_deref().map(path_key));
            }
        }
        Self {
            project,
            files,
            folder: format!("imported/{chart}"),
            ids: project.resources.iter().map(|resource| resource.id.clone()).collect(),
            paths,
            moved: BTreeMap::new(),
            copies: Vec::new(),
        }
    }

    /// The project's resource that is the same file, with [`Files::Shared`]: same kind and path, the same ID first.
    fn existing(&self, resource: &Resource) -> Option<String> {
        if self.files == Files::Separate {
            return None;
        }
        let same = |other: &&Resource| other.kind == resource.kind && other.path == resource.path;
        let resources = &self.project.resources;
        resources
            .iter()
            .filter(same)
            .find(|other| other.id == resource.id)
            .or_else(|| resources.iter().find(same))
            .map(|other| other.id.clone())
    }

    fn resource_id(&mut self, id: &str) -> String {
        let id = numbered(id, |candidate| self.ids.contains(candidate));
        self.ids.insert(id.clone());
        id
    }

    /// The project path of a source file, planning its copy with [`Files::Separate`].
    fn path(&mut self, from: &str) -> String {
        if self.files == Files::Shared {
            return from.into();
        }
        if let Some(to) = self.moved.get(from) {
            return to.clone();
        }
        let to = if self.paths.contains(&path_key(from)) {
            let name = from.rsplit('/').next().unwrap_or(from);
            let (stem, extension) = match name.rfind('.') {
                Some(dot) if dot > 0 => name.split_at(dot),
                _ => (name, ""),
            };
            let folder = &self.folder;
            let paths = &self.paths;
            let mut count = 1;
            loop {
                let candidate = if count == 1 {
                    format!("{folder}/{stem}{extension}")
                } else {
                    format!("{folder}/{stem}-{count}{extension}")
                };
                if !paths.contains(&path_key(&candidate)) {
                    break candidate;
                }
                count += 1;
            }
        } else {
            from.to_owned()
        };
        self.paths.insert(path_key(&to));
        self.moved.insert(from.into(), to.clone());
        self.copies.push(FileCopy {
            from: from.into(),
            to: to.clone(),
        });
        to
    }
}

/// `wanted`, or `wanted-2`, `wanted-3` and so on, whichever is free first.
fn numbered(wanted: &str, taken: impl Fn(&str) -> bool) -> String {
    if !taken(wanted) {
        return wanted.into();
    }
    (2_u32..)
        .map(|count| format!("{wanted}-{count}"))
        .find(|candidate| !taken(candidate))
        .unwrap_or_else(|| wanted.into())
}

#[cfg(test)]
mod tests;
