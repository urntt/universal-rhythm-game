//! What the results screen saves of a run (D163), as VISION's results and replay settings describe it: the score
//! goes into the play history, the input replay and the video recording are each kept or dropped on their own, and
//! the player can keep the score without the replay.
//!
//! [`plan`] turns the player's [`Settings`] and the run into one [`Choice`] for each of the three. A [`Choice::Ask`]
//! is a question on the results screen; its `suggested` answer is the one the screen selects first, yes for a new
//! personal best or a full combo, since those are the runs players most often want to watch again.
//!
//! ```
//! use urg_gameplay::history::{History, Playfield, Record, System};
//! use urg_gameplay::results::{plan, Choice, Run, Settings};
//!
//! let record = Record {
//!     played_at: 1_000,
//!     chart: "hash".to_owned(),
//!     playfield: Playfield::Ring,
//!     system: System::Achievement,
//!     score: 99.5,
//!     full_combo: false,
//!     all_perfect: false,
//!     cleared: true,
//!     mods: vec![],
//!     source: None,
//! };
//! let run = Run { record: &record, has_replay: true, has_video: false };
//! let plan = plan(&Settings::default(), &History::new(), &run);
//! assert!(plan.is_new_best);
//! assert_eq!(plan.score, Choice::Save);
//! assert_eq!(plan.replay, Choice::Ask { suggested: true });
//! assert_eq!(plan.video, Choice::Skip);
//! ```

use serde::{Deserialize, Serialize};

use crate::history::{History, Record};
use crate::mods::Mod;

/// When to add a run's score to the play history.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ScoreSaving {
    /// Every run, the default: the history keeps every run and the personal best counts only the runs whose mods
    /// allow it, so nothing needs asking.
    #[default]
    Always,
    /// Every run, but ask first when a mod keeps it from counting toward the personal best, such as auto play or
    /// practice.
    AskWithEasierMods,
    /// Only runs that can count toward the personal best; the others are dropped without asking.
    OnlyCounting,
}

/// When to keep a run's input replay or video recording.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FileSaving {
    /// Ask on the results screen, the default as VISION says.
    #[default]
    Ask,
    /// Keep it without asking.
    Always,
    /// Keep it without asking for a new personal best or a full combo, and ask for the other runs.
    AlwaysForHighlights,
    /// Drop it without asking.
    Never,
}

/// The player's results settings.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// When to save the score.
    pub score: ScoreSaving,
    /// When to keep the input replay.
    pub replay: FileSaving,
    /// When to keep the video recording.
    pub video: FileSaving,
}

/// A run that just ended.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Run<'a> {
    /// Its record, as it would go into the history.
    pub record: &'a Record,
    /// Whether an input replay was recorded. A run under auto play has none worth keeping.
    pub has_replay: bool,
    /// Whether the screen and sound were recorded.
    pub has_video: bool,
}

/// What to do with one thing the run left.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "choice", rename_all = "snake_case")]
pub enum Choice {
    /// Save it without asking.
    Save,
    /// Drop it without asking.
    Skip,
    /// Ask the player, with `suggested` selected first.
    Ask {
        /// Whether yes is selected first.
        suggested: bool,
    },
}

/// What the results screen does with a run.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Plan {
    /// Whether the run beats the personal best of its chart, playfield and scoring system, or sets the first one.
    pub is_new_best: bool,
    /// The score.
    pub score: Choice,
    /// The input replay.
    pub replay: Choice,
    /// The video recording.
    pub video: Choice,
}

