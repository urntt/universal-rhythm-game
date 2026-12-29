//! Local log and report viewer. Keep the query, window focus and preview separate from recording.

pub mod fault;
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
    CAPACITIES, CRASH_PAGE, Crash, DAYS, Draft, Event, Filter, LEVELS, Policy, Record, Renderer, diagnostic, log_text,
    modules, select,
};

pub use input::Field;
use input::Fields;
use recorder::Recorder;
pub(crate) use recorder::now;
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
    History,
    Crash,
    ClearHistory,
    Runtime,
    Draft,
    Preview,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Export {
    All,
    Filtered,
    Runtime,
    Crash,
    Report,
}

impl Export {
    pub fn name(self) -> &'static str {
        match self {
            Self::All => "urg-log.txt",
            Self::Filtered => "urg-filtered.txt",
            Self::Runtime => "urg-environment.txt",
            Self::Crash => "urg-crash.txt",
            Self::Report => "urg-diagnostic.txt",
        }
    }
}

pub fn save_text(path: &Path, text: &str) -> Result<()> {
    ensure!(!text.is_empty(), "empty export");
    let parent = path.parent().context("invalid export directory")?;
    let mut temp = NamedTempFile::new_in(parent)?;
    temp.write_all(text.as_bytes())?;
    temp.as_file().sync_all()?;
    temp.persist_noclobber(path)?;
    Ok(())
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
    CrashDays,
    Capacity,
    History(usize),
    Inspect(usize),
    ClearHistory,
    Stack,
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
    pub stack: bool,
    source: Option<usize>,
    previous: Option<Draft>,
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

    pub fn finish(&mut self) {
        self.recorder.take();
    }

    pub fn busy(&self) -> bool {
        self.recorder.as_ref().is_some_and(|r| r.pending)
    }

    pub fn confirming(&self) -> bool {
        matches!(self.mode, Mode::Clear | Mode::ClearHistory)
    }

    pub fn unavailable(&self) -> bool {
        self.snapshot.unavailable
    }

    pub fn dropped(&self) -> usize {
        self.snapshot.skipped
            + self.snapshot.history.skipped
            + self.recorder.as_ref().map_or(0, |writer| writer.dropped)
    }

    pub fn crashes(&self) -> &[Crash] {
        &self.snapshot.history.rows
    }

    pub fn history_offset(&self) -> usize {
        self.snapshot.history.offset
    }

    pub fn history_count(&self) -> usize {
        self.snapshot.history.count
    }

    pub fn source(&self) -> Option<&Crash> {
        self.source.and_then(|index| self.crashes().get(index))
    }

    pub fn attachable(&self) -> usize {
        self.source().map_or(self.selected.len(), |crash| {
            self.selected.partition_point(|r| r.at <= crash.at())
        })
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
        self.detach();
        self.offset = 0;
        self.scroll = 0.0;
        if snapshot.history_only {
            self.snapshot.history = snapshot.history;
            self.mode = Mode::History;
            return;
        }
        self.preferences = snapshot.policy;
        self.snapshot = snapshot;
        self.selected = select(&self.snapshot.records, &self.filter);
        self.mode = Mode::Events;
    }

    fn detach(&mut self) {
        self.preview.clear();
        self.stack = false;
        self.source = None;
        if let Some(draft) = self.previous.take() {
            self.fields.draft = draft;
        }
    }

    fn preview_crash(&mut self) -> Result<()> {
        let crash = self.source().context("missing crash")?;
        self.preview = crash.report(self.fields.draft.environment, self.stack).to_text();
        self.mode = Mode::Crash;
        Ok(())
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

    pub fn can_export(&self, target: Export) -> bool {
        if self.busy() {
            return false;
        }
        match target {
            Export::All => self.mode == Mode::Events && self.total() > 0 && !self.dirty(),
            Export::Filtered => self.mode == Mode::Events && !self.selected.is_empty() && !self.dirty(),
            Export::Report => self.mode == Mode::Preview && !self.preview.is_empty(),
            Export::Crash => self.mode == Mode::Crash && !self.preview.is_empty(),
            Export::Runtime => self.mode == Mode::Runtime && !self.preview.is_empty(),
        }
    }

    pub fn export(&self, target: Export) -> Result<String> {
        ensure!(self.can_export(target), "stale or empty selection");
        Ok(match target {
            Export::All => log_text(&self.snapshot.records),
            Export::Filtered => log_text(&self.selected),
            Export::Report | Export::Crash | Export::Runtime => self.preview.clone(),
        })
    }

    fn change(&mut self, command: Command, reverse: bool, backend: &str) -> Result<()> {
        use Command::*;
        self.fields.blur();
        if matches!(
            command,
            Command::Show(_) | Command::Apply | Command::Reset | Command::Older | Command::Newer | Command::Inspect(_)
        ) {
            self.scroll = 0.0;
        }
        let mut focus = None;
        let prefs = &mut self.preferences;
        match command {
            Inspect(index) if self.mode == Mode::History => {
                let crash = self.crashes().get(index).context("unknown crash")?;
                self.stack = crash.has_stack();
                self.source = Some(index);
                let draft = Draft {
                    environment: true,
                    ..Draft::default()
                };
                self.previous = Some(std::mem::replace(&mut self.fields.draft, draft));
                self.preview_crash()?;
            }
            Show(Mode::Crash) => self.preview_crash()?,
            Show(Mode::Runtime) => {
                let runtime = urg_client::diagnostics::Environment {
                    renderer: Renderer::from_label(backend),
                };
                self.preview = runtime.to_text();
                self.mode = Mode::Runtime;
            }
            Stack => {
                self.stack ^= true;
                if self.mode == Mode::Crash {
                    self.preview_crash()?;
                }
            }
            History(offset) if self.mode == Mode::History && offset % CRASH_PAGE == 0 => {
                self.request(Request::History(offset))?;
            }
            Show(Mode::Preview) => {
                ensure!(!self.dirty(), "apply filters first");
                let runtime = urg_client::diagnostics::Environment {
                    renderer: Renderer::from_label(backend),
                };
                let report = match self.source() {
                    Some(crash) => crash.diagnostic(now(), &self.selected, &self.fields.draft, self.stack),
                    None => diagnostic(now(), runtime, &self.selected, &self.fields.draft),
                }
                .context("invalid report draft")?;
                self.preview = report.to_text();
                self.mode = Mode::Preview;
            }
            Show(mode) => {
                self.preview.clear();
                if matches!(mode, Mode::Events | Mode::History) {
                    self.detach();
                }
                if mode == Mode::Settings && self.mode != Mode::Clear {
                    self.preferences = self.snapshot.policy;
                }
                self.mode = mode;
            }
            Edit(field) => {
                if !field.multiline() && self.mode != Mode::Events {
                    self.mode = Mode::Events;
                    self.detach();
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
            CrashDays => prefs.crash_days = next(&DAYS, prefs.crash_days, reverse),
            Capacity => prefs.capacity = next(&CAPACITIES, prefs.capacity, reverse),
            Save => self.request(Request::Save {
                expected: self.snapshot.policy,
                next: self.preferences,
            })?,
            Clear if self.mode == Mode::Clear => self.request(Request::Clear)?,
            ClearHistory if self.mode == Mode::ClearHistory => self.request(Request::ClearHistory)?,
            Log => self.fields.draft.log ^= true,
            Environment => {
                self.fields.draft.environment ^= true;
                if self.mode == Mode::Crash {
                    self.preview_crash()?;
                }
            }
            Clear | ClearHistory | History(_) | Inspect(_) | Older | Copy(_) | Export(_) => {
                bail!("invalid journal action")
            }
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
        self.logs.request(Request::Startup)?;
        if self.page == Page::Diagnostics {
            self.logs.enter()?;
        }
        Ok(())
    }

    pub fn poll_logs(&mut self) -> bool {
        let Some(snapshot) = self.logs.recorder.as_mut().and_then(Recorder::poll) else {
            return false;
        };
        if snapshot.startup {
            if snapshot.notice {
                self.tell(self.t(
                    "上次异常退出，可在设置 → 日志查看报告",
                    "Unexpected exit. See Settings → Logs.",
                ));
            }
            if self.page == Page::Diagnostics && self.logs.request(Request::Read).is_err() {
                self.tell(self.t("请刷新日志后重试", "Refresh the log and try again."));
            }
            return true;
        }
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
        } else if command == Command::Show(Mode::Runtime) {
            self.logs
                .preview
                .push_str(&self.graphics.report(self.settings, self.active_sync));
        }
    }
}
