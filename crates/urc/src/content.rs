//! The content hash of a chart: which notes there are and how they are played, without names, art or anything else
//! that changes nothing for the player, so local score history follows a chart across moves, repacks and lossless
//! conversions (VISION's chart identification).
//!
//! The hash is the SHA-256 of a canonical JSON form of the chart, after [`CONTENT_HASH_VERSION`] and a line break,
//! in lowercase hexadecimal. The canonical form leaves out:
//!
//! - the chart's ID, display name, level, designer, constant, color, music, cover and background video;
//! - every object ID, with a line's parent given by the parent's place among the lines instead;
//! - how a tap is drawn (round or star), whether a slide head is drawn as a star or a tap, and Touch fireworks;
//! - line names, textures and their GIF events, the part of the game screen a line carries, draw order, colors, text
//!   events, and the drawn size, hit sound and tints of line notes;
//! - time signatures, which only decide where bar lines are drawn (D233);
//! - extension data, which holds what URG does not model and so does not play, such as the difficulty number and
//!   version a source format wrote.
//!
//! Lengths of holds and slides count in seconds, so a length written in beats and the same length at a fixed tempo
//! hash the same.
//!
//! Notes are sorted, so the order a file lists them in does not matter, and object keys are sorted. Everything else
//! counts, such as line motion, note speeds and visibility: leaving out something that matters would merge the
//! history of two different charts, while counting something that does not only starts a new one.
//!
//! ```
//! use urg_core::Rational;
//! use urg_urc::Chart;
//!
//! let mut chart = Chart::new("master", Rational::from_integer(120));
//! let hash = chart.content_hash();
//! assert_eq!(hash.len(), 64);
//! chart.name = "Master".to_owned();
//! chart.level = "13+".to_owned();
//! assert_eq!(chart.content_hash(), hash);
//! ```

use std::collections::HashMap;

use serde_json::Value;

use crate::id::ObjectId;
use crate::ring::{RingNoteKind, SlideDuration, SlideHead, TapStyle};
use crate::{Chart, Extensions, source};
use urg_core::{Rational, Span, TempoMap};

/// The version of the canonical form, written before it into the hash. A change to what the hash covers changes
/// the version, so a host can tell an old hash from a different chart and work the new one out again.
pub const CONTENT_HASH_VERSION: &str = "urg-content-1";

impl Chart {
    /// The content hash of the chart, as the [module](crate::content) describes it.
    ///
    /// # Panics
    ///
    /// Never: a chart always turns into JSON.
    #[must_use]
    pub fn content_hash(&self) -> String {
        let canonical = canonical(&playable(self));
        source::sha256_hex(format!("{CONTENT_HASH_VERSION}\n{canonical}").as_bytes())
    }
}

