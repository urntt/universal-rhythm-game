//! Comparing two versions of a project (D171), as VISION's version comparison and recovery describes it.
//!
//! [`compare`] lists what was added, removed and changed from an older document to a newer one: the song metadata, each
//! resource, the order of the charts, each chart's own settings (its name, level, designer, resources, timing and
//! playfield settings), and each note and judgment line by its stable [`ObjectId`]. A chart added or removed as a whole
//! is one difference, not one per note in it. A changed item also names the fields that differ, such as `beat` or
//! `kind`, so the version history can say "moved 3 notes" rather than only "changed 3 notes".
//!
//! Line notes are matched by their ID within the chart, which is unique there, so a note moved to another judgment
//! line is a change of its `line`, not a removal and an addition.
//!
//! ```
//! use urg_core::Rational;
//! use urg_editor::compare::{Change, Item, compare};
//! use urg_urc::{Chart, Document};
//!
//! let mut old = Document::new();
//! old.charts.push(Chart::new("master", Rational::from(120)));
//! let mut new = old.clone();
//! new.metadata.title = "Renamed".into();
//! new.charts[0].level = "13+".into();
//!
//! let differences = compare(&old, &new);
//! assert_eq!(differences.len(), 2);
//! assert_eq!(differences[0].item, Item::Metadata);
//! assert_eq!(differences[0].change, Change::Modified { fields: vec!["title".into()] });
//! assert_eq!(differences[1].item, Item::Chart { chart: "master".into() });
//! ```

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use urg_urc::line::JudgeLine;
use urg_urc::ring::RingNote;
use urg_urc::{Chart, Document, ObjectId, Resource};

/// What a difference is about.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "item")]
pub enum Item {
    /// The song metadata.
    Metadata,
    /// The document's own extension data.
    Extensions,
    /// The order of the charts, which is the order the difficulties are shown in (D275). Its change lists, as its
    /// fields, the IDs of the charts in both versions in their newer order.
    ChartOrder,
    /// A resource.
    Resource {
        /// Its ID.
        id: String,
    },
    /// A chart's own settings, or the whole chart when it was added or removed.
    Chart {
        /// The chart's ID.
        chart: String,
    },
    /// A ring note.
    RingNote {
        /// The chart's ID.
        chart: String,
        /// The note's ID.
        id: ObjectId,
    },
    /// A judgment line's own settings and animations, without its notes.
    Line {
        /// The chart's ID.
        chart: String,
        /// The line's ID.
        id: ObjectId,
    },
    /// A note on a judgment line.
    LineNote {
        /// The chart's ID.
        chart: String,
        /// The line the note is on in the newer version, or was on when it was removed.
        line: ObjectId,
        /// The note's ID.
        id: ObjectId,
    },
}

/// How an item differs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "change")]
pub enum Change {
    /// Only the newer version has it.
    Added,
    /// Only the older version has it.
    Removed,
    /// Both have it, with these fields changed, in order. A line note moved to another line lists `line`.
    Modified {
        /// The names of the changed fields, as in URC.
        fields: Vec<String>,
    },
}

/// One difference between two versions.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Difference {
    /// What it is about.
    #[serde(flatten)]
    pub item: Item,
    /// How it differs.
    #[serde(flatten)]
    pub change: Change,
}

/// How many items were added, removed and changed.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Counts {
    /// Added items.
    pub added: usize,
    /// Removed items.
    pub removed: usize,
    /// Changed items.
    pub modified: usize,
}

/// Counts the differences by how they differ.
pub fn count(differences: &[Difference]) -> Counts {
    let mut counts = Counts::default();
    for difference in differences {
        match difference.change {
            Change::Added => counts.added += 1,
            Change::Removed => counts.removed += 1,
            Change::Modified { .. } => counts.modified += 1,
        }
    }
    counts
}

