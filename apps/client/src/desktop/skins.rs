//! Desktop host for the shared play-skin catalog and preset editor.

mod labels;
mod store;

#[cfg(test)]
pub(crate) mod tests;

use std::path::PathBuf;

use urg_client::Sound;
use urg_client::skins::{Assignment, Context, Edit, EditError, Selection};
use urg_resources::mix::{Conflicts, Decision, Scope};
use urg_resources::skin::{Component, Prefer, Source};

pub(crate) use self::store::backup::Backup;
use self::store::{Change, Failure, Store};
use crate::editor::Editor;
use crate::model::{Model, Page, Popup};
use crate::profile::Profile;
use crate::worker::{Wake, Worker};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Tab {
    #[default]
    Mix,
    Presets,
    Packs,
    Confirm,
    Sources,
    Fallback,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Command {
    Show(Tab),
    Install,
    InstallFolder,
    Scope,
    Source,
    Apply,
    Follow,
    Scale(Component),
    Priority(Option<Component>),
    Listen(Sound),
    Target,
    Preset,
    EditName,
    Copy,
    Pack,
    Remove,
    Resolve(Decision),
}

pub struct Pending {
    pub conflict: Conflicts,
    scope: Scope,
    id: String,
}

#[derive(Default)]
pub struct SoundUsage {
    pub chart: usize,
    pub player: usize,
    pub builtin: usize,
    pub damaged: usize,
}

#[derive(Default)]
pub struct Skins {
    pub sounds: std::collections::BTreeMap<Sound, SoundUsage>,
    pub lines: urg_client::skins::LineUsage,
    store: Store,
    pub wake: Wake,
    context: Context,
    task: Option<Worker<std::result::Result<Store, Failure>>>,
    preparing: Context,
    writing: bool,
    error: Option<Failure>,
    disabled: bool,
    pub editor: Option<Editor>,
    pub name: String,
    copying: bool,
    pub tab: Tab,
    pub settings_return: Option<f32>,
    pub pending: Option<Pending>,
    pub selections: Vec<Selection>,
    usage: Vec<urg_client::skins::LayerUsage>,
    selected: Option<Scope>,
    source: Option<String>,
    pack: Option<String>,
    target: Option<Assignment>,
}

impl Skins {
    pub(crate) fn backup(&self) -> Option<Backup> {
        if self.busy() || self.disabled {
            return None;
        }
        self.store.backup()
    }

    pub fn open(profile: &Profile) -> Self {
        match Store::open(profile) {
            Ok(store) => Self {
                store,
                disabled: profile.safe_mode() || profile.read_only(),
                ..Self::default()
            },
            Err(error) => Self {
                error: Some(error),
                disabled: true,
                ..Self::default()
            },
        }
    }

    pub fn busy(&self) -> bool {
        self.task.is_some()
    }

    pub fn writing(&self) -> bool {
        self.writing
    }

    pub fn disabled(&self) -> bool {
        self.disabled
    }

    pub fn ready(&self) -> Option<std::sync::Arc<urg_client::skins::Skin>> {
        self.store.ready.clone()
    }

    pub fn row(&self) -> Option<&Selection> {
        self.selections
            .iter()
            .find(|row| Some(row.scope) == self.selected)
            .or_else(|| self.selections.first())
    }

    pub fn selected_source(&self) -> Option<&str> {
        let row = self.row()?;
        self.source
            .as_ref()
            .filter(|id| row.available.contains(id))
            .or_else(|| row.selected.as_ref().filter(|id| row.available.contains(id)))
            .or_else(|| row.available.first())
            .map(String::as_str)
    }

    pub fn target(&self) -> Assignment {
        self.target
            .unwrap_or_else(|| self.store.book().current(&self.context).1)
    }

    fn priorities(component: Option<Component>) -> &'static [Option<Prefer>] {
        if component.is_some() {
            &[None, Some(Prefer::Chart), Some(Prefer::Player)]
        } else {
            &[Some(Prefer::Chart), Some(Prefer::Player)]
        }
    }

    // Recount on entry or composition changes only. Never traverse the chart during a popup redraw.
    fn sound_usage(&mut self, view: &urg_client::View) {
        self.sounds.clear();
        let empty = urg_client::skins::HitSounds::default();
        let sounds = self.store.ready.as_ref().map_or(&empty, |skin| &skin.sounds);
        let clips = view.clips();
        for cue in view.cues() {
            let playable = cue
                .custom
                .is_some_and(|index| clips.get(index).is_some_and(Option::is_some));
            let row = self.sounds.entry(cue.sound).or_default();
            match sounds.source(cue.sound, playable) {
                Source::Chart => row.chart += 1,
                Source::Player => row.player += 1,
                Source::Default => row.builtin += 1,
            }
            row.damaged += usize::from(cue.custom.is_some() && !playable);
        }
    }

    fn begin(&mut self, change: Change) {
        if self.busy() || (self.disabled && !matches!(change, Change::Refresh)) {
            return;
        }
        // The original encoded media and the live texture are shared with this cheap candidate.
        let store = self.store.clone();
        let context = self.context.clone();
        self.preparing = context.clone();
        let writing = !matches!(change, Change::Refresh);
        match self
            .wake
            .spawn("play-skins", move || Ok(store.changed(&context, change)))
        {
            Ok(task) => {
                self.task = Some(task);
                self.writing = writing;
                self.error = None;
            }
            Err(_) => self.error = Some(Failure::Interrupted),
        }
    }

    pub fn install(&mut self, path: PathBuf) {
        self.begin(Change::Install { path, directory: false });
    }

    pub fn install_folder(&mut self, path: PathBuf) {
        self.begin(Change::Install { path, directory: true });
    }
}

