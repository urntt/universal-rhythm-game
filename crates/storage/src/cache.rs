//! Caches, as VISION's resource loading and memory management and its precompiled data describe them.
//!
//! The host keeps the cached items, in memory or on disk, and lists them as [`Entry`] values. This module decides:
//!
//! - [`release`]: which items to drop, those unused for longer than [`Limits::idle`] and then the least recently
//!   used until the cache fits [`Limits::bytes`]. Items in use are never dropped, and preloaded ones go last.
//! - [`stale`]: which derived items no longer match what they were made from, such as a precompiled chart whose
//!   chart, mapping rules or timing algorithm changed. Only the affected items go.
//! - [`usage`] and [`clear`]: how much each category takes, and what clearing categories removes. Clearing removes
//!   only derived data, which can be made again, never original charts, assets or the player's edits.
//!
//! ```
//! use std::collections::BTreeMap;
//! use urg_storage::cache::{release, Entry, Limits};
//!
//! let cover = |key: &str, last_used| Entry { key: key.into(), category: "cover".into(), bytes: 400, last_used,
//!     ..Entry::default() };
//! let entries = [cover("old", 0), cover("new", 9_000)];
//! let limits = Limits { bytes: Some(500), idle: None };
//! assert_eq!(release(&entries, 10_000, &limits), ["old"]);
//! ```

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

/// How long a memory cache keeps an item nobody used, by default: five minutes, in milliseconds.
pub const DEFAULT_IDLE: i64 = 5 * 60 * 1000;

/// One cached item.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Entry {
    /// The host's name for it.
    pub key: String,
    /// What kind it is, by the host's names, such as `cover`, `preview_audio` or `precompiled_chart`.
    pub category: String,
    /// How many bytes it takes.
    pub bytes: u64,
    /// When it was last used, in milliseconds since the Unix epoch.
    pub last_used: i64,
    /// Whether it is in use now, such as the chart being played and its audio.
    pub is_in_use: bool,
    /// Whether the player preloaded it.
    pub is_preloaded: bool,
    /// Whether it can be made again from other data, such as a precompiled chart or a decoded cover. Original
    /// charts, assets and the player's edits are not.
    pub is_derived: bool,
    /// What it was made from and the version of each, such as `chart:<id>` and the chart's content hash, or
    /// `algorithm:timing` and its version number.
    pub made_from: BTreeMap<String, String>,
}

/// How much a cache may keep.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Limits {
    /// The most bytes, or `None` for no limit.
    pub bytes: Option<u64>,
    /// How long an item nobody uses is kept, in milliseconds, or `None` to keep it while there is room.
    pub idle: Option<i64>,
}

impl Default for Limits {
    /// No size limit, and items unused for [`DEFAULT_IDLE`] dropped, as a memory cache does by default.
    fn default() -> Self {
        Limits {
            bytes: None,
            idle: Some(DEFAULT_IDLE),
        }
    }
}

/// The keys of the items to drop at `now` under `limits`, in the order to drop them.
///
/// Items in use stay, even over the limit. Idle items go first, oldest first; then, while the cache is over
/// [`Limits::bytes`], the least recently used items that are not preloaded, and last the preloaded ones. An item
/// last used later than `now`, after the clock was set back, counts as just used.
pub fn release(entries: &[Entry], now: i64, limits: &Limits) -> Vec<String> {
    let mut dropped = Vec::new();
    let mut idle_bytes: u64 = 0;
    let mut kept: Vec<&Entry> = Vec::new();
    let mut candidates: Vec<&Entry> = entries.iter().filter(|entry| !entry.is_in_use).collect();
    candidates.sort_by_key(|entry| (entry.last_used.min(now), entry.key.as_str()));
    for entry in candidates {
        let idle_for = now.saturating_sub(entry.last_used.min(now));
        if limits.idle.is_some_and(|idle| idle_for > idle) && !entry.is_preloaded {
            dropped.push(entry.key.clone());
            idle_bytes = idle_bytes.saturating_add(entry.bytes);
        } else {
            kept.push(entry);
        }
    }
    let Some(budget) = limits.bytes else {
        return dropped;
    };
    let all: u64 = entries.iter().map(|entry| entry.bytes).fold(0, u64::saturating_add);
    let mut total = all.saturating_sub(idle_bytes);
    // Preloaded items go only after everything else; within each group the least recently used go first. The sort
    // is stable, so the order by last use holds.
    kept.sort_by_key(|entry| entry.is_preloaded);
    for entry in kept {
        if total <= budget {
            break;
        }
        total = total.saturating_sub(entry.bytes);
        dropped.push(entry.key.clone());
    }
    dropped
}