/// Lists what differs from `old` to `new`, as the module describes, sorted by item.
pub fn compare(old: &Document, new: &Document) -> Vec<Difference> {
    let mut differences = Vec::new();
    push_modified(&mut differences, Item::Metadata, &old.metadata, &new.metadata);
    if old.extensions != new.extensions {
        differences.push(Difference {
            item: Item::Extensions,
            change: Change::Modified { fields: Vec::new() },
        });
    }
    diff_maps(&mut differences, resources(old), resources(new), |id| Item::Resource {
        id,
    });
    let in_both = |document: &Document, other: &Document| -> Vec<String> {
        document
            .charts
            .iter()
            .filter(|chart| other.chart(&chart.id).is_some())
            .map(|chart| chart.id.clone())
            .collect()
    };
    let newer_order = in_both(new, old);
    if in_both(old, new) != newer_order {
        differences.push(Difference {
            item: Item::ChartOrder,
            change: Change::Modified { fields: newer_order },
        });
    }
    let old_charts: BTreeMap<_, _> = old.charts.iter().map(|chart| (chart.id.as_str(), chart)).collect();
    let new_charts: BTreeMap<_, _> = new.charts.iter().map(|chart| (chart.id.as_str(), chart)).collect();
    for (&id, &chart) in &old_charts {
        match new_charts.get(id) {
            Some(&newer) => compare_charts(&mut differences, chart, newer),
            None => differences.push(Difference {
                item: Item::Chart { chart: id.to_owned() },
                change: Change::Removed,
            }),
        }
    }
    for &id in new_charts.keys().filter(|id| !old_charts.contains_key(*id)) {
        differences.push(Difference {
            item: Item::Chart { chart: id.to_owned() },
            change: Change::Added,
        });
    }
    differences.sort_by(|a, b| a.item.cmp(&b.item));
    differences
}

fn compare_charts(differences: &mut Vec<Difference>, old: &Chart, new: &Chart) {
    let chart = &new.id;
    push_modified(
        differences,
        Item::Chart { chart: chart.clone() },
        &settings(old),
        &settings(new),
    );
    diff_maps(differences, ring_notes(old), ring_notes(new), |id| Item::RingNote {
        chart: chart.clone(),
        id,
    });
    let lines = |chart: &Chart| {
        chart
            .lines
            .iter()
            .flat_map(|playfield| &playfield.lines)
            .map(|line| (line.id, without_notes(line)))
            .collect::<BTreeMap<_, _>>()
    };
    diff_maps(differences, lines(old), lines(new), |id| Item::Line {
        chart: chart.clone(),
        id,
    });
    // Line notes are keyed by their ID alone, with the line they are on as one more field.
    let line_notes = |chart: &Chart| {
        let mut notes = BTreeMap::new();
        for line in chart.lines.iter().flat_map(|playfield| &playfield.lines) {
            for note in &line.notes {
                let mut value = to_value(note);
                if let serde_json::Value::Object(fields) = &mut value {
                    fields.insert("line".to_owned(), to_value(line.id));
                }
                notes.insert(note.id, (line.id, value));
            }
        }
        notes
    };
    let old_notes = line_notes(old);
    let new_notes = line_notes(new);
    for (&id, (line, value)) in &old_notes {
        let item = |line| Item::LineNote {
            chart: chart.clone(),
            line,
            id,
        };
        match new_notes.get(&id) {
            Some((newer_line, newer)) => {
                let fields = changed_fields(value, newer);
                if !fields.is_empty() {
                    differences.push(Difference {
                        item: item(*newer_line),
                        change: Change::Modified { fields },
                    });
                }
            }
            None => differences.push(Difference {
                item: item(*line),
                change: Change::Removed,
            }),
        }
    }
    for (&id, (line, _)) in new_notes.iter().filter(|(id, _)| !old_notes.contains_key(*id)) {
        differences.push(Difference {
            item: Item::LineNote {
                chart: chart.clone(),
                line: *line,
                id,
            },
            change: Change::Added,
        });
    }
}

fn resources(document: &Document) -> BTreeMap<String, &Resource> {
    document
        .resources
        .iter()
        .map(|resource| (resource.id.clone(), resource))
        .collect()
}

fn ring_notes(chart: &Chart) -> BTreeMap<ObjectId, &RingNote> {
    chart
        .ring
        .iter()
        .flat_map(|ring| &ring.notes)
        .map(|note| (note.id, note))
        .collect()
}

/// A chart without its notes and lines, so that its own settings compare on their own.
fn settings(chart: &Chart) -> Chart {
    let mut settings = chart.clone();
    if let Some(ring) = &mut settings.ring {
        ring.notes.clear();
    }
    if let Some(lines) = &mut settings.lines {
        lines.lines.clear();
    }
    settings
}

fn without_notes(line: &JudgeLine) -> JudgeLine {
    JudgeLine {
        notes: Vec::new(),
        ..line.clone()
    }
}

