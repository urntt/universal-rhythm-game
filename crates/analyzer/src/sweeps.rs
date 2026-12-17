//! Fast sweeps across a judgment line (D210), as VISION's "let feel take part in checking mappings" describes.
//!
//! Keys 8 and 1 sit side by side on the ring but at the two ends of a row of lanes, so a converted chart can ask a
//! hand to cross the whole line in a moment. [`sweeps`] plays the judged notes of each judgment line with two
//! hands, each note taken by the free hand nearer to it, and lists every move of one hand that covers at least
//! [`Limits::min_distance`] of the line faster than [`Limits::max_speed`], with whether the other hand is busy
//! meanwhile. Distances are along the line, as shares of the canvas width; a line that moves or turns between two
//! notes is measured as if it stood still. The two hands are an estimate of how the chart is played, so the list
//! points the charter at passages to try in the player, not at mistakes.
//!
//! ```
//! use urg_analyzer::sweeps::{Limits, Press, find};
//!
//! let press = |id, start, end, x| Press { id, line: 0, start, end, x };
//! // A tap on the left, a hold on the right, then a tap the left hand has to cross the line for.
//! let found = find(&[press(1, 0.0, 0.0, -0.4), press(2, 0.0, 1.0, 0.4), press(3, 0.1, 0.1, 0.3)], Limits::default());
//! assert_eq!(found.len(), 1);
//! assert_eq!((found[0].from, found[0].to), (1, 3));
//! assert!(found[0].is_other_hand_busy);
//! ```

use serde::{Deserialize, Serialize};
use urg_playback::Timeline;
use urg_urc::Chart;
use urg_urc::id::ObjectId;
use urg_urc::line::LineNoteKind;

/// When two moves count as a sweep worth checking.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Limits {
    /// The fastest a hand may cross the line, in canvas widths a second.
    pub max_speed: f64,
    /// The shortest move that counts, as a share of the canvas width; shorter moves are left to the fingers.
    pub min_distance: f64,
}

impl Default for Limits {
    /// Half the line, faster than three widths a second: from one half of the line to the other in under a sixth
    /// of a second. Both are a first guess, to tune with play tests.
    fn default() -> Self {
        Self {
            max_speed: 3.0,
            min_distance: 0.5,
        }
    }
}

/// One judged note, as a hand meets it.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Press<Id = ObjectId> {
    /// The note.
    pub id: Id,
    /// The index of its judgment line.
    pub line: usize,
    /// When it is hit, in song seconds.
    pub start: f64,
    /// When it is let go, in song seconds: the end of a hold, the start for other notes.
    pub end: f64,
    /// Where it is along the line, as a share of the canvas width from the line's center.
    pub x: f64,
}

/// A move of one hand faster than the limits allow.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Sweep<Id = ObjectId> {
    /// The index of the judgment line.
    pub line: usize,
    /// The note the hand leaves.
    pub from: Id,
    /// The note the hand moves to.
    pub to: Id,
    /// When the hand leaves, in song seconds.
    pub start: f64,
    /// When it has to arrive, in song seconds.
    pub end: f64,
    /// How far it moves, as a share of the canvas width.
    pub distance: f64,
    /// How fast, in canvas widths a second.
    pub speed: f64,
    /// Whether the other hand is holding or hitting a note on the same line meanwhile, so it cannot help.
    pub is_other_hand_busy: bool,
}

struct Hand<Id> {
    last: Option<Press<Id>>,
    /// When each note this hand took starts and ends.
    spans: Vec<(f64, f64)>,
}

impl<Id> Hand<Id> {
    const fn new() -> Self {
        Self {
            last: None,
            spans: Vec::new(),
        }
    }

    fn is_busy(&self, start: f64, end: f64) -> bool {
        self.spans.iter().any(|&(from, to)| from <= end && to >= start)
    }
}

/// Every sweep of `presses`, line by line in time order. Notes come to the hand that is free, not already taking a
/// note at the same moment and nearer; a hand that has taken nothing yet costs nothing to bring in. A third note at
/// a moment both hands are taken is left out.
pub fn find<Id: Copy>(presses: &[Press<Id>], limits: Limits) -> Vec<Sweep<Id>> {
    let mut sorted: Vec<&Press<Id>> = presses.iter().filter(|press| press.start.is_finite()).collect();
    sorted.sort_by(|a, b| {
        a.line
            .cmp(&b.line)
            .then(a.start.total_cmp(&b.start))
            .then(a.x.total_cmp(&b.x))
    });
    let mut found = Vec::new();
    let mut index = 0;
    while index < sorted.len() {
        let line = sorted[index].line;
        let mut hands: [Hand<Id>; 2] = [Hand::new(), Hand::new()];
        let mut moves: Vec<(usize, Press<Id>, Press<Id>)> = Vec::new();
        while index < sorted.len() && sorted[index].line == line {
            let press = *sorted[index];
            index += 1;
            let cost = |hand: &Hand<Id>| {
                let is_free = hand
                    .last
                    .is_none_or(|last| last.end < press.start && last.start < press.start);
                is_free.then(|| hand.last.map_or(0.0, |last| (last.x - press.x).abs()))
            };
            let chosen = match (cost(&hands[0]), cost(&hands[1])) {
                (Some(left), Some(right)) => usize::from(right < left),
                (Some(_), None) => 0,
                (None, Some(_)) => 1,
                (None, None) => continue,
            };
            let hand = &mut hands[chosen];
            if let Some(last) = hand.last {
                moves.push((chosen, last, press));
            }
            hand.spans.push((press.start, press.end.max(press.start)));
            hand.last = Some(press);
        }
        for (hand, from, to) in moves {
            let distance = (to.x - from.x).abs();
            let seconds = to.start - from.end.max(from.start);
            if distance < limits.min_distance {
                continue;
            }
            let speed = if seconds > 0.0 {
                distance / seconds
            } else {
                f64::INFINITY
            };
            if speed > limits.max_speed {
                found.push(Sweep {
                    line,
                    from: from.id,
                    to: to.id,
                    start: from.end.max(from.start),
                    end: to.start,
                    distance,
                    speed,
                    is_other_hand_busy: hands[1 - hand].is_busy(from.end.max(from.start), to.start),
                });
            }
        }
    }
    found
}

/// The judged notes of `chart`'s judgment lines as [`Press`]es; fake notes are left out. Empty for a chart with no
/// judgment lines.
pub fn presses(chart: &Chart) -> Vec<Press> {
    let Some(lines) = &chart.lines else {
        return Vec::new();
    };
    let timeline = Timeline::new(chart.timing.tempo.clone(), chart.timing.offset);
    let width = if lines.canvas_width > 0.0 {
        lines.canvas_width
    } else {
        1.0
    };
    lines
        .lines
        .iter()
        .enumerate()
        .flat_map(|(index, line)| line.notes.iter().map(move |note| (index, note)))
        .filter(|(_, note)| !note.is_fake)
        .map(|(line, note)| {
            let start = timeline.seconds_at(note.beat);
            let end = if note.kind == LineNoteKind::Hold {
                timeline.seconds_at(note.end_beat)
            } else {
                start
            };
            Press {
                id: note.id,
                line,
                start,
                end,
                x: note.position_x / width,
            }
        })
        .collect()
}

/// Every sweep of `chart` faster than `limits` allow, line by line in time order.
pub fn sweeps(chart: &Chart, limits: Limits) -> Vec<Sweep> {
    find(&presses(chart), limits)
}

#[cfg(test)]
mod tests;
