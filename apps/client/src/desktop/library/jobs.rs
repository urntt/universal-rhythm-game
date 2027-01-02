//! Serialize original-file writes and preview preparation. Only the newest waiting selection is retained.

use std::path::PathBuf;
use std::sync::Arc;

use anyhow::{Context, Result, ensure};
use urg_client::audio::Loading;
use urg_library::local::{Entry, Package};

use super::store::StoredOriginals;
use super::{Library, Store};
use crate::Sample;
use crate::reading::ReadControl;
use crate::song::{DifficultySource, Input, PreviewSource, Song};
use crate::worker::Worker;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Task {
    Save,
    Sample,
    Files,
    Output,
    // Index in the current immutable document, never in the mutable library.
    Difficulty(usize),
    Reselect,
    Reopen,
}

pub enum Event {
    Originals(Box<StoredOriginals>),
    Identified(Box<PreviewSource>, Package),
    Prepared {
        song: Box<Song>,
        package: Package,
        loading: Loading,
        at: Option<f64>,
    },
    Cancelled,
}

impl Event {
    fn preview(source: PreviewSource, package: Package, loading: Loading, control: &ReadControl) -> Result<Self> {
        let at = source.at;
        let song = Box::new(source.prepare(loading, || control.check())?);
        Ok(Self::Prepared {
            song,
            package,
            loading,
            at,
        })
    }
}

pub(super) struct Job {
    handle: Worker<Event>,
    task: Task,
    control: Arc<ReadControl>,
}

pub(super) enum Request {
    Sample(Sample, Package, String, Loading),
    Files(Vec<PathBuf>),
    Output(PreviewSource),
    Difficulty(usize, Box<DifficultySource>, Package, Loading),
    Reselect(Vec<PathBuf>, Package, String),
    Reopen(Box<Entry>, String),
}

impl Request {
    fn task(&self) -> Task {
        match self {
            Self::Sample(..) => Task::Sample,
            Self::Files(_) => Task::Files,
            Self::Output(_) => Task::Output,
            Self::Difficulty(index, ..) => Task::Difficulty(*index),
            Self::Reselect(..) => Task::Reselect,
            Self::Reopen(..) => Task::Reopen,
        }
    }

    fn read(self, store: Option<Store>, control: &ReadControl) -> Result<Event> {
        control.check()?;
        let (source, package) = match self {
            Self::Sample(sample, package, id, loading) => {
                // Built-in package IDs come from the bundled catalog. Even copying the archive
                // belongs on the worker, and no lookup of the remembered difficulty is needed.
                let source = PreviewSource::new(Input::demo(sample), Some(id));
                return Event::preview(source, package, loading, control);
            }
            Self::Files(paths) => {
                let input = Input::selected_with(&paths, control)?;
                let package = input.package_with(control)?;
                (PreviewSource::new(input, None), package)
            }
            Self::Output(source) => {
                let package = source.file.package_with(control)?;
                (source, package)
            }
            Self::Difficulty(_, source, package, loading) => {
                // This package and difficulty are already known. No need to reopen files or ask
                // the window to resolve the preferred level again after a pending write.
                return Ok(Event::Prepared {
                    song: Box::new(source.prepare(loading, || control.check())?),
                    package,
                    loading,
                    at: None,
                });
            }
            Self::Reselect(paths, package, id) => {
                let input = Input::selected_with(&paths, control)?;
                ensure!(input.package_with(control)? == package, "original files do not match");
                (PreviewSource::new(input, Some(id)), package)
            }
            Self::Reopen(entry, id) => {
                // Store::reopen_with already checks every original against this package.
                let input = store.context("cannot read originals")?.reopen_with(&entry, control)?;
                (PreviewSource::new(input, Some(id)), entry.package)
            }
        };
        Ok(Event::Identified(Box::new(source), package))
    }
}

impl Library {
    pub fn busy(&self) -> bool {
        self.job.is_some() || self.next_open.is_some()
    }

    pub fn writing(&self) -> bool {
        self.job.as_ref().is_some_and(|job| job.task == Task::Save)
    }

    pub fn opening(&self) -> bool {
        self.opening_task().is_some()
    }