fn diff_maps<K: Ord + Clone, V: Serialize>(
    differences: &mut Vec<Difference>,
    old: BTreeMap<K, V>,
    new: BTreeMap<K, V>,
    item: impl Fn(K) -> Item,
) {
    for (key, value) in &old {
        match new.get(key) {
            Some(newer) => push_modified(differences, item(key.clone()), value, newer),
            None => differences.push(Difference {
                item: item(key.clone()),
                change: Change::Removed,
            }),
        }
    }
    for key in new.keys().filter(|key| !old.contains_key(*key)) {
        differences.push(Difference {
            item: item(key.clone()),
            change: Change::Added,
        });
    }
}

fn push_modified<T: Serialize>(differences: &mut Vec<Difference>, item: Item, old: &T, new: &T) {
    let fields = changed_fields(&to_value(old), &to_value(new));
    if !fields.is_empty() {
        differences.push(Difference {
            item,
            change: Change::Modified { fields },
        });
    }
}

fn to_value<T: Serialize>(value: T) -> serde_json::Value {
    // URC types serialize to JSON without failing: their maps have string keys and their numbers are finite or
    // written as null.
    serde_json::to_value(value).unwrap_or(serde_json::Value::Null)
}

/// The top-level fields that differ, in order. Values that are not objects differ as a whole, named `value`.
fn changed_fields(old: &serde_json::Value, new: &serde_json::Value) -> Vec<String> {
    match (old, new) {
        (serde_json::Value::Object(old), serde_json::Value::Object(new)) => {
            let mut fields: Vec<String> = old
                .iter()
                .filter(|(key, value)| new.get(*key) != Some(value))
                .map(|(key, _)| key.clone())
                .chain(new.keys().filter(|key| !old.contains_key(*key)).cloned())
                .collect();
            fields.sort();
            fields
        }
        _ if old == new => Vec::new(),
        _ => vec!["value".to_owned()],
    }
}

#[cfg(test)]
mod tests {
    use urg_core::Rational;
    use urg_urc::line::{ExtendedEvents, LineNote, LineNoteKind, LinePlayfield, LineSide};
    use urg_urc::ring::{Key, NoteModifiers, RingNoteKind, RingPlayfield};

    use super::*;

    fn tap(id: u64, beat: i64) -> RingNote {
        RingNote {
            id: ObjectId(id),
            beat: Rational::from(beat),
            kind: RingNoteKind::Tap {
                key: Key::new(1).unwrap(),
                style: Default::default(),
            },
            modifiers: NoteModifiers::default(),
            extensions: Default::default(),
        }
    }

    fn document() -> Document {
        let mut document = Document::new();
        let mut chart = Chart::new("master", Rational::from(120));
        chart.ring = Some(RingPlayfield {
            notes: vec![tap(1, 0), tap(2, 1), tap(3, 2)],
            ..Default::default()
        });
        document.charts.push(chart);
        document.charts.push(Chart::new("expert", Rational::from(120)));
        document
    }

    #[test]
    fn moving_a_difficulty_is_a_change_of_the_chart_order() {
        let old = document();
        let mut new = old.clone();
        new.charts.swap(0, 1);
        assert_eq!(
            compare(&old, &new),
            vec![Difference {
                item: Item::ChartOrder,
                change: Change::Modified {
                    fields: vec!["expert".into(), "master".into()],
                },
            }]
        );
        // Adding or removing a chart alone leaves the order of the others as it was.
        let mut added = old.clone();
        added.charts.insert(0, Chart::new("basic", Rational::from(120)));
        assert!(
            compare(&old, &added)
                .iter()
                .all(|difference| difference.item != Item::ChartOrder)
        );
        let mut removed = old.clone();
        removed.charts.remove(0);
        assert!(
            compare(&old, &removed)
                .iter()
                .all(|difference| difference.item != Item::ChartOrder)
        );
    }

    #[test]
    fn same_documents_have_no_differences() {
        assert!(compare(&document(), &document()).is_empty());
    }

    #[test]
    fn notes_are_matched_by_id() {
        let old = document();
        let mut new = old.clone();
        let notes = &mut new.charts[0].ring.as_mut().unwrap().notes;
        notes.remove(0);
        notes[0].beat = Rational::from(5);
        notes.push(tap(4, 3));
        let differences = compare(&old, &new);
        let note = |id| Item::RingNote {
            chart: "master".into(),
            id: ObjectId(id),
        };
        assert_eq!(
            differences,
            [
                Difference {
                    item: note(1),
                    change: Change::Removed
                },
                Difference {
                    item: note(2),
                    change: Change::Modified {
                        fields: vec!["beat".into()]
                    }
                },
                Difference {
                    item: note(4),
                    change: Change::Added
                },
            ]
        );
        assert_eq!(
            count(&differences),
            Counts {
                added: 1,
                removed: 1,
                modified: 1
            }
        );
    }

