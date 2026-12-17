//! How a chart package being imported relates to one already in the library, by the content hash of each chart, as
//! VISION's duplicate imports and versions need.
//!
//! Each incoming chart is first paired with an existing chart of the same content hash, whatever its ID, so a
//! difficulty that was only renamed keeps its scores. The rest are paired by ID, as charts that changed; the
//! charts left over were added or removed.
//!
//! ```
//! use urg_core::Rational;
//! use urg_urc::Chart;
//! use urg_urc::matching::{ChartMatch, ImportCase, compare};
//!
//! let mut existing: urg_urc::Document = serde_json::from_str(
//!     r#"{"format":"urc","version":"0.1","metadata":{"title":"Song"},"charts":[]}"#,
//! )?;
//! existing.charts.push(Chart::new("expert", Rational::from_integer(120)));
//! existing.charts.push(Chart::new("master", Rational::from_integer(120)));
//! let mut incoming = existing.clone();
//! incoming.charts[1].timing.offset = Rational::from_integer(1);
//!
//! let found = compare(&existing, &incoming);
//! assert_eq!(found.case, ImportCase::PartlyChanged);
//! assert_eq!(found.charts[0], ChartMatch::Same { existing: 0, incoming: 0 });
//! assert_eq!(found.charts[1], ChartMatch::Changed { existing: 1, incoming: 1 });
//! # Ok::<(), serde_json::Error>(())
//! ```

use serde::{Deserialize, Serialize};

use crate::{Document, Metadata, Resource};

/// How one chart of the incoming package relates to the library's, by index into each document's charts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ChartMatch {
    /// The same content, so the same score history, whatever the IDs.
    Same {
        /// The existing chart.
        existing: usize,
        /// The incoming chart.
        incoming: usize,
    },
    /// The same ID with different content: a new score history that is still linked to the old one.
    Changed {
        /// The existing chart.
        existing: usize,
        /// The incoming chart.
        incoming: usize,
    },
    /// An incoming chart with no counterpart.
    Added {
        /// The incoming chart.
        incoming: usize,
    },
    /// An existing chart with no counterpart.
    Removed {
        /// The existing chart.
        existing: usize,
    },
}

/// What kind of duplicate an import is, which decides what the library offers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ImportCase {
    /// Every chart has the same content. Only metadata or resources may differ, so the import can be skipped or
    /// can update them.
    SameContent,
    /// Some charts have the same content and others changed, were added or were removed. The unchanged charts keep
    /// their scores.
    PartlyChanged,
    /// No chart has the same content but the title is the same: a new version of the package or another package of
    /// the same song. Import it on its own rather than over the old one unless the player says it is a new version.
    SameTitle,
    /// Nothing in common.
    Different,
}

/// How an incoming package relates to an existing one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImportMatch {
    /// What kind of duplicate it is.
    pub case: ImportCase,
    /// The incoming charts in their order, then the existing charts with no counterpart.
    pub charts: Vec<ChartMatch>,
    /// Whether the title, artist, illustrator, display BPM or tags differ.
    pub metadata_differs: bool,
    /// Whether the resources differ in kind or path. Whether files with the same path hold the same bytes is the
    /// host's to check.
    pub resources_differ: bool,
}

/// How `incoming` relates to `existing`.
pub fn compare(existing: &Document, incoming: &Document) -> ImportMatch {
    let old: Vec<String> = existing.charts.iter().map(crate::Chart::content_hash).collect();
    let new: Vec<String> = incoming.charts.iter().map(crate::Chart::content_hash).collect();
    let mut used = vec![false; old.len()];
    let mut pairs: Vec<Option<ChartMatch>> = vec![None; new.len()];
    for (index, hash) in new.iter().enumerate() {
        if let Some(found) = (0..old.len()).find(|&candidate| !used[candidate] && &old[candidate] == hash) {
            used[found] = true;
            pairs[index] = Some(ChartMatch::Same {
                existing: found,
                incoming: index,
            });
        }
    }
    for (index, chart) in incoming.charts.iter().enumerate() {
        if pairs[index].is_some() {
            continue;
        }
        let same_id = (0..old.len()).find(|&candidate| !used[candidate] && existing.charts[candidate].id == chart.id);
        pairs[index] = Some(match same_id {
            Some(found) => {
                used[found] = true;
                ChartMatch::Changed {
                    existing: found,
                    incoming: index,
                }
            }
            None => ChartMatch::Added { incoming: index },
        });
    }
    let mut charts: Vec<ChartMatch> = pairs.into_iter().flatten().collect();
    charts.extend(
        used.iter()
            .enumerate()
            .filter(|(_, is_used)| !**is_used)
            .map(|(index, _)| ChartMatch::Removed { existing: index }),
    );
    let same = charts
        .iter()
        .filter(|found| matches!(found, ChartMatch::Same { .. }))
        .count();
    let case = if same == charts.len() {
        ImportCase::SameContent
    } else if same > 0 {
        ImportCase::PartlyChanged
    } else if same_title(&existing.metadata, &incoming.metadata) {
        ImportCase::SameTitle
    } else {
        ImportCase::Different
    };
    ImportMatch {
        case,
        charts,
        metadata_differs: !same_metadata(&existing.metadata, &incoming.metadata),
        resources_differ: resource_set(&existing.resources) != resource_set(&incoming.resources),
    }
}

