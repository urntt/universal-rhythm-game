//! Checks that a document is consistent beyond what its JSON shape guarantees.

use std::collections::{BTreeMap, BTreeSet};

use urg_core::{Diagnostic, Location, Rational};

use crate::document::{Chart, Document};
use crate::line::LineNoteKind;
use crate::ring::{RingNoteKind, SlideShape};

/// Checks a document and returns every problem found. Errors mean other tools may reject or misread the
/// document; warnings point at content that is allowed but probably unintended.
pub fn validate(document: &Document) -> Vec<Diagnostic> {
    let mut out = Vec::new();
    if !document.version.is_readable() {
        out.push(Diagnostic::error(
            "urc.unsupported_version",
            format!("format version {} is not supported by this tool", document.version),
        ));
    }

    let mut resource_ids = BTreeSet::new();
    for (index, resource) in document.resources.iter().enumerate() {
        let location = Location::Path(format!("resources[{index}]"));
        if !resource_ids.insert(resource.id.as_str()) {
            out.push(
                Diagnostic::error(
                    "urc.duplicate_resource",
                    format!("resource ID `{}` is used twice", resource.id),
                )
                .at(location.clone()),
            );
        }
        if let Err(reason) = check_relative_path(&resource.path) {
            out.push(
                Diagnostic::error(
                    "urc.unsafe_resource_path",
                    format!("resource path `{}` {reason}", resource.path),
                )
                .at(location),
            );
        }
    }

    let mut chart_ids = BTreeSet::new();
    for (index, chart) in document.charts.iter().enumerate() {
        if !chart_ids.insert(chart.id.as_str()) {
            out.push(
                Diagnostic::error("urc.duplicate_chart", format!("chart ID `{}` is used twice", chart.id))
                    .at(Location::Path(format!("charts[{index}]"))),
            );
        }
        validate_chart(chart, index, &resource_ids, &mut out);
    }
    out
}

/// Checks that `path` is a relative path that stays inside its folder.
///
/// # Errors
///
/// Returns a short English reason for a path that [`urg_archive::check_path`] rejects.
pub fn check_relative_path(path: &str) -> Result<(), &'static str> {
    urg_archive::check_path(path).map_err(urg_archive::PathError::reason)
}

fn object(chart: &Chart, id: u64) -> Location {
    Location::Object {
        chart: chart.id.clone(),
        object: id,
    }
}

