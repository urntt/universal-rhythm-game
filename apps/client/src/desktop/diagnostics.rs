//! Local log and report viewer. Keep the query, window focus and preview separate from recording.

mod input;
mod recorder;
mod store;
#[cfg(test)]
mod tests;

use std::io::Write;
use std::path::Path;

use anyhow::{Context, Result, bail, ensure};
use tempfile::NamedTempFile;
use urg_client::diagnostics::{
    CAPACITIES, DAYS, Draft, Event, Filter, LEVELS, Policy, Record, Renderer, diagnostic, log_text, modules, select,
};

pub use input::Field;
use input::Fields;
use recorder::{Recorder, now};
use store::{Request, Snapshot};

use crate::model::{Model, Page, cycle, next};
use crate::profile::Profile;

pub const PAGE: usize = 25;

#[derive(Default, Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    #[default]
    Events,
    Settings,
    Clear,
    Draft,
    Preview,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Export {
    All,
    Filtered,
    Report,
}

impl Export {
    pub fn name(self) -> &'static str {
        match self {
            Self::All => "urg-log.txt",
            Self::Filtered => "urg-filtered.txt",
            Self::Report => "urg-diagnostic.txt",
        }
    }

    pub fn save(self, path: &Path, text: &str) -> Result<()> {
        ensure!(!text.is_empty(), "empty export");
        let parent = path.parent().context("invalid export directory")?;
        let mut temp = NamedTempFile::new_in(parent)?;
        temp.write_all(text.as_bytes())?;
        temp.as_file().sync_all()?;
        temp.persist_noclobber(path)?;
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Command {
    Show(Mode),
    Edit(Field),
    Level,
    Module,
    Apply,
    Reset,
    Refresh,
    Older,
    Newer,
    Record,
    Days,
    Capacity,
    Save,
    Clear,
    Log,
    Environment,
    Copy(Export),
    Export(Export),
}

#[derive(Default)]
pub struct Viewer {
    pub mode: Mode,
    pub scroll: f32,
    pub fields: Fields,
    pub level: usize,
    pub module: usize,
    pub offset: usize,
    pub selected: Vec<Record>,
    pub preferences: Policy,
    pub preview: String,
    filter: Filter,
    snapshot: Snapshot,
    recorder: Option<Recorder>,
}

impl Viewer {
    pub fn start(&mut self, profile: &Profile) -> Result<()> {
        if self.recorder.is_none() {
            let root = profile.root().map(Path::to_owned);
            self.recorder = Some(Recorder::start(root)?);
        }
        Ok(())
    }

    pub fn inspect(&mut self, profile: &Profile) -> Result<()> {
        if let Some(root) = profile.root() {
            self.accept(store::inspect(root, now())?);
        }
        Ok(())
    }

    pub fn record(&mut self, event: Event) {
        if let Some(writer) = &mut self.recorder {
            writer.record(event);
        }
    }

    pub fn busy(&self) -> bool {
        self.recorder.as_ref().is_some_and(|r| r.pending)
    }

    pub fn unavailable(&self) -> bool {
        self.snapshot.unavailable
    }

    pub fn dropped(&self) -> usize {
        self.snapshot.skipped + self.recorder.as_ref().map_or(0, |writer| writer.dropped)
    }

    pub fn total(&self) -> usize {
        self.snapshot.records.len()
    }

    pub fn policy(&self) -> Policy {
        self.snapshot.policy
    }

    fn request(&mut self, request: Request) -> Result<()> {
        let Some(writer) = &mut self.recorder else {
            if request == Request::Read {
                return Ok(());
            }
            bail!("read-only journal");
        };
        writer.request(request)
    }

    fn accept(&mut self, snapshot: Snapshot) {
        self.preferences = snapshot.policy;
        self.snapshot = snapshot;
        self.selected = select(&self.snapshot.records, &self.filter);
        self.mode = Mode::Events;
        self.offset = 0;
        self.scroll = 0.0;
    }

    pub fn reset(&mut self) {
        let recorder = self.recorder.take();
        *self = Self {
            recorder,
            ..Self::default()
        };
    }

    pub fn enter(&mut self) -> Result<()> {
        self.reset();
        self.fields.draft = Draft {
            environment: true,
            log: true,
            ..Draft::default()
        };
        if !self.busy() {
            self.request(Request::Read)?;
        }
        Ok(())
    }

    fn query(&self) -> Option<Filter> {
        let mut query = self.fields.filter()?;
        query.level = LEVELS[self.level];
        if self.module > 0 {
            query.modules.push(modules()[self.module - 1].to_owned());
        }
        Some(query)
    }

    pub fn dirty(&self) -> bool {
        self.query().as_ref() != Some(&self.filter)
    }

    pub fn export(&self, export: Export) -> Result<String> {
        let text = match export {
            Export::All => log_text(&self.snapshot.records),
            Export::Filtered if !self.dirty() => log_text(&self.selected),
            Export::Report if self.mode == Mode::Preview => self.preview.clone(),
            _ => bail!("stale selection"),
        };
        ensure!(!text.is_empty(), "empty selection");
        Ok(text)
    }

    fn change(&mut self, command: Command, reverse: bool, backend: &str) -> Result<()> {
        use Command::*;
        self.fields.blur();
        if matches!(
            command,
            Command::Show(_) | Command::Apply | Command::Reset | Command::Older | Command::Newer
        ) {
            self.scroll = 0.0;
        }
        let mut focus = None;
        let prefs = &mut self.preferences;
        match command {
            Show(Mode::Preview) => {
                ensure!(!self.dirty(), "apply filters first");
                let runtime = urg_client::diagnostics::Environment {
                    renderer: Renderer::from_label(backend),
                };
                let report =
                    diagnostic(now(), runtime, &self.selected, &self.fields.draft).context("invalid report draft")?;
                self.preview = report.to_text();
                self.mode = Mode::Preview;
            }
            Show(mode) => {
                self.preview.clear();
                if mode == Mode::Settings && self.mode != Mode::Clear {
                    self.preferences = self.snapshot.policy;
                }
                self.mode = mode;
            }
            Edit(field) => {
                if !field.multiline() && self.mode != Mode::Events {
                    self.mode = Mode::Events;
                    self.preview.clear();
                }
                focus = Some(field);
            }
            Level => self.level = cycle(self.level, LEVELS.len(), reverse),
            Module => self.module = cycle(self.module, modules().len() + 1, reverse),
            Apply | Reset => {
                if command == Reset {
                    self.fields.reset();
                    self.level = 0;
                    self.module = 0;
                }
                self.filter = self.query().context("invalid UTC range")?;
                self.selected = select(&self.snapshot.records, &self.filter);
                self.offset = 0;
            }
            Refresh => self.request(Request::Read)?,
            Older if self.offset + PAGE < self.selected.len() => self.offset += PAGE,
            Newer => self.offset = self.offset.saturating_sub(PAGE),
            Record => prefs.level = next(&LEVELS, prefs.level, reverse),
            Days => prefs.days = next(&DAYS, prefs.days, reverse),
            Capacity => prefs.capacity = next(&CAPACITIES, prefs.capacity, reverse),
            Save => self.request(Request::Save {
                expected: self.snapshot.policy,
                next: self.preferences,
            })?,
            Clear if self.mode == Mode::Clear => self.request(Request::Clear)?,
            Log => self.fields.draft.log ^= true,
            Environment => self.fields.draft.environment ^= true,
            Clear | Older | Copy(_) | Export(_) => bail!("invalid journal action"),
        }
        if let Some(field) = focus {
            self.fields.begin(field);
        }
        Ok(())
    }
}

impl Model {
    pub fn start_recording(&mut self) -> Result<()> {
        self.logs.start(&self.profile)?;
        self.logs.record(Event::Started);
        if self.profile.issue().is_some() {
            self.logs.record(Event::SettingsUnavailable);
        }
        self.logs.record(if self.library.issue {
            Event::LibraryUnavailable
        } else {
            Event::LibraryReady
        });
        if self.song.is_some() {
            self.logs.record(Event::Loaded);
        }
        if self.page == Page::Diagnostics {
            self.logs.enter()?;
        }
        Ok(())
    }

    pub fn poll_logs(&mut self) -> bool {
        let Some(snapshot) = self.logs.recorder.as_mut().and_then(Recorder::poll) else {
            return false;
        };
        if self.page != Page::Diagnostics {
            return false;
        }
        if snapshot.conflict {
            self.tell(self.t(
                "设置已更改，未覆盖，请重新检查",
                "Settings changed elsewhere. Check again.",
            ));
        }
        self.logs.accept(snapshot);
        true
    }

    pub fn log_action(&mut self, command: Command, reverse: bool) {
        if self.logs.busy() {
            return;
        }
        if self.logs.change(command, reverse, &self.backend).is_err() {
            let message = if command == Command::Apply {
                self.t("请检查 UTC 时间与顺序", "Check the UTC dates and their order.")
            } else {
                self.t("操作未完成，请刷新日志后重试", "Refresh the log and try again.")
            };
            self.tell(message);
        }
    }
}
