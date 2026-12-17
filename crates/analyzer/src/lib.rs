//! Chart analysis for Universal Rhythm Game.
//!
//! [`analyze`] measures what makes one chart hard to play, from its notes and tempo alone: how many notes come a
//! second on average and at the busiest moment, how often notes come together, how many are long, how many fall off
//! the half beat and how far the tempo moves. [`Analysis::radar`] scales these to the six axes of the difficulty
//! radar on a chart's detail page. The numbers describe the chart as given, so a chart converted to another
//! mechanism or changed by a mod is analysed again by passing the new chart.
//!
//! Only judged notes count: fake judgment line notes and notes the importer kept as source text are left out.
//! [`groups`] lists the notes of each kind by ID, so that a host can highlight them, and [`flashes`] finds where
//! judgment lines flash faster than is safe to look at. [`sweeps`] finds where one hand has to cross a judgment line
//! faster than is comfortable, as after converting keys that are neighbours on the ring.
//!
//! ```
//! use urg_urc::ChartFormat;
//!
//! let document = urg_format_simai::Simai.import(b"&inote_5=(120){4}1/5,2,3h[4:1],4,\n").unwrap().document;
//! let analysis = urg_analyzer::analyze(&document.charts[0]);
//! assert_eq!(analysis.notes, 5);
//! assert_eq!(analysis.chord_share, 0.4);
//! assert_eq!(analysis.long_share, 0.2);
//! assert!(analysis.radar().chords > 0.0);
//! ```

pub mod flashes;
pub mod groups;
pub mod sweeps;

use serde::Serialize;
use urg_core::Rational;
use urg_playback::NoteIndex;
use urg_urc::Chart;
use urg_urc::ring::RingNoteKind;

/// How close two note starts may be, in seconds, and still be played together as a chord: a millisecond, well
/// below any gap a player could tell apart.
pub const CHORD_GAP: f64 = 0.001;

/// The length of the window the busiest moment is measured over, in seconds. Two seconds is long enough that one
/// fast burst of a few notes does not count as a whole stream, and short enough to find a hard passage.
pub const PEAK_WINDOW: f64 = 2.0;

/// The notes a second, on average, that fill the stream axis of the radar.
pub const FULL_STREAM: f64 = 8.0;

/// The notes a second at the busiest moment that fill the burst axis of the radar.
pub const FULL_BURST: f64 = 16.0;

/// The share of notes in chords, long or off the half beat that fills those axes of the radar: when half the
/// notes are like that, the chart is as much about them as anything.
pub const FULL_SHARE: f64 = 0.5;

/// What [`analyze`] measures of one chart.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Analysis {
    /// The judged notes.
    pub notes: usize,
    /// From the first judged note's start to the last one's end, in seconds.
    pub length: f64,
    /// The judged notes a second over [`Self::length`], taken as at least one second.
    pub average_density: f64,
    /// The most judged notes that start within any [`PEAK_WINDOW`], per second.
    pub peak_density: f64,
    /// When the busiest [`PEAK_WINDOW`] starts, in song seconds, or `None` without notes.
    pub peak_at: Option<f64>,
    /// The share of judged notes that start within [`CHORD_GAP`] of another one.
    pub chord_share: f64,
    /// The most judged notes that start together.
    pub largest_chord: usize,
    /// The share of judged notes that last: holds, slides and judgment line holds.
    pub long_share: f64,
    /// The share of judged notes whose beat is not on a half beat, such as sixteenths and triplets.
    pub off_beat_share: f64,
    /// The lowest BPM of the tempo map.
    pub bpm_min: f64,
    /// The highest BPM of the tempo map.
    pub bpm_max: f64,
    /// The changes of tempo after the first, and of ring note speed.
    pub speed_changes: usize,
}

/// The six axes of the difficulty radar, each from 0 to 1.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Radar {
    /// The average density against [`FULL_STREAM`].
    pub stream: f64,
    /// The peak density against [`FULL_BURST`].
    pub burst: f64,
    /// The chord share against [`FULL_SHARE`].
    pub chords: f64,
    /// The long note share against [`FULL_SHARE`].
    pub holds: f64,
    /// The off beat share against [`FULL_SHARE`].
    pub rhythm: f64,
    /// How far the tempo moves: one octave between the lowest and the highest BPM fills it.
    pub tempo: f64,
}