/// The chart with what the hash leaves out cleared, as JSON.
fn playable(chart: &Chart) -> Value {
    let mut chart = chart.clone();
    chart.id.clear();
    chart.name.clear();
    chart.level.clear();
    chart.designer.clear();
    chart.constant = None;
    chart.color = None;
    chart.music = None;
    chart.illustration = None;
    chart.video = None;
    chart.extensions = Extensions::default();
    chart.timing.meters.clear();
    let tempo = chart.timing.tempo.clone();
    if let Some(ring) = &mut chart.ring {
        for note in &mut ring.notes {
            note.id = ObjectId(0);
            note.extensions = Extensions::default();
            match &mut note.kind {
                RingNoteKind::Tap { style, .. } => *style = TapStyle::Ring,
                RingNoteKind::Touch { firework, .. } => *firework = false,
                RingNoteKind::Hold { duration, .. } => in_seconds(duration, note.beat, &tempo),
                RingNoteKind::TouchHold { duration, firework, .. } => {
                    *firework = false;
                    in_seconds(duration, note.beat, &tempo);
                }
                RingNoteKind::Slide { head, tracks, .. } => {
                    if *head == SlideHead::Tap {
                        *head = SlideHead::Star;
                    }
                    for track in tracks {
                        let Ok(mut start) = track.wait.end_beat(note.beat, &tempo) else {
                            continue;
                        };
                        in_seconds(&mut track.wait, note.beat, &tempo);
                        match &mut track.duration {
                            SlideDuration::Total(span) => in_seconds(span, start, &tempo),
                            SlideDuration::PerSegment(spans) => {
                                for span in spans {
                                    let next = span.end_beat(start, &tempo);
                                    in_seconds(span, start, &tempo);
                                    let Ok(next) = next else { break };
                                    start = next;
                                }
                            }
                        }
                    }
                }
                RingNoteKind::Raw { .. } => {}
            }
        }
        ring.notes.sort_by_cached_key(|note| canonical(&to_json(note)));
    }
    if let Some(lines) = &mut chart.lines {
        // How long the lines are drawn changes how the chart looks, not how it plays.
        lines.line_length = crate::line::DEFAULT_LINE_LENGTH;
        let places: HashMap<ObjectId, usize> = lines
            .lines
            .iter()
            .enumerate()
            .map(|(place, line)| (line.id, place))
            .collect();
        for line in &mut lines.lines {
            line.id = ObjectId(0);
            // A parent that is not a line of the chart stays as it is.
            line.parent = line
                .parent
                .map(|parent| places.get(&parent).map_or(parent, |&place| ObjectId(place as u64)));
            line.name.clear();
            line.texture = None;
            line.attach_ui = None;
            line.z_order = 0;
            line.extended.color.clear();
            line.extended.text.clear();
            line.extended.gif = None;
            line.extensions = Extensions::default();
            let extended = &mut line.extended;
            let events = line
                .layers
                .iter_mut()
                .chain(line.judge_layers.iter_mut().flatten())
                .flat_map(|layer| {
                    [
                        &mut layer.move_x,
                        &mut layer.move_y,
                        &mut layer.rotate,
                        &mut layer.alpha,
                        &mut layer.speed,
                    ]
                });
            for event in events
                .chain([&mut extended.scale_x, &mut extended.scale_y, &mut extended.incline])
                .flatten()
            {
                event.extensions = Extensions::default();
            }
            for note in &mut line.notes {
                note.id = ObjectId(0);
                note.extensions = Extensions::default();
                // Only how wide the note is drawn; `judge_area` is how wide it is judged.
                note.size = 1.0;
                note.hitsound = None;
                note.tint = None;
                note.hit_effect_tint = None;
            }
            line.notes.sort_by_cached_key(|note| canonical(&to_json(note)));
        }
    }
    to_json(&chart)
}

/// Turns a length into seconds from `start`, so that the same length written in beats, seconds or beats at a fixed
/// tempo counts the same. A length whose seconds do not fit stays as it is.
fn in_seconds(span: &mut Span, start: Rational, tempo: &TempoMap) {
    if let Ok(seconds) = span.seconds_from(start, tempo) {
        *span = Span::Seconds(seconds);
    }
}

fn to_json(value: &impl serde::Serialize) -> Value {
    serde_json::to_value(value).expect("chart data turns into JSON")
}

/// Compact JSON with the keys of every object sorted.
fn canonical(value: &Value) -> String {
    let mut text = String::new();
    write_canonical(value, &mut text);
    text
}

