//! A summary of a document: its metadata, resources, and the tempo, length and note counts of each chart. `urg info`
//! prints it, and the WebAssembly library returns it as JSON.
//!
//! ```
//! use urg_urc::summary;
//!
//! let document: urg_urc::Document = serde_json::from_str(
//!     r#"{"format":"urc","version":"0.1","metadata":{"title":"Demo"},"charts":[]}"#,
//! )?;
//! let info = summary::document_info(&document, "urc");
//! assert_eq!(info.title, "Demo");
//! assert!(summary::render(&info).starts_with("Title:  Demo\n"));
//! # Ok::<(), serde_json::Error>(())
//! ```

use std::fmt::Write as _;

use crate::line::LineNoteKind;
use crate::ring::RingNoteKind;
use crate::{Chart, Document};
use serde::Serialize;
use urg_core::Rational;

/// How many notes of each kind a ring playfield has.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct RingCounts {
    /// Taps, stars included.
    pub taps: usize,
    /// Holds.
    pub holds: usize,
    /// Touches.
    pub touches: usize,
    /// Touch holds.
    pub touch_holds: usize,
    /// Slides, each with all its tracks.
    pub slides: usize,
    /// Notes kept as unreadable source text.
    pub raw: usize,
    /// Notes of any kind that are breaks.
    pub breaks: usize,
    /// Changes of note speed.
    pub speed_changes: usize,
}

/// How many lines, events and notes of each kind a judgment line playfield has.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct LineCounts {
    /// Judgment lines.
    pub lines: usize,
    /// Taps that are not fake.
    pub taps: usize,
    /// Holds that are not fake.
    pub holds: usize,
    /// Flicks that are not fake.
    pub flicks: usize,
    /// Drags that are not fake.
    pub drags: usize,
    /// Fake notes of any kind.
    pub fake: usize,
    /// Animation events on all lines.
    pub events: usize,
}

/// A summary of one chart.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ChartInfo {
    /// The chart ID.
    pub id: String,
    /// The chart's display name.
    pub name: String,
    /// The level as the chart gives it.
    pub level: String,
    /// The chart designer.
    pub designer: String,
    /// The audio time of beat 0, as a decimal.
    pub offset_seconds: String,
    /// The lowest BPM, as a decimal.
    pub bpm_min: String,
    /// The highest BPM, as a decimal.
    pub bpm_max: String,
    /// The entries of the tempo map, the first BPM included.
    pub tempo_changes: usize,
    /// The chart's time signatures (D234), left out when it has none.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub meters: Vec<crate::meter::Meter>,
    /// The beat where the last note ends, as a fraction.
    pub last_beat: String,
    /// The time from beat 0 to [`Self::last_beat`].
    pub length_seconds: f64,
    /// The content hash that local score history is kept under ([`Chart::content_hash`]).
    pub content_hash: String,
    /// The note counts of a ring playfield.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ring: Option<RingCounts>,
    /// The counts of a judgment line playfield.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lines: Option<LineCounts>,
}

/// A resource of the document.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ResourceInfo {
    /// The resource ID.
    pub id: String,
    /// The kind as URC writes it, such as `music`.
    pub kind: String,
    /// The path relative to the document.
    pub path: String,
}

/// A summary of a document.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct DocumentInfo {
    /// The format the document was read from, such as `simai`.
    pub source_format: String,
    /// The URC version of the document.
    pub urc_version: String,
    /// The song title.
    pub title: String,
    /// The song artist.
    pub artist: String,
    /// The illustrator of the cover.
    pub illustrator: String,
    /// Every resource, in document order.
    pub resources: Vec<ResourceInfo>,
    /// Every chart, in document order.
    pub charts: Vec<ChartInfo>,
    /// For an AstroDX package, every level folder in it, with `.` for the top level.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub package_levels: Vec<String>,
    /// For an AstroDX package, the level folder that was read.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub package_level: Option<String>,
}

