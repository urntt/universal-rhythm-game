//! Which saved replays and recordings to clean up, as VISION's automatic cleanup setting needs: the player sets a
//! [`Policy`] for each kind of file, and [`plan`] lists the files to delete under it. Deleting them is left to the
//! host, which can show the list first.
//!
//! A file the player pinned is never on the list, and neither is the replay of a personal best when the policy
//! keeps bests. The rest are listed when they are older than the age limit, when their chart has more files than
//! the policy keeps, and then from the oldest down until the files fit in the size limit.
//!
//! ```
//! use urg_gameplay::retention::{Kind, Policy, Saved, plan};
//!
//! let saved = |key: &str, played_at, is_best| Saved {
//!     key: key.to_owned(),
//!     chart: "hash".to_owned(),
//!     kind: Kind::Replay,
//!     played_at,
//!     bytes: 1_000,
//!     is_best,
//!     is_pinned: false,
//! };
//! let files = [saved("a", 1, true), saved("b", 2, false), saved("c", 3, false), saved("d", 4, false)];
//! let policy = Policy { keep_latest: Some(2), max_age: None, max_bytes: None, keep_bests: true };
//! // The best and the two latest stay.
//! assert_eq!(plan(&files, &policy, 10), ["b"]);
//! ```

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

/// The kind of a saved file. Each kind has its own policy.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    /// An input replay.
    Replay,
    /// A video recording.
    Video,
}

/// A saved file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Saved {
    /// The host's key for the file, such as its path.
    pub key: String,
    /// The content hash of the chart the run was on.
    pub chart: String,
    /// The kind of file.
    pub kind: Kind,
    /// When the run ended, in milliseconds since the Unix epoch.
    pub played_at: i64,
    /// The size of the file.
    pub bytes: u64,
    /// Whether the file belongs to the run that is the chart's personal best.
    #[serde(default)]
    pub is_best: bool,
    /// Whether the player pinned the file to keep it.
    #[serde(default)]
    pub is_pinned: bool,
}

/// How many files of one kind to keep. `None` sets no limit.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Policy {
    /// The files to keep for each chart, the latest first.
    pub keep_latest: Option<usize>,
    /// The age, in milliseconds, past which a file goes.
    pub max_age: Option<i64>,
    /// The size all files of the kind may take up together.
    pub max_bytes: Option<u64>,
    /// Whether the files of personal bests always stay.
    pub keep_bests: bool,
}

impl Policy {
    /// The policy that keeps every file.
    pub const KEEP_ALL: Self = Self {
        keep_latest: None,
        max_age: None,
        max_bytes: None,
        keep_bests: true,
    };

    /// The default policy for replays: the latest 20 for each chart and the bests, in up to 500 MB. Replays are
    /// small, a few hundred kilobytes for a long chart, so the limit is reached only by a large library.
    pub const REPLAYS: Self = Self {
        keep_latest: Some(20),
        max_age: None,
        max_bytes: Some(500_000_000),
        keep_bests: true,
    };

    /// The default policy for recordings: the latest 2 for each chart and the bests, in up to 20 GB. A recording
    /// of a few minutes is hundreds of megabytes, so recordings are kept far fewer.
    pub const VIDEOS: Self = Self {
        keep_latest: Some(2),
        max_age: None,
        max_bytes: Some(20_000_000_000),
        keep_bests: true,
    };

    /// The default policy for `kind`.
    pub const fn default_for(kind: Kind) -> Self {
        match kind {
            Kind::Replay => Self::REPLAYS,
            Kind::Video => Self::VIDEOS,
        }
    }
}

