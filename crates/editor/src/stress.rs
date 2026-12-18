//! Program-made stress charts for VISION's benchmarks: a chart with as many notes, chords, holds and judgment lines
//! as asked, to find where a device starts to struggle.
//!
//! [`stress`] builds a whole document from a [`Stress`] description. The same description gives the same chart on
//! every platform, so two devices or two versions can be compared on it. Notes come at an even rate, in chords of
//! the size asked for; keys, positions and line movements are picked from the seed. The chart has no music: it is
//! for measuring drawing and judging, and it plays against silence.
//!
//! ```
//! use urg_editor::stress::{Stress, StressPlayfield, stress};
//!
//! let document = stress(&Stress { seconds: 10, notes_per_second: 20, ..Stress::default() }).unwrap();
//! let ring = document.charts[0].ring.as_ref().unwrap();
//! assert_eq!(ring.notes.len(), 200);
//!
//! let lines = stress(&Stress { playfield: StressPlayfield::Lines, lines: 30, ..Stress::default() }).unwrap();
//! assert_eq!(lines.charts[0].lines.as_ref().unwrap().lines.len(), 30);
//! ```

use serde::{Deserialize, Serialize};
use thiserror::Error;
use urg_core::{Rational, Span};
use urg_urc::line::{
    Easing, Event, EventLayer, EventValue, JudgeLine, LineNote, LineNoteKind, LinePlayfield, LineSide,
};
use urg_urc::ring::{Key, NoteModifiers, RingNote, RingNoteKind, RingPlayfield};
use urg_urc::{Chart, Document, Extensions, ObjectId};

/// The most notes a stress chart may have.
pub const MAX_NOTES: u64 = 1_000_000;

/// The most judgment lines a stress chart may have.
pub const MAX_LINES: u32 = 1000;

/// The most line events a stress chart may have, counting each move, turn and change of opacity.
pub const MAX_EVENTS: u64 = 4_000_000;

/// The longest stress chart, in seconds.
pub const MAX_SECONDS: u32 = 3600;

/// Which playfield the chart is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StressPlayfield {
    /// The ring: taps and holds on the eight keys.
    #[default]
    Ring,
    /// Judgment lines: taps, drags, flicks and holds spread over the lines.
    Lines,
}

/// What a stress chart holds. Every field has a default, so a description can name only what it changes.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Stress {
    /// The playfield.
    pub playfield: StressPlayfield,
    /// The length, from the first note to the last, in seconds.
    pub seconds: u32,
    /// The tempo the notes are placed on.
    pub bpm: u32,
    /// How many notes come each second, counting each note of a chord.
    pub notes_per_second: u32,
    /// How many notes share each moment, from 1. The ring takes at most eight, one a key.
    pub chord: u32,
    /// The share of notes that are holds, from 0 to 1.
    pub holds: f64,
    /// How many judgment lines a line chart has, from 1. Not used on the ring.
    pub lines: u32,
    /// How many movements each judgment line makes each beat: a move, a turn and a change of opacity each, from
    /// one random value to the next. 0 keeps the lines still.
    pub moves_per_beat: u32,
    /// The seed every random choice comes from.
    pub seed: u64,
}

impl Default for Stress {
    fn default() -> Self {
        Self {
            playfield: StressPlayfield::Ring,
            seconds: 60,
            bpm: 120,
            notes_per_second: 10,
            chord: 1,
            holds: 0.0,
            lines: 1,
            moves_per_beat: 0,
            seed: 0,
        }
    }
}

/// Why a stress chart cannot be built.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum StressError {
    /// A number is out of its range.
    #[error("{0}")]
    OutOfRange(String),
}