/// Titles count as the same when they match after trimming and ignoring case.
fn same_title(a: &Metadata, b: &Metadata) -> bool {
    let title = |metadata: &Metadata| metadata.title.trim().to_lowercase();
    !title(a).is_empty() && title(a) == title(b)
}

fn same_metadata(a: &Metadata, b: &Metadata) -> bool {
    a.title == b.title
        && a.artist == b.artist
        && a.illustrator == b.illustrator
        && a.display_bpm == b.display_bpm
        && a.tags == b.tags
}

fn resource_set(resources: &[Resource]) -> Vec<(String, String)> {
    let mut set: Vec<(String, String)> = resources
        .iter()
        .map(|resource| (format!("{:?}", resource.kind), resource.path.clone()))
        .collect();
    set.sort();
    set
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Chart;
    use urg_core::Rational;

    fn document(title: &str, offsets: &[(&str, i64)]) -> Document {
        let mut document: Document = serde_json::from_str(&format!(
            r#"{{"format":"urc","version":"0.1","metadata":{{"title":"{title}"}},"charts":[]}}"#
        ))
        .expect("a document");
        for &(id, offset) in offsets {
            let mut chart = Chart::new(id, Rational::from_integer(120));
            chart.timing.offset = Rational::from_integer(offset);
            document.charts.push(chart);
        }
        document
    }

    #[test]
    fn the_same_charts_under_new_ids_keep_their_history() {
        let existing = document("Song", &[("expert", 0), ("master", 1)]);
        let mut incoming = document("Song (repack)", &[("Master", 1), ("Expert", 0)]);
        incoming.metadata.artist = "Someone".to_owned();
        let found = compare(&existing, &incoming);
        assert_eq!(found.case, ImportCase::SameContent);
        assert_eq!(
            found.charts,
            [
                ChartMatch::Same {
                    existing: 1,
                    incoming: 0
                },
                ChartMatch::Same {
                    existing: 0,
                    incoming: 1
                }
            ]
        );
        assert!(found.metadata_differs);
        assert!(!found.resources_differ);
    }

    #[test]
    fn added_and_removed_charts_are_listed() {
        let existing = document("Song", &[("expert", 0), ("remaster", 2)]);
        let incoming = document("Song", &[("expert", 0), ("master", 1)]);
        let found = compare(&existing, &incoming);
        assert_eq!(found.case, ImportCase::PartlyChanged);
        assert_eq!(found.charts[1], ChartMatch::Added { incoming: 1 });
        assert_eq!(found.charts[2], ChartMatch::Removed { existing: 1 });
        assert!(!found.metadata_differs);
    }

    #[test]
    fn same_title_and_different_songs() {
        let existing = document("Song", &[("expert", 0)]);
        assert_eq!(
            compare(&existing, &document(" song ", &[("expert", 3)])).case,
            ImportCase::SameTitle
        );
        let other = compare(&existing, &document("Other", &[("expert", 3)]));
        assert_eq!(other.case, ImportCase::Different);
        assert_eq!(
            other.charts,
            [ChartMatch::Changed {
                existing: 0,
                incoming: 0
            }]
        );
        assert_eq!(
            compare(&document("", &[]), &document("", &[])).case,
            ImportCase::SameContent
        );
        assert_eq!(
            compare(&document("", &[("a", 0)]), &document("", &[("b", 1)])).case,
            ImportCase::Different
        );
    }

    #[test]
    fn resources_compare_by_kind_and_path() {
        let existing = document("Song", &[]);
        let mut incoming = existing.clone();
        incoming.resources.push(Resource {
            rights: None,
            id: "music".to_owned(),
            kind: crate::ResourceKind::Music,
            path: "track.ogg".to_owned(),
            extensions: crate::Extensions::default(),
        });
        assert!(compare(&existing, &incoming).resources_differ);
        assert!(!compare(&incoming, &incoming).resources_differ);
    }
}
