//! Crash-safe launch history for the first interactive window using a local profile.

mod prompt;
#[cfg(test)]
mod tests;

use std::fs::File;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use urg_platform::graphics::VSync;
use urg_storage::launch::{Item, ItemKind, KEPT_RUNS, Launches, SafeMode, StartCheck};

use crate::diagnostics::now;
use crate::gpu::Backend;
use crate::model::{Setting, Settings};
use crate::profile::{self, Issue, Profile};
use crate::{Language, Options};

const FILE: &str = "launches.json";
const LOCK: &str = ".launches.lock";
const VERSION: u32 = 1;
const PLAYER: &str = env!("CARGO_PKG_VERSION");

const RENDERER: &str = "renderer";
const FEATURES: &[(&str, (&str, &str))] = &[
    (RENDERER, ("渲染后端", "renderer")),
    ("video", ("背景视频", "background video")),
    ("effects", ("打击特效", "hit effects")),
    ("screen_effects", ("屏幕特效", "screen effects")),
    ("contacts", ("触摸轨迹", "touch trails")),
    ("vsync", ("垂直同步", "vertical sync")),
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    Loading,
    Window,
    Renderer,
    FirstFrame,
}

impl Stage {
    fn id(self) -> &'static str {
        match self {
            Self::Loading => "loading",
            Self::Window => "window",
            Self::Renderer => "renderer",
            Self::FirstFrame => "first_frame",
        }
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Archive {
    version: u32,
    history: Launches,
}

impl Archive {
    fn decode(bytes: &[u8]) -> Result<Self, Issue> {
        let archive: Self = serde_json::from_slice(bytes).map_err(|_| Issue::Invalid)?;
        // Preserve unknown nested fields from newer hosts by declining to rewrite the file.
        let valid = archive.version == VERSION
            && archive.history.runs.len() <= KEPT_RUNS
            && archive.history.runs.iter().all(|run| {
                (1..=64).contains(&run.version.len())
                    && run
                        .version
                        .bytes()
                        .all(|c| c.is_ascii_alphanumeric() || b".-+".contains(&c))
                    && run.started_at >= 0
                    && run.stage.as_deref().is_some_and(|id| prompt::stage(id).is_some())
                    && run.safe_mode.as_ref().is_none_or(|mode| {
                        mode.enabled.len() <= FEATURES.len()
                            && mode.enabled.iter().enumerate().all(|(index, item)| {
                                item.kind == ItemKind::Graphics
                                    && prompt::feature(&item.id).is_some()
                                    && !mode.enabled[..index].contains(item)
                            })
                    })
            })
            && serde_json::to_value(&archive).map_err(|_| Issue::Invalid)?
                == serde_json::from_slice::<serde_json::Value>(bytes).map_err(|_| Issue::Invalid)?;
        valid.then_some(archive).ok_or(Issue::Invalid)
    }
}

struct Journal {
    // Replacing the history file must not release the lock. The OS releases this handle even on a hard stop.
    _lease: File,
    root: PathBuf,
    previous: Option<Vec<u8>>,
    archive: Archive,
}

impl Journal {
    fn open(root: &Path) -> Result<Self, Issue> {
        let lease = profile::claim(root, LOCK)?;
        let previous = profile::read(&root.join(FILE))?;
        let archive = match &previous {
            Some(bytes) => Archive::decode(bytes)?,
            None => Archive {
                version: VERSION,
                history: Launches::default(),
            },
        };
        Ok(Self {
            _lease: lease,
            root: root.to_owned(),
            previous,
            archive,
        })
    }

    fn save(&mut self) -> Result<(), Issue> {
        let mut bytes = serde_json::to_vec(&self.archive).map_err(|_| Issue::Write)?;
        bytes.push(b'\n');
        profile::replace(&self.root, FILE, self.previous.as_deref(), &bytes)?;
        self.previous = Some(bytes);
        Ok(())
    }
}

#[derive(Default)]
pub struct Session {
    journal: Option<Journal>,
    ready: bool,
    pub unavailable: bool,
    pub interrupted: bool,
}

impl Session {
    pub fn prepare(profile: &Profile, options: &mut Options) -> Option<Self> {
        Self::begin(profile, options, prompt::offer)
    }

    fn begin(
        profile: &Profile,
        options: &mut Options,
        offer: impl FnOnce(&StartCheck, Language) -> Option<bool>,
    ) -> Option<Self> {
        let Some(root) = profile.root().filter(|_| !profile.read_only()) else {
            return Some(Self::default());
        };
        let mut journal = match Journal::open(root) {
            Ok(value) => value,
            // A secondary window neither reports nor completes the owning window's launch.
            Err(Issue::Conflict) => return Some(Self::default()),
            Err(_) => {
                return Some(Self {
                    unavailable: true,
                    ..Self::default()
                });
            }
        };
        let history = &mut journal.archive.history;
        let last = history.check(PLAYER);
        if last.offer_safe_mode && !options.safe_mode {
            let language = options.language.unwrap_or(profile.settings().language);
            options.safe_mode = offer(&last, language)?;
        }
        let mut mode = options.safe_mode.then(SafeMode::default);
        if let Some(mode) = &mut mode
            && options.renderer.is_some_and(|api| api != Backend::Auto)
        {
            mode.enable(Item::new(ItemKind::Graphics, RENDERER));
        }
        history.start(now(), PLAYER, mode);
        let mut result = Self {
            journal: Some(journal),
            interrupted: last.stopped_unexpectedly && !last.failed_to_start,
            ..Self::default()
        };
        result.reach(Stage::Loading);
        Some(result)
    }

    fn update(&mut self, change: impl FnOnce(&mut Launches)) {
        if let Some(journal) = &mut self.journal {
            change(&mut journal.archive.history);
            if journal.save().is_err() && !self.unavailable {
                eprintln!("URG: failed to update local startup history");
                self.unavailable = true;
            }
        }
    }

    pub fn reach(&mut self, stage: Stage) {
        if !self.ready {
            self.update(|history| history.reach(stage.id()));
        }
    }

    pub fn ready(&mut self) -> bool {
        if self.ready {
            return false;
        }
        self.ready = true;
        self.update(Launches::ready);
        true
    }

    pub fn finish(&mut self) {
        self.update(Launches::exit);
        self.journal = None;
    }

    pub fn trial(&mut self, control: Setting, settings: Settings) {
        let (id, enabled) = match control {
            Setting::Renderer => (RENDERER, settings.renderer != Backend::Auto),
            Setting::Video => ("video", settings.video),
            Setting::Effects => ("effects", settings.layers.effects),
            Setting::ScreenEffects => ("screen_effects", settings.screen_effects_enabled()),
            Setting::Trails => ("contacts", settings.layers.contacts),
            Setting::Vsync => ("vsync", settings.vsync.0 != VSync::On),
            _ => return,
        };
        self.update(|history| {
            let item = Item::new(ItemKind::Graphics, id);
            if enabled {
                history.enable(item);
            } else if let Some(mode) = history.runs.last_mut().and_then(|run| run.safe_mode.as_mut()) {
                mode.disable(&item);
            }
        });
    }
}
