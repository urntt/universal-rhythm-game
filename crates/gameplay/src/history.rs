//! A chart's play history and the personal best worked out from it, as VISION's play history needs: every run is
//! kept in order of play, a new best never replaces an older record, and only runs whose mods leave the chart as
//! hard as it is count toward the best.
//!
//! Runs are kept under the content hash of the chart as it was before any mod (`urg_urc::Chart::content_hash`), so
//! a chart keeps its history across moves, repacks and lossless conversions. Runs on the two playfields, and in
//! the two scoring systems, are never compared with one another.
//!
//! ```
//! use urg_gameplay::history::{History, Playfield, Record, System};
//! use urg_gameplay::mods::Mod;
//!
//! let record = |played_at, score, mods: Vec<Mod>| Record {
//!     played_at,
//!     chart: "hash".to_owned(),
//!     playfield: Playfield::Ring,
//!     system: System::Achievement,
//!     score,
//!     full_combo: false,
//!     all_perfect: false,
//!     cleared: true,
//!     mods,
//!     source: None,
//! };
//! let mut history = History::new();
//! history.add(record(1_000, 98.5, vec![]));
//! history.add(record(2_000, 101.0, vec![Mod::AutoPlay]));
//! history.add(record(3_000, 99.25, vec![Mod::MirrorLeftRight]));
//! let best = history.best("hash", Playfield::Ring, System::Achievement).unwrap();
//! assert_eq!(best.score, 99.25);
//! assert_eq!(history.records().len(), 3);
//! ```

use serde::{Deserialize, Serialize};

use crate::mods::{self, Mod};

/// The playfield a run was played on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Playfield {
    /// The ring.
    Ring,
    /// Judgment lines.
    Lines,
}

/// The scoring system a run's score is in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum System {
    /// Achievement in percent, up to 101.
    Achievement,
    /// Points out of 1 000 000.
    Million,
}

/// One run.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Record {
    /// When the run ended, in milliseconds since the Unix epoch, as the host's clock gives it.
    pub played_at: i64,
    /// The content hash of the chart before any mod.
    pub chart: String,
    /// The playfield it was played on.
    pub playfield: Playfield,
    /// The scoring system of `score`.
    pub system: System,
    /// The score as the system shows it.
    pub score: f64,
    /// Whether no note broke the combo.
    #[serde(default)]
    pub full_combo: bool,
    /// Whether every note was a Perfect or better.
    #[serde(default)]
    pub all_perfect: bool,
    /// Whether the run was a clear, as the host decides it: for example a challenge that never failed, or a score
    /// at or over the clear line of the scoring system.
    #[serde(default)]
    pub cleared: bool,
    /// The mods that were on.
    #[serde(default)]
    pub mods: Vec<Mod>,
    /// The player the run was imported from, such as `majdataplay`, or `None` for a run played in URG. Imported
    /// runs count toward the best like any other, as VISION says.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
}

impl Record {
    /// Whether the run counts toward the personal best: its score is a finite number and none of its mods makes
    /// the chart easier ([`mods::best_blockers`]).
    pub fn counts_for_best(&self) -> bool {
        self.score.is_finite() && mods::best_blockers(&self.mods).is_empty()
    }
}

/// Which runs to list.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Filter {
    /// Only runs of the chart with this content hash.
    pub chart: Option<String>,
    /// Only runs on this playfield.
    pub playfield: Option<Playfield>,
    /// Only runs with none of the mods on.
    pub no_mods: bool,
    /// Only runs with every mod of these names on, as [`Mod::name`] gives them, such as `mirror_left_right`.
    pub with_mods: Vec<String>,
    /// Only runs that count toward the personal best.
    pub best_only: bool,
}

impl Filter {
    /// Whether `record` is one of the runs to list.
    pub fn accepts(&self, record: &Record) -> bool {
        self.chart.as_ref().is_none_or(|chart| &record.chart == chart)
            && self.playfield.is_none_or(|playfield| record.playfield == playfield)
            && (!self.no_mods || record.mods.is_empty())
            && self
                .with_mods
                .iter()
                .all(|name| record.mods.iter().any(|item| item.name() == name))
            && (!self.best_only || record.counts_for_best())
    }
}

/// Every run, in order of play.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(transparent)]
pub struct History {
    records: Vec<Record>,
}

impl History {
    /// No runs.
    pub const fn new() -> Self {
        Self { records: Vec::new() }
    }

    /// A history from saved records in any order, sorted by when they were played.
    pub fn from_records(mut records: Vec<Record>) -> Self {
        records.sort_by_key(|record| record.played_at);
        Self { records }
    }

    /// Every run, in order of play.
    pub fn records(&self) -> &[Record] {
        &self.records
    }

    /// Adds a run after every run played at or before it, so an imported run lands in its place.
    pub fn add(&mut self, record: Record) {
        let index = self
            .records
            .partition_point(|other| other.played_at <= record.played_at);
        self.records.insert(index, record);
    }