/// A document with one chart, `stress`, as `settings` describes it.
///
/// # Errors
///
/// Returns [`StressError::OutOfRange`] for a length, tempo, rate, chord, hold share or line count out of range, or
/// a chart that would pass [`MAX_NOTES`] or [`MAX_EVENTS`].
pub fn stress(settings: &Stress) -> Result<Document, StressError> {
    let out_of_range = |message: String| Err(StressError::OutOfRange(message));
    if settings.seconds == 0 || settings.seconds > MAX_SECONDS {
        return out_of_range(format!("the length must be 1 to {MAX_SECONDS} seconds"));
    }
    if !(1..=1000).contains(&settings.bpm) {
        return out_of_range("the BPM must be 1 to 1000".to_owned());
    }
    let max_chord = match settings.playfield {
        StressPlayfield::Ring => 8,
        StressPlayfield::Lines => 64,
    };
    if settings.chord == 0 || settings.chord > max_chord {
        return out_of_range(format!("chords must have 1 to {max_chord} notes"));
    }
    if settings.notes_per_second < settings.chord {
        return out_of_range("there must be at least one chord a second".to_owned());
    }
    if !(0.0..=1.0).contains(&settings.holds) {
        return out_of_range("the share of holds must be from 0 to 1".to_owned());
    }
    if settings.playfield == StressPlayfield::Lines && !(1..=MAX_LINES).contains(&settings.lines) {
        return out_of_range(format!("there must be 1 to {MAX_LINES} lines"));
    }
    if settings.moves_per_beat > 64 {
        return out_of_range("lines can move at most 64 times a beat".to_owned());
    }
    let chords = u64::from(settings.seconds) * u64::from(settings.notes_per_second) / u64::from(settings.chord);
    if chords * u64::from(settings.chord) > MAX_NOTES {
        return out_of_range(format!("a stress chart can have at most {MAX_NOTES} notes"));
    }
    if settings.playfield == StressPlayfield::Lines {
        let events = u64::from(settings.lines) * u64::from(settings.moves_per_beat) * 4 * (beats(settings) as u64);
        if events > MAX_EVENTS {
            return out_of_range(format!("a stress chart can have at most {MAX_EVENTS} line events"));
        }
    }
    let bpm = i64::from(settings.bpm);
    let mut chart = Chart::new("stress", Rational::from_integer(bpm));
    chart.name = "Stress".to_owned();
    let mut random = Random(settings.seed);
    // Chord `index` comes at index × chord / rate seconds, which is index × chord × BPM / (60 × rate) beats.
    let beat_of = |index: u64| {
        let chord = i128::from(settings.chord);
        Rational::new(
            i128::from(index) * chord * i128::from(bpm),
            60 * i128::from(settings.notes_per_second),
        )
        .expect("the rate is above zero")
    };
    // A hold lasts until the chord after next, so that it overlaps the next notes.
    let hold = beat_of(2);
    let mut next_id = 1;
    let mut id = || {
        next_id += 1;
        ObjectId(next_id - 1)
    };
    match settings.playfield {
        StressPlayfield::Ring => {
            let mut notes = Vec::new();
            for index in 0..chords {
                let beat = beat_of(index);
                for key in random.keys(settings.chord) {
                    let key = Key::new(key).expect("keys are 1 to 8");
                    let kind = if random.chance(settings.holds) {
                        RingNoteKind::Hold {
                            key,
                            duration: Span::Beats(hold),
                        }
                    } else {
                        RingNoteKind::Tap {
                            key,
                            style: Default::default(),
                        }
                    };
                    notes.push(RingNote {
                        id: id(),
                        beat,
                        kind,
                        modifiers: NoteModifiers::default(),
                        extensions: Extensions::new(),
                    });
                }
            }
            chart.ring = Some(RingPlayfield {
                notes,
                ..RingPlayfield::default()
            });
        }
        StressPlayfield::Lines => {
            let count = settings.lines as usize;
            let mut lines: Vec<JudgeLine> = (0..count)
                .map(|index| {
                    let mut line = judge_line(id(), index);
                    line.layers = vec![moves(settings, &mut random, index, count)];
                    line
                })
                .collect();
            let mut next_line = 0;
            for index in 0..chords {
                let beat = beat_of(index);
                for _ in 0..settings.chord {
                    let is_hold = random.chance(settings.holds);
                    let kind = if is_hold {
                        LineNoteKind::Hold
                    } else {
                        [LineNoteKind::Tap, LineNoteKind::Drag, LineNoteKind::Flick][random.below(3) as usize]
                    };
                    let end_beat = if is_hold {
                        beat.checked_add(hold).expect("stress beats are small")
                    } else {
                        beat
                    };
                    lines[next_line].notes.push(LineNote {
                        tint: None,
                        hit_effect_tint: None,
                        id: id(),
                        kind,
                        beat,
                        end_beat,
                        position_x: (random.unit() - 0.5) * 1200.0,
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
                    });
                    next_line = (next_line + 1) % count;
                }
            }
            chart.lines = Some(LinePlayfield {
                lines,
                ..LinePlayfield::default()
            });
        }
    }
    let mut document = Document::new();
    document.metadata.title = "Stress test".to_owned();
    document.charts.push(chart);
    Ok(document)
}