impl Analysis {
    /// The difficulty radar of this analysis.
    pub fn radar(&self) -> Radar {
        let tempo = if self.bpm_min > 0.0 && self.bpm_max.is_finite() {
            (self.bpm_max / self.bpm_min).log2()
        } else {
            0.0
        };
        Radar {
            stream: fill(self.average_density / FULL_STREAM),
            burst: fill(self.peak_density / FULL_BURST),
            chords: fill(self.chord_share / FULL_SHARE),
            holds: fill(self.long_share / FULL_SHARE),
            rhythm: fill(self.off_beat_share / FULL_SHARE),
            tempo: fill(tempo),
        }
    }
}

/// The analysis of one chart with its radar, as `urg analyze --json` lists them.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ChartAnalysis {
    /// The chart ID.
    pub chart: String,
    /// What was measured.
    pub analysis: Analysis,
    /// The difficulty radar.
    pub radar: Radar,
    /// Where judgment lines flash faster than is safe to look at ([`flashes::flashes`]).
    pub flashes: Vec<flashes::FlashStretch>,
    /// Where one hand has to cross a judgment line faster than the default limits ([`sweeps::sweeps`]).
    pub sweeps: Vec<sweeps::Sweep>,
}

impl ChartAnalysis {
    /// Analyses `chart` and works out its radar.
    pub fn of(chart: &Chart) -> Self {
        let analysis = analyze(chart);
        Self {
            chart: chart.id.clone(),
            radar: analysis.radar(),
            analysis,
            flashes: flashes::flashes(chart),
            sweeps: sweeps::sweeps(chart, sweeps::Limits::default()),
        }
    }
}

/// The analysis of one chart as text, as `urg analyze` prints it.
pub fn render(analysis: &ChartAnalysis) -> String {
    use std::fmt::Write as _;
    let a = &analysis.analysis;
    let r = &analysis.radar;
    let mut out = String::new();
    let _ = writeln!(out, "Chart:      {}", analysis.chart);
    let _ = writeln!(out, "  Notes:    {} over {:.2} s", a.notes, a.length);
    let _ = write!(out, "  Density:  {:.2} a second on average", a.average_density);
    match a.peak_at {
        Some(at) => {
            let _ = writeln!(out, ", {:.2} at the busiest, from {at:.2} s", a.peak_density);
        }
        None => out.push('\n'),
    }
    let _ = writeln!(
        out,
        "  Chords:   {} of notes, up to {} at once",
        percent(a.chord_share),
        a.largest_chord
    );
    let _ = writeln!(out, "  Long:     {} of notes", percent(a.long_share));
    let _ = writeln!(
        out,
        "  Off beat: {} of notes off the half beat",
        percent(a.off_beat_share)
    );
    if a.bpm_min == a.bpm_max {
        let _ = write!(out, "  BPM:      {}", a.bpm_min);
    } else {
        let _ = write!(out, "  BPM:      {} to {}", a.bpm_min, a.bpm_max);
    }
    let plural = if a.speed_changes == 1 { "" } else { "s" };
    let _ = writeln!(out, ", {} speed change{plural}", a.speed_changes);
    let _ = writeln!(
        out,
        "  Radar:    stream {:.2}, burst {:.2}, chords {:.2}, holds {:.2}, rhythm {:.2}, tempo {:.2}",
        r.stream, r.burst, r.chords, r.holds, r.rhythm, r.tempo
    );
    for stretch in &analysis.flashes {
        let _ = writeln!(
            out,
            "  Flashes:  line {} from {:.2} s to {:.2} s, up to {} a second",
            stretch.line, stretch.start, stretch.end, stretch.flashes
        );
    }
    for sweep in &analysis.sweeps {
        let busy = if sweep.is_other_hand_busy {
            ", while the other hand is busy"
        } else {
            ""
        };
        let _ = writeln!(
            out,
            "  Sweep:    line {} from {:.2} s, {} of the line in {:.3} s{busy}",
            sweep.line,
            sweep.start,
            percent(sweep.distance),
            sweep.end - sweep.start
        );
    }
    out
}

