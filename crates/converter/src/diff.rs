//! Comparing two URC documents and listing what differs.
//!
//! Object IDs are ignored, because importing the same chart twice, or reading it back after a round trip, numbers
//! the objects again. Notes are matched by their content within the same place (the ring, or the judgment line at
//! the same position in the list), so a note that only moved shows up as one change at its beat when nothing else
//! there changed, and otherwise as a removal and an addition. Notes are compared by beat, not by time: when the
//! tempo differs, notes at the same moment count as different. Numbers within [`FLOAT_TOLERANCE`] of each other count
//! as equal, so the small rounding that text formats bring does not show up.
//!
//! # Examples
//!
//! ```
//! use urg_converter::diff::{Change, diff};
//! use urg_format_simai::Simai;
//! use urg_urc::ChartFormat;
//!
//! let before = Simai.import(b"&title=Song\n&inote_5=(120){4}1,2,3,E\n")?.document;
//! let after = Simai.import(b"&title=Song\n&inote_5=(120){4}1,2,4,E\n")?.document;
//! let differences = diff(&before, &after);
//! // The third tap moved from key 3 to key 4.
//! assert_eq!(differences.entries.len(), 1);
//! assert_eq!(differences.entries[0].change, Change::Changed);
//! assert_eq!(differences.summary.changed, 1);
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```

use std::collections::BTreeMap;
use std::fmt;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use urg_core::Rational;
use urg_urc::line::JudgeLine;
use urg_urc::ring::RingPlayfield;
use urg_urc::{Chart, Document, Timing};

/// Numbers closer than this count as equal.
pub const FLOAT_TOLERANCE: f64 = 1e-6;

/// What happened to one item.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Change {
    /// The item is only in the second document.
    Added,
    /// The item is only in the first document.
    Removed,
    /// The item is in both, with different values.
    Changed,
}

impl Change {
    /// The sign used in text output: `+`, `-` or `~`.
    pub fn sign(self) -> char {
        match self {
            Self::Added => '+',
            Self::Removed => '-',
            Self::Changed => '~',
        }
    }
}

/// One difference between the documents.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DiffEntry {
    /// What happened.
    pub change: Change,
    /// Where it happened, such as `metadata.title`, `charts[master].ring.notes` or `charts[0].lines[2].layers`.
    pub path: String,
    /// The beat of a note, when the entry is about one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub beat: Option<Rational>,
    /// The audio time of that beat in seconds, in the second document for added notes and in the first otherwise.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seconds: Option<f64>,
    /// The value in the first document, without object IDs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub before: Option<Value>,
    /// The value in the second document, without object IDs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after: Option<Value>,
}

/// How many entries of each kind there are.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiffSummary {
    /// Entries for items only in the second document.
    pub added: usize,
    /// Entries for items only in the first document.
    pub removed: usize,
    /// Entries for items with different values.
    pub changed: usize,
}

/// Everything that differs between two documents.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Diff {
    /// The differences, document fields first, then each chart in order, with notes sorted by beat.
    pub entries: Vec<DiffEntry>,
    /// The counts.
    pub summary: DiffSummary,
}

impl Diff {
    /// Whether the documents have the same content.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    fn push(&mut self, entry: DiffEntry) {
        match entry.change {
            Change::Added => self.summary.added += 1,
            Change::Removed => self.summary.removed += 1,
            Change::Changed => self.summary.changed += 1,
        }
        self.entries.push(entry);
    }

    fn value(&mut self, path: String, before: Option<Value>, after: Option<Value>) {
        let change = match (&before, &after) {
            (None, None) => return,
            (Some(before), Some(after)) if same(before, after) => return,
            (None, Some(_)) => Change::Added,
            (Some(_), None) => Change::Removed,
            (Some(_), Some(_)) => Change::Changed,
        };
        self.push(DiffEntry {
            change,
            path,
            beat: None,
            seconds: None,
            before,
            after,
        });
    }

    /// Compares two JSON objects key by key, skipping `skip`.
    fn fields(&mut self, path: &str, before: &Value, after: &Value, skip: &[&str]) {
        let empty = Map::new();
        let before = before.as_object().unwrap_or(&empty);
        let after = after.as_object().unwrap_or(&empty);
        let keys = before
            .keys()
            .chain(after.keys().filter(|key| !before.contains_key(*key)));
        for key in keys.filter(|key| !skip.contains(&key.as_str())) {
            self.value(
                format!("{path}.{key}"),
                before.get(key).cloned(),
                after.get(key).cloned(),
            );
        }
    }
}

impl fmt::Display for Diff {
    /// Writes one line per entry, then a summary, as `urg diff` prints them.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for entry in &self.entries {
            write!(f, "{} {}", entry.change.sign(), entry.path)?;
            if let Some(beat) = entry.beat {
                write!(f, " at beat {beat}")?;
                if let Some(seconds) = entry.seconds {
                    write!(f, " ({seconds:.3} s)")?;
                }
            }
            match (&entry.before, &entry.after) {
                (Some(before), Some(after)) => {
                    let mut parts = Vec::new();
                    changed_parts(before, after, String::new(), &mut parts);
                    let parts: Vec<String> = parts
                        .into_iter()
                        .map(|(path, before, after)| {
                            let path = if path.is_empty() {
                                String::new()
                            } else {
                                format!("{path} ")
                            };
                            format!("{path}{} -> {}", brief(before), brief(after))
                        })
                        .collect();
                    writeln!(f, ": {}", parts.join("; "))?;
                }
                (Some(value), None) | (None, Some(value)) => writeln!(f, ": {}", brief(value))?,
                (None, None) => writeln!(f)?,
            }
        }
        let summary = &self.summary;
        if self.is_empty() {
            write!(f, "No differences.")
        } else {
            write!(
                f,
                "{} added, {} removed, {} changed.",
                summary.added, summary.removed, summary.changed
            )
        }
    }
}

/// The longest value text shown on one line of [`Diff`]'s text output.
const BRIEF_LENGTH: usize = 100;

/// Shortens a value for one line of text: long lists and texts become a count or end with `...`.
fn brief(value: &Value) -> String {
    let text = match value {
        Value::Array(items) if items.len() > 3 => format!("[{} items]", items.len()),
        _ => value.to_string(),
    };
    if text.chars().count() > BRIEF_LENGTH {
        let cut: String = text.chars().take(BRIEF_LENGTH - 3).collect();
        format!("{cut}...")
    } else {
        text
    }
}

/// Finds the parts of two values that differ, going into objects and same-length lists, so a changed note shows
/// only what changed in it, such as `duration.beats "1" -> "2"`.
fn changed_parts<'a>(
    before: &'a Value,
    after: &'a Value,
    path: String,
    parts: &mut Vec<(String, &'a Value, &'a Value)>,
) {
    if same(before, after) {
        return;
    }
    let join = |key: &str| {
        if path.is_empty() {
            key.to_owned()
        } else {
            format!("{path}.{key}")
        }
    };
    match (before, after) {
        (Value::Object(before_object), Value::Object(after_object))
            if before_object.keys().all(|key| after_object.contains_key(key))
                && after_object.keys().all(|key| before_object.contains_key(key)) =>
        {
            for (key, value) in before_object {
                changed_parts(value, &after_object[key], join(key), parts);
            }
        }
        (Value::Array(before_items), Value::Array(after_items)) if before_items.len() == after_items.len() => {
            for (index, (before, after)) in before_items.iter().zip(after_items).enumerate() {
                changed_parts(before, after, format!("{path}[{index}]"), parts);
            }
        }
        _ => parts.push((path, before, after)),
    }
}

/// Lists everything that differs from `before` to `after`.
///
/// Charts with the same ID are compared with each other. Charts left over on both sides are paired in order, and
/// the rest count as added or removed. Judgment lines are paired by their position in the list.
pub fn diff(before: &Document, after: &Document) -> Diff {
    let mut diff = Diff::default();
    let before_value = to_value(before);
    let after_value = to_value(after);
    diff.value(
        "version".to_owned(),
        before_value.get("version").cloned(),
        after_value.get("version").cloned(),
    );
    diff.fields(
        "metadata",
        before_value.get("metadata").unwrap_or(&Value::Null),
        after_value.get("metadata").unwrap_or(&Value::Null),
        &[],
    );
    diff.fields(
        "resources",
        &keyed(
            before
                .resources
                .iter()
                .map(|resource| (resource.id.clone(), to_value(resource))),
        ),
        &keyed(
            after
                .resources
                .iter()
                .map(|resource| (resource.id.clone(), to_value(resource))),
        ),
        &[],
    );
    diff.fields(
        "extensions",
        before_value.get("extensions").unwrap_or(&Value::Null),
        after_value.get("extensions").unwrap_or(&Value::Null),
        &[],
    );
    for (before, after) in pair_charts(&before.charts, &after.charts) {
        match (before, after) {
            (Some(before), Some(after)) => compare_charts(&mut diff, before, after),
            (Some(chart), None) => diff.value(format!("charts[{}]", chart.id), Some(to_value(chart)), None),
            (None, Some(chart)) => diff.value(format!("charts[{}]", chart.id), None, Some(to_value(chart))),
            (None, None) => {}
        }
    }
    diff
}

fn to_value(value: &impl Serialize) -> Value {
    serde_json::to_value(value).unwrap_or(Value::Null)
}

fn keyed(items: impl Iterator<Item = (String, Value)>) -> Value {
    Value::Object(items.collect())
}

/// Pairs charts by ID, then the remaining ones in order.
fn pair_charts<'a>(before: &'a [Chart], after: &'a [Chart]) -> Vec<(Option<&'a Chart>, Option<&'a Chart>)> {
    let mut pairs = Vec::new();
    let mut left: Vec<&Chart> = Vec::new();
    let mut taken = vec![false; after.len()];
    for chart in before {
        match after.iter().position(|other| other.id == chart.id) {
            Some(index) if !taken[index] => {
                taken[index] = true;
                pairs.push((Some(chart), Some(&after[index])));
            }
            _ => left.push(chart),
        }
    }
    let mut right = after
        .iter()
        .zip(&taken)
        .filter(|(_, taken)| !**taken)
        .map(|(chart, _)| chart);
    for chart in left {
        pairs.push((Some(chart), right.next()));
    }
    pairs.extend(right.map(|chart| (None, Some(chart))));
    pairs
}

fn compare_charts(diff: &mut Diff, before: &Chart, after: &Chart) {
    let path = if before.id == after.id {
        format!("charts[{}]", before.id)
    } else {
        format!("charts[{}->{}]", before.id, after.id)
    };
    diff.fields(&path, &to_value(before), &to_value(after), &["id", "ring", "lines"]);
    match (&before.ring, &after.ring) {
        (Some(ring_before), Some(ring_after)) => {
            let path = format!("{path}.ring");
            diff.value(
                format!("{path}.speed_changes"),
                Some(to_value(&ring_before.speed_changes)),
                Some(to_value(&ring_after.speed_changes)),
            );
            let notes = |chart: &Chart, ring: &RingPlayfield| -> Vec<Note> {
                ring.notes
                    .iter()
                    .map(|note| Note::new(note.beat, to_value(note), &chart.timing))
                    .collect()
            };
            compare_notes(
                diff,
                &format!("{path}.notes"),
                notes(before, ring_before),
                notes(after, ring_after),
            );
        }
        (ring_before, ring_after) => diff.value(
            format!("{path}.ring"),
            ring_before.as_ref().map(to_value),
            ring_after.as_ref().map(to_value),
        ),
    }
    match (&before.lines, &after.lines) {
        (Some(lines_before), Some(lines_after)) => {
            let path = format!("{path}.lines");
            diff.fields(&path, &to_value(lines_before), &to_value(lines_after), &["lines"]);
            let count = lines_before.lines.len().max(lines_after.lines.len());
            for index in 0..count {
                let path = format!("{path}[{index}]");
                match (lines_before.lines.get(index), lines_after.lines.get(index)) {
                    (Some(line_before), Some(line_after)) => compare_lines(
                        diff,
                        &path,
                        (before, &lines_before.lines, line_before),
                        (after, &lines_after.lines, line_after),
                    ),
                    (line_before, line_after) => {
                        diff.value(path, line_before.map(to_value), line_after.map(to_value));
                    }
                }
            }
        }
        (lines_before, lines_after) => diff.value(
            format!("{path}.lines"),
            lines_before.as_ref().map(to_value),
            lines_after.as_ref().map(to_value),
        ),
    }
}

/// A chart, the lines of its playfield and one of those lines.
type LineIn<'a> = (&'a Chart, &'a [JudgeLine], &'a JudgeLine);

fn compare_lines(diff: &mut Diff, path: &str, before: LineIn<'_>, after: LineIn<'_>) {
    let (chart_before, lines_before, line_before) = before;
    let (chart_after, lines_after, line_after) = after;
    diff.fields(
        path,
        &to_value(line_before),
        &to_value(line_after),
        &["id", "parent", "notes"],
    );
    // A parent is an object ID, so compare where the parent sits in the list instead.
    let parent = |lines: &[JudgeLine], line: &JudgeLine| {
        line.parent.map(|parent| {
            lines
                .iter()
                .position(|other| other.id == parent)
                .map_or(Value::Null, Value::from)
        })
    };
    diff.value(
        format!("{path}.parent"),
        parent(lines_before, line_before),
        parent(lines_after, line_after),
    );
    let notes = |chart: &Chart, line: &JudgeLine| -> Vec<Note> {
        line.notes
            .iter()
            .map(|note| Note::new(note.beat, to_value(note), &chart.timing))
            .collect()
    };
    compare_notes(
        diff,
        &format!("{path}.notes"),
        notes(chart_before, line_before),
        notes(chart_after, line_after),
    );
}

/// A note without its object ID.
struct Note {
    beat: Rational,
    seconds: Option<f64>,
    value: Value,
    key: String,
}

impl Note {
    fn new(beat: Rational, mut value: Value, timing: &Timing) -> Self {
        if let Some(object) = value.as_object_mut() {
            object.remove("id");
        }
        let key = canonical(&value).to_string();
        let seconds = timing.audio_seconds_at(beat).ok().map(Rational::to_f64);
        Self {
            beat,
            seconds,
            value,
            key,
        }
    }
}

/// Lists the notes only on one side, sorted by beat. A removed and an added note at the same beat become one
/// change, paired in the order they appear.
fn compare_notes(diff: &mut Diff, path: &str, before: Vec<Note>, after: Vec<Note>) {
    let mut counts: BTreeMap<&str, isize> = BTreeMap::new();
    for note in &after {
        *counts.entry(note.key.as_str()).or_default() += 1;
    }
    let mut removed = Vec::new();
    for note in &before {
        let count = counts.entry(note.key.as_str()).or_default();
        if *count > 0 {
            *count -= 1;
        } else {
            removed.push(note);
        }
    }
    // What is left in the counts are the added notes; take them from the end of their run so the first copies match.
    let mut added = Vec::new();
    for note in after.iter().rev() {
        if let Some(count) = counts.get_mut(note.key.as_str())
            && *count > 0
        {
            *count -= 1;
            added.push(note);
        }
    }
    added.reverse();
    let mut by_beat: BTreeMap<Rational, (Vec<&Note>, Vec<&Note>)> = BTreeMap::new();
    for note in removed {
        by_beat.entry(note.beat).or_default().0.push(note);
    }
    for note in added {
        by_beat.entry(note.beat).or_default().1.push(note);
    }
    for (beat, (removed, added)) in by_beat {
        let paired = removed.len().min(added.len());
        let entry = |change, seconds, before: Option<&Note>, after: Option<&Note>| DiffEntry {
            change,
            path: path.to_owned(),
            beat: Some(beat),
            seconds,
            before: before.map(|note| note.value.clone()),
            after: after.map(|note| note.value.clone()),
        };
        for (before, after) in removed.iter().zip(&added) {
            diff.push(entry(Change::Changed, before.seconds, Some(before), Some(after)));
        }
        for note in &removed[paired..] {
            diff.push(entry(Change::Removed, note.seconds, Some(note), None));
        }
        for note in &added[paired..] {
            diff.push(entry(Change::Added, note.seconds, None, Some(note)));
        }
    }
}

/// Sorts object keys and rounds numbers to [`FLOAT_TOLERANCE`], so equal content gives equal text.
fn canonical(value: &Value) -> Value {
    match value {
        Value::Object(object) => {
            let mut keys: Vec<&String> = object.keys().collect();
            keys.sort();
            Value::Object(
                keys.into_iter()
                    .map(|key| (key.clone(), canonical(&object[key])))
                    .collect(),
            )
        }
        Value::Array(items) => Value::Array(items.iter().map(canonical).collect()),
        Value::Number(number) if !number.is_i64() && !number.is_u64() => number
            .as_f64()
            .and_then(|number| serde_json::Number::from_f64((number / FLOAT_TOLERANCE).round() * FLOAT_TOLERANCE))
            .map_or_else(|| value.clone(), Value::Number),
        _ => value.clone(),
    }
}

fn same(before: &Value, after: &Value) -> bool {
    before == after || canonical(before) == canonical(after)
}

#[cfg(test)]
mod tests {
    use super::*;
    use urg_urc::ObjectId;
    use urg_urc::extension::Extensions;
    use urg_urc::line::{ExtendedEvents, LineNote, LineNoteKind, LinePlayfield, LineSide};

    fn document(charts: Vec<Chart>) -> Document {
        let mut document = Document::new();
        document.charts = charts;
        document
    }

    fn line(id: u64, parent: Option<u64>, notes: Vec<LineNote>) -> JudgeLine {
        JudgeLine {
            attach_ui: None,
            id: ObjectId(id),
            name: String::new(),
            texture: None,
            parent: parent.map(ObjectId),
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
            extensions: Extensions::new(),
        }
    }

    fn note(id: u64, beat: i64, x: f64) -> LineNote {
        let beat = Rational::from_integer(beat);
        LineNote {
            tint: None,
            hit_effect_tint: None,
            id: ObjectId(id),
            kind: LineNoteKind::Tap,
            beat,
            end_beat: beat,
            position_x: x,
            side: LineSide::Above,
            is_fake: false,
            speed: 1.0,
            size: 1.0,
            judge_area: 1.0,
            y_offset: 0.0,
            visible_time: 999_999.0,
            alpha: 255.0,
            hitsound: None,
            extensions: Extensions::new(),
        }
    }

    fn lines_chart(lines: Vec<JudgeLine>) -> Chart {
        let mut chart = Chart::new("hard", Rational::from_integer(120));
        chart.lines = Some(LinePlayfield {
            lines,
            ..LinePlayfield::default()
        });
        chart
    }

    #[test]
    fn ignores_object_ids_and_rounding() {
        let before = document(vec![lines_chart(vec![line(
            1,
            None,
            vec![note(2, 1, 0.1), note(3, 2, 0.2)],
        )])]);
        let after = document(vec![lines_chart(vec![line(
            7,
            None,
            vec![note(9, 1, 0.1 + 1e-9), note(8, 2, 0.2)],
        )])]);
        let differences = diff(&before, &after);
        assert!(differences.is_empty(), "{differences}");
        assert_eq!(differences.to_string(), "No differences.");
    }

    #[test]
    fn lists_added_removed_and_changed_notes_by_beat() {
        let before = document(vec![lines_chart(vec![line(
            1,
            None,
            vec![note(2, 1, 0.0), note(3, 2, 0.0)],
        )])]);
        let after = document(vec![lines_chart(vec![line(
            1,
            None,
            vec![note(2, 2, 0.5), note(4, 3, 0.0)],
        )])]);
        let differences = diff(&before, &after);
        let found: Vec<(Change, Option<Rational>)> = differences
            .entries
            .iter()
            .map(|entry| (entry.change, entry.beat))
            .collect();
        assert_eq!(
            found,
            [
                (Change::Removed, Some(Rational::from_integer(1))),
                (Change::Changed, Some(Rational::from_integer(2))),
                (Change::Added, Some(Rational::from_integer(3))),
            ]
        );
        assert_eq!(differences.entries[0].path, "charts[hard].lines[0].notes");
        // At 120 BPM, beat 1 is half a second in.
        assert_eq!(differences.entries[0].seconds, Some(0.5));
        assert_eq!(
            differences.entries[0].before.as_ref().and_then(|note| note.get("id")),
            None
        );
        assert_eq!(
            differences.summary,
            DiffSummary {
                added: 1,
                removed: 1,
                changed: 1
            }
        );
        let text = differences.to_string();
        assert!(
            text.starts_with("- charts[hard].lines[0].notes at beat 1 (0.500 s): {"),
            "{text}"
        );
        assert!(text.ends_with("1 added, 1 removed, 1 changed."), "{text}");
    }

    #[test]
    fn duplicate_notes_are_counted() {
        let before = document(vec![lines_chart(vec![line(1, None, vec![note(2, 1, 0.0)])])]);
        let after = document(vec![lines_chart(vec![line(
            1,
            None,
            vec![note(2, 1, 0.0), note(3, 1, 0.0)],
        )])]);
        let differences = diff(&before, &after);
        assert_eq!(differences.summary.added, 1);
        assert_eq!(differences.entries.len(), 1);
    }

    #[test]
    fn compares_parents_by_position_and_lines_by_index() {
        let before = document(vec![lines_chart(vec![line(1, None, vec![]), line(2, Some(1), vec![])])]);
        let after = document(vec![lines_chart(vec![
            line(5, None, vec![]),
            line(6, Some(5), vec![]),
            line(7, Some(6), vec![]),
        ])]);
        let differences = diff(&before, &after);
        assert_eq!(differences.entries.len(), 1, "{differences}");
        assert_eq!(differences.entries[0].path, "charts[hard].lines[2]");
        assert_eq!(differences.entries[0].change, Change::Added);
    }

    #[test]
    fn pairs_charts_by_id_then_in_order() {
        let mut easy = lines_chart(vec![]);
        easy.id = "easy".to_owned();
        let mut renamed = lines_chart(vec![]);
        renamed.id = "master".to_owned();
        renamed.level = "13".to_owned();
        let before = document(vec![easy.clone(), lines_chart(vec![])]);
        let after = document(vec![renamed, easy, lines_chart(vec![]), lines_chart(vec![])]);
        let differences = diff(&before, &after);
        let paths: Vec<&str> = differences.entries.iter().map(|entry| entry.path.as_str()).collect();
        // `easy` and the first `hard` match by ID; the second `hard` is left over and counts as added. `master` has
        // no partner left, so it is added too.
        assert_eq!(paths, ["charts[master]", "charts[hard]"]);
        assert!(differences.entries.iter().all(|entry| entry.change == Change::Added));
    }

    #[test]
    fn charts_left_over_pair_in_order_and_the_rest_are_removed() {
        let mut easy = lines_chart(vec![line(1, None, vec![note(2, 1, 0.0)])]);
        easy.id = "easy".to_owned();
        let mut master = lines_chart(vec![line(1, None, vec![note(2, 1, 0.0), note(3, 2, 0.0)])]);
        master.id = "master".to_owned();
        let before = document(vec![easy, lines_chart(vec![])]);
        let after = document(vec![master]);
        let differences = diff(&before, &after);
        let entries: Vec<(&str, Change)> = differences
            .entries
            .iter()
            .map(|entry| (entry.path.as_str(), entry.change))
            .collect();
        // `easy` has no partner by ID, so it is compared with `master`, the first chart left over; `hard` has none.
        assert!(entries.contains(&("charts[hard]", Change::Removed)), "{entries:?}");
        assert!(
            entries
                .iter()
                .any(|(path, change)| path.starts_with("charts[easy->master]") && *change == Change::Added),
            "{entries:?}"
        );
        assert!(differences.to_string().contains("easy->master"), "{differences}");
    }

    #[test]
    fn reports_document_fields_and_playfields() {
        let mut before = document(vec![lines_chart(vec![])]);
        before.metadata.title = "A".to_owned();
        let mut after = before.clone();
        after.metadata.title = "B".to_owned();
        after.charts[0].lines = None;
        let differences = diff(&before, &after);
        let found: Vec<(&str, Change)> = differences
            .entries
            .iter()
            .map(|entry| (entry.path.as_str(), entry.change))
            .collect();
        assert_eq!(
            found,
            [
                ("metadata.title", Change::Changed),
                ("charts[hard].lines", Change::Removed)
            ]
        );
        assert!(
            differences
                .to_string()
                .starts_with("~ metadata.title: \"A\" -> \"B\"\n")
        );
    }

    #[test]
    fn changed_notes_show_only_what_changed() {
        let before = document(vec![lines_chart(vec![line(1, None, vec![note(2, 1, 0.0)])])]);
        let after = document(vec![lines_chart(vec![line(1, None, vec![note(2, 1, 0.5)])])]);
        let mut after_with_two = after.clone();
        let mut moved = note(3, 1, 0.0);
        moved.speed = 2.0;
        after_with_two.charts[0].lines.as_mut().unwrap().lines[0].notes = vec![moved];
        let text = diff(&before, &after).to_string();
        assert!(
            text.starts_with("~ charts[hard].lines[0].notes at beat 1 (0.500 s): position_x 0.0 -> 0.5\n"),
            "{text}"
        );
        let text = diff(&before, &after_with_two).to_string();
        assert!(text.contains(": speed 1.0 -> 2.0\n"), "{text}");
        let text = diff(&before, &before).to_string();
        assert_eq!(text, "No differences.");
        let (left, right) = (serde_json::json!([1, {"a": 2}]), serde_json::json!([1, {"a": 3}]));
        let mut parts = Vec::new();
        changed_parts(&left, &right, String::new(), &mut parts);
        assert_eq!(parts.len(), 1);
        assert_eq!(parts[0].0, "[1].a");
    }

    #[test]
    fn long_values_are_shortened() {
        assert_eq!(brief(&Value::from(vec![1, 2, 3, 4])), "[4 items]");
        let long = brief(&Value::from("x".repeat(200)));
        assert_eq!(long.chars().count(), BRIEF_LENGTH);
        assert!(long.ends_with("..."));
    }
}
