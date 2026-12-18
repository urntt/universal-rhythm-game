//! Rules for bringing a library over from another player (D204), as VISION's migrating from other players lists
//! the sources and leaves the matching, merging and missing mods open.
//!
//! Each source format is read elsewhere, such as `urg_gameplay::migrate::majdataplay` for MajdataPlay's score
//! backup. This module holds what every source shares:
//!
//! - [`Source::targets`] lists what can come over from each player, as VISION's table.
//! - [`match_chart`] finds the library chart a migrated item belongs to: by content hash, then by the source's own
//!   chart ID as the host maps it, both used as they are. Title, artist and level only suggest a chart for the
//!   player to confirm, since two charts can share them.
//! - [`merge_favorites`] adds favourites without removing any, and [`merge_setting`] takes a setting from the source
//!   only where URG still has its default, so nothing the player set in URG is overwritten.
//! - [`map_mod`] turns a mod name of the source into URG's, and keeps one URG has no counterpart for as
//!   `Mod::Unknown`, so the run stays in the history without counting toward the best.
//!
//! ```
//! use std::collections::BTreeMap;
//! use urg_library::migration::{Chart, Found, How, Source, Target, match_chart};
//!
//! assert!(Source::AstroDx.targets().contains(&Target::Favorites));
//! let starlight = Chart {
//!     hash: "h1".into(),
//!     title: "Starlight".into(),
//!     artist: "Mira".into(),
//!     level: "Master".into(),
//! };
//! let library = [starlight];
//! let ids = BTreeMap::from([("adx-42".to_owned(), "h1".to_owned())]);
//! let found = match_chart(None, Some("adx-42"), ("Starlight", "Mira", "Master"), &library, &ids);
//! assert_eq!(found, Found::Matched { hash: "h1".into(), how: How::SourceId });
//! ```

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};
use urg_gameplay::mods::Mod;

/// A player URG can migrate from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Source {
    /// MajdataPlay.
    MajdataPlay,
    /// AstroDX.
    AstroDx,
    /// Phira.
    Phira,
}

/// Something that can come over from another player.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Target {
    /// The charts of its library, or the local charts for Phira.
    Library,
    /// The scores.
    Scores,
    /// The favourites.
    Favorites,
    /// Some of the settings, those with a counterpart in URG.
    Settings,
}

impl Source {
    /// What can come over from this player, as VISION lists it. Which fields each version really gives still has
    /// to be checked against its data and what the platform lets URG read.
    pub const fn targets(self) -> &'static [Target] {
        match self {
            Self::MajdataPlay | Self::Phira => &[Target::Library, Target::Scores, Target::Favorites, Target::Settings],
            Self::AstroDx => &[Target::Library, Target::Scores, Target::Favorites],
        }
    }

    /// The source name runs imported from this player carry in the history.
    pub const fn name(self) -> &'static str {
        match self {
            Self::MajdataPlay => "majdataplay",
            Self::AstroDx => "astrodx",
            Self::Phira => "phira",
        }
    }
}

/// A chart in the library, as matching needs it.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Chart {
    /// Its content hash.
    pub hash: String,
    /// The song title.
    pub title: String,
    /// The artist.
    pub artist: String,
    /// The level's name, such as `Master`.
    pub level: String,
}

/// How a migrated item found its chart.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum How {
    /// The source gave the chart's content, and the hash is the same.
    Content,
    /// The source's own ID of the chart, which the host mapped when it imported the chart.
    SourceId,
}

/// What matching found for one migrated item.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "kind")]
pub enum Found {
    /// The item belongs to this chart.
    Matched {
        /// The chart's content hash.
        hash: String,
        /// How it was found.
        how: How,
    },
    /// Charts with the same title, artist and level, for the player to confirm one or skip the item; one hash
    /// alone is still only a suggestion.
    Suggested {
        /// Their content hashes, in library order, each once.
        hashes: Vec<String>,
    },
    /// No chart in the library fits. The item is skipped and listed, and can be migrated again after the chart is
    /// imported.
    None,
}

/// Finds the library chart of a migrated item: by `content` hash when the source gives the chart itself, then by
/// the source's chart ID through `ids` (source ID to content hash, as the host recorded on import), and last by
/// `title`, `artist` and `level`, compared without case and surrounding space, as a suggestion.
pub fn match_chart(
    content: Option<&str>,
    source_id: Option<&str>,
    (title, artist, level): (&str, &str, &str),
    library: &[Chart],
    ids: &BTreeMap<String, String>,
) -> Found {
    if let Some(content) = content
        && library.iter().any(|chart| chart.hash == content)
    {
        return Found::Matched {
            hash: content.to_owned(),
            how: How::Content,
        };
    }
    if let Some(hash) = source_id.and_then(|id| ids.get(id))
        && library.iter().any(|chart| &chart.hash == hash)
    {
        return Found::Matched {
            hash: hash.clone(),
            how: How::SourceId,
        };
    }
    let same = |a: &str, b: &str| {
        let (a, b) = (a.trim(), b.trim());
        !a.is_empty() && a.to_lowercase() == b.to_lowercase()
    };
    let mut hashes: Vec<String> = Vec::new();
    for chart in library {
        // The same chart in two packages is one chart to confirm (D355).
        if same(title, &chart.title)
            && same(artist, &chart.artist)
            && same(level, &chart.level)
            && !hashes.contains(&chart.hash)
        {
            hashes.push(chart.hash.clone());
        }
    }
    if hashes.is_empty() {
        Found::None
    } else {
        Found::Suggested { hashes }
    }
}

