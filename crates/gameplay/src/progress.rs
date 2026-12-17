//! What the chart details page shows of a chart's history (D174): the personal best, how many times it was played,
//! the latest runs and the progress curve, as VISION's chart details page lists them.
//!
//! [`summary`] reads the runs of one chart on one playfield in one scoring system, the same runs the personal best
//! is worked out from. The progress curve has one [`Point`] for each run that counts toward the best, with the best
//! so far, so a host can draw both the scores and the line of personal bests rising under them. Runs with mods that
//! make the chart easier still count as plays and show among the latest runs, as VISION has them kept in the
//! history; they are left off the curve, which tracks the best.
//!
//! ```
//! use urg_gameplay::history::{History, Playfield, Record, System};
//! use urg_gameplay::progress::summary;
//!
//! let record = |played_at, score| Record {
//!     played_at,
//!     chart: "hash".to_owned(),
//!     playfield: Playfield::Ring,
//!     system: System::Achievement,
//!     score,
//!     full_combo: false,
//!     all_perfect: false,
//!     cleared: score >= 80.0,
//!     mods: Vec::new(),
//!     source: None,
//! };
//! let history = History::from_records(vec![record(1_000, 75.0), record(2_000, 92.5), record(3_000, 90.0)]);
//! let summary = summary(&history, "hash", Playfield::Ring, System::Achievement);
//! assert_eq!(summary.plays, 3);
//! assert_eq!(summary.best.map(|best| best.score), Some(92.5));
//! assert_eq!(summary.first_clear_at, Some(2_000));
//! let bests: Vec<f64> = summary.progress.iter().map(|point| point.best).collect();
//! assert_eq!(bests, [75.0, 92.5, 92.5]);
//! ```

use serde::{Deserialize, Serialize};

use crate::history::{History, Playfield, Record, System};

/// How many of the latest runs the summary lists.
pub const RECENT_RUNS: usize = 10;

/// One run on the progress curve.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Point {
    /// When the run ended, in milliseconds since the Unix epoch.
    pub played_at: i64,
    /// Its score.
    pub score: f64,
    /// The personal best after it.
    pub best: f64,
    /// Whether it set a new personal best. The first run that counts always does.
    pub is_new_best: bool,
}

/// What the details page shows of a chart's history on one playfield in one scoring system.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Summary {
    /// Every run, whatever its mods.
    pub plays: usize,
    /// The personal best, as [`History::best`] picks it.
    pub best: Option<Record>,
    /// The latest runs, newest first, at most [`RECENT_RUNS`].
    pub recent: Vec<Record>,
    /// The runs that count toward the best, in order of play.
    pub progress: Vec<Point>,
    /// When the first run that counts was a clear.
    pub first_clear_at: Option<i64>,
    /// When the first run that counts was a full combo.
    pub first_full_combo_at: Option<i64>,
    /// When the first run that counts was an all perfect.
    pub first_all_perfect_at: Option<i64>,
}

/// The summary of the runs of `chart`, a content hash, on `playfield` in `system`, as the module describes.
pub fn summary(history: &History, chart: &str, playfield: Playfield, system: System) -> Summary {
    let runs: Vec<&Record> = history
        .records()
        .iter()
        .filter(|record| record.chart == chart && record.playfield == playfield && record.system == system)
        .collect();
    let mut progress = Vec::new();
    let mut best: Option<f64> = None;
    let mut firsts = [None; 3];
    for record in runs.iter().filter(|record| record.counts_for_best()) {
        let is_new_best = best.is_none_or(|best| record.score > best);
        if is_new_best {
            best = Some(record.score);
        }
        progress.push(Point {
            played_at: record.played_at,
            score: record.score,
            best: best.unwrap_or(record.score),
            is_new_best,
        });
        for (first, reached) in firsts
            .iter_mut()
            .zip([record.cleared, record.full_combo, record.all_perfect])
        {
            if reached && first.is_none() {
                *first = Some(record.played_at);
            }
        }
    }
    let [first_clear_at, first_full_combo_at, first_all_perfect_at] = firsts;
    Summary {
        plays: runs.len(),
        best: history.best(chart, playfield, system).cloned(),
        recent: runs
            .iter()
            .rev()
            .take(RECENT_RUNS)
            .map(|record| (*record).clone())
            .collect(),
        progress,
        first_clear_at,
        first_full_combo_at,
        first_all_perfect_at,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mods::Mod;

    fn record(played_at: i64, score: f64, mods: Vec<Mod>) -> Record {
        Record {
            played_at,
            chart: "a".to_owned(),
            playfield: Playfield::Lines,
            system: System::Million,
            score,
            full_combo: score >= 900_000.0,
            all_perfect: score >= 1_000_000.0,
            cleared: score >= 700_000.0,
            mods,
            source: None,
        }
    }

    #[test]
    fn easier_runs_are_plays_but_not_progress() {
        let mut other = record(5, 1_000_000.0, Vec::new());
        other.chart = "b".to_owned();
        let history = History::from_records(vec![
            record(1, 650_000.0, Vec::new()),
            record(2, 1_000_000.0, vec![Mod::AutoPlay]),
            record(3, 910_000.0, Vec::new()),
            record(4, 910_000.0, Vec::new()),
            other,
        ]);
        let summary = summary(&history, "a", Playfield::Lines, System::Million);
        assert_eq!(summary.plays, 4);
        assert_eq!(
            summary.recent.iter().map(|run| run.played_at).collect::<Vec<_>>(),
            [4, 3, 2, 1]
        );
        assert_eq!(
            summary
                .progress
                .iter()
                .map(|point| point.is_new_best)
                .collect::<Vec<_>>(),
            [true, true, false]
        );
        assert_eq!(summary.best.map(|best| best.played_at), Some(3));
        assert_eq!(
            (summary.first_clear_at, summary.first_full_combo_at),
            (Some(3), Some(3))
        );
        assert_eq!(summary.first_all_perfect_at, None);
    }

    #[test]
    fn only_the_latest_runs_are_listed() {
        let history = History::from_records((0..25).map(|at| record(at, 800_000.0, Vec::new())).collect());
        let summary = summary(&history, "a", Playfield::Lines, System::Million);
        assert_eq!(summary.recent.len(), RECENT_RUNS);
        assert_eq!(summary.recent[0].played_at, 24);
        assert_eq!(summary.progress.len(), 25);
        assert_eq!(summary, summary.clone());
        let empty = super::summary(&History::new(), "a", Playfield::Lines, System::Million);
        assert_eq!(empty, Summary::default());
    }
}