/// A judgment line with no events yet, the `index`th of the chart.
fn judge_line(id: ObjectId, index: usize) -> JudgeLine {
    JudgeLine {
        attach_ui: None,
        id,
        name: format!("line {}", index + 1),
        texture: None,
        parent: None,
        rotate_with_parent: false,
        offset_axes: Default::default(),
        z_order: 0,
        is_cover: true,
        bpm_factor: 1.0,
        layers: Vec::new(),
        judge_layers: None,
        extended: Default::default(),
        controls: Default::default(),
        notes: Vec::new(),
        extensions: Extensions::new(),
    }
}

/// The events of the `index`th of `count` lines: where it stays, and the movements `settings` asks for.
fn moves(settings: &Stress, random: &mut Random, index: usize, count: usize) -> EventLayer {
    let event = |start: Rational, end: Rational, from: f64, to: f64| Event {
        start,
        end,
        from: EventValue::Number(from),
        to: EventValue::Number(to),
        easing: Easing::LINEAR,
        extensions: Extensions::new(),
    };
    let zero = Rational::from_integer(0);
    let height = (index as f64 + 0.5) / count as f64 * 800.0 - 400.0;
    let mut layer = EventLayer {
        move_x: vec![event(zero, zero, 0.0, 0.0)],
        move_y: vec![event(zero, zero, height, height)],
        rotate: vec![event(zero, zero, 0.0, 0.0)],
        alpha: vec![event(zero, zero, 255.0, 255.0)],
        speed: vec![event(zero, zero, 10.0, 10.0)],
    };
    if settings.moves_per_beat == 0 {
        return layer;
    }
    let steps = beats(settings) * i128::from(settings.moves_per_beat);
    let (mut x, mut y, mut angle, mut alpha) = (0.0, height, 0.0, 255.0);
    for step in 0..steps {
        let start = Rational::new(step, i128::from(settings.moves_per_beat)).expect("moves are above zero");
        let end = Rational::new(step + 1, i128::from(settings.moves_per_beat)).expect("moves are above zero");
        let (next_x, next_y) = ((random.unit() - 0.5) * 600.0, height + (random.unit() - 0.5) * 100.0);
        let (next_angle, next_alpha) = ((random.unit() - 0.5) * 90.0, 128.0 + random.unit() * 127.0);
        layer.move_x.push(event(start, end, x, next_x));
        layer.move_y.push(event(start, end, y, next_y));
        layer.rotate.push(event(start, end, angle, next_angle));
        layer.alpha.push(event(start, end, alpha, next_alpha));
        (x, y, angle, alpha) = (next_x, next_y, next_angle, next_alpha);
    }
    layer
}

/// The beats the lines move over: every whole beat up to the one after the last note.
fn beats(settings: &Stress) -> i128 {
    i128::from(settings.seconds) * i128::from(settings.bpm) / 60 + 1
}

/// SplitMix64, so that a seed gives the same chart everywhere.
struct Random(u64);

impl Random {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    /// A number from 0 up to but not including 1.
    fn unit(&mut self) -> f64 {
        (self.next() >> 11) as f64 / (1u64 << 53) as f64
    }

    fn below(&mut self, count: u64) -> u64 {
        self.next() % count
    }

    fn chance(&mut self, share: f64) -> bool {
        share > 0.0 && self.unit() < share
    }