impl Model {
    pub(super) fn reload_skins(&mut self) {
        let mut restored = Skins::open(&self.profile);
        restored.wake = self.skins.wake.clone();
        self.skins = restored;
        self.forget_hit_sounds();
        self.refresh_skin();
    }

    pub(super) fn update_skin_rows(&mut self) {
        let Some(song) = &self.song else { return };
        let view = song.player.view();
        let counts = view.play_skin_counts(self.view_settings().grade_style(view.is_ring()));
        let skins = &mut self.skins;
        let profile = skins.store.book().profile(&skins.context);
        skins.lines = song.player.view().line_textures().usage(skins.store.ready.as_deref());
        if skins.tab == Tab::Sources {
            skins.sound_usage(song.player.view());
        }
        skins.usage = skins
            .store
            .ready
            .as_ref()
            .map_or_else(Vec::new, |skin| skin.usage(&counts, skins.lines.builtin));
        skins.selections = skins.store.catalog.selections(&profile, &counts);
        if !skins.selections.iter().any(|row| Some(row.scope) == skins.selected) {
            skins.selected = None;
        }
    }

    /// A remap can change counts without changing the playfield or song.
    pub(super) fn refresh_skin(&mut self) {
        let Some(song) = &self.song else { return };
        let key = self.library.active().map(|entry| entry.card.id.as_str());
        let context = Context::new(song.player.view().field(), key, song.player.id());
        let skins = &mut self.skins;
        let switched = context != skins.context;
        let recompose = switched
            && (skins.context.field.is_empty()
                || skins.store.book().profile(&context) != skins.store.book().profile(&skins.context));
        skins.context = context;
        skins.pending = None;
        if switched {
            skins.target = None;
            skins.tab = Tab::Mix;
            skins.editor = None;
            skins.name.clear();
        }
        if self.popup == Some(Popup::Skins) {
            self.menu = None;
        }
        if recompose && !skins.store.empty() {
            skins.store.ready = None;
            skins.begin(Change::Refresh);
            self.forget_hit_sounds();
        }
        self.update_skin_rows();
    }

    pub(super) fn poll_skins(&mut self) -> bool {
        let skins = &mut self.skins;
        let Some(done) = skins.task.as_ref().and_then(Worker::poll) else {
            return false;
        };
        skins.task = None;
        skins.writing = false;
        let different_context = skins.preparing != skins.context;
        let previous = skins.ready();
        match done.unwrap_or(Err(Failure::Interrupted)) {
            Ok(mut store) => {
                if !different_context && let Some(id) = &store.installed {
                    skins.source = Some(id.clone());
                    skins.pack = Some(id.clone());
                    skins.selected = None;
                }
                if different_context {
                    // Keep a completed explicit save. Never display its pixels on a later chart.
                    store.ready = None;
                }
                if skins.copying {
                    skins.name.clear();
                }
                skins.error = store.warning;
                skins.store = store;
            }
            Err(error) => skins.error = Some(error),
        }
        skins.copying = false;
        if different_context && !skins.store.empty() {
            skins.begin(Change::Refresh);
        }
        let empty = urg_client::skins::HitSounds::default();
        let old = previous.as_ref().map_or(&empty, |skin| &skin.sounds);
        let new = skins.store.ready.as_ref().map_or(&empty, |skin| &skin.sounds);
        if !old.same_bank(new) {
            self.refresh_hit_sounds();
        }
        self.update_skin_rows();
        true
    }

