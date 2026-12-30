//! One local conversion workspace, independent of the playing chart.
//!
//! There is a single in-flight operation. The form cannot change while a worker
//! is using it. Editing inputs or settings invalidates all previous output actions.

mod files;
mod form;
pub mod labels;
#[cfg(test)]
mod tests;

use std::path::PathBuf;
use std::sync::Arc;
use std::thread::{self, JoinHandle};

use anyhow::{Context, Result, anyhow, bail, ensure};
use urg_client::exchange::{Error, Inspection, Readback, retry_levels};
use urg_converter::{FileReport, Target};
use urg_wasm::{Chart, Format, Package};

pub use files::FileKind;
pub use form::{Choice, Destination, Form, InvalidWidth, READERS};

use crate::Sample;
use crate::editor::{Change, Edit, Editor};
use crate::model::cycle;
use crate::song::{Input, PreviewSource};

const MAX_WIDTH_CHARS: usize = 128;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Command {
    Current,
    Demo(Sample),
    Change(Choice),
    EditWidth,
    Run,
    Save(FileKind),
    Unpack(Side),
    Preview(Preview),
    Browse(Section),
    /// The previous page of a section's details.
    Back(Section),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Preview {
    File,
    Start,
    End,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    Input,
    Output,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Section {
    Input,
    Mapping,
    Encoding,
    Timing,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Task {
    Opening,
    Reading,
    Converting,
    Saving,
    Unpacking,
}

#[derive(Debug, Clone, Copy)]
pub enum Done {
    Saved,
    Extracted(usize),
}

pub struct Source {
    pub chart: Chart,
    pub inspection: Inspection,
}

pub struct Loaded {
    pub source: Arc<Source>,
    pub form: Form,
}

pub struct Product {
    pub file: Input,
    pub source: Format,
    pub packed: bool,
    pub target: Option<Target>,
    pub report: FileReport,
    pub readback: Result<Readback, Error>,
}

impl Product {
    pub fn comparisons(&self) -> &[urg_client::exchange::CheckedTiming] {
        self.readback.as_ref().map_or(&[], |check| check.charts.as_slice())
    }

    pub fn diagnostics(&self) -> impl Iterator<Item = &urg_core::Diagnostic> {
        let check = self.readback.as_ref().ok();
        self.report
            .diagnostics
            .iter()
            .chain(check.into_iter().flat_map(|c| &c.diagnostics))
    }
}

impl Source {
    pub fn diagnostics(&self) -> impl Iterator<Item = &urg_core::Diagnostic> {
        self.inspection.read.iter().chain(&self.inspection.validation)
    }
}

enum Response {
    Files(Input),
    Loaded(Loaded),
    FailedLevel(Package, anyhow::Error),
    Product(Arc<Product>),
    Finished(Done),
}

struct Pending {
    task: Task,
    handle: JoinHandle<Result<Response>>,
}

#[derive(Default)]
pub struct Studio {
    pub input: Option<Input>,
    pub queued_input: Option<Vec<PathBuf>>,
    pub restore: bool,
    pub loaded: Option<Loaded>,
    pub width_editor: Option<Editor>,
    pub product: Option<Arc<Product>>,
    pub error: Option<anyhow::Error>,
    pub done: Option<Done>,
    pub scroll: f32,
    pub reveal_output: bool,
    failed_package: Option<Package>,
    input_index: usize,
    change_index: usize,
    diagnostic_index: usize,
    timing_index: usize,
    pending: Option<Pending>,
}

impl Studio {
    pub fn task(&self) -> Option<Task> {
        self.pending.as_ref().map(|p| p.task)
    }

    pub fn writing(&self) -> bool {
        matches!(self.task(), Some(Task::Saving | Task::Unpacking))
    }

    fn idle(&self) -> Result<()> {
        ensure!(self.pending.is_none(), "conversion workspace is busy");
        Ok(())
    }

    fn spawn(&mut self, task: Task, work: impl FnOnce() -> Result<Response> + Send + 'static) -> Result<()> {
        self.idle()?;
        let handle = thread::Builder::new().name("urg-conversion".to_owned()).spawn(work)?;
        // Until all selected files are available the previous workspace is still authoritative.
        if task != Task::Opening {
            self.error = None;
            self.done = None;
        }
        self.pending = Some(Pending { task, handle });
        Ok(())
    }

    pub fn poll(&mut self) -> Option<Result<Task>> {
        if !self.pending.as_ref()?.handle.is_finished() {
            return None;
        }
        let pending = self.pending.take()?;
        Some(self.accept(pending))
    }

    pub fn finish(&mut self) -> Result<()> {
        while let Some(pending) = self.pending.take() {
            self.accept(pending)?;
        }
        Ok(())
    }

    fn accept(&mut self, pending: Pending) -> Result<Task> {
        match pending
            .handle
            .join()
            .unwrap_or_else(|_| Err(anyhow!("conversion worker stopped")))
        {
            Ok(Response::Files(input)) => self.select(input, None)?,
            Ok(Response::Loaded(loaded)) => self.loaded = Some(loaded),
            Ok(Response::FailedLevel(package, error)) => {
                self.failed_package = Some(package);
                self.error = Some(error);
                self.reveal_output = true;
            }
            Ok(Response::Product(product)) => {
                self.product = Some(product);
                self.reveal_output = true;
            }
            Ok(Response::Finished(done)) => self.done = Some(done),
            Err(error) if pending.task == Task::Opening => return Err(error),
            Err(error) => {
                self.error = Some(error);
                self.reveal_output = true;
            }
        }
        Ok(pending.task)
    }

    fn invalidate(&mut self) {
        self.product = None;
        self.change_index = 0;
        self.diagnostic_index = 0;
        self.timing_index = 0;
        self.done = None;
        self.error = None;
        self.reveal_output = false;
    }

    pub fn select_files(&mut self, paths: &[PathBuf]) -> Result<()> {
        let paths = paths.to_vec();
        self.spawn(Task::Opening, move || Ok(Response::Files(Input::selected(&paths)?)))
    }

    pub fn select(&mut self, input: Input, id: Option<String>) -> Result<()> {
        self.inspect(input, false, id)?;
        self.scroll = 0.0;
        Ok(())
    }

    fn inspect(&mut self, input: Input, restore: bool, id: Option<String>) -> Result<()> {
        let selected = input.clone();
        self.spawn(Task::Reading, move || {
            let chart = match input.read(restore) {
                Ok(chart) => chart,
                Err(error) => match retry_levels(&input.bytes, &input.name, input.format, input.level.as_deref()) {
                    Some(package) => return Ok(Response::FailedLevel(package, error)),
                    None => return Err(error),
                },
            };
            let inspection = Inspection::new(&chart);
            if let Some(id) = &id {
                ensure!(
                    inspection.info.charts.iter().any(|c| &c.id == id),
                    "unknown chart: {id}"
                );
            }
            let form = Form::new(&inspection, id.as_deref());
            let source = Arc::new(Source { chart, inspection });
            Ok(Response::Loaded(Loaded { source, form }))
        })?;
        // A reader can fail on valid file bytes. Keep those bytes available for a different reader.
        self.invalidate();
        self.loaded = None;
        self.failed_package = None;
        self.width_editor = None;
        self.input_index = 0;
        self.input = Some(selected);
        self.restore = restore;
        Ok(())
    }

    pub fn focus_width(&mut self) {
        if self.pending.is_none()
            && let Some(loaded) = &self.loaded
            && loaded.form.advanced
            && loaded.form.target() == Some(Target::Ring)
        {
            self.width_editor = Some(Editor::at_end(&loaded.form.width));
        }
    }

    pub fn edit_width(&mut self, edit: Edit<'_>) -> Change {
        let (Some(editor), Some(loaded), None) = (&mut self.width_editor, &mut self.loaded, &self.pending) else {
            return Change::Unchanged;
        };
        let change = editor.edit(&mut loaded.form.width, edit, MAX_WIDTH_CHARS, false);
        if change == Change::Modified {
            self.invalidate();
        }
        change
    }

    /// Change `key` to the next choice, the one before it when `reverse`, or the `picked`th one of
    /// [`Form::options`] (D794), or of the reader or level folder lists.
    pub fn change(&mut self, key: Choice, reverse: bool, picked: Option<usize>) -> Result<()> {
        self.idle()?;
        self.width_editor = None;
        let input = self.input.as_ref().context("choose an input")?;
        match key {
            Choice::Reader => {
                let mut input = input.clone();
                input.format = crate::model::choose(form::READERS, input.format, reverse, picked);
                input.level = None;
                return self.inspect(input, false, None);
            }
            Choice::Restore => {
                let restore = crate::model::choose(&[false, true], self.restore, reverse, picked);
                if restore == self.restore {
                    return Ok(());
                }
                return self.inspect(input.clone(), restore, None);
            }
            Choice::Level => {
                let package = self.levels().context("choose a multi-level ADX package")?;
                let levels = &package.levels;
                let current = levels
                    .iter()
                    .position(|level| level == &package.root)
                    .context("unknown level")?;
                let mut input = input.clone();
                let index = picked
                    .filter(|&index| index < levels.len())
                    .unwrap_or_else(|| cycle(current, levels.len(), reverse));
                input.level = Some(levels[index].clone());
                return self.inspect(input, self.restore, None);
            }
            _ => {
                let loaded = self.loaded.as_mut().context("choose a chart")?;
                let count = loaded.source.inspection.info.charts.len();
                match picked {
                    Some(index) => loaded.form.set(key, count, index),
                    None => loaded.form.change(key, count, reverse),
                }
                if key != Choice::Advanced {
                    self.invalidate();
                }
            }
        }
        Ok(())
    }

    pub fn run(&mut self) -> Result<()> {
        self.idle()?;
        self.invalidate();
        self.width_editor = None;
        let loaded = self.loaded.as_mut().context("choose a chart")?;
        let source = loaded.source.clone();
        let dest = loaded.form.dest;
        let request = match loaded.form.request(&source.inspection) {
            Ok(request) => request,
            Err(error) => {
                loaded.form.advanced = true;
                self.focus_width();
                return Err(error.into());
            }
        };
        self.spawn(Task::Converting, move || {
            let output = request.write(&source.chart)?;
            Ok(Response::Product(Arc::new(Product::new(&source, dest, output))))
        })
    }

    pub fn save(&mut self, kind: FileKind, path: PathBuf) -> Result<()> {
        let product = self.product.clone().context("convert the chart first")?;
        self.spawn(Task::Saving, move || {
            product.save(kind, &path)?;
            Ok(Response::Finished(Done::Saved))
        })
    }

    pub fn unpack(&mut self, side: Side, path: PathBuf) -> Result<()> {
        let file = match side {
            Side::Input => self.input.clone().context("choose a package")?,
            Side::Output => self.product.as_ref().context("convert the chart first")?.file.clone(),
        };
        self.spawn(Task::Unpacking, move || {
            let count = files::unpack(&file, &path)?;
            Ok(Response::Finished(Done::Extracted(count)))
        })
    }

    pub fn preview(&self, kind: Preview) -> Result<PreviewSource> {
        let output = self.product.as_ref().context("convert the chart first")?;
        let file = output.file.clone();
        let Some(current) = output.comparisons().get(self.timing_index) else {
            return Ok(PreviewSource::new(file, None));
        };
        let shift = match kind {
            Preview::File => None,
            Preview::Start => current.timing.starts,
            Preview::End => current.timing.ends,
        };
        Ok(PreviewSource {
            file,
            id: Some(current.written.clone()),
            field: Some(current.field),
            at: shift.map(|s| s.after_seconds),
        })
    }

    pub fn browse(&mut self, section: Section, reverse: bool) -> Result<()> {
        let count = self.count(section);
        if count == 0 {
            bail!("no details available");
        }
        let index = match section {
            Section::Input => &mut self.input_index,
            Section::Mapping => &mut self.change_index,
            Section::Encoding => &mut self.diagnostic_index,
            Section::Timing => &mut self.timing_index,
        };
        *index = cycle(*index, count, reverse);
        Ok(())
    }

    pub fn count(&self, section: Section) -> usize {
        if section == Section::Input {
            return self.loaded.as_ref().map_or(0, |l| {
                l.source.diagnostics().count() + l.source.inspection.missing.len()
            });
        }
        let Some(product) = &self.product else { return 0 };
        match section {
            Section::Input => 0,
            Section::Encoding => product.diagnostics().count(),
            Section::Mapping => product.report.entries.len(),
            Section::Timing => product.comparisons().len(),
        }
    }

    pub fn index(&self, section: Section) -> usize {
        match section {
            Section::Input => self.input_index,
            Section::Mapping => self.change_index,
            Section::Encoding => self.diagnostic_index,
            Section::Timing => self.timing_index,
        }
    }

    pub fn has_package(&self) -> bool {
        self.input.as_ref().is_some_and(|file| file.bytes.starts_with(b"PK"))
    }

    pub fn levels(&self) -> Option<&Package> {
        self.loaded
            .as_ref()
            .and_then(|loaded| loaded.source.chart.package())
            .or(self.failed_package.as_ref())
            .filter(|package| package.levels.len() > 1)
    }

    /// Display the top level as a dot, retaining the reader's empty-string selector internally.
    pub fn level_folder(&self) -> Option<&str> {
        let root = &self.levels()?.root;
        Some(if root.is_empty() { "." } else { root })
    }

    pub fn can_restore(&self) -> bool {
        self.restore
            || self
                .loaded
                .as_ref()
                .is_some_and(|l| files::is_package(l.source.chart.format()))
    }
}
