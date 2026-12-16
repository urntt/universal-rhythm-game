//! Judgment line playfield to ring playfield (for example RPE to Simai).
//!
//! Notes are placed on keys by their position along their line, split into eight equal lanes. Line movement,
//! rotation and other animations have no ring equivalent and are reported as lost, one entry per line.

use std::collections::{BTreeMap, BTreeSet};

use urg_core::{Location, Rational, Span};
use urg_urc::line::{EventValue, LineNote, LineNoteKind, LinePlayfield, LineSide};
use urg_urc::ring::{Key, NoteModifiers, RingNote, RingNoteKind, RingPlayfield, TapStyle, TouchArea, TouchGroup};
use urg_urc::{Chart, Extensions, IdAllocator, ObjectId};

use crate::ring_to_lines::{LANE_SPACING, lane_x};
use crate::{ChangeKind, ConversionError, Report, ReportEntry, Strategy, object};

/// Returns the key whose lane is nearest to `x`.
fn key_for(x: f64) -> Key {
    let lane = (x / LANE_SPACING + 4.5).round().clamp(1.0, 8.0);
    // The clamp keeps the lane in 1..=8.
    Key::FIRST.rotate(lane as i32 - 1)
}

fn looks_default(note: &LineNote) -> bool {
    note.side == LineSide::Above
        && note.speed == 1.0
        && note.size == 1.0
        && note.y_offset == 0.0
        && note.alpha >= 255.0
        && note.hitsound.is_none()
}

/// Groups of notes that changed the same way on one line, so a chart with thousands of drags gets one entry.
#[derive(Default)]
struct Group {
    first: Option<ObjectId>,
    count: usize,
    produced: Vec<ObjectId>,
}

impl Group {
    fn add(&mut self, source: ObjectId, produced: Option<ObjectId>) {
        self.first.get_or_insert(source);
        self.count += 1;
        self.produced.extend(produced);
    }
}