/// What to do with the score, the replay and the recording of `run`, given the runs already in `history`.
pub fn plan(settings: &Settings, history: &History, run: &Run<'_>) -> Plan {
    let record = run.record;
    let counts = record.counts_for_best();
    let is_new_best = counts
        && history
            .best(&record.chart, record.playfield, record.system)
            .is_none_or(|best| record.score > best.score);
    let is_highlight = is_new_best || (counts && record.full_combo);
    let score = match settings.score {
        ScoreSaving::Always => Choice::Save,
        ScoreSaving::AskWithEasierMods if !counts => Choice::Ask { suggested: true },
        ScoreSaving::AskWithEasierMods => Choice::Save,
        ScoreSaving::OnlyCounting if counts => Choice::Save,
        ScoreSaving::OnlyCounting => Choice::Skip,
    };
    let is_auto = record.mods.iter().any(|item| matches!(item, Mod::AutoPlay));
    let file = |saving: FileSaving, exists: bool| match saving {
        _ if !exists => Choice::Skip,
        FileSaving::Ask => Choice::Ask {
            suggested: is_highlight,
        },
        FileSaving::Always => Choice::Save,
        FileSaving::AlwaysForHighlights if is_highlight => Choice::Save,
        FileSaving::AlwaysForHighlights => Choice::Ask { suggested: false },
        FileSaving::Never => Choice::Skip,
    };
    Plan {
        is_new_best,
        score,
        replay: file(settings.replay, run.has_replay && !is_auto),
        video: file(settings.video, run.has_video),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::history::{Playfield, System};

    fn record(played_at: i64, score: f64, mods: Vec<Mod>) -> Record {
        Record {
            played_at,
            chart: "a".to_owned(),
            playfield: Playfield::Ring,
            system: System::Achievement,
            score,
            full_combo: false,
            all_perfect: false,
            cleared: true,
            mods,
            source: None,
        }
    }

    fn run(record: &Record) -> Run<'_> {
        Run {
            record,
            has_replay: true,
            has_video: true,
        }
    }

    #[test]
    fn only_a_higher_counting_score_is_a_new_best() {
        let history = History::from_records(vec![record(1, 99.0, vec![])]);
        let settings = Settings::default();
        let higher = record(2, 99.5, vec![]);
        let equal = record(2, 99.0, vec![]);
        let easier = record(2, 100.5, vec![Mod::Practice]);
        assert!(plan(&settings, &history, &run(&higher)).is_new_best);
        assert!(!plan(&settings, &history, &run(&equal)).is_new_best);
        assert!(!plan(&settings, &history, &run(&easier)).is_new_best);
        let other_system = Record {
            system: System::Million,
            ..record(2, 1.0, vec![])
        };
        assert!(plan(&settings, &history, &run(&other_system)).is_new_best);
    }

    #[test]
    fn scores_are_saved_or_asked_about_by_the_setting() {
        let history = History::new();
        let easier = record(1, 99.0, vec![Mod::AutoPlay]);
        let counting = record(1, 99.0, vec![]);
        let with = |score| Settings {
            score,
            ..Settings::default()
        };
        assert_eq!(plan(&Settings::default(), &history, &run(&easier)).score, Choice::Save);
        let ask = with(ScoreSaving::AskWithEasierMods);
        assert_eq!(
            plan(&ask, &history, &run(&easier)).score,
            Choice::Ask { suggested: true }
        );
        assert_eq!(plan(&ask, &history, &run(&counting)).score, Choice::Save);
        let only = with(ScoreSaving::OnlyCounting);
        assert_eq!(plan(&only, &history, &run(&easier)).score, Choice::Skip);
        assert_eq!(plan(&only, &history, &run(&counting)).score, Choice::Save);
    }

    #[test]
    fn files_follow_their_own_settings() {
        let history = History::from_records(vec![record(1, 100.0, vec![])]);
        let plain = record(2, 98.0, vec![]);
        let full_combo = Record {
            full_combo: true,
            ..record(2, 98.0, vec![])
        };
        let settings = Settings {
            replay: FileSaving::AlwaysForHighlights,
            video: FileSaving::Never,
            ..Settings::default()
        };
        let plain_plan = plan(&settings, &history, &run(&plain));
        assert_eq!(plain_plan.replay, Choice::Ask { suggested: false });
        assert_eq!(plain_plan.video, Choice::Skip);
        assert_eq!(plan(&settings, &history, &run(&full_combo)).replay, Choice::Save);
        let asked = plan(&Settings::default(), &history, &run(&full_combo));
        assert_eq!(asked.replay, Choice::Ask { suggested: true });
        assert_eq!(asked.video, Choice::Ask { suggested: true });
        let always = Settings {
            video: FileSaving::Always,
            ..Settings::default()
        };
        assert_eq!(plan(&always, &history, &run(&plain)).video, Choice::Save);
    }

    #[test]
    fn missing_files_and_auto_play_replays_are_skipped() {
        let history = History::new();
        let auto = record(1, 101.0, vec![Mod::AutoPlay]);
        let settings = Settings {
            replay: FileSaving::Always,
            video: FileSaving::Always,
            ..Settings::default()
        };
        let auto_plan = plan(&settings, &history, &run(&auto));
        assert_eq!(auto_plan.replay, Choice::Skip);
        assert_eq!(auto_plan.video, Choice::Save);
        let plain = record(1, 99.0, vec![]);
        let without = Run {
            record: &plain,
            has_replay: false,
            has_video: false,
        };
        let plan = plan(&settings, &history, &without);
        assert_eq!((plan.replay, plan.video), (Choice::Skip, Choice::Skip));
    }

    #[test]
    fn settings_read_from_partial_json() {
        let settings: Settings = serde_json::from_str(r#"{"replay": "never"}"#).unwrap();
        assert_eq!(settings.replay, FileSaving::Never);
        assert_eq!(settings.score, ScoreSaving::Always);
        assert_eq!(
            serde_json::to_string(&Choice::Ask { suggested: true }).unwrap(),
            r#"{"choice":"ask","suggested":true}"#
        );
    }
}