fn last_beat(chart: &Chart) -> Rational {
    let tempo = &chart.timing.tempo;
    let mut last = Rational::ZERO;
    if let Some(ring) = &chart.ring {
        for note in &ring.notes {
            let end = match &note.kind {
                RingNoteKind::Hold { duration, .. } | RingNoteKind::TouchHold { duration, .. } => {
                    duration.end_beat(note.beat, tempo).unwrap_or(note.beat)
                }
                RingNoteKind::Slide { tracks, .. } => tracks
                    .iter()
                    .filter_map(|track| {
                        let (wait, length) = track.seconds(note.beat, tempo).ok()?;
                        let seconds = tempo
                            .seconds_at(note.beat)
                            .ok()?
                            .checked_add(wait)
                            .ok()?
                            .checked_add(length)
                            .ok()?;
                        tempo.beat_at(seconds).ok()
                    })
                    .max()
                    .unwrap_or(note.beat),
                _ => note.beat,
            };
            last = last.max(end);
        }
    }
    if let Some(lines) = &chart.lines {
        for note in lines.lines.iter().flat_map(|line| &line.notes) {
            last = last.max(note.end_beat);
        }
    }
    last
}

/// Summarizes one chart.
pub fn chart_info(chart: &Chart) -> ChartInfo {
    let tempo = &chart.timing.tempo;
    let bpms = tempo.changes().iter().map(|change| change.bpm);
    let bpm_min = bpms.clone().min().unwrap_or(Rational::ZERO);
    let bpm_max = bpms.max().unwrap_or(Rational::ZERO);
    let last = last_beat(chart);
    let ring = chart.ring.as_ref().map(|ring| {
        let mut counts = RingCounts {
            speed_changes: ring.speed_changes.len(),
            ..RingCounts::default()
        };
        for note in &ring.notes {
            match note.kind {
                RingNoteKind::Tap { .. } => counts.taps += 1,
                RingNoteKind::Hold { .. } => counts.holds += 1,
                RingNoteKind::Touch { .. } => counts.touches += 1,
                RingNoteKind::TouchHold { .. } => counts.touch_holds += 1,
                RingNoteKind::Slide { .. } => counts.slides += 1,
                RingNoteKind::Raw { .. } => counts.raw += 1,
            }
            if note.modifiers.is_break {
                counts.breaks += 1;
            }
        }
        counts
    });
    let lines = chart.lines.as_ref().map(|playfield| {
        let mut counts = LineCounts {
            lines: playfield.lines.len(),
            ..LineCounts::default()
        };
        for line in &playfield.lines {
            counts.events += line.events().count();
            for note in &line.notes {
                if note.is_fake {
                    counts.fake += 1;
                    continue;
                }
                match note.kind {
                    LineNoteKind::Tap => counts.taps += 1,
                    LineNoteKind::Hold => counts.holds += 1,
                    LineNoteKind::Flick => counts.flicks += 1,
                    LineNoteKind::Drag => counts.drags += 1,
                }
            }
        }
        counts
    });
    ChartInfo {
        id: chart.id.clone(),
        name: chart.name.clone(),
        level: chart.level.clone(),
        designer: chart.designer.clone(),
        offset_seconds: decimal(chart.timing.offset),
        bpm_min: decimal(bpm_min),
        bpm_max: decimal(bpm_max),
        tempo_changes: tempo.changes().len(),
        meters: chart.timing.meters.clone(),
        last_beat: last.to_string(),
        length_seconds: tempo.seconds_at(last).map_or(0.0, Rational::to_f64),
        content_hash: chart.content_hash(),
        ring,
        lines,
    }
}

fn decimal(value: Rational) -> String {
    value
        .to_decimal_string()
        .unwrap_or_else(|| format!("{:.6}", value.to_f64()))
}

/// Summarizes a document read from `source_format`. The package fields are left empty for the caller to fill.
pub fn document_info(document: &Document, source_format: &str) -> DocumentInfo {
    DocumentInfo {
        source_format: source_format.to_owned(),
        urc_version: document.version.to_string(),
        title: document.metadata.title.clone(),
        artist: document.metadata.artist.clone(),
        illustrator: document.metadata.illustrator.clone(),
        resources: document
            .resources
            .iter()
            .map(|resource| ResourceInfo {
                id: resource.id.clone(),
                kind: serde_json::to_value(resource.kind)
                    .ok()
                    .and_then(|v| v.as_str().map(str::to_owned))
                    .unwrap_or_default(),
                path: resource.path.clone(),
            })
            .collect(),
        charts: document.charts.iter().map(chart_info).collect(),
        package_levels: Vec::new(),
        package_level: None,
    }
}

