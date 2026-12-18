//! Scores migrated from other players (D169), as VISION's migrating from other players describes it. For now this
//! reads the score backups that MajdataPlay exports, the source VISION puts first.
//!
//! A MajdataPlay backup is the JSON file its Export Backup writes: `{format: "MajdataPlay.Scores", version,
//! exportedAt, scores}`, or a bare array of scores from older versions. Each score sums up every play of one
//! difficulty: the best achievement and DX score, the best combo, the play count and when it was last played. It is
//! keyed by MajdataPlay's own hash of the difficulty, with a `falling:` prefix for its falling mode, which is not
//! URG's content hash, so the host supplies the matches: for each chart in the library, the hash MajdataPlay gives it.
//!
//! [`majdataplay`] turns each matched score into one [`Record`] marked with the source `majdataplay`, at the time of
//! the last play, and lists the scores it skipped and why. A score that is already in the history is skipped, so
//! importing the same backup twice adds nothing.
//!
//! ```
//! use std::collections::BTreeMap;
//! use urg_gameplay::history::{History, Playfield};
//! use urg_gameplay::migrate::majdataplay;
//!
//! let backup = r#"{"format": "MajdataPlay.Scores", "version": 2, "scores": [{
//!     "LevelHash": "falling:abc", "Acc": {"DX": 100.5, "Classic": 100.0}, "DXScore": 900, "TotalDXScore": 960,
//!     "PlayCount": 3, "Timestamp": "2026-11-01T20:00:00+08:00", "ComboState": 3
//! }]}"#;
//! let matches = BTreeMap::from([("abc".to_owned(), "urg-hash".to_owned())]);
//! let import = majdataplay(backup, &matches, &History::new(), 0).unwrap();
//! let record = &import.scores[0].record;
//! assert_eq!((record.chart.as_str(), record.playfield, record.score), ("urg-hash", Playfield::Lines, 100.5));
//! assert!(record.all_perfect && record.full_combo && record.cleared);
//! assert_eq!(record.played_at, 1_793_534_400_000);
//! assert_eq!(import.scores[0].plays, 3);
//! ```

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::history::{History, Playfield, Record, System};

/// The source name of runs imported from MajdataPlay.
pub const MAJDATAPLAY: &str = "majdataplay";

/// The `format` of a MajdataPlay backup.
pub const MAJDATAPLAY_FORMAT: &str = "MajdataPlay.Scores";

/// The newest MajdataPlay backup version this reads.
pub const MAJDATAPLAY_VERSION: u32 = 2;

/// The achievement at which a maimai-style run counts as a clear, the A grade.
pub const CLEAR_ACHIEVEMENT: f64 = 80.0;

const FALLING_PREFIX: &str = "falling:";

/// Why a backup cannot be read at all.
#[derive(Debug, thiserror::Error)]
pub enum MigrateError {
    /// The file is not JSON of a MajdataPlay backup.
    #[error("not a MajdataPlay score backup: {0}")]
    Json(#[from] serde_json::Error),
    /// The file names another format.
    #[error("not a MajdataPlay score backup: the format is {0:?}")]
    Format(String),
    /// The backup comes from a newer MajdataPlay than this reads.
    #[error("MajdataPlay score backup version {0} is newer than {MAJDATAPLAY_VERSION}")]
    Version(u32),
}

/// Why one score was skipped.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Skip {
    /// It comes from an older backup keyed by song and difficulty, which only MajdataPlay's own song list can turn
    /// into a difficulty hash: export the backup again from a current MajdataPlay.
    Legacy,
    /// No chart in the library has its hash.
    Unmatched,
    /// It records no play.
    NotPlayed,
    /// Its achievement or its time cannot be read.
    Unreadable,
    /// The history already has it.
    Duplicate,
}

/// A score taken from a backup.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Imported {
    /// The run to add to the history.
    pub record: Record,
    /// How many plays MajdataPlay counted for it.
    pub plays: u64,
    /// Its best DX score and the most it could have been, which URG's history does not keep.
    pub dx_score: (i64, i64),
}