/// The keys of the files of `files` to delete under `policy` at `now`, in milliseconds since the Unix epoch, oldest
/// first. Only files of one kind should be passed; mix kinds and the size limit counts them together. The files
/// that stay may still go over the size limit when pinned files and bests alone go over it.
pub fn plan(files: &[Saved], policy: &Policy, now: i64) -> Vec<String> {
    let kept = |file: &Saved| file.is_pinned || (policy.keep_bests && file.is_best);
    let mut order: Vec<usize> = (0..files.len()).collect();
    // Newest first, with the key breaking ties so that the plan does not depend on the order of `files`.
    order.sort_by(|&a, &b| (files[b].played_at, &files[b].key).cmp(&(files[a].played_at, &files[a].key)));
    let mut remove = vec![false; files.len()];
    let mut per_chart: HashMap<&str, usize> = HashMap::new();
    for &index in &order {
        let file = &files[index];
        if kept(file) {
            continue;
        }
        let too_old = policy
            .max_age
            .is_some_and(|age| now.saturating_sub(file.played_at) > age);
        let seen = per_chart.entry(file.chart.as_str()).or_default();
        let too_many = policy.keep_latest.is_some_and(|keep| *seen >= keep);
        if too_old || too_many {
            remove[index] = true;
        } else {
            *seen += 1;
        }
    }
    if let Some(max) = policy.max_bytes {
        let mut total: u64 = (0..files.len())
            .filter(|&index| !remove[index])
            .map(|index| files[index].bytes)
            .fold(0, u64::saturating_add);
        for &index in order.iter().rev() {
            if total <= max {
                break;
            }
            if !remove[index] && !kept(&files[index]) {
                remove[index] = true;
                total -= files[index].bytes;
            }
        }
    }
    order
        .iter()
        .rev()
        .filter(|&&index| remove[index])
        .map(|&index| files[index].key.clone())
        .collect()
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    fn file(key: &str, chart: &str, played_at: i64, bytes: u64) -> Saved {
        Saved {
            key: key.to_owned(),
            chart: chart.to_owned(),
            kind: Kind::Replay,
            played_at,
            bytes,
            is_best: false,
            is_pinned: false,
        }
    }

    #[test]
    fn keep_all_removes_nothing() {
        let files = [file("a", "x", 1, 10), file("b", "x", 2, 10)];
        assert!(plan(&files, &Policy::KEEP_ALL, i64::MAX).is_empty());
    }

    #[test]
    fn the_latest_are_kept_for_each_chart() {
        let files = [
            file("a", "x", 1, 1),
            file("b", "y", 2, 1),
            file("c", "x", 3, 1),
            file("d", "y", 4, 1),
        ];
        let policy = Policy {
            keep_latest: Some(1),
            ..Policy::KEEP_ALL
        };
        assert_eq!(plan(&files, &policy, 0), ["a", "b"]);
    }

    #[test]
    fn old_files_go_unless_pinned() {
        let mut pinned = file("a", "x", 0, 1);
        pinned.is_pinned = true;
        let files = [pinned, file("b", "x", 50, 1), file("c", "x", 100, 1)];
        let policy = Policy {
            max_age: Some(60),
            ..Policy::KEEP_ALL
        };
        assert_eq!(plan(&files, &policy, 120), ["b"]);
    }

    #[test]
    fn bests_stay_only_when_the_policy_keeps_them() {
        let mut best = file("a", "x", 1, 1);
        best.is_best = true;
        let files = [best, file("b", "x", 2, 1)];
        let mut policy = Policy {
            keep_latest: Some(0),
            ..Policy::KEEP_ALL
        };
        assert_eq!(plan(&files, &policy, 0), ["b"]);
        policy.keep_bests = false;
        assert_eq!(plan(&files, &policy, 0), ["a", "b"]);
    }

    #[test]
    fn the_size_limit_removes_the_oldest_first() {
        let files = [file("c", "x", 3, 40), file("a", "x", 1, 40), file("b", "y", 2, 40)];
        let policy = Policy {
            max_bytes: Some(50),
            ..Policy::KEEP_ALL
        };
        assert_eq!(plan(&files, &policy, 0), ["a", "b"]);
    }

    #[test]
    fn kept_files_can_leave_the_size_limit_exceeded() {
        let mut pinned = file("a", "x", 1, 100);
        pinned.is_pinned = true;
        let files = [pinned, file("b", "x", 2, 10)];
        let policy = Policy {
            max_bytes: Some(50),
            ..Policy::KEEP_ALL
        };
        assert_eq!(plan(&files, &policy, 0), ["b"]);
    }

    #[test]
    fn defaults_are_per_kind() {
        assert_eq!(Policy::default_for(Kind::Replay), Policy::REPLAYS);
        assert_eq!(Policy::default_for(Kind::Video), Policy::VIDEOS);
        let json = serde_json::to_string(&Policy::REPLAYS).unwrap();
        assert_eq!(serde_json::from_str::<Policy>(&json).unwrap(), Policy::REPLAYS);
    }

    proptest! {
        #[test]
        fn the_plan_never_removes_kept_files_and_does_not_depend_on_order(
            entries in proptest::collection::vec((0_i64..20, 0_u64..100, any::<bool>(), any::<bool>(), 0_u8..3), 0..20),
            keep in proptest::option::of(0_usize..4),
            age in proptest::option::of(0_i64..20),
            max in proptest::option::of(0_u64..500),
        ) {
            let files: Vec<Saved> = entries
                .iter()
                .enumerate()
                .map(|(index, &(played_at, bytes, is_best, is_pinned, chart))| Saved {
                    is_best,
                    is_pinned,
                    ..file(&index.to_string(), &chart.to_string(), played_at, bytes)
                })
                .collect();
            let policy = Policy { keep_latest: keep, max_age: age, max_bytes: max, keep_bests: true };
            let removed = plan(&files, &policy, 20);
            for key in &removed {
                let file = files.iter().find(|file| &file.key == key).unwrap();
                prop_assert!(!file.is_pinned && !file.is_best);
            }
            let mut reversed = files.clone();
            reversed.reverse();
            prop_assert_eq!(plan(&reversed, &policy, 20), removed.clone());
            if let Some(max) = max {
                let left: u64 = files.iter().filter(|file| !removed.contains(&file.key)).map(|file| file.bytes).sum();
                let kept: u64 = files.iter().filter(|file| file.is_pinned || file.is_best).map(|file| file.bytes).sum();
                prop_assert!(left <= max.max(kept));
            }
        }
    }
}
