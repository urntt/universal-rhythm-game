//! Noticing that the app stopped unexpectedly, and VISION's safe mode for finding what stops it from starting.
//!
//! The host keeps a [`Launches`] record on disk and saves it after every change. At start it calls
//! [`Launches::start`], which tells it how the last run ended: cleanly, during start-up, or later. As start-up goes
//! on it calls [`Launches::reach`] with each stage, and [`Launches::ready`] once the app can be used; when the player
//! quits, [`Launches::exit`]. A run that never got to `exit` stopped unexpectedly, and one that never got to
//! `ready` failed to start.
//!
//! After a failed start the host offers safe mode. In safe mode every third-party plugin, the custom skin and the
//! advanced graphics options are off, but the settings keep them: [`SafeMode`] says which of them the player has
//! turned back on, one at a time, to see which one brings the failure back. When a safe-mode run fails again, the
//! item turned back on last is the [`StartCheck::suspect`].
//!
//! ```
//! use urg_storage::launch::{Item, Launches};
//!
//! let mut launches = Launches::default();
//! launches.start(1_000, "0.1.0", None);
//! launches.reach("renderer");
//! // The app stops here. On the next start:
//! let check = launches.start(2_000, "0.1.0", None);
//! assert!(check.failed_to_start && check.offer_safe_mode);
//! assert_eq!(check.stage.as_deref(), Some("renderer"));
//! ```

use serde::{Deserialize, Serialize};

/// How many runs a record keeps, newest last.
pub const KEPT_RUNS: usize = 20;

/// What safe mode turns off.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ItemKind {
    /// A third-party plugin.
    Plugin,
    /// The custom skin, or a resource pack.
    Skin,
    /// An advanced graphics option, such as a renderer or post-processing.
    Graphics,
}

/// One thing safe mode turns off, by kind and the host's ID for it.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct Item {
    /// What it is.
    pub kind: ItemKind,
    /// The host's ID for it, such as a plugin ID or a setting's name.
    pub id: String,
}

impl Item {
    /// The item of `kind` with `id`.
    pub fn new(kind: ItemKind, id: impl Into<String>) -> Self {
        Self { kind, id: id.into() }
    }
}

/// Which of the things safe mode turns off the player has turned back on, in the order they did.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct SafeMode {
    /// The items turned back on, oldest first.
    pub enabled: Vec<Item>,
}

impl SafeMode {
    /// Whether `item` is on in this safe-mode run.
    pub fn allows(&self, item: &Item) -> bool {
        self.enabled.contains(item)
    }

    /// Turns `item` back on. It becomes the newest, and so the suspect if this run fails.
    pub fn enable(&mut self, item: Item) {
        self.enabled.retain(|enabled| *enabled != item);
        self.enabled.push(item);
    }

    /// Turns `item` off again.
    pub fn disable(&mut self, item: &Item) {
        self.enabled.retain(|enabled| enabled != item);
    }

    /// Those of `configured`, the items the settings have on, that are on in this run, in the settings' order.
    pub fn filter<'a>(&self, configured: &'a [Item]) -> Vec<&'a Item> {
        configured.iter().filter(|item| self.allows(item)).collect()
    }
}

/// One run of the app.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Run {
    /// When it started, in milliseconds since the Unix epoch.
    pub started_at: i64,
    /// The version of URG.
    pub version: String,
    /// The last start-up stage it reached, as the host names them, such as `settings` or `renderer`.
    #[serde(default)]
    pub stage: Option<String>,
    /// Whether it got through start-up.
    #[serde(default)]
    pub is_ready: bool,
    /// Whether it ended with the player quitting.
    #[serde(default)]
    pub is_clean_exit: bool,
    /// For a safe-mode run, what was turned back on.
    #[serde(default)]
    pub safe_mode: Option<SafeMode>,
}