    fn skin_tab(&mut self, tab: Tab) {
        if tab == Tab::Sources
            && let Some(song) = &self.song
        {
            self.skins.sound_usage(song.player.view());
        }
        self.skins.tab = tab;
        self.skins.editor = None;
        self.skins.pending = None;
        self.popup_scroll = 0.0;
        self.menu = None;
    }

    fn change_skin(&mut self, edit: Edit) {
        let Some(song) = &self.song else { return };
        let view = song.player.view();
        let counts = view.play_skin_counts(self.view_settings().grade_style(view.is_ring()));
        let skins = &mut self.skins;
        match skins.store.book().edited(&skins.context, &counts, edit.clone()) {
            Ok(book) => {
                skins.pending = None;
                skins.begin(Change::Edit(book));
                if matches!(edit, Edit::Copy { .. }) {
                    skins.copying = skins.writing;
                    skins.editor = None;
                }
            }
            Err(EditError::Conflicts(conflict)) => {
                if let Edit::Pick { scope, id, .. } = edit {
                    skins.pending = Some(Pending { conflict, scope, id });
                    self.popup_scroll = 0.0;
                }
            }
            Err(EditError::Name) => self.tell(self.t(
                "请输入不同的预设名，最多 48 个字符",
                "Use a unique name up to 48 characters.",
            )),
            Err(_) => self.tell(self.t("无法应用皮肤设置", "Could not apply this skin setting.")),
        }
    }

    pub(super) fn skin_action(&mut self, cmd: Command, picked: Option<usize>) {
        if self.page != Page::Player || self.popup != Some(Popup::Skins) || self.skins.busy() || self.skins.disabled() {
            return;
        }
        let skins = &mut self.skins;
        let edit = match cmd {
            Command::Show(tab) => return self.skin_tab(tab),
            Command::Install | Command::InstallFolder => return,
            Command::Scope => {
                if let Some(row) = picked.and_then(|i| skins.selections.get(i)) {
                    skins.selected = Some(row.scope);
                    skins.source = None;
                }
                return;
            }
            Command::Source => {
                skins.source = picked.and_then(|i| skins.row()?.available.get(i)).cloned();
                return;
            }
            Command::Apply => {
                let (Some(row), Some(id)) = (skins.row(), skins.selected_source()) else {
                    return;
                };
                Edit::Pick {
                    scope: row.scope,
                    id: id.into(),
                    decision: Decision::Ask,
                }
            }
            Command::Follow => {
                let Some(row) = skins.row() else { return };
                Edit::Inherit { scope: row.scope }
            }
            Command::Resolve(decision) => {
                let Some(pending) = skins.pending.take() else { return };
                if decision == Decision::Ask {
                    return;
                }
                Edit::Pick {
                    scope: pending.scope,
                    id: pending.id,
                    decision,
                }
            }
            Command::Priority(component) => {
                let Some(&prefer) = picked.and_then(|i| Skins::priorities(component).get(i)) else {
                    return;
                };
                Edit::Priority { component, prefer }
            }
            Command::Listen(role) => {
                if skins.tab == Tab::Sources
                    && let Some(skin) = skins.ready()
                    && let Some(Ok(sample)) = skin.sounds.sample(role)
                    && let Err(error) = self.audition_skin(sample.clip.clone())
                {
                    self.tell_output(error.to_string());
                }
                return;
            }
            Command::Scale(component) => {
                let Some(percent) = picked
                    .and_then(|i| u16::try_from(i).ok())
                    .and_then(|i| i.checked_add(25))
                else {
                    return;
                };
                Edit::Scale { component, percent }
            }
            Command::Target => {
                skins.target = picked.and_then(|i| skins.targets().get(i).copied());
                return;
            }
            Command::Preset => {
                let names = skins.preset_choices();
                let Some(name) = picked.and_then(|i| names.get(i)) else {
                    return;
                };
                Edit::Use {
                    target: skins.target(),
                    name: name.map(str::to_owned),
                }
            }
            Command::EditName => {
                skins.editor = Some(Editor::at_end(&skins.name));
                return;
            }
            Command::Copy => Edit::Copy {
                target: skins.target(),
                name: skins.name.clone(),
            },
            Command::Pack => {
                skins.pack = picked.and_then(|i| skins.pack_ids().get(i).map(|id| (*id).to_owned()));
                return;
            }
            Command::Remove => {
                let Some(id) = skins.pack_id().map(str::to_owned) else {
                    return;
                };
                skins.begin(Change::Remove(id));
                return self.skin_tab(Tab::Packs);
            }
        };
        self.change_skin(edit);
    }
}
