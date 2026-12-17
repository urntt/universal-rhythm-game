//! How URG tells charts apart and which scores they share (D202), as VISION's chart identification says.
//!
//! A chart has several identities, each for its own job: the package ID keeps library entries, favourites and
//! playlists together, the content hash (`urg_urc::Chart::content_hash`) keeps the local play history of one level,
//! the file hash spots files that are exactly the same, and the server with its remote chart ID keeps online scores
//! apart. [`Identity`] holds them and says which scores two charts share.
//!
//! When a conversion keeps the gameplay, the target has the same content hash and simply shares the history. When it
//! changes what the player does, such as splitting a Slide into Drags, the target has its own hash and its own
//! scores, and a [`Link`] in [`Links`] remembers which chart it came from, so the details page can show the source's
//! scores beside it.
//!
//! ```
//! use urg_library::identity::{Links, Relation};
//!
//! let mut links = Links::default();
//! // A lossless conversion has the same hash, so there is nothing to link: the history is shared.
//! assert!(!links.add("ring", "ring", Relation::Converted));
//! assert!(links.add("ring", "drags", Relation::Converted));
//! assert!(links.add("drags", "drags-edited", Relation::Edited));
//! assert_eq!(links.sources("drags-edited")[0].source, "drags");
//! assert_eq!(links.related("ring"), ["drags", "drags-edited"]);
//! ```

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

/// A chart on a server: the server's identifier, such as its address, and the chart's ID there.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct Remote {
    /// The server the chart came from.
    pub server: String,
    /// The chart's ID on that server.
    pub chart: String,
}

/// Every identity of one level of a chart.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Identity {
    /// The package the level is in, for library entries, favourites, playlists and package versions.
    pub package: Option<String>,
    /// The content hash of the level, which its local play history is kept under.
    pub content: String,
    /// The SHA-256 of the file the level was read from, when the host has it, to reuse caches.
    pub file: Option<String>,
    /// Where the level came from online, if anywhere.
    pub remote: Option<Remote>,
}

impl Identity {
    /// Whether the two levels share their local play history: their contents are the same, wherever they came from
    /// and however they are packed.
    pub fn shares_history(&self, other: &Self) -> bool {
        !self.content.is_empty() && self.content == other.content
    }

    /// Whether the two levels share online scores: only the same chart on the same server does. Local charts have
    /// no online scores, and sharing local history never merges the scores of two servers.
    pub fn shares_online_scores(&self, other: &Self) -> bool {
        self.remote.is_some() && self.remote == other.remote
    }

    /// Whether the two levels were read from exactly the same file, so a cache made for one serves the other.
    pub fn is_same_file(&self, other: &Self) -> bool {
        self.file.is_some() && self.file == other.file
    }
}

/// Why a chart was made from another one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Relation {
    /// It was converted to another playfield or format, and the conversion changed the gameplay.
    Converted,
    /// It was edited from the source, for example as a new version in the editor.
    Edited,
}

/// The target chart was made from the source chart, by content hash.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct Link {
    /// The content hash of the chart it was made from.
    pub source: String,
    /// The content hash of the chart that was made.
    pub target: String,
    /// How it was made.
    pub relation: Relation,
}

/// Every link between charts the library knows, saved as a JSON array.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Links(Vec<Link>);

impl Links {
    /// Remembers that `target` was made from `source`. Returns `false` and adds nothing when the two have the same
    /// content, which share their history instead, when a hash is empty, or when the link is already known; a known
    /// pair keeps its first relation.
    pub fn add(&mut self, source: &str, target: &str, relation: Relation) -> bool {
        if source.is_empty() || target.is_empty() || source == target {
            return false;
        }
        if self.0.iter().any(|link| link.source == source && link.target == target) {
            return false;
        }
        self.0.push(Link {
            source: source.to_owned(),
            target: target.to_owned(),
            relation,
        });
        true
    }

    /// The links to the charts `hash` was made from.
    pub fn sources(&self, hash: &str) -> Vec<&Link> {
        self.0.iter().filter(|link| link.target == hash).collect()
    }