/// What the host should know about the last run when the app starts.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StartCheck {
    /// Whether the last run stopped without the player quitting. The host says so and offers to restore unsaved
    /// work and to save a crash report.
    pub stopped_unexpectedly: bool,
    /// Whether the last run stopped during start-up.
    pub failed_to_start: bool,
    /// The last stage the failed run reached, to show the player and put in the report.
    pub stage: Option<String>,
    /// How many runs in a row, up to the last one, failed to start.
    pub failed_starts_in_a_row: usize,
    /// Whether to offer safe mode: the last run failed to start.
    pub offer_safe_mode: bool,
    /// When the last run was in safe mode and failed to start, the item turned back on last, which most likely
    /// brought the failure back.
    pub suspect: Option<Item>,
    /// Whether the last run was of another version: a failure right after an update points at the update.
    pub version_changed: bool,
}

/// The runs of the app, newest last.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Launches {
    /// The runs, at most [`KEPT_RUNS`].
    pub runs: Vec<Run>,
}

impl Launches {
    /// Inspect the last run without creating a new one. Hosts can ask whether to enter safe mode and
    /// keep the previous run untouched when the user cancels.
    pub fn check(&self, version: &str) -> StartCheck {
        let failed_starts_in_a_row = self
            .runs
            .iter()
            .rev()
            .take_while(|run| !run.is_ready && !run.is_clean_exit)
            .count();
        match self.runs.last() {
            Some(last) => {
                let failed_to_start = !last.is_ready && !last.is_clean_exit;
                StartCheck {
                    stopped_unexpectedly: !last.is_clean_exit,
                    failed_to_start,
                    stage: if failed_to_start { last.stage.clone() } else { None },
                    failed_starts_in_a_row,
                    offer_safe_mode: failed_to_start,
                    suspect: match &last.safe_mode {
                        Some(safe_mode) if failed_to_start => safe_mode.enabled.last().cloned(),
                        _ => None,
                    },
                    version_changed: last.version != version,
                }
            }
            None => StartCheck {
                stopped_unexpectedly: false,
                failed_to_start: false,
                stage: None,
                failed_starts_in_a_row: 0,
                offer_safe_mode: false,
                suspect: None,
                version_changed: false,
            },
        }
    }

    /// Starts a run at `now` of `version`, in safe mode when `safe_mode` is given, and says how the last one ended.
    pub fn start(&mut self, now: i64, version: &str, safe_mode: Option<SafeMode>) -> StartCheck {
        let check = self.check(version);
        self.runs.push(Run {
            started_at: now,
            version: version.to_owned(),
            stage: None,
            is_ready: false,
            is_clean_exit: false,
            safe_mode,
        });
        if self.runs.len() > KEPT_RUNS {
            self.runs.drain(..self.runs.len() - KEPT_RUNS);
        }
        check
    }

    /// Notes that the current run reached the start-up stage `stage`.
    pub fn reach(&mut self, stage: &str) {
        if let Some(run) = self.runs.last_mut() {
            run.stage = Some(stage.to_owned());
        }
    }

    /// Notes that the current run got through start-up.
    pub fn ready(&mut self) {
        if let Some(run) = self.runs.last_mut() {
            run.is_ready = true;
        }
    }

    /// Notes that the player quit the current run.
    pub fn exit(&mut self) {
        if let Some(run) = self.runs.last_mut() {
            run.is_clean_exit = true;
        }
    }

