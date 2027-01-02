//! Offline backup page. File dialogs stay on the event thread. Hashing, compression and I/O run on one worker.

mod io;
mod settings;

use std::path::PathBuf;
use std::sync::Arc;
use std::thread::{Builder, JoinHandle};

use anyhow::{Context, Result, ensure};
use urg_client::backup::Selection;

use self::io::{Restored, Review, Summary};
use crate::library::Store;
use crate::model::Settings;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Command {
    Settings,
    Library,
    Originals,
    Presets,
    Packs,
    Export,
    Inspect,
    Increment,
    Close,
    Arm,
    Cancel,
    Apply,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Task {
    Export,
    Inspect,
    Increment,
    Restore,
}

pub enum Event {
    Saved(u64),
    Inspected,
    Restored(Box<Restored>),
}

enum Outcome {
    Saved(u64),
    Review(Arc<Review>),
    Restored(Box<Restored>),
}

pub struct Backups {
    pub selected: Selection,
    pub summary: Summary,
    pub confirming: bool,
    pub scroll: f32,
    pub success: Option<String>,
    pub error: Option<String>,
    review: Option<Arc<Review>>,
    job: Option<(Task, JoinHandle<Result<Outcome>>)>,
}

impl Default for Backups {
    fn default() -> Self {
        Self {
            selected: Selection::STANDARD,
            summary: Summary::default(),
            confirming: false,
            scroll: 0.0,
            success: None,
            error: None,
            review: None,
            job: None,
        }
    }
}

impl Backups {
    pub fn available(&self) -> Selection {
        self.review.as_ref().map_or(Selection::ALL, |review| review.available)
    }

    pub fn depth(&self) -> usize {
        self.review.as_ref().map_or(0, |review| review.manifests.len())
    }

    pub fn task(&self) -> Option<Task> {
        self.job.as_ref().map(|(task, _)| *task)
    }

    pub fn writing(&self) -> bool {
        matches!(self.task(), Some(Task::Export | Task::Increment | Task::Restore))
    }

    pub fn change(&mut self, command: Command) -> Result<()> {
        ensure!(self.job.is_none(), "backup busy");
        self.success = None;
        self.error = None;
        self.confirming = false;
        let mut selected = self.selected;
        match command {
            Command::Settings => selected.settings = !selected.settings,
            Command::Library => selected.library = !selected.library,
            Command::Originals => selected.originals = !selected.originals,
            Command::Presets => selected.presets = !selected.presets,
            Command::Packs => selected.packs = !selected.packs,
            Command::Close => {
                *self = Self::default();
                return Ok(());
            }
            Command::Cancel => return Ok(()),
            Command::Arm if self.review.is_some() && selected.any() => {
                self.confirming = true;
                self.scroll = f32::MAX;
                return Ok(());
            }
            _ => anyhow::bail!("invalid backup action"),
        }
        if let Some(review) = &self.review {
            self.summary = review.summary(selected)?;
        }
        self.selected = selected;
        Ok(())
    }

    pub fn start(
        &mut self,
        task: Task,
        store: Store,
        settings: Settings,
        mut paths: Vec<PathBuf>,
        skins: Option<crate::skins::Backup>,
    ) -> Result<()> {
        ensure!(self.job.is_none(), "backup busy");
        let selection = self.selected;
        if task != Task::Inspect {
            ensure!(selection.any(), "select at least one category");
        }
        if task == Task::Restore {
            ensure!(self.confirming, "preview and confirm the restore");
            if selection.settings {
                let before = self.review.as_ref().context("preview required")?.current;
                ensure!(before == settings, "settings changed since preview");
            }
        }
        let review = match task {
            Task::Restore | Task::Increment => Some(self.review.clone().context("select the backup chain")?),
            _ => None,
        };
        self.error = None;
        self.success = None;
        self.confirming = false;
        self.scroll = 0.0;
        let worker = Builder::new().name("urg-backup".into()).spawn(move || match task {
            Task::Export | Task::Increment => {
                let path = paths.pop().context("no destination")?;
                let size = io::export(&path, &store, settings, selection, review.as_deref(), skins.as_ref())?;
                Ok(Outcome::Saved(size))
            }
            Task::Inspect => Ok(Outcome::Review(Arc::new(Review::inspect(
                paths, &store, settings, skins,
            )?))),
            Task::Restore => {
                let preview = review.context("missing preview")?;
                Ok(Outcome::Restored(Box::new(preview.restore(&store, selection)?)))
            }
        })?;
        self.job = Some((task, worker));
        Ok(())
    }

    pub fn poll(&mut self) -> Option<(Task, Result<Event>)> {
        if !self.job.as_ref()?.1.is_finished() {
            return None;
        }
        let (task, worker) = self.job.take()?;
        let result = worker
            .join()
            .map_err(|_| anyhow::anyhow!("backup worker failed"))
            .and_then(|result| result)
            .and_then(|outcome| match outcome {
                Outcome::Review(review) => {
                    // Calibration and display settings are device-specific. Require explicit opt-in.
                    let selected = Selection {
                        settings: false,
                        presets: false,
                        packs: false,
                        ..review.available
                    };
                    self.summary = review.summary(selected)?;
                    self.selected = selected;
                    self.review = Some(review);
                    Ok(Event::Inspected)
                }
                Outcome::Saved(bytes) => Ok(Event::Saved(bytes)),
                Outcome::Restored(result) => Ok(Event::Restored(result)),
            });
        if task == Task::Restore || (task == Task::Increment && result.is_ok()) {
            self.review = None;
            self.selected = Selection::STANDARD;
            self.summary = Summary::default();
        }
        Some((task, result))
    }
}

impl crate::model::Model {
    pub fn missing_originals(&self, packages: usize) -> String {
        self.count(
            packages,
            "个谱包待补原件",
            "package missing originals",
            "packages missing originals",
        )
    }

    pub fn restore_protected(&self) -> bool {
        let selected = self.backups.selected;
        self.profile.safe_mode() && (selected.settings || selected.presets || selected.packs)
    }

    // File pickers, shortcuts and delayed clicks must obey the same rules as the displayed form.
    pub fn can_backup(&self, command: Command) -> bool {
        let state = &self.backups;
        if self.page != crate::model::Page::Backups || state.task().is_some() {
            return false;
        }
        if command != Command::Cancel && (self.library.busy() || self.library.temporary() || self.skins.busy()) {
            return false;
        }
        let review = state.depth() != 0;
        let selected = state.selected.any();
        let can_restore = review && selected && !self.restore_protected();
        match command {
            Command::Library => state.available().library,
            Command::Originals => state.available().originals,
            Command::Settings => state.available().settings,
            Command::Presets => state.available().presets && !self.skins.disabled(),
            Command::Packs => state.available().packs && !self.skins.disabled(),
            Command::Inspect => !review,
            Command::Export => !review && selected,
            Command::Close => review && !state.confirming,
            Command::Increment => review && !state.confirming && selected,
            Command::Arm => can_restore && !state.confirming,
            Command::Apply => can_restore && state.confirming,
            Command::Cancel => state.confirming,
        }
    }

    pub fn start_backup(&mut self, task: Task, paths: Vec<PathBuf>) -> Result<()> {
        ensure!(
            task != Task::Restore || !self.restore_protected(),
            self.t(
                "请退出安全模式或取消恢复偏好设置",
                "Leave safe mode or deselect preferences."
            )
        );
        ensure!(
            !self.library.busy() && !self.skins.busy() && self.backups.task().is_none(),
            self.t("请等待上一次曲库操作完成", "Wait for the library operation to finish.")
        );
        let store = self
            .library
            .backend()
            .context(self.t("请使用可写的本地数据目录", "Use a writable local data folder."))?;
        if task != Task::Inspect && self.backups.selected.settings {
            self.profile
                .flush()
                .and_then(|()| self.profile.verify())
                .map_err(|issue| anyhow::anyhow!(issue.message(self.settings.language)))?;
        }
        if task == Task::Restore {
            self.pause();
        }
        self.backups
            .start(task, store, self.profile.settings(), paths, self.skins.backup())
            .map_err(|_| {
                anyhow::anyhow!(self.t("无法开始，请检查选择并重新预览", "Check selection and preview again."))
            })
    }

    pub fn poll_backup(&mut self) -> bool {
        let Some((task, result)) = self.backups.poll() else {
            return false;
        };
        let result = result.and_then(|event| match event {
            Event::Inspected => Ok(self
                .t("已读取清单，选择要恢复的内容", "Choose data to restore or back up.")
                .into()),
            Event::Saved(bytes) => Ok(format!(
                "{} · {:.2} MiB",
                self.t("已保存备份", "Backup saved"),
                bytes as f64 / 1048576.0
            )),
            Event::Restored(outcome) => self.finish_restore(*outcome),
        });
        use urg_client::diagnostics::Event as Log;
        self.logs.record(match (&result, task) {
            (Err(_), _) => Log::BackupFailed,
            (_, Task::Inspect) => Log::Inspected,
            (_, Task::Restore) => Log::Restored,
            (_, Task::Export | Task::Increment) => Log::BackupReady,
        });
        match result {
            Ok(message) => self.backups.success = Some(message),
            Err(error) => {
                let message = if let Some(issue) = error.downcast_ref::<PartialRestore>() {
                    let reason = issue.settings.message(self.settings.language);
                    let completed = match (issue.library, issue.skins) {
                        (true, true) => self.t("曲库已合并，皮肤已恢复", "Library merged and skins restored"),
                        (true, false) => self.t("曲库已合并", "Library merged"),
                        (false, true) => self.t("皮肤已恢复", "Skins restored"),
                        (false, false) => "",
                    };
                    if completed.is_empty() {
                        reason.to_owned()
                    } else {
                        format!("{completed} · {reason}")
                    }
                } else {
                    match task {
                        Task::Inspect if error.is::<io::UnreadableOriginal>() => self.t(
                            "无法核对本机原件，请检查文件和读取权限",
                            "Check local originals and read permissions.",
                        ),
                        Task::Inspect => self.t(
                            "无法读取，请选择完整备份及全部后续增量",
                            "Check the full backup and all increments.",
                        ),
                        Task::Export | Task::Increment => self.t(
                            "未保存，请选择新文件并检查空间和原件",
                            "Choose a new file. Check free space and originals.",
                        ),
                        Task::Restore => self.t(
                            "恢复未完成，请检查文件和曲库后重新预览",
                            "Restore failed. Check files and preview again.",
                        ),
                    }
                    .to_owned()
                };
                self.backups.error = Some(message);
            }
        }
        if self.page != crate::model::Page::Backups
            && let Some(message) = self.backups.error.as_ref().or(self.backups.success.as_ref())
        {
            self.tell(message.clone());
        }
        true
    }

    fn finish_restore(&mut self, restored: Restored) -> Result<String> {
        let previous = self.view_settings();
        let library = restored.entries.is_some();
        if restored.skins {
            self.reload_skins();
        }
        if let Some(entries) = restored.entries {
            self.library.restored(entries, self.song.as_mut())?;
            self.apply_view_speeds()?;
            if previous.layout_choices() != self.view_settings().layout_choices() {
                self.remap_layout();
            }
        }
        if let Some((expected, next)) = restored.settings {
            let previous = self.view_settings();
            self.profile
                .restore(expected, next)
                .map_err(|settings| PartialRestore {
                    settings,
                    library,
                    skins: restored.skins,
                })?;
            let now = self.clock();
            if let Some(song) = &mut self.song {
                song.player.set_rate(now, next.rate)?;
                song.player.set_auto(next.auto);
            }
            // The worker merged portable preferences into the stored profile. The running session
            // may have stricter, temporary device settings, e.g. a disabled video decoder.
            self.settings = crate::model::Settings {
                video: self.settings.video,
                renderer: self.settings.renderer,
                compatibility: self.settings.compatibility,
                ..next
            };
            self.apply_view_speeds()?;
            if previous.layout_choices() != self.view_settings().layout_choices() {
                self.remap_layout();
            }
        }
        let mut message = self.t("恢复完成", "Restore complete").to_owned();
        if restored.summary.missing > 0 {
            message = format!("{message} · {}", self.missing_originals(restored.summary.missing));
        }
        let repairs = restored.summary.repairs;
        if repairs > 0 {
            let kept = self.count(repairs, "份损坏副本已保留", "damaged copy kept", "damaged copies kept");
            message = format!("{message} · {kept}");
        }
        Ok(message)
    }
}

#[derive(Debug, thiserror::Error)]
#[error("could not restore settings")]
struct PartialRestore {
    settings: crate::profile::Issue,
    library: bool,
    skins: bool,
}

#[cfg(test)]
mod tests;

#[cfg(test)]
pub(crate) use tests::{backup_review, drain as drain_backup};