    /// The runs `filter` accepts, in order of play.
    pub fn list<'a>(&'a self, filter: &'a Filter) -> impl Iterator<Item = &'a Record> + 'a {
        self.records.iter().filter(move |record| filter.accepts(record))
    }

    /// The personal best of a chart on a playfield in a scoring system: the highest score among the runs that
    /// count, the earliest of equal scores.
    pub fn best(&self, chart: &str, playfield: Playfield, system: System) -> Option<&Record> {
        self.records
            .iter()
            .filter(|record| {
                record.chart == chart
                    && record.playfield == playfield
                    && record.system == system
                    && record.counts_for_best()
            })
            .fold(None, |best: Option<&Record>, record| match best {
                Some(best) if best.score >= record.score => Some(best),
                _ => Some(record),
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn record(played_at: i64, playfield: Playfield, score: f64, mods: Vec<Mod>) -> Record {
        Record {
            played_at,
            chart: "a".to_owned(),
            playfield,
            system: match playfield {
                Playfield::Ring => System::Achievement,
                Playfield::Lines => System::Million,
            },
            score,
            full_combo: false,
            all_perfect: false,
            cleared: false,
            mods,
            source: None,
        }
    }

    #[test]
    fn runs_stay_in_order_of_play() {
        let mut history = History::from_records(vec![
            record(3, Playfield::Ring, 90.0, vec![]),
            record(1, Playfield::Ring, 80.0, vec![]),
        ]);
        history.add(record(2, Playfield::Ring, 85.0, vec![]));
        history.add(record(2, Playfield::Lines, 900_000.0, vec![]));
        let order: Vec<_> = history.records().iter().map(|record| record.played_at).collect();
        assert_eq!(order, [1, 2, 2, 3]);
        assert_eq!(history.records()[2].playfield, Playfield::Lines);
    }

    #[test]
    fn the_best_keeps_playfields_apart_and_prefers_the_earliest_tie() {
        let mut history = History::new();
        history.add(record(1, Playfield::Ring, 99.0, vec![]));
        history.add(record(2, Playfield::Ring, 99.0, vec![Mod::Hidden]));
        history.add(record(3, Playfield::Ring, 100.5, vec![Mod::Windows { scale: 2.0 }]));
        history.add(record(4, Playfield::Lines, 950_000.0, vec![]));
        history.add(record(5, Playfield::Ring, f64::NAN, vec![]));
        let best = history.best("a", Playfield::Ring, System::Achievement).expect("a best");
        assert_eq!((best.played_at, best.score), (1, 99.0));
        assert_eq!(
            history
                .best("a", Playfield::Lines, System::Million)
                .expect("a best")
                .played_at,
            4
        );
        assert!(history.best("a", Playfield::Lines, System::Achievement).is_none());
        assert!(history.best("b", Playfield::Ring, System::Achievement).is_none());
    }

    #[test]
    fn filters_pick_runs_by_mods() {
        let history = History::from_records(vec![
            record(1, Playfield::Ring, 90.0, vec![]),
            record(2, Playfield::Ring, 91.0, vec![Mod::MirrorLeftRight, Mod::Hidden]),
            record(3, Playfield::Ring, 92.0, vec![Mod::MirrorLeftRight, Mod::AutoPlay]),
            record(4, Playfield::Lines, 900_000.0, vec![Mod::MirrorLeftRight]),
        ]);
        let times = |filter: Filter| history.list(&filter).map(|record| record.played_at).collect::<Vec<_>>();
        assert_eq!(
            times(Filter {
                no_mods: true,
                ..Filter::default()
            }),
            [1]
        );
        let mirrored = Filter {
            with_mods: vec!["mirror_left_right".to_owned()],
            ..Filter::default()
        };
        assert_eq!(times(mirrored.clone()), [2, 3, 4]);
        assert_eq!(
            times(Filter {
                playfield: Some(Playfield::Ring),
                best_only: true,
                ..mirrored
            }),
            [2]
        );
        let json: Filter = serde_json::from_str(r#"{"chart": "z"}"#).expect("a filter");
        assert!(history.list(&json).next().is_none());
    }

    #[test]
    fn history_reads_back_from_json() {
        let history = History::from_records(vec![Record {
            source: Some("majdataplay".to_owned()),
            ..record(1, Playfield::Ring, 97.0, vec![Mod::Sudden])
        }]);
        let json = serde_json::to_string(&history).expect("json");
        assert!(json.starts_with(r#"[{"played_at":1,"chart":"a""#));
        assert_eq!(serde_json::from_str::<History>(&json).expect("a history"), history);
        let short: Record = serde_json::from_str(
            r#"{"played_at": 5, "chart": "a", "playfield": "lines", "system": "million", "score": 1}"#,
        )
        .expect("a record");
        assert!(short.mods.is_empty() && short.counts_for_best());
    }
}