fn percent(share: f64) -> String {
    format!("{:.0}%", share * 100.0)
}

/// Analyses `chart` on both playfields.
pub fn analyze(chart: &Chart) -> Analysis {
    let index = NoteIndex::new(chart);
    let spans: Vec<_> = index.spans().iter().filter(|span| span.is_judged).collect();
    let notes = spans.len();
    let starts: Vec<f64> = spans.iter().map(|span| span.start).collect();
    let first = starts.first().copied();
    let last = spans.iter().map(|span| span.end).fold(f64::NEG_INFINITY, f64::max);
    let length = first.map_or(0.0, |first| (last - first).max(0.0));
    let (peak_count, peak_at) = busiest(&starts);
    let (in_chords, largest_chord) = chords(&starts);
    let long = spans.iter().filter(|span| span.end > span.start).count();
    let beats = judged_beats(chart);
    let off_beat = beats.iter().filter(|beat| !is_on_half_beat(**beat)).count();
    let tempo = chart.timing.tempo.changes();
    let bpms = tempo.iter().map(|change| change.bpm.to_f64());
    let ring_speed_changes = chart.ring.as_ref().map_or(0, |ring| ring.speed_changes.len());
    Analysis {
        notes,
        length,
        average_density: notes as f64 / length.max(1.0),
        peak_density: peak_count as f64 / PEAK_WINDOW,
        peak_at,
        chord_share: share(in_chords, notes),
        largest_chord,
        long_share: share(long, notes),
        off_beat_share: share(off_beat, beats.len()),
        bpm_min: bpms.clone().fold(f64::INFINITY, f64::min),
        bpm_max: bpms.fold(0.0, f64::max),
        speed_changes: tempo.len().saturating_sub(1) + ring_speed_changes,
    }
}

/// The most starts within a [`PEAK_WINDOW`] and where that window starts, from sorted starts.
fn busiest(starts: &[f64]) -> (usize, Option<f64>) {
    let mut best = (0, None);
    let mut back = 0;
    for (front, &start) in starts.iter().enumerate() {
        while start - starts[back] >= PEAK_WINDOW {
            back += 1;
        }
        let count = front - back + 1;
        if count > best.0 {
            best = (count, Some(starts[back]));
        }
    }
    best
}

/// How many sorted starts share their time with another, and the largest such group.
fn chords(starts: &[f64]) -> (usize, usize) {
    let mut in_chords = 0;
    let mut largest = usize::from(!starts.is_empty());
    let mut group = 1;
    for pair in starts.windows(2) {
        if pair[1] - pair[0] <= CHORD_GAP {
            group += 1;
        } else {
            if group > 1 {
                in_chords += group;
            }
            group = 1;
        }
        largest = largest.max(group);
    }
    if group > 1 {
        in_chords += group;
    }
    (in_chords, largest)
}

/// The beats of the judged notes, slides by their head.
fn judged_beats(chart: &Chart) -> Vec<Rational> {
    let mut beats = Vec::new();
    if let Some(ring) = &chart.ring {
        beats.extend(
            ring.notes
                .iter()
                .filter(|note| !matches!(note.kind, RingNoteKind::Raw { .. }))
                .map(|note| note.beat),
        );
    }
    if let Some(lines) = &chart.lines {
        for line in &lines.lines {
            beats.extend(line.notes.iter().filter(|note| !note.is_fake).map(|note| note.beat));
        }
    }
    beats
}

/// Whether a beat falls on a whole or half beat.
fn is_on_half_beat(beat: Rational) -> bool {
    beat.denom() <= 2
}

fn share(part: usize, whole: usize) -> f64 {
    if whole == 0 { 0.0 } else { part as f64 / whole as f64 }
}

fn fill(value: f64) -> f64 {
    if value.is_nan() { 0.0 } else { value.clamp(0.0, 1.0) }
}

#[cfg(test)]
mod tests;
