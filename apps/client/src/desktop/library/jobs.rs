//! Serialize original-file writes and preview preparation. Only the newest waiting selection is retained.

use std::path::PathBuf;
use std::thread::{Builder, JoinHandle};

use anyhow::{Context, Result, ensure};
use urg_client::audio::Loading;
use urg_library::local::{Entry, Package};

use super::{Library, Store};
use crate::song::{Input, PreviewSource, Song};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Task {
    Save,
    Files,
    Output,
    Reselect,
    Reopen,
}

pub enum Event {
    Saved(Box<Entry>),
    Identified(Box<PreviewSource>, Package),
    Prepared {
        song: Box<Song>,
        package: Package,
        loading: Loading,
        at: Option<f64>,
    },
    Cancelled,
}

pub(super) struct Job {
    handle: JoinHandle<Result<Event>>,
    task: Task,
    cancelled: bool,
}

pub(super) enum Request {
    Files(Vec<PathBuf>),
    Output(PreviewSource),
    Reselect(Vec<PathBuf>, Package, String),
    Reopen(Box<Entry>, String),
}

impl Request {
    fn task(&self) -> Task {
        match self {
            Self::Files(_) => Task::Files,
            Self::Output(_) => Task::Output,
            Self::Reselect(..) => Task::Reselect,
            Self::Reopen(..) => Task::Reopen,
        }
    }

    fn read(self, store: Option<Store>) -> Result<Event> {
        let (source, package) = match self {
            Self::Files(paths) => {
                let input = Input::selected(&paths)?;
                let package = input.package()?;
                (PreviewSource::new(input, None), package)
            }
            Self::Output(source) => {
                let package = source.file.package()?;
                (source, package)
            }
            Self::Reselect(paths, package, id) => {
                let input = Input::selected(&paths)?;
                ensure!(input.package()? == package, "original files do not match");
                (PreviewSource::new(input, Some(id)), package)
            }
            Self::Reopen(entry, id) => {
                // Store::reopen already checks every original against this package.
                let input = store.context("cannot read originals")?.reopen(&entry)?;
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
            (!job.cancelled && job.task != Task::Save).then_some(job.task)
        })
    }

    pub fn preview(&mut self, paths: &[PathBuf]) -> Result<()> {
        self.request(Request::Files(paths.to_vec()))
    }

    pub fn preview_output(&mut self, source: PreviewSource) -> Result<()> {
        self.request(Request::Output(source))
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
        self.spawn(request.task(), move || request.read(store))
    }

    pub fn prepare(&mut self, task: Task, mut source: PreviewSource, package: Package, loading: Loading) -> Result<()> {
        // Resolve the preference against the current catalog without sending a copy of the catalog to the worker.
        if source.id.is_none() {
            source.id = self.preferred(&package).map(str::to_owned);
        }
        self.spawn(task, move || {
            let at = source.at;
            let song = Box::new(source.prepare(loading)?);
            Ok(Event::Prepared {
                song,
                package,
                loading,
                at,
            })
        })
    }

    pub(super) fn spawn(&mut self, task: Task, work: impl FnOnce() -> Result<Event> + Send + 'static) -> Result<()> {
        ensure!(!self.busy(), "library busy");
        let handle = Builder::new().name("urg-library".into()).spawn(work)?;
        self.job = Some(Job {
            handle,
            task,
            cancelled: false,
        });
        Ok(())
    }

    pub fn cancel_open(&mut self) {
        self.next_open = None;
        if let Some(job) = &mut self.job
            && job.task != Task::Save
        {
            job.cancelled = true;
        }
    }

    pub fn poll(&mut self) -> Option<(Task, Result<Event>)> {
        // Deliver the outcome of a write before starting any queued read.
        if self.job.is_none()
            && let Some(request) = self.next_open.take()
        {
            let task = request.task();
            if let Err(error) = self.read(request) {
                return Some((task, Err(error)));
            }
        }
        if !self.job.as_ref()?.handle.is_finished() {
            return None;
        }
        let job = self.job.take()?;
        let result = job
            .handle
            .join()
            .map_err(|_| anyhow::anyhow!("library worker failed"))
            .and_then(|r| r);
        Some((job.task, if job.cancelled { Ok(Event::Cancelled) } else { result }))
    }
}