/// A score left out, by its MajdataPlay hash.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Skipped {
    /// The hash as the backup writes it, or an empty string for a legacy score without one.
    pub hash: String,
    /// Why.
    pub reason: Skip,
}

/// What a backup gives.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Import {
    /// The scores to add, in the order of the backup.
    pub scores: Vec<Imported>,
    /// The scores left out.
    pub skipped: Vec<Skipped>,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum File {
    Wrapped {
        #[serde(default)]
        format: Option<String>,
        #[serde(default)]
        version: Option<u32>,
        scores: Vec<serde_json::Value>,
    },
    Bare(Vec<serde_json::Value>),
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "PascalCase", default)]
struct Score {
    level_hash: String,
    acc: Accuracy,
    #[serde(rename = "DXScore")]
    dx_score: i64,
    #[serde(rename = "TotalDXScore")]
    total_dx_score: i64,
    play_count: u64,
    timestamp: String,
    combo_state: u8,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Accuracy {
    #[serde(rename = "DX")]
    dx: f64,
}

/// Reads a MajdataPlay score backup. `matches` maps MajdataPlay's hash of each difficulty, without the `falling:`
/// prefix, to the content hash of the same chart in URG. `local_offset_minutes` is the offset from UTC of the
/// device the backup was made on, for times written without one.
///
/// # Errors
///
/// [`MigrateError`] when the file is not a MajdataPlay backup or is newer than [`MAJDATAPLAY_VERSION`]; a score
/// that cannot be used is skipped instead.
pub fn majdataplay(
    json: &str,
    matches: &BTreeMap<String, String>,
    history: &History,
    local_offset_minutes: i32,
) -> Result<Import, MigrateError> {
    let items = match serde_json::from_str(json)? {
        File::Wrapped {
            format,
            version,
            scores,
        } => {
            if let Some(format) = format.filter(|format| format != MAJDATAPLAY_FORMAT) {
                return Err(MigrateError::Format(format));
            }
            if let Some(version) = version.filter(|version| *version > MAJDATAPLAY_VERSION) {
                return Err(MigrateError::Version(version));
            }
            scores
        }
        File::Bare(scores) => scores,
    };
    let mut import = Import::default();
    for item in items {
        let Ok(score) = serde_json::from_value::<Score>(item) else {
            import.skipped.push(Skipped {
                hash: String::new(),
                reason: Skip::Unreadable,
            });
            continue;
        };
        let skip = |reason| Skipped {
            hash: score.level_hash.clone(),
            reason,
        };
        if score.level_hash.is_empty() {
            import.skipped.push(skip(Skip::Legacy));
            continue;
        }
        let (hash, playfield) = match score.level_hash.strip_prefix(FALLING_PREFIX) {
            Some(hash) => (hash, Playfield::Lines),
            None => (score.level_hash.as_str(), Playfield::Ring),
        };
        let Some(chart) = matches.get(hash) else {
            import.skipped.push(skip(Skip::Unmatched));
            continue;
        };
        if score.play_count == 0 {
            import.skipped.push(skip(Skip::NotPlayed));
            continue;
        }
        let Some(played_at) = parse_time(&score.timestamp, local_offset_minutes) else {
            import.skipped.push(skip(Skip::Unreadable));
            continue;
        };
        if !score.acc.dx.is_finite() {
            import.skipped.push(skip(Skip::Unreadable));
            continue;
        }
        let record = Record {
            played_at,
            chart: chart.clone(),
            playfield,
            system: System::Achievement,
            score: score.acc.dx,
            full_combo: score.combo_state >= 1,
            all_perfect: score.combo_state >= 3,
            cleared: score.acc.dx >= CLEAR_ACHIEVEMENT,
            mods: Vec::new(),
            source: Some(MAJDATAPLAY.to_owned()),
        };
        let is_duplicate = history.records().iter().any(|other| {
            other.source == record.source
                && other.chart == record.chart
                && other.playfield == record.playfield
                && other.played_at == record.played_at
                && other.score == record.score
        }) || import.scores.iter().any(|other| other.record == record);
        if is_duplicate {
            import.skipped.push(skip(Skip::Duplicate));
            continue;
        }
        import.scores.push(Imported {
            record,
            plays: score.play_count,
            dx_score: (score.dx_score, score.total_dx_score),
        });
    }
    Ok(import)
}

/// The largest offset from UTC that a time may give, in hours, as .NET allows.
const MAX_OFFSET_HOURS: i64 = 14;

/// Milliseconds since the Unix epoch of an ISO 8601 time such as `2026-11-01T20:00:00.1234567+08:00`, as .NET
/// writes a `DateTime`: `Z` for UTC, an offset for local time, or nothing, which means `local_offset_minutes`.
fn parse_time(text: &str, local_offset_minutes: i32) -> Option<i64> {
    let number = |part: &str| -> Option<i64> {
        (!part.is_empty() && part.bytes().all(|byte| byte.is_ascii_digit())).then(|| part.parse().ok())?
    };
    let (date, rest) = text.split_once('T')?;
    let mut date = date.splitn(3, '-');
    let (year, month, day) = (number(date.next()?)?, number(date.next()?)?, number(date.next()?)?);
    let (time, offset_minutes) = if let Some(time) = rest.strip_suffix('Z') {
        (time, 0)
    } else if let Some(index) = rest.rfind(['+', '-']) {
        let (time, offset) = rest.split_at(index);
        let (hours, minutes) = offset[1..].split_once(':')?;
        let (hours, minutes) = (number(hours)?, number(minutes)?);
        if hours > MAX_OFFSET_HOURS || minutes > 59 {
            return None;
        }
        let minutes = hours * 60 + minutes;
        (time, if offset.starts_with('-') { -minutes } else { minutes })
    } else {
        (rest, i64::from(local_offset_minutes))
    };
    let (clock, fraction) = time.split_once('.').unwrap_or((time, ""));
    let mut clock = clock.splitn(3, ':');
    let (hour, minute, second) = (number(clock.next()?)?, number(clock.next()?)?, number(clock.next()?)?);
    let millis = if fraction.is_empty() {
        0
    } else {
        let digits: String = fraction.chars().chain("000".chars()).take(3).collect();
        number(&digits)?
    };
    // .NET's DateTime runs from year 1 to 9999, and a day must be in its month; a year out of that range would
    // also overflow the day count below (D357).
    let is_leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
    let month_days = match month {
        2 if is_leap => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    };
    if !(1..=9999).contains(&year)
        || !(1..=12).contains(&month)
        || !(1..=month_days).contains(&day)
        || hour > 23
        || minute > 59
        || second > 60
    {
        return None;
    }
    // Days from 1970-01-01 to the date in the proleptic Gregorian calendar (Howard Hinnant's days_from_civil).
    let year = if month <= 2 { year - 1 } else { year };
    let era = year.div_euclid(400);
    let year_of_era = year - era * 400;
    let day_of_year = (153 * ((month + 9) % 12) + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    let days = era * 146_097 + day_of_era - 719_468;
    let seconds = days * 86_400 + hour * 3_600 + minute * 60 + second - offset_minutes * 60;
    Some(seconds * 1_000 + millis)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn matches() -> BTreeMap<String, String> {
        BTreeMap::from([
            ("a".to_owned(), "chart-a".to_owned()),
            ("b".to_owned(), "chart-b".to_owned()),
        ])
    }

    #[test]
    fn times_are_read_with_their_offset() {
        assert_eq!(parse_time("1970-01-01T00:00:00Z", 0), Some(0));
        assert_eq!(parse_time("1970-01-01T08:00:00+08:00", 0), Some(0));
        assert_eq!(parse_time("1969-12-31T19:00:00.5-05:00", 0), Some(500));
        assert_eq!(parse_time("1970-01-01T09:00:00", 540), Some(0));
        assert_eq!(parse_time("2000-03-01T00:00:00.1234567Z", 0), Some(951_868_800_123));
        assert_eq!(parse_time("2026-12-17T00:00:00Z", 0), Some(1_797_465_600_000));
        assert_eq!(parse_time("2024-02-29T00:00:00Z", 0), Some(1_709_164_800_000));
        for bad in [
            "",
            "2026-13-01T00:00:00Z",
            "2026-01-01 00:00:00",
            "2026-01-01T25:00:00Z",
            "x-01-01T00:00:00Z",
            // Out of .NET's DateTime range, which also kept the day count from overflowing.
            "99999999999999999-01-01T00:00:00Z",
            "0000-01-01T00:00:00Z",
            "2026-02-29T00:00:00Z",
            "2026-04-31T00:00:00Z",
            "2026-01-01T00:00:00+08:60",
        ] {
            assert_eq!(parse_time(bad, 0), None, "{bad}");
        }
    }

    #[test]
    fn scores_become_records_or_are_skipped() {
        let backup = r#"[
            {"LevelHash": "a", "Acc": {"DX": 97.25}, "PlayCount": 2, "Timestamp": "2026-01-01T00:00:00Z",
             "ComboState": 1, "JudgeDeatil": {}},
            {"LevelHash": "c", "Acc": {"DX": 99.0}, "PlayCount": 1, "Timestamp": "2026-01-01T00:00:00Z"},
            {"Hash": "song", "ChartLevel": 4, "Acc": {"DX": 99.0}, "PlayCount": 1},
            {"LevelHash": "b", "PlayCount": 0, "Timestamp": "2026-01-01T00:00:00Z"},
            {"LevelHash": "b", "Acc": {"DX": 50.0}, "PlayCount": 1, "Timestamp": "yesterday"},
            {"LevelHash": "b", "Acc": "fast"},
            {"LevelHash": "b", "Acc": {"DX": 70.0}, "PlayCount": 1, "Timestamp": "2026-01-02T00:00:00Z"}
        ]"#;
        let import = majdataplay(backup, &matches(), &History::new(), 0).unwrap();
        assert_eq!(import.scores.len(), 2);
        let first = &import.scores[0].record;
        assert_eq!(
            (first.chart.as_str(), first.playfield, first.score),
            ("chart-a", Playfield::Ring, 97.25)
        );
        assert!(first.full_combo && !first.all_perfect && first.cleared);
        assert_eq!(first.source.as_deref(), Some(MAJDATAPLAY));
        assert!(!import.scores[1].record.cleared);
        let reasons: Vec<_> = import.skipped.iter().map(|skipped| skipped.reason).collect();
        assert_eq!(
            reasons,
            [
                Skip::Unmatched,
                Skip::Legacy,
                Skip::NotPlayed,
                Skip::Unreadable,
                Skip::Unreadable
            ]
        );
        assert_eq!(import.skipped[0].hash, "c");
    }

    #[test]
    fn importing_twice_adds_nothing() {
        let backup = r#"{"format": "MajdataPlay.Scores", "version": 2, "exportedAt": "2026-01-03T00:00:00Z", "scores": [
            {"LevelHash": "a", "Acc": {"DX": 99.0}, "PlayCount": 1, "Timestamp": "2026-01-01T00:00:00Z"},
            {"LevelHash": "a", "Acc": {"DX": 99.0}, "PlayCount": 1, "Timestamp": "2026-01-01T00:00:00Z"}
        ]}"#;
        let first = majdataplay(backup, &matches(), &History::new(), 0).unwrap();
        assert_eq!((first.scores.len(), first.skipped[0].reason), (1, Skip::Duplicate));
        let history = History::from_records(first.scores.into_iter().map(|imported| imported.record).collect());
        let again = majdataplay(backup, &matches(), &history, 0).unwrap();
        assert!(again.scores.is_empty() && again.skipped.iter().all(|skipped| skipped.reason == Skip::Duplicate));
    }

    #[test]
    fn other_files_are_refused() {
        assert!(matches!(
            majdataplay("5", &matches(), &History::new(), 0),
            Err(MigrateError::Json(_))
        ));
        let other = r#"{"format": "Other", "scores": []}"#;
        assert!(matches!(
            majdataplay(other, &matches(), &History::new(), 0),
            Err(MigrateError::Format(_))
        ));
        let newer = r#"{"format": "MajdataPlay.Scores", "version": 3, "scores": []}"#;
        assert!(matches!(
            majdataplay(newer, &matches(), &History::new(), 0),
            Err(MigrateError::Version(3))
        ));
    }
}