    #[test]
    fn whole_charts_and_resources() {
        let old = document();
        let mut new = old.clone();
        new.charts.remove(0);
        new.charts.push(Chart::new("basic", Rational::from(120)));
        new.resources.push(Resource {
            rights: None,
            id: "song".into(),
            kind: urg_urc::ResourceKind::Music,
            path: "song.ogg".into(),
            extensions: Default::default(),
        });
        let items: Vec<_> = compare(&old, &new).into_iter().map(|d| (d.item, d.change)).collect();
        assert_eq!(
            items,
            [
                (Item::Resource { id: "song".into() }, Change::Added),
                (Item::Chart { chart: "basic".into() }, Change::Added),
                (Item::Chart { chart: "master".into() }, Change::Removed),
            ]
        );
    }

    #[test]
    fn moved_line_notes_are_changes() {
        let note = LineNote {
            tint: None,
            hit_effect_tint: None,
            id: ObjectId(10),
            kind: LineNoteKind::Tap,
            beat: Rational::from(1),
            end_beat: Rational::from(1),
            position_x: 0.0,
            side: LineSide::default(),
            is_fake: false,
            speed: 1.0,
            size: 1.0,
            judge_area: 1.0,
            y_offset: 0.0,
            visible_time: 999.0,
            alpha: 255.0,
            hitsound: None,
            extensions: Default::default(),
        };
        let line = |id, notes| JudgeLine {
            attach_ui: None,
            id: ObjectId(id),
            name: String::new(),
            texture: None,
            parent: None,
            rotate_with_parent: false,
            offset_axes: Default::default(),
            z_order: 0,
            is_cover: true,
            bpm_factor: 1.0,
            layers: Vec::new(),
            judge_layers: None,
            extended: ExtendedEvents::default(),
            controls: Default::default(),
            notes,
            extensions: Default::default(),
        };
        let mut old = Document::new();
        let mut chart = Chart::new("lines", Rational::from(120));
        chart.lines = Some(LinePlayfield {
            lines: vec![line(1, vec![note]), line(2, Vec::new())],
            ..Default::default()
        });
        old.charts.push(chart);
        let mut new = old.clone();
        let lines = &mut new.charts[0].lines.as_mut().unwrap().lines;
        let moved = lines[0].notes.pop().unwrap();
        lines[1].notes.push(moved);
        lines[1].name = "second".into();
        assert_eq!(
            compare(&old, &new),
            [
                Difference {
                    item: Item::Line {
                        chart: "lines".into(),
                        id: ObjectId(2)
                    },
                    change: Change::Modified {
                        fields: vec!["name".into()]
                    }
                },
                Difference {
                    item: Item::LineNote {
                        chart: "lines".into(),
                        line: ObjectId(2),
                        id: ObjectId(10)
                    },
                    change: Change::Modified {
                        fields: vec!["line".into()]
                    }
                },
            ]
        );
        // A note taken off a line, one put on it, and other extensions on the document.
        let mut added = new.clone();
        let lines = &mut added.charts[0].lines.as_mut().unwrap().lines;
        let mut other = lines[1].notes.pop().unwrap();
        other.id = ObjectId(11);
        lines[0].notes.push(other);
        added.extensions.insert("tool", 1, serde_json::json!(1));
        let changes: Vec<(Item, Change)> = compare(&new, &added)
            .into_iter()
            .map(|difference| (difference.item, difference.change))
            .collect();
        let line_note = |line, id| Item::LineNote {
            chart: "lines".into(),
            line: ObjectId(line),
            id: ObjectId(id),
        };
        assert_eq!(
            changes,
            [
                (Item::Extensions, Change::Modified { fields: Vec::new() }),
                (line_note(1, 11), Change::Added),
                (line_note(2, 10), Change::Removed),
            ]
        );
    }

    #[test]
    fn differences_read_as_json() {
        let difference = Difference {
            item: Item::Chart { chart: "master".into() },
            change: Change::Modified {
                fields: vec!["level".into()],
            },
        };
        let json = serde_json::to_value(&difference).unwrap();
        assert_eq!(
            json,
            serde_json::json!({"item": "chart", "chart": "master", "change": "modified", "fields": ["level"]})
        );
        assert_eq!(serde_json::from_value::<Difference>(json).unwrap(), difference);
    }
}