    /// Turns `item` back on in the current safe-mode run, so that a failure is put down to it. Does nothing outside
    /// safe mode.
    pub fn enable(&mut self, item: Item) {
        if let Some(safe_mode) = self.runs.last_mut().and_then(|run| run.safe_mode.as_mut()) {
            safe_mode.enable(item);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plugin(id: &str) -> Item {
        Item::new(ItemKind::Plugin, id)
    }

    #[test]
    fn a_clean_run_needs_nothing() {
        let mut launches = Launches::default();
        assert!(!launches.start(0, "1", None).stopped_unexpectedly);
        launches.reach("menu");
        launches.ready();
        launches.exit();
        let check = launches.start(1, "1", None);
        assert!(!check.stopped_unexpectedly && !check.offer_safe_mode && !check.version_changed);
    }

    #[test]
    fn a_crash_after_start_up_offers_no_safe_mode() {
        let mut launches = Launches::default();
        launches.start(0, "1", None);
        launches.reach("menu");
        launches.ready();
        let check = launches.start(1, "2", None);
        assert!(check.stopped_unexpectedly && !check.failed_to_start && !check.offer_safe_mode);
        assert_eq!(check.stage, None);
        assert!(check.version_changed);
    }

    #[test]
    fn checking_before_the_safe_mode_prompt_does_not_record_a_launch() {
        let mut launches = Launches::default();
        launches.start(10, "1.0.0", None);
        launches.reach("renderer");
        let previous = launches.clone();
        let check = launches.check("2.0.0");
        assert_eq!(launches, previous);
        assert!(check.offer_safe_mode && check.version_changed);
        assert_eq!(launches.start(20, "2.0.0", Some(SafeMode::default())), check);
        assert_eq!(launches.runs.len(), 2);
    }

    #[test]
    fn failed_starts_are_counted_until_one_gets_through() {
        let mut launches = Launches::default();
        for now in 0..3 {
            launches.start(now, "1", None);
            launches.reach("skin");
        }
        let check = launches.start(3, "1", None);
        assert_eq!(
            (check.failed_starts_in_a_row, check.stage.as_deref()),
            (3, Some("skin"))
        );
        launches.ready();
        launches.start(4, "1", None);
        assert_eq!(launches.start(5, "1", None).failed_starts_in_a_row, 1);
    }

    #[test]
    fn the_item_turned_back_on_last_is_the_suspect() {
        let mut launches = Launches::default();
        launches.start(0, "1", None);
        launches.start(1, "1", Some(SafeMode::default()));
        launches.enable(Item::new(ItemKind::Skin, "neon"));
        launches.enable(plugin("lyrics"));
        launches.enable(plugin("visualizer"));
        let check = launches.start(2, "1", Some(SafeMode::default()));
        assert_eq!(check.suspect, Some(plugin("visualizer")));
        // A safe-mode run that started fine blames nothing.
        launches.ready();
        launches.exit();
        assert_eq!(launches.start(3, "1", None).suspect, None);
    }

    #[test]
    fn safe_mode_keeps_only_what_was_turned_back_on() {
        let mut safe_mode = SafeMode::default();
        let configured = [plugin("a"), plugin("b"), Item::new(ItemKind::Graphics, "bloom")];
        safe_mode.enable(plugin("b"));
        safe_mode.enable(Item::new(ItemKind::Graphics, "bloom"));
        safe_mode.enable(plugin("b"));
        assert_eq!(safe_mode.enabled.last(), Some(&plugin("b")));
        assert_eq!(safe_mode.filter(&configured), [&configured[1], &configured[2]]);
        safe_mode.disable(&plugin("b"));
        assert_eq!(safe_mode.filter(&configured), [&configured[2]]);
        // Outside safe mode there is nothing to turn back on.
        let mut launches = Launches::default();
        launches.start(0, "1", None);
        launches.enable(plugin("a"));
        assert_eq!(launches.runs[0].safe_mode, None);
    }

    #[test]
    fn old_runs_are_dropped() {
        let mut launches = Launches::default();
        for now in 0..30 {
            launches.start(now, "1", None);
            launches.exit();
        }
        assert_eq!(launches.runs.len(), KEPT_RUNS);
        assert_eq!(launches.runs[0].started_at, 10);
        let json = serde_json::to_string(&launches).unwrap();
        assert_eq!(serde_json::from_str::<Launches>(&json).unwrap(), launches);
    }
}