    pub fn opening_task(&self) -> Option<Task> {
        self.next_open.as_ref().map(Request::task).or_else(|| {
            let job = self.job.as_ref()?;
            (!job.control.cancelled() && job.task != Task::Save).then_some(job.task)
        })
    }

    pub fn preview(&mut self, paths: &[PathBuf]) -> Result<()> {
        self.request(Request::Files(paths.to_vec()))
    }

    pub fn open_sample(&mut self, sample: Sample, package: Package, id: String, loading: Loading) -> Result<()> {
        self.request(Request::Sample(sample, package, id, loading))
    }

    pub fn preview_output(&mut self, source: PreviewSource) -> Result<()> {
        self.request(Request::Output(source))
    }

    pub fn difficulty(
        &mut self,
        index: usize,
        source: DifficultySource,
        package: Package,
        loading: Loading,
    ) -> Result<()> {
        self.request(Request::Difficulty(index, Box::new(source), package, loading))
    }

    pub fn pending_difficulty(&self) -> Option<usize> {
        match self.opening_task()? {
            Task::Difficulty(index) => Some(index),
            _ => None,
        }
    }

    pub fn reselect(&mut self, card: usize, level: usize, paths: &[PathBuf]) -> Result<()> {
        let (entry, id) = self.pick(card, level)?;
        self.request(Request::Reselect(paths.to_vec(), entry.package.clone(), id))
    }

    pub fn reopen(&mut self, card: usize, level: usize) -> Result<()> {
        let (entry, id) = self.pick(card, level)?;
        self.request(Request::Reopen(Box::new(entry.clone()), id))
    }

    fn request(&mut self, request: Request) -> Result<()> {
        self.cancel_open();
        if self.job.is_some() {
            // The index can change before the read starts. Never keep a row number past the selection.
            self.next_open = Some(request);
            return Ok(());
        }
        self.read(request)
    }

    fn read(&mut self, request: Request) -> Result<()> {
        let store = self.store.clone();
        self.spawn(request.task(), move |control| request.read(store, control))
    }

    pub fn prepare(&mut self, task: Task, mut source: PreviewSource, package: Package, loading: Loading) -> Result<()> {
        // Resolve the preference against the current catalog without sending a copy of the catalog to the worker.
        if source.id.is_none() {
            source.id = self.preferred(&package).map(str::to_owned);
        }
        self.spawn(task, move |control| Event::preview(source, package, loading, control))
    }

    pub(super) fn spawn(
        &mut self,
        task: Task,
        work: impl FnOnce(&ReadControl) -> Result<Event> + Send + 'static,
    ) -> Result<()> {
        ensure!(!self.busy(), "library busy");
        let control = Arc::new(ReadControl::default());
        let worker = control.clone();
        let handle = self.wake.spawn("urg-library", move || work(&worker))?;
        self.job = Some(Job { handle, task, control });
        Ok(())
    }

    pub fn cancel_open(&mut self) {
        self.next_open = None;
        if let Some(job) = &mut self.job
            && job.task != Task::Save
        {
            job.control.cancel();
        }
    }

    pub fn poll(&mut self) -> Option<(Task, Result<Event>)> {
        self.receive(Worker::poll)
    }

    /// Worker completion drives headless tests. Identification and preparation are separate
    /// jobs, each with its own hang guard. The interactive poll above never blocks.
    #[cfg(test)]
    pub fn wait_for_job(&mut self) -> (Task, Result<Event>) {
        assert!(self.busy(), "cannot wait for an idle library");
        self.receive(|worker| Some(worker.finish()))
            .expect("a busy library has a running or queued job")
    }

    fn receive(&mut self, take: impl FnOnce(&Worker<Event>) -> Option<Result<Event>>) -> Option<(Task, Result<Event>)> {
        // Deliver the outcome of a write before starting any queued read.
        if self.job.is_none()
            && let Some(request) = self.next_open.take()
        {
            let task = request.task();
            if let Err(error) = self.read(request) {
                return Some((task, Err(error)));
            }
        }
        let result = take(&self.job.as_ref()?.handle)?;
        let job = self.job.take()?;
        Some((
            job.task,
            if job.control.cancelled() {
                Ok(Event::Cancelled)
            } else {
                result
            },
        ))
    }
}