/// The keys of the derived items that no longer match `current`, the current version of everything items can be
/// made from. An item is stale when something it was made from has another version now, or is gone.
pub fn stale(entries: &[Entry], current: &BTreeMap<String, String>) -> Vec<String> {
    entries
        .iter()
        .filter(|entry| entry.is_derived && !entry.is_in_use)
        .filter(|entry| {
            entry
                .made_from
                .iter()
                .any(|(source, version)| current.get(source) != Some(version))
        })
        .map(|entry| entry.key.clone())
        .collect()
}

/// How much one category takes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Usage {
    /// How many items.
    pub items: usize,
    /// How many bytes in all.
    pub bytes: u64,
    /// How many of those bytes clearing the category would free.
    pub clearable_bytes: u64,
}

/// How much each category takes, by category name.
pub fn usage(entries: &[Entry]) -> BTreeMap<String, Usage> {
    let mut usage: BTreeMap<String, Usage> = BTreeMap::new();
    for entry in entries {
        let category = usage.entry(entry.category.clone()).or_default();
        category.items += 1;
        category.bytes = category.bytes.saturating_add(entry.bytes);
        if is_clearable(entry) {
            category.clearable_bytes = category.clearable_bytes.saturating_add(entry.bytes);
        }
    }
    usage
}

fn is_clearable(entry: &Entry) -> bool {
    entry.is_derived && !entry.is_in_use
}

/// The keys of the items that clearing `categories` removes: the derived ones not in use. An empty list clears
/// every category.
pub fn clear(entries: &[Entry], categories: &[String]) -> Vec<String> {
    let categories: BTreeSet<&str> = categories.iter().map(String::as_str).collect();
    entries
        .iter()
        .filter(|entry| categories.is_empty() || categories.contains(entry.category.as_str()))
        .filter(|entry| is_clearable(entry))
        .map(|entry| entry.key.clone())
        .collect()
}

#[cfg(test)]
mod tests {
    use proptest::prelude::any;

    use super::*;

    fn entry(key: &str, bytes: u64, last_used: i64) -> Entry {
        Entry {
            key: key.into(),
            category: "cover".into(),
            bytes,
            last_used,
            is_derived: true,
            ..Entry::default()
        }
    }

    #[test]
    fn idle_items_go_first_and_in_use_items_stay() {
        let mut playing = entry("playing", 100, 0);
        playing.is_in_use = true;
        let entries = [entry("a", 1, 0), entry("b", 1, 2 * DEFAULT_IDLE), playing];
        assert_eq!(release(&entries, 2 * DEFAULT_IDLE, &Limits::default()), ["a"]);
        let keep_all = Limits {
            bytes: None,
            idle: None,
        };
        assert!(release(&entries, 2 * DEFAULT_IDLE, &keep_all).is_empty());
    }

    #[test]
    fn over_the_limit_the_least_recently_used_go_and_preloaded_items_last() {
        let mut preloaded = entry("preloaded", 100, 0);
        preloaded.is_preloaded = true;
        let mut playing = entry("playing", 100, 0);
        playing.is_in_use = true;
        let entries = [
            entry("new", 100, 30),
            preloaded,
            entry("old", 100, 10),
            entry("mid", 100, 20),
            playing,
        ];
        let limits = |bytes| Limits {
            bytes: Some(bytes),
            idle: None,
        };
        assert_eq!(release(&entries, 40, &limits(300)), ["old", "mid"]);
        assert_eq!(release(&entries, 40, &limits(100)), ["old", "mid", "new", "preloaded"]);
        assert_eq!(release(&entries, 40, &limits(0)), ["old", "mid", "new", "preloaded"]);
        assert!(release(&entries, 40, &limits(500)).is_empty());
    }

    #[test]
    fn preloaded_items_do_not_go_for_being_idle() {
        let mut preloaded = entry("preloaded", 1, 0);
        preloaded.is_preloaded = true;
        assert!(release(&[preloaded], 10 * DEFAULT_IDLE, &Limits::default()).is_empty());
    }

    #[test]
    fn a_clock_set_back_keeps_items_as_just_used() {
        assert!(
            release(
                &[entry("future", 1, 50 * DEFAULT_IDLE)],
                DEFAULT_IDLE,
                &Limits::default()
            )
            .is_empty()
        );
    }