fn validate_chart(chart: &Chart, index: usize, resources: &BTreeSet<&str>, out: &mut Vec<Diagnostic>) {
    let path = |field: &str| Location::Path(format!("charts[{index}].{field}"));
    for (field, value) in [
        ("music", &chart.music),
        ("illustration", &chart.illustration),
        ("video", &chart.video),
    ] {
        if let Some(id) = value
            && !resources.contains(id.as_str())
        {
            out.push(
                Diagnostic::warning(
                    "urc.unknown_resource",
                    format!("chart `{}` refers to missing resource `{id}`", chart.id),
                )
                .at(path(field)),
            );
        }
    }
    if chart.ring.is_none() && chart.lines.is_none() {
        out.push(Diagnostic::info("urc.empty_chart", format!("chart `{}` has no playfield", chart.id)).at(path("id")));
    }
    for problem in crate::meter::problems(&chart.timing.meters) {
        let meter = chart.timing.meters[problem];
        out.push(
            Diagnostic::warning(
                "urc.invalid_meter",
                format!(
                    "the time signature {}/{} at beat {} is not 1 to 64 over a power of two up to 64, is before beat \
                     0, or is not after the signature before it; bars count it as described in the specification",
                    meter.numerator, meter.denominator, meter.beat
                ),
            )
            .at(path(&format!("timing.meters[{problem}]"))),
        );
    }

    let mut ids = BTreeSet::new();
    let mut check_id = |id: u64, out: &mut Vec<Diagnostic>| {
        if !ids.insert(id) {
            out.push(
                Diagnostic::error("urc.duplicate_object", format!("object ID #{id} is used twice"))
                    .at(object(chart, id)),
            );
        }
    };

    if let Some(ring) = &chart.ring {
        let mut previous: Option<Rational> = None;
        for note in &ring.notes {
            check_id(note.id.0, out);
            if note.beat.is_negative() {
                out.push(
                    Diagnostic::warning("urc.negative_beat", "the note is before beat 0").at(object(chart, note.id.0)),
                );
            }
            if previous.is_some_and(|beat| note.beat < beat) {
                out.push(
                    Diagnostic::warning("urc.unsorted_notes", "the note comes before the note listed above it")
                        .at(object(chart, note.id.0)),
                );
            }
            previous = Some(note.beat);
            if let RingNoteKind::Hold { duration, .. } | RingNoteKind::TouchHold { duration, .. } = &note.kind
                && duration.is_negative()
            {
                out.push(
                    Diagnostic::error("urc.reversed_note", "the hold ends before it starts")
                        .at(object(chart, note.id.0)),
                );
            }
            if let RingNoteKind::Slide { key, tracks, .. } = &note.kind {
                if tracks.is_empty() {
                    out.push(
                        Diagnostic::error("urc.empty_slide", "the slide has no track").at(object(chart, note.id.0)),
                    );
                }
                for track in tracks {
                    if track.segments.is_empty() {
                        out.push(
                            Diagnostic::error("urc.empty_slide", "a slide track has no segment")
                                .at(object(chart, note.id.0)),
                        );
                    }
                    if track
                        .segments
                        .iter()
                        .any(|segment| segment.shape == SlideShape::ViaKey && segment.via.is_none())
                    {
                        out.push(
                            Diagnostic::error("urc.missing_via_key", "a via-key slide segment has no via key")
                                .at(object(chart, note.id.0)),
                        );
                    }
                    let mut from = *key;
                    for segment in &track.segments {
                        if let SlideShape::Code { steps } = &segment.shape {
                            if steps.iter().any(|step| !step.is_valid()) {
                                out.push(
                                    Diagnostic::error(
                                        "urc.invalid_path_step",
                                        "a Slide Code path names a node or circle that does not exist",
                                    )
                                    .at(object(chart, note.id.0)),
                                );
                            } else if let Some(problem) = crate::geometry::code_problem(from, steps, segment.end) {
                                out.push(
                                    Diagnostic::warning(
                                        "urc.impossible_path",
                                        format!("{problem}; MajdataPlay cannot draw this path"),
                                    )
                                    .at(object(chart, note.id.0)),
                                );
                            }
                        }
                        from = segment.end;
                    }
                    let durations = match &track.duration {
                        crate::ring::SlideDuration::Total(span) => std::slice::from_ref(span),
                        crate::ring::SlideDuration::PerSegment(spans) => spans.as_slice(),
                    };
                    if track.wait.is_negative() || durations.iter().any(urg_core::Span::is_negative) {
                        out.push(
                            Diagnostic::error(
                                "urc.reversed_note",
                                "a slide track waits or moves for less than no time",
                            )
                            .at(object(chart, note.id.0)),
                        );
                    }
                    if let crate::ring::SlideDuration::PerSegment(spans) = &track.duration
                        && spans.len() != track.segments.len()
                    {
                        out.push(
                            Diagnostic::error(
                                "urc.slide_duration_count",
                                "a slide track has a different number of durations and segments",
                            )
                            .at(object(chart, note.id.0)),
                        );
                    }
                }
            }
        }
    }

    if let Some(lines) = &chart.lines {
        let known: BTreeMap<u64, Option<u64>> = lines
            .lines
            .iter()
            .map(|line| (line.id.0, line.parent.map(|parent| parent.0)))
            .collect();
        let cyclic = in_cycles(&known);
        for line in &lines.lines {
            check_id(line.id.0, out);
            if let Some(parent) = line.parent {
                if !known.contains_key(&parent.0) {
                    out.push(
                        Diagnostic::error("urc.unknown_parent", format!("the parent line {parent} does not exist"))
                            .at(object(chart, line.id.0)),
                    );
                } else if cyclic.contains(&line.id.0) {
                    out.push(
                        Diagnostic::error("urc.parent_cycle", "the line is its own ancestor")
                            .at(object(chart, line.id.0)),
                    );
                }
            }
            for event in line.events() {
                if event.end < event.start {
                    out.push(
                        Diagnostic::error(
                            "urc.reversed_event",
                            format!("an event ends at beat {} before it starts", event.end),
                        )
                        .at(object(chart, line.id.0)),
                    );
                }
                if let Some(error) = event
                    .easing
                    .expression
                    .as_ref()
                    .and_then(|expression| expression.error())
                {
                    out.push(
                        Diagnostic::warning(
                            "urc.invalid_expression",
                            format!("an easing expression can't be used, so its curve is used instead: {error}"),
                        )
                        .at(object(chart, line.id.0)),
                    );
                }
            }
            for note in &line.notes {
                check_id(note.id.0, out);
                if note.end_beat < note.beat {
                    out.push(
                        Diagnostic::error("urc.reversed_note", "the note ends before it starts")
                            .at(object(chart, note.id.0)),
                    );
                } else if note.kind != LineNoteKind::Hold && note.end_beat != note.beat {
                    out.push(
                        Diagnostic::warning("urc.length_on_short_note", "only holds have a length; it is ignored")
                            .at(object(chart, note.id.0)),
                    );
                }
            }
        }
    }
}