    /// The links to the charts made from `hash`.
    pub fn derived(&self, hash: &str) -> Vec<&Link> {
        self.0.iter().filter(|link| link.source == hash).collect()
    }

    /// Every chart linked to `hash` through any number of links, in either direction, without `hash` itself, in
    /// hash order.
    pub fn related(&self, hash: &str) -> Vec<String> {
        let mut found = BTreeSet::from([hash.to_owned()]);
        let mut next = vec![hash.to_owned()];
        while let Some(current) = next.pop() {
            for link in &self.0 {
                let other = if link.source == current {
                    &link.target
                } else if link.target == current {
                    &link.source
                } else {
                    continue;
                };
                if found.insert(other.clone()) {
                    next.push(other.clone());
                }
            }
        }
        found.remove(hash);
        found.into_iter().collect()
    }

    /// Forgets the links of charts that `is_kept` no longer keeps, such as charts whose every copy left the
    /// library and that have no history, and returns how many links went.
    pub fn retain(&mut self, mut is_kept: impl FnMut(&str) -> bool) -> usize {
        let before = self.0.len();
        self.0.retain(|link| is_kept(&link.source) && is_kept(&link.target));
        before - self.0.len()
    }

    /// Every link, in the order they were added.
    pub fn as_slice(&self) -> &[Link] {
        &self.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn identity(content: &str, file: Option<&str>, remote: Option<(&str, &str)>) -> Identity {
        Identity {
            package: Some("pack".to_owned()),
            content: content.to_owned(),
            file: file.map(str::to_owned),
            remote: remote.map(|(server, chart)| Remote {
                server: server.to_owned(),
                chart: chart.to_owned(),
            }),
        }
    }

    #[test]
    fn the_same_content_shares_history_but_not_online_scores() {
        let official = identity("a", Some("f1"), Some(("urg.example", "1")));
        let mirror = identity("a", Some("f2"), Some(("mirror.example", "1")));
        let local = identity("a", Some("f1"), None);
        assert!(official.shares_history(&mirror) && official.shares_history(&local));
        assert!(!official.shares_online_scores(&mirror));
        assert!(!local.shares_online_scores(&local));
        assert!(official.shares_online_scores(&official.clone()));
        assert!(official.is_same_file(&local) && !official.is_same_file(&mirror));
        let edited = identity("b", Some("f1"), None);
        assert!(!edited.shares_history(&local));
        assert!(!Identity::default().shares_history(&Identity::default()));
    }

    #[test]
    fn links_skip_equal_contents_and_repeats() {
        let mut links = Links::default();
        assert!(!links.add("a", "a", Relation::Converted));
        assert!(!links.add("", "b", Relation::Converted));
        assert!(links.add("a", "b", Relation::Converted));
        assert!(!links.add("a", "b", Relation::Edited));
        assert_eq!(links.as_slice()[0].relation, Relation::Converted);
        assert_eq!(links.derived("a").len(), 1);
        assert!(links.sources("a").is_empty());
    }

    #[test]
    fn related_charts_follow_links_both_ways_and_survive_cycles() {
        let mut links = Links::default();
        links.add("a", "b", Relation::Converted);
        links.add("b", "c", Relation::Edited);
        links.add("c", "a", Relation::Converted);
        links.add("x", "y", Relation::Converted);
        assert_eq!(links.related("b"), ["a", "c"]);
        assert_eq!(links.related("y"), ["x"]);
        assert!(links.related("z").is_empty());
        assert_eq!(links.retain(|hash| hash != "c"), 2);
        assert_eq!(links.related("a"), ["b"]);
    }

    #[test]
    fn links_save_as_a_json_array() {
        let mut links = Links::default();
        links.add("a", "b", Relation::Edited);
        let json = serde_json::to_value(&links).unwrap();
        assert_eq!(
            json,
            serde_json::json!([{"source": "a", "target": "b", "relation": "edited"}])
        );
        assert_eq!(serde_json::from_value::<Links>(json).unwrap(), links);
    }
}