/// Converts a judgment line playfield to a ring playfield.
///
/// # Errors
///
/// Returns an error when strict conversion meets inexact content.
#[allow(clippy::too_many_lines)]
pub fn lines_to_ring(
    chart: &Chart,
    lines: &LinePlayfield,
    strategy: Strategy,
) -> Result<(RingPlayfield, Report), ConversionError> {
    let last_source = lines
        .lines
        .iter()
        .flat_map(|line| std::iter::once(line.id).chain(line.notes.iter().map(|n| n.id)))
        .max();
    let mut ids = IdAllocator::after(last_source.max(chart.max_object_id()));
    let mut report = Report::default();
    let mut notes: Vec<RingNote> = Vec::new();
    let mut taken: BTreeSet<(Rational, u8, bool)> = BTreeSet::new();
    let chart_id = chart.id.as_str();

    for line in &lines.lines {
        let name = if line.name.is_empty() {
            format!("{}", line.id)
        } else {
            format!("`{}`", line.name)
        };
        let moving = line
            .events()
            .filter(|event| event.from != event.to && !matches!(event.from, EventValue::Text(_)))
            .count();
        if moving > 0 {
            report.push(
                ReportEntry::new(
                    ChangeKind::Lost,
                    "convert.line_animation_lost",
                    format!("line {name} has {moving} moving animation event(s); ring charts have no moving lines"),
                    object(chart_id, line.id),
                ),
                strategy,
            )?;
        } else if line.events().next().is_some() || line.texture.is_some() {
            report.push(
                ReportEntry::new(
                    ChangeKind::Cosmetic,
                    "convert.line_looks_lost",
                    format!("the position and look of line {name} were not kept"),
                    object(chart_id, line.id),
                ),
                strategy,
            )?;
        }
        if line.bpm_factor != 1.0 && !line.notes.is_empty() {
            report.push(
                ReportEntry::new(
                    ChangeKind::Approximated,
                    "convert.bpm_factor_ignored",
                    format!(
                        "line {name} has a BPM factor of {}; its notes were placed by their written beats",
                        line.bpm_factor
                    ),
                    object(chart_id, line.id),
                ),
                strategy,
            )?;
        }

        let mut groups: BTreeMap<&'static str, Group> = BTreeMap::new();
        for note in &line.notes {
            report.summary.source_objects += 1;
            if note.is_fake {
                groups.entry("convert.fake_dropped").or_default().add(note.id, None);
                continue;
            }
            let key = key_for(note.position_x);
            let touch = note.kind == LineNoteKind::Drag;
            if !taken.insert((note.beat, key.number(), touch)) {
                groups.entry("convert.overlap_dropped").or_default().add(note.id, None);
                continue;
            }
            let id = ids.allocate();
            let mut exact = true;
            let kind = match note.kind {
                LineNoteKind::Tap => RingNoteKind::Tap {
                    key,
                    style: TapStyle::Ring,
                },
                LineNoteKind::Hold => {
                    let length = note.end_beat.checked_sub(note.beat).unwrap_or(Rational::ZERO);
                    RingNoteKind::Hold {
                        key,
                        duration: Span::Beats(length),
                    }
                }
                LineNoteKind::Flick => {
                    exact = false;
                    groups.entry("convert.flick_to_tap").or_default().add(note.id, Some(id));
                    RingNoteKind::Tap {
                        key,
                        style: TapStyle::Ring,
                    }
                }
                LineNoteKind::Drag => {
                    exact = false;
                    groups
                        .entry("convert.drag_to_touch")
                        .or_default()
                        .add(note.id, Some(id));
                    let area = TouchArea::new(TouchGroup::A, key.number()).unwrap_or(TouchArea::CENTER);
                    RingNoteKind::Touch { area, firework: false }
                }
            };
            if (note.position_x - lane_x(key)).abs() > f64::EPSILON {
                exact = false;
                groups
                    .entry("convert.position_to_key")
                    .or_default()
                    .add(note.id, Some(id));
            }
            if !looks_default(note) {
                groups
                    .entry("convert.note_looks_lost")
                    .or_default()
                    .add(note.id, Some(id));
            }
            if exact {
                report.summary.exact += 1;
            }
            notes.push(RingNote {
                id,
                beat: note.beat,
                kind,
                modifiers: NoteModifiers::default(),
                extensions: Extensions::new(),
            });
        }

        for (code, group) in groups {
            let Some(first) = group.first else { continue };
            let count = group.count;
            let (kind, message) = match code {
                "convert.fake_dropped" => (
                    ChangeKind::Lost,
                    format!("{count} fake note(s) on line {name} were dropped"),
                ),
                "convert.overlap_dropped" => (
                    ChangeKind::Lost,
                    format!(
                        "{count} note(s) on line {name} landed on a key that already had a note at that beat and were dropped"
                    ),
                ),
                "convert.flick_to_tap" => (
                    ChangeKind::Approximated,
                    format!("{count} flick(s) on line {name} became taps"),
                ),
                "convert.drag_to_touch" => (
                    ChangeKind::Approximated,
                    format!("{count} drag(s) on line {name} became touches in the outer area next to their key"),
                ),
                "convert.position_to_key" => (
                    ChangeKind::Approximated,
                    format!("{count} note(s) on line {name} were moved to the nearest of eight lanes"),
                ),
                _ => (
                    ChangeKind::Cosmetic,
                    format!("{count} note(s) on line {name} lost their side, speed, size or opacity"),
                ),
            };
            report.push(
                ReportEntry::new(kind, code, message, object(chart_id, first)).produced(group.produced),
                strategy,
            )?;
        }
    }
    notes.sort_by_key(|note| note.beat);
    report.summary.target_objects = notes.len();
    if lines.lines.len() > 1 {
        report.push(
            ReportEntry::new(
                ChangeKind::Cosmetic,
                "convert.lines_merged",
                format!("{} judgment lines were merged onto one ring", lines.lines.len()),
                Location::Path("lines".into()),
            ),
            strategy,
        )?;
    }
    Ok((
        RingPlayfield {
            notes,
            speed_changes: Vec::new(),
        },
        report,
    ))
}