    #[test]
    fn only_items_made_from_something_that_changed_are_stale() {
        let made = |key: &str, chart: &str, timing: &str| {
            let mut item = entry(key, 1, 0);
            item.made_from = BTreeMap::from([
                ("chart:a".into(), chart.into()),
                ("algorithm:timing".into(), timing.into()),
            ]);
            item
        };
        let mut original = made("original", "old", "1");
        original.is_derived = false;
        let entries = [
            made("fresh", "h1", "2"),
            made("old_chart", "h0", "2"),
            made("old_timing", "h1", "1"),
            original,
        ];
        let current = BTreeMap::from([("chart:a".into(), "h1".into()), ("algorithm:timing".into(), "2".into())]);
        assert_eq!(stale(&entries, &current), ["old_chart", "old_timing"]);
        assert_eq!(stale(&entries, &BTreeMap::new()), ["fresh", "old_chart", "old_timing"]);
    }

    #[test]
    fn clearing_keeps_originals_and_items_in_use() {
        let mut original = entry("chart", 10, 0);
        original.is_derived = false;
        let mut playing = entry("playing", 20, 0);
        playing.is_in_use = true;
        let mut audio = entry("audio", 40, 0);
        audio.category = "preview_audio".into();
        let entries = [entry("cover", 5, 0), original, playing, audio];
        assert_eq!(clear(&entries, &[]), ["cover", "audio"]);
        assert_eq!(clear(&entries, &["cover".into()]), ["cover"]);
        let usage = usage(&entries);
        assert_eq!(
            usage["cover"],
            Usage {
                items: 3,
                bytes: 35,
                clearable_bytes: 5
            }
        );
        assert_eq!(usage["preview_audio"].clearable_bytes, 40);
    }

    #[test]
    fn entries_and_limits_read_from_plain_json() {
        let entries: Vec<Entry> = serde_json::from_str(r#"[{"key": "a", "bytes": 3}]"#).unwrap();
        assert_eq!((entries[0].bytes, entries[0].is_derived), (3, false));
        let limits: Limits = serde_json::from_str(r#"{"bytes": 100}"#).unwrap();
        assert_eq!(
            limits,
            Limits {
                bytes: Some(100),
                idle: Some(DEFAULT_IDLE)
            }
        );
    }

    proptest::proptest! {
        #[test]
        fn any_cache_drops_only_unused_items_and_stops_once_it_fits(
            items in proptest::collection::vec((0_u64..1_000, -5_000_i64..20_000, any::<(bool, bool)>()), 0..16),
            budget in proptest::option::of(0_u64..5_000),
            idle in proptest::option::of(0_i64..10_000),
        ) {
            let entries: Vec<Entry> = items
                .iter()
                .enumerate()
                .map(|(index, &(bytes, last_used, (is_in_use, is_preloaded)))| Entry {
                    is_in_use,
                    is_preloaded,
                    ..entry(&index.to_string(), bytes, last_used)
                })
                .collect();
            let now = 10_000;
            let dropped = release(&entries, now, &Limits { bytes: budget, idle });
            let is_dropped = |entry: &Entry| dropped.contains(&entry.key);
            let mut unique = dropped.clone();
            unique.sort();
            unique.dedup();
            proptest::prop_assert_eq!(unique.len(), dropped.len());
            for entry in &entries {
                proptest::prop_assert!(!(entry.is_in_use && is_dropped(entry)), "an item in use stays");
                let is_idle = idle.is_some_and(|idle| now - entry.last_used.min(now) > idle);
                if is_idle && !entry.is_in_use && !entry.is_preloaded {
                    proptest::prop_assert!(is_dropped(entry), "an idle item goes");
                }
            }
            if let Some(budget) = budget {
                let left: u64 = entries.iter().filter(|entry| !is_dropped(entry)).map(|entry| entry.bytes).sum();
                let all_gone = entries.iter().all(|entry| entry.is_in_use || is_dropped(entry));
                proptest::prop_assert!(left <= budget || all_gone, "the cache fits or has nothing left to drop");
                // The last item dropped for room was needed: without dropping it the cache would not fit.
                if let Some(last) = dropped.last().and_then(|key| entries.iter().find(|entry| entry.key == *key)) {
                    let is_idle = idle.is_some_and(|idle| now - last.last_used.min(now) > idle);
                    if !(is_idle && !last.is_preloaded) {
                        proptest::prop_assert!(left + last.bytes > budget);
                    }
                }
            }
        }
    }
}
