//! A summary of a document for `urg info`.

use std::fmt::Write as _;

use serde::Serialize;
use urg_core::Rational;
use urg_urc::line::LineNoteKind;
use urg_urc::ring::RingNoteKind;
use urg_urc::{Chart, Document};

#[derive(Debug, Default, Serialize)]
pub struct RingCounts {
    pub taps: usize,
    pub holds: usize,
    pub touches: usize,
    pub touch_holds: usize,
    pub slides: usize,
    pub raw: usize,
    pub breaks: usize,
    pub speed_changes: usize,
}

#[derive(Debug, Default, Serialize)]
pub struct LineCounts {
    pub lines: usize,
    pub taps: usize,
    pub holds: usize,
    pub flicks: usize,
    pub drags: usize,
    pub fake: usize,
    pub events: usize,
}

#[derive(Debug, Serialize)]
pub struct ChartInfo {
    pub id: String,
    pub name: String,
    pub level: String,
    pub designer: String,
    pub offset_seconds: String,
    pub bpm_min: String,
    pub bpm_max: String,
    pub tempo_changes: usize,
    pub last_beat: String,
    pub length_seconds: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ring: Option<RingCounts>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lines: Option<LineCounts>,
}

#[derive(Debug, Serialize)]
pub struct ResourceInfo {
    pub id: String,
    pub kind: String,
    pub path: String,
}

#[derive(Debug, Serialize)]
pub struct DocumentInfo {
    pub source_format: String,
    pub urc_version: String,
    pub title: String,
    pub artist: String,
    pub illustrator: String,
    pub resources: Vec<ResourceInfo>,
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
                        let seconds = tempo
                            .seconds_at(note.beat)
                            .ok()?
                            .checked_add(track.wait.seconds_from(note.beat, tempo).ok()?)
                            .ok()?
                            .checked_add(track.duration.total_seconds(note.beat, tempo).ok()?)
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

fn chart_info(chart: &Chart) -> ChartInfo {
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
        last_beat: last.to_string(),
        length_seconds: tempo.seconds_at(last).map_or(0.0, Rational::to_f64),
        ring,
        lines,
    }
}

fn decimal(value: Rational) -> String {
    value
        .to_decimal_string()
        .unwrap_or_else(|| format!("{:.6}", value.to_f64()))
}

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