/// Writes a summary as the text `urg info` prints, one line per fact and a block per chart.
pub fn render(info: &DocumentInfo) -> String {
    let mut out = String::new();
    let or_dash = |text: &str| {
        if text.is_empty() {
            "-".to_owned()
        } else {
            text.to_owned()
        }
    };
    let _ = writeln!(out, "Title:  {}", or_dash(&info.title));
    let _ = writeln!(out, "Artist: {}", or_dash(&info.artist));
    if !info.illustrator.is_empty() {
        let _ = writeln!(out, "Illustrator: {}", info.illustrator);
    }
    let _ = writeln!(out, "Format: {} (URC {})", info.source_format, info.urc_version);
    if info.package_levels.len() > 1 {
        let _ = writeln!(
            out,
            "Package levels: {} (reading {}; pick one with --level)",
            info.package_levels.join(", "),
            info.package_level.as_deref().unwrap_or("-")
        );
    }
    for resource in &info.resources {
        let _ = writeln!(out, "Resource {}: {} ({})", resource.id, resource.path, resource.kind);
    }
    for chart in &info.charts {
        let _ = writeln!(out);
        let name = if chart.name.is_empty() {
            String::new()
        } else {
            format!(" {}", chart.name)
        };
        let _ = writeln!(out, "Chart {}{name}", chart.id);
        if !chart.level.is_empty() {
            let _ = writeln!(out, "  Level: {}", chart.level);
        }
        if !chart.designer.is_empty() {
            let _ = writeln!(out, "  Designer: {}", chart.designer);
        }
        let bpm = if chart.bpm_min == chart.bpm_max {
            chart.bpm_min.clone()
        } else {
            format!("{}-{}", chart.bpm_min, chart.bpm_max)
        };
        let _ = writeln!(
            out,
            "  BPM {bpm} ({} change(s)), offset {} s, length {:.2} s",
            chart.tempo_changes.saturating_sub(1),
            chart.offset_seconds,
            chart.length_seconds
        );
        if !chart.meters.is_empty() {
            let meters: Vec<String> = chart
                .meters
                .iter()
                .map(|meter| format!("{}/{} from beat {}", meter.numerator, meter.denominator, meter.beat))
                .collect();
            let _ = writeln!(out, "  Time signatures: {}", meters.join(", "));
        }
        let _ = writeln!(out, "  Content hash: {}", chart.content_hash);
        if let Some(ring) = &chart.ring {
            let _ = writeln!(
                out,
                "  Ring: {} tap, {} hold, {} touch, {} touch hold, {} slide ({} break){}",
                ring.taps,
                ring.holds,
                ring.touches,
                ring.touch_holds,
                ring.slides,
                ring.breaks,
                if ring.raw > 0 {
                    format!(", {} unreadable", ring.raw)
                } else {
                    String::new()
                }
            );
        }
        if let Some(lines) = &chart.lines {
            let _ = writeln!(
                out,
                "  Lines: {} line(s), {} event(s); {} tap, {} hold, {} flick, {} drag, {} fake",
                lines.lines, lines.events, lines.taps, lines.holds, lines.flicks, lines.drags, lines.fake
            );
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use urg_core::Rational;

    use super::*;
    use crate::meter::Meter;

    #[test]
    fn time_signatures_are_listed_only_when_there_are_some() {
        let mut document = Document::new();
        document.charts.push(Chart::new("plain", Rational::from(120)));
        let mut waltz = Chart::new("waltz", Rational::from(120));
        waltz.timing.meters.push(Meter {
            beat: Rational::from(16),
            numerator: 3,
            denominator: 4,
        });
        document.charts.push(waltz);
        let info = document_info(&document, "urc");
        let json = serde_json::to_value(&info).expect("JSON");
        assert!(json["charts"][0].get("meters").is_none());
        assert_eq!(json["charts"][1]["meters"][0]["beat"], "16");
        let text = render(&info);
        assert_eq!(text.matches("Time signatures").count(), 1);
        assert!(text.contains("  Time signatures: 3/4 from beat 16\n"), "{text}");
    }
}