    /// `count` different keys from 1 to 8.
    fn keys(&mut self, count: u32) -> Vec<u8> {
        let mut keys: Vec<u8> = (1..=8).collect();
        for index in 0..count as usize {
            let pick = index + self.below((8 - index) as u64) as usize;
            keys.swap(index, pick);
        }
        keys.truncate(count as usize);
        keys
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::*;

    fn ring(document: &Document) -> &RingPlayfield {
        document.charts[0].ring.as_ref().expect("a ring chart")
    }

    #[test]
    fn notes_come_at_the_rate_asked_for() {
        let document = stress(&Stress {
            seconds: 4,
            bpm: 150,
            notes_per_second: 12,
            chord: 3,
            ..Stress::default()
        })
        .expect("a stress chart");
        let notes = &ring(&document).notes;
        assert_eq!(notes.len(), 48);
        // 16 chords over 4 seconds: one every quarter second, which is 0.625 beats at 150 BPM.
        assert_eq!(notes[3].beat, Rational::new(5, 8).expect("a beat"));
        assert_eq!(notes[47].beat, Rational::new(75, 8).expect("a beat"));
        for chord in notes.chunks(3) {
            let keys: HashSet<_> = chord
                .iter()
                .map(|note| match note.kind {
                    RingNoteKind::Tap { key, .. } | RingNoteKind::Hold { key, .. } => key,
                    _ => unreachable!("stress charts have taps and holds"),
                })
                .collect();
            assert_eq!(keys.len(), 3, "the notes of a chord are on different keys");
        }
        assert!(!urg_core::diagnostics::has_errors(&urg_urc::validate(&document)));
    }

    #[test]
    fn the_same_seed_gives_the_same_chart() {
        let settings = Stress {
            playfield: StressPlayfield::Lines,
            lines: 5,
            moves_per_beat: 2,
            holds: 0.3,
            seed: 7,
            ..Stress::default()
        };
        assert_eq!(stress(&settings), stress(&settings));
        assert_ne!(stress(&settings), stress(&Stress { seed: 8, ..settings }));
    }

    #[test]
    fn the_hold_share_is_kept() {
        let all = stress(&Stress {
            holds: 1.0,
            ..Stress::default()
        })
        .expect("a stress chart");
        assert!(
            ring(&all)
                .notes
                .iter()
                .all(|note| matches!(note.kind, RingNoteKind::Hold { .. }))
        );
        let none = stress(&Stress::default()).expect("a stress chart");
        assert!(
            ring(&none)
                .notes
                .iter()
                .all(|note| matches!(note.kind, RingNoteKind::Tap { .. }))
        );
        let some = stress(&Stress {
            holds: 0.5,
            ..Stress::default()
        })
        .expect("a stress chart");
        let holds = ring(&some)
            .notes
            .iter()
            .filter(|note| matches!(note.kind, RingNoteKind::Hold { .. }))
            .count();
        assert!((200..400).contains(&holds), "{holds} of 600 notes are holds");
    }

    #[test]
    fn lines_share_the_notes_and_move_as_asked() {
        let document = stress(&Stress {
            playfield: StressPlayfield::Lines,
            seconds: 10,
            notes_per_second: 30,
            lines: 4,
            moves_per_beat: 4,
            ..Stress::default()
        })
        .expect("a stress chart");
        let lines = &document.charts[0].lines.as_ref().expect("a line chart").lines;
        assert_eq!(lines.len(), 4);
        assert!(lines.iter().all(|line| line.notes.len() == 75));
        // 10 seconds at 120 BPM is 20 beats, and the lines move to the beat after the last note.
        assert!(lines.iter().all(|line| line.layers[0].rotate.len() == 1 + 21 * 4));
        let ids: HashSet<_> = lines
            .iter()
            .flat_map(|line| std::iter::once(line.id).chain(line.notes.iter().map(|note| note.id)))
            .collect();
        assert_eq!(ids.len(), 4 + 300, "every object has its own ID");
        assert!(!urg_core::diagnostics::has_errors(&urg_urc::validate(&document)));
    }

    #[test]
    fn settings_out_of_range_are_refused() {
        let refused = |settings: Stress| matches!(stress(&settings), Err(StressError::OutOfRange(_)));
        assert!(refused(Stress {
            seconds: 0,
            ..Stress::default()
        }));
        assert!(refused(Stress {
            chord: 9,
            ..Stress::default()
        }));
        assert!(refused(Stress {
            notes_per_second: 0,
            ..Stress::default()
        }));
        assert!(refused(Stress {
            holds: 1.5,
            ..Stress::default()
        }));
        assert!(refused(Stress {
            holds: f64::NAN,
            ..Stress::default()
        }));
        assert!(refused(Stress {
            playfield: StressPlayfield::Lines,
            lines: 0,
            ..Stress::default()
        }));
        assert!(refused(Stress {
            seconds: 3600,
            notes_per_second: 300,
            ..Stress::default()
        }));
    }

    #[test]
    fn descriptions_name_only_what_they_change() {
        let settings: Stress = serde_json::from_str(r#"{"playfield": "lines", "lines": 3}"#).expect("settings");
        assert_eq!(
            settings,
            Stress {
                playfield: StressPlayfield::Lines,
                lines: 3,
                ..Stress::default()
            }
        );
    }
}