fn write_canonical(value: &Value, text: &mut String) {
    match value {
        Value::Array(items) => {
            text.push('[');
            for (index, item) in items.iter().enumerate() {
                if index > 0 {
                    text.push(',');
                }
                write_canonical(item, text);
            }
            text.push(']');
        }
        Value::Object(map) => {
            let mut entries: Vec<_> = map.iter().collect();
            entries.sort_by_key(|(key, _)| *key);
            text.push('{');
            for (index, (key, item)) in entries.into_iter().enumerate() {
                if index > 0 {
                    text.push(',');
                }
                text.push_str(&Value::String(key.clone()).to_string());
                text.push(':');
                write_canonical(item, text);
            }
            text.push('}');
        }
        scalar => text.push_str(&scalar.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::package;

    fn chart(json: &str) -> Chart {
        let document =
            format!(r#"{{"format": "urc", "version": "0.1", "metadata": {{"title": "Test"}}, "charts": [{json}]}}"#);
        package::parse_document_with_diagnostics(document.as_bytes())
            .expect("the document reads")
            .document
            .charts
            .remove(0)
    }

    const TEMPO: &str = r#""timing": {"tempo": [{"beat": "0", "bpm": "120"}]}"#;

    fn ring(id: &str, notes: &str) -> Chart {
        chart(&format!(r#"{{"id": "{id}", {TEMPO}, "ring": {{"notes": [{notes}]}}}}"#))
    }

    #[test]
    fn names_ids_note_order_and_looks_do_not_count() {
        let first = ring(
            "master",
            r#"{"id": 1, "beat": "0", "type": "tap", "key": 1},
               {"id": 2, "beat": "1", "type": "touch", "area": "C", "firework": true},
               {"id": 3, "beat": "2", "type": "slide", "key": 3, "head": {"kind": "tap"},
                "tracks": [{"segments": [{"kind": "straight", "end": 7}], "wait": {"beats": "1"},
                            "duration": {"total": {"beats": "1"}}}]}"#,
        );
        let mut second = ring(
            "expert",
            r#"{"id": 30, "beat": "2", "type": "slide", "key": 3,
                "tracks": [{"segments": [{"kind": "straight", "end": 7}], "wait": {"beats": "1"},
                            "duration": {"total": {"beats": "1"}}}]},
               {"id": 10, "beat": "0", "type": "tap", "key": 1, "style": "star"},
               {"id": 20, "beat": "1", "type": "touch", "area": "C"}"#,
        );
        second.name = "Expert".to_owned();
        second.designer = "Someone".to_owned();
        second.constant = Some(Rational::new(147, 10).unwrap());
        second.color = Some([255, 0, 0]);
        second.music = Some("song".to_owned());
        assert_eq!(first.content_hash(), second.content_hash());
        let hash = first.content_hash();
        assert_eq!(hash.len(), 64);
        assert!(
            hash.bytes()
                .all(|byte| byte.is_ascii_hexdigit() && !byte.is_ascii_uppercase())
        );
    }

    #[test]
    fn notes_timing_and_flags_count() {
        let tap = ring("a", r#"{"id": 1, "beat": "0", "type": "tap", "key": 1}"#);
        let other_key = ring("a", r#"{"id": 1, "beat": "0", "type": "tap", "key": 2}"#);
        let later = ring("a", r#"{"id": 1, "beat": "1", "type": "tap", "key": 1}"#);
        let broken = ring(
            "a",
            r#"{"id": 1, "beat": "0", "type": "tap", "key": 1, "modifiers": {"is_break": true}}"#,
        );
        let mut offset = tap.clone();
        offset.timing.offset = urg_core::Rational::new(1, 10).expect("a rational");
        let hashes = [&tap, &other_key, &later, &broken, &offset].map(Chart::content_hash);
        for (index, hash) in hashes.iter().enumerate() {
            assert!(
                !hashes[..index].contains(hash),
                "chart {index} hashes like an earlier one"
            );
        }
    }

    #[test]
    fn time_signatures_do_not_count() {
        let tap = ring("a", r#"{"id": 1, "beat": "0", "type": "tap", "key": 1}"#);
        let mut waltz = tap.clone();
        waltz.timing.meters.push(crate::meter::Meter {
            beat: urg_core::Rational::from(4),
            numerator: 3,
            denominator: 4,
        });
        assert_eq!(waltz.content_hash(), tap.content_hash());
    }

    #[test]
    fn line_parents_count_by_place_and_looks_do_not_count() {
        let lines = |first: u64, second: u64, name: &str, color: &str, size: f64| {
            chart(&format!(
                r#"{{"id": "x", {TEMPO}, "lines": {{"canvas_width": 1350, "canvas_height": 900, "lines": [
                    {{"id": {first}, "name": "{name}", "notes": [
                        {{"id": 5, "kind": "tap", "beat": "1", "end_beat": "1", "position_x": 0,
                          "speed": 1, "size": {size},
                          "y_offset": 0, "visible_time": 999, "alpha": 255, "hitsound": "{name}.wav"}}]}},
                    {{"id": {second}, "parent": {first}, "z_order": 3, "extended": {{"color": [{color}]}}}}]}}}}"#
            ))
        };
        let event =
            r#"{"start": "0", "end": "1", "from": [255, 0, 0], "to": [0, 0, 255], "easing": {"curve": "linear"}}"#;
        let plain = lines(1, 2, "a", "", 1.0);
        let renamed = lines(7, 8, "b", event, 2.0);
        assert_eq!(plain.content_hash(), renamed.content_hash());
        let mut moved = plain.clone();
        let notes = &mut moved.lines.as_mut().expect("lines").lines[0].notes;
        notes[0].position_x = 10.0;
        assert_ne!(moved.content_hash(), plain.content_hash());
    }

    #[test]
    fn canonical_json_sorts_keys_at_every_depth() {
        let value = serde_json::json!({"b": [{"d": 1, "c": "x"}], "a": null});
        assert_eq!(canonical(&value), r#"{"a":null,"b":[{"c":"x","d":1}]}"#);
    }
}