/// Adds the migrated favourites to `favorites` and returns the ones that were new; none is removed.
pub fn merge_favorites(favorites: &mut BTreeSet<String>, migrated: impl IntoIterator<Item = String>) -> Vec<String> {
    migrated
        .into_iter()
        .filter(|item| favorites.insert(item.clone()))
        .collect()
}

/// What happens to one setting brought over from another player.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Setting {
    /// URG still had its default, so it takes the source's value.
    Taken,
    /// The source has the same value already.
    Same,
    /// The player set it in URG already, which stays; the report lists the source's value for the player to take
    /// by hand.
    KeptUrg,
}

/// Whether to take a setting from the source: only where URG's `current` value is still its `default`.
pub fn merge_setting<T: PartialEq>(current: &T, default: &T, source: &T) -> Setting {
    if current == source {
        Setting::Same
    } else if current == default {
        Setting::Taken
    } else {
        Setting::KeptUrg
    }
}

/// URG's mod for the mod `name` of a source, by the table `known` (the source's names to URG mods), or
/// `Mod::Unknown` with the name when it has none.
pub fn map_mod(name: &str, known: &BTreeMap<String, Mod>) -> Mod {
    known
        .get(name)
        .cloned()
        .unwrap_or_else(|| Mod::Unknown { name: name.to_owned() })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chart(hash: &str, title: &str, level: &str) -> Chart {
        Chart {
            hash: hash.to_owned(),
            title: title.to_owned(),
            artist: "Mira".to_owned(),
            level: level.to_owned(),
        }
    }

    #[test]
    fn each_source_brings_what_vision_lists() {
        assert_eq!(Source::MajdataPlay.targets().len(), 4);
        assert!(!Source::AstroDx.targets().contains(&Target::Settings));
        assert!(Source::Phira.targets().contains(&Target::Settings));
        assert_eq!(Source::MajdataPlay.name(), urg_gameplay::migrate::MAJDATAPLAY);
    }

    #[test]
    fn content_comes_first_then_the_source_id_then_a_suggestion() {
        let library = [
            chart("a", "Starlight", "Master"),
            chart("b", "Starlight", "Master"),
            chart("c", "Moon", "Expert"),
        ];
        let ids = BTreeMap::from([("x".to_owned(), "c".to_owned()), ("gone".to_owned(), "z".to_owned())]);
        let names = ("starlight ", "MIRA", "master");
        assert_eq!(
            match_chart(Some("b"), Some("x"), names, &library, &ids),
            Found::Matched {
                hash: "b".into(),
                how: How::Content
            }
        );
        assert_eq!(
            match_chart(Some("unknown"), Some("x"), names, &library, &ids),
            Found::Matched {
                hash: "c".into(),
                how: How::SourceId
            }
        );
        // A recorded ID whose chart left the library falls through to the names.
        assert_eq!(
            match_chart(None, Some("gone"), names, &library, &ids),
            Found::Suggested {
                hashes: vec!["a".into(), "b".into()]
            }
        );
        assert_eq!(
            match_chart(None, None, ("Sun", "Mira", "Master"), &library, &ids),
            Found::None
        );
        assert_eq!(
            match_chart(None, None, ("", "", ""), &[Chart::default()], &ids),
            Found::None
        );
    }

    #[test]
    fn a_chart_in_two_packages_is_suggested_once() {
        let library = [
            chart("a", "Starlight", "Master"),
            chart("b", "Starlight", "Master"),
            chart("a", "Starlight", "Master"),
        ];
        assert_eq!(
            match_chart(None, None, ("Starlight", "Mira", "Master"), &library, &BTreeMap::new()),
            Found::Suggested {
                hashes: vec!["a".into(), "b".into()]
            }
        );
    }

    #[test]
    fn merging_never_removes_or_overwrites() {
        let mut favorites = BTreeSet::from(["a".to_owned()]);
        let added = merge_favorites(&mut favorites, ["a".to_owned(), "b".to_owned(), "b".to_owned()]);
        assert_eq!(added, ["b"]);
        assert_eq!(favorites.len(), 2);
        assert_eq!(merge_setting(&0, &0, &5), Setting::Taken);
        assert_eq!(merge_setting(&3, &0, &5), Setting::KeptUrg);
        assert_eq!(merge_setting(&5, &0, &5), Setting::Same);
    }

    #[test]
    fn unknown_mods_keep_the_run_out_of_the_best() {
        let known = BTreeMap::from([("mirror".to_owned(), Mod::MirrorLeftRight)]);
        assert_eq!(map_mod("mirror", &known), Mod::MirrorLeftRight);
        let unknown = map_mod("ghost", &known);
        assert_eq!(unknown, Mod::Unknown { name: "ghost".into() });
        assert_eq!(urg_gameplay::mods::best_blockers(&[Mod::MirrorLeftRight, unknown]), [1]);
    }
}