/// The lines whose chain of parents comes back to a line it passed, in a loop or leading into one. Each line is
/// walked once: a walk stops at a line whose answer is known and gives that answer to every line it passed.
fn in_cycles(parents: &BTreeMap<u64, Option<u64>>) -> BTreeSet<u64> {
    let mut answers: BTreeMap<u64, bool> = BTreeMap::new();
    for &start in parents.keys() {
        if answers.contains_key(&start) {
            continue;
        }
        let (mut path, mut passed) = (Vec::new(), BTreeSet::new());
        let mut current = Some(start);
        let cyclic = loop {
            let Some(id) = current else { break false };
            if let Some(&known) = answers.get(&id) {
                break known;
            }
            if !passed.insert(id) {
                break true;
            }
            path.push(id);
            current = parents.get(&id).copied().flatten();
        };
        answers.extend(path.into_iter().map(|id| (id, cyclic)));
    }
    answers
        .into_iter()
        .filter(|&(_, cyclic)| cyclic)
        .map(|(id, _)| id)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::document::{Resource, ResourceKind};
    use crate::extension::Extensions;
    use crate::id::ObjectId;
    use crate::line::{ExtendedEvents, JudgeLine, LinePlayfield};

    fn line(id: u64, parent: Option<u64>) -> JudgeLine {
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
            notes: Vec::new(),
            extensions: Extensions::new(),
        }
    }

    fn codes(document: &Document) -> Vec<String> {
        validate(document).into_iter().map(|d| d.code).collect()
    }

    #[test]
    fn paths_must_stay_inside_the_folder() {
        assert!(check_relative_path("audio/song.ogg").is_ok());
        for bad in ["", "/etc/passwd", "C:/x", "a/../b", "./a", "a//b", "a\\b"] {
            assert!(check_relative_path(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn cycles_are_found_along_long_chains_once() {
        // 1 → 2 → 3 → 2 is a loop that line 1 leads into; a long chain of parents below line 4 has none.
        let count = 200_000;
        let mut lines = vec![line(1, Some(2)), line(2, Some(3)), line(3, Some(2)), line(4, None)];
        lines.extend((5..count).map(|id| line(id, Some(id - 1))));
        let mut chart = Chart::new("c", Rational::from_integer(120));
        chart.lines = Some(LinePlayfield {
            lines,
            ..LinePlayfield::default()
        });
        let mut document = Document::new();
        document.charts.push(chart);
        let started = std::time::Instant::now();
        let cycles: Vec<_> = validate(&document)
            .into_iter()
            .filter(|diagnostic| diagnostic.code == "urc.parent_cycle")
            .filter_map(|diagnostic| match diagnostic.location {
                Some(Location::Object { object, .. }) => Some(object),
                _ => None,
            })
            .collect();
        assert_eq!(cycles, [1, 2, 3]);
        // Walking each chain from every line takes minutes here.
        assert!(
            started.elapsed() < std::time::Duration::from_secs(20),
            "{:?}",
            started.elapsed()
        );
    }

    #[test]
    fn finds_duplicates_and_cycles() {
        let mut document = Document::new();
        document.resources = vec![
            Resource {
                rights: None,
                id: "m".into(),
                kind: ResourceKind::Music,
                path: "a.ogg".into(),
                extensions: Extensions::new(),
            },
            Resource {
                rights: None,
                id: "m".into(),
                kind: ResourceKind::Music,
                path: "../b.ogg".into(),
                extensions: Extensions::new(),
            },
        ];
        let mut chart = Chart::new("c", Rational::from_integer(120));
        chart.music = Some("missing".into());
        chart.timing.meters.push(crate::meter::Meter {
            beat: Rational::from_integer(4),
            numerator: 3,
            denominator: 5,
        });
        chart.lines = Some(LinePlayfield {
            lines: vec![line(1, Some(2)), line(2, Some(1)), line(3, Some(9)), {
                let mut line = line(4, None);
                line.extended.incline.push(crate::line::Event {
                    start: Rational::ZERO,
                    end: Rational::ONE,
                    from: crate::line::EventValue::Number(0.0),
                    to: crate::line::EventValue::Number(1.0),
                    easing: crate::line::Easing {
                        expression: Some(crate::expression::Expression::parse("sin(")),
                        ..crate::line::Easing::LINEAR
                    },
                    extensions: Extensions::new(),
                });
                line
            }],
            ..LinePlayfield::default()
        });
        document.charts = vec![chart.clone(), chart];
        let found = codes(&document);
        for code in [
            "urc.duplicate_resource",
            "urc.unsafe_resource_path",
            "urc.duplicate_chart",
            "urc.unknown_resource",
            "urc.parent_cycle",
            "urc.unknown_parent",
            "urc.invalid_expression",
            "urc.invalid_meter",
        ] {
            assert!(found.iter().any(|found| found == code), "{code} not in {found:?}");
        }
    }

    #[test]
    fn ring_lengths_below_zero_are_reversed_notes() {
        let mut chart = Chart::new("c", Rational::from_integer(120));
        chart.ring = Some(
            serde_json::from_str(
                r#"{"notes": [
                    {"id": 1, "beat": "0", "type": "hold", "key": 1, "duration": {"seconds": "-1"}},
                    {"id": 2, "beat": "1", "type": "touch_hold", "area": "C", "duration": {"beats": "0"}},
                    {"id": 3, "beat": "2", "type": "slide", "key": 1, "tracks": [{"segments": [{"kind": "straight",
                        "end": 5}], "wait": {"beats": "1"}, "duration": {"total": {"fixed_tempo": {"beats": "-1",
                        "bpm": "120"}}}}]}
                ]}"#,
            )
            .unwrap(),
        );
        let mut document = Document::new();
        document.charts = vec![chart];
        let reversed: Vec<_> = validate(&document)
            .into_iter()
            .filter(|diagnostic| diagnostic.code == "urc.reversed_note")
            .map(|diagnostic| diagnostic.location)
            .collect();
        let at = |id| Some(object(&document.charts[0], id));
        assert_eq!(reversed, [at(1), at(3)]);
    }

    #[test]
    fn empty_document_is_valid() {
        assert!(validate(&Document::new()).is_empty());
    }
}
