//! Judgment line playfield to ring playfield (for example RPE to Simai).
//!
//! The layout follows the earlier universal-rhythm-chart prototype, which was tuned by play tests:
//!
//! 1. Each note is placed by where it is on screen at the beat it is judged, following line movement, rotation
//!    and parent lines. The screen is split into eight lanes, left to right, and lane n is key n. The lanes are
//!    fitted to the chart so that its outermost notes sit in the middle of lanes 1 and 8, but they are never
//!    narrower than the lanes [`crate::ring_to_lines`] writes, so a ring chart comes back on the same keys.
//! 2. Drags that trail one another become a path: a slide along the ring, split where the path turns round, or a
//!    hold when it stays in one lane. A tap where the path starts becomes the slide's star. A lone drag becomes an
//!    EX tap, and a flick a break EX tap.
//! 3. Notes take their keys in time order. A note whose key is in use moves to the nearest free key; with none
//!    free it is dropped. A drag that only asks for a key that is already pressed or held is dropped, since that
//!    press already does what it asked for.
//!
//! Line movement, rotation and other animations have no ring equivalent and are reported as lost, one entry per
//! line. The note speed of the line that holds the most notes becomes the ring's note speed changes (`<HS*x>` in
//! Simai, D273), relative to the speed at which its first note comes, so a ring chart that went to lines and back
//! keeps its speed changes.

use std::collections::BTreeMap;

use urg_core::{Location, Rational, Span};
use urg_urc::animation::{Poser, Track};
use urg_urc::line::{DEFAULT_CANVAS_WIDTH, EventValue, LineNote, LineNoteKind, LinePlayfield, LineSide};
use urg_urc::ring::{
    Key, NoteModifiers, RingNote, RingNoteKind, RingPlayfield, SlideDuration, SlideHead, SlideSegment, SlideShape,
    SlideTrack, SpeedChange, SpeedTarget, TapStyle,
};
use urg_urc::{Chart, Extensions, IdAllocator, ObjectId};

use crate::ring_to_lines::LANE_SPACING;
use crate::{
    ChangeKind, ConversionError, DragMapping, FlickMapping, LaneSource, Options, Origin, Report, ReportEntry, Strategy,
    object,
};

/// The farthest apart two consecutive drags of one path can be, in lanes.
const CHAIN_STEP: f64 = 1.5;
/// How far a path has to come back, in lanes, before that counts as turning round.
const TURN: f64 = 0.5;

/// The longest gap between two drags of one path, and the shortest stay in one lane that becomes a hold rather
/// than a tap, in beats.
fn half_beat() -> Rational {
    Rational::new(1, 2).unwrap_or(Rational::ONE)
}

/// The usual time between a slide's star and its movement, in beats. Slides with no star are written this early.
const DEFAULT_WAIT: Rational = Rational::ONE;

fn looks_default(note: &LineNote) -> bool {
    note.side == LineSide::Above
        && note.speed == 1.0
        && note.size == 1.0
        && note.y_offset == 0.0
        && note.alpha >= 255.0
        && note.hitsound.is_none()
        && note.tint.is_none()
        && note.hit_effect_tint.is_none()
}

fn lane_of(u: f64) -> u8 {
    // The clamp keeps the lane in 0..=7.
    (u + 1e-9).floor().clamp(0.0, 7.0) as u8
}

fn key_of(lane: u8) -> Key {
    Key::FIRST.rotate(i32::from(lane))
}

/// Where a path starts, turns round or ends.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Leg {
    beat: Rational,
    /// 0..=7.
    lane: u8,
}

/// Reduces a path of `(beat, u)` points, sorted by beat, to the lanes where it starts, turns round and ends.
fn legs_of(points: &[(Rational, f64)]) -> Vec<Leg> {
    let last = points.len() - 1;
    let mut turns = vec![0];
    let mut direction = 0.0;
    let mut far = 0;
    for (index, &(_, u)) in points.iter().enumerate().skip(1) {
        if direction == 0.0 {
            if (u - points[0].1).abs() >= TURN {
                direction = (u - points[0].1).signum();
                far = index;
            }
        } else if (u - points[far].1) * direction > 0.0 {
            far = index;
        } else if (points[far].1 - u) * direction >= TURN {
            turns.push(far);
            direction = -direction;
            far = index;
        }
    }
    if direction != 0.0 && turns.last() != Some(&far) {
        turns.push(far);
    }
    if turns.last() != Some(&last) {
        turns.push(last);
    }
    // A stretch shorter than TURN lanes stays in the lane it started from, whatever boundary it crosses.
    let mut raw: Vec<Leg> = Vec::new();
    for (index, &at) in turns.iter().enumerate() {
        let (beat, u) = points[at];
        let stays = index > 0 && (u - points[turns[index - 1]].1).abs() < TURN;
        let lane = if stays { raw[index - 1].lane } else { lane_of(u) };
        raw.push(Leg { beat, lane });
    }
    tidy(&raw)
}

/// Drops legs that go nowhere. The first leg keeps the start beat and the last one the end beat.
fn tidy(raw: &[Leg]) -> Vec<Leg> {
    let mut out = vec![raw[0]];
    for (index, leg) in raw.iter().enumerate().skip(1) {
        let is_end = index == raw.len() - 1;
        let count = out.len();
        if leg.beat == out[count - 1].beat {
            // A jump: the path is simply somewhere else now.
            out[count - 1].lane = leg.lane;
            if count > 1 && out[count - 2].lane == out[count - 1].lane {
                out.pop();
            }
        } else if leg.lane != out[count - 1].lane {
            out.push(*leg);
        } else if is_end && count > 1 {
            // Arriving early and waiting is the same slide ending later.
            out[count - 1].beat = leg.beat;
        }
    }
    out
}

/// What happened to a source note, for the report.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Code {
    Fake,
    GestureKey,
    Flick,
    LoneDrag,
    DragsToSlide,
    DragsToHold,
    Covered,
    KeyTaken,
    NoFreeKey,
    Position,
    Looks,
}

impl Code {
    fn as_str(self) -> &'static str {
        match self {
            Self::Fake => "convert.fake_dropped",
            Self::GestureKey => "preview.gesture_on_key",
            Self::Flick => "convert.flick_to_tap",
            Self::LoneDrag => "convert.drag_to_ex_tap",
            Self::DragsToSlide => "convert.drags_to_slide",
            Self::DragsToHold => "convert.drags_to_hold",
            Self::Covered => "convert.drag_covered",
            Self::KeyTaken => "convert.key_taken",
            Self::NoFreeKey => "convert.no_free_key",
            Self::Position => "convert.position_to_key",
            Self::Looks => "convert.note_looks_lost",
        }
    }

    fn message(self, count: usize, line: &str, options: &Options, lane_span: f64) -> (ChangeKind, String) {
        match self {
            Self::Fake => (
                ChangeKind::Lost,
                format!("{count} fake note(s) on line {line} were dropped"),
            ),
            Self::GestureKey => (
                ChangeKind::Approximated,
                format!("{count} gesture(s) on line {line} kept their actions at ring keys"),
            ),
            Self::Flick => (
                ChangeKind::Approximated,
                format!(
                    "{count} flick(s) on line {line} became {}",
                    match options.flicks {
                        FlickMapping::BreakEx => "break EX taps",
                        FlickMapping::Break => "break taps",
                        FlickMapping::Ex => "EX taps",
                        FlickMapping::Tap => "taps",
                    }
                ),
            ),
            Self::LoneDrag => (
                ChangeKind::Approximated,
                match options.drags {
                    DragMapping::Slide => format!("{count} lone drag(s) on line {line} became EX taps"),
                    DragMapping::Tap => format!("{count} drag(s) on line {line} became EX taps"),
                },
            ),
            Self::DragsToSlide => (
                ChangeKind::Approximated,
                format!(
                    "{count} drag(s) on line {line} became slides along the ring, through the lanes where their \
                     path starts, turns round and ends"
                ),
            ),
            Self::DragsToHold => (
                ChangeKind::Approximated,
                format!("{count} drag(s) on line {line} stay in one lane and became holds or taps"),
            ),
            Self::Covered => (
                ChangeKind::Approximated,
                format!(
                    "{count} drag(s) on line {line} were not written: their key is already pressed or held then, \
                     which is all they asked for"
                ),
            ),
            Self::KeyTaken => (
                ChangeKind::Approximated,
                format!("{count} note(s) on line {line} moved to the nearest free key because theirs was in use"),
            ),
            Self::NoFreeKey => (
                ChangeKind::Lost,
                format!("{count} note(s) on line {line} were dropped because all eight keys were in use"),
            ),
            Self::Position => (
                ChangeKind::Approximated,
                format!(
                    "{count} note(s) on line {line} were moved to the middle of the nearest of eight lanes, which \
                     span {lane_span:.1} canvas units {}",
                    match options.lanes {
                        LaneSource::Screen => "on screen",
                        LaneSource::Line => "along each line",
                    }
                ),
            ),
            Self::Looks => (
                ChangeKind::Cosmetic,
                format!("{count} note(s) on line {line} lost their side, speed, size, opacity or tint"),
            ),
        }
    }
}

/// Groups of notes that changed the same way on one line, so a chart with thousands of drags gets one entry.
#[derive(Default)]
struct Groups {
    groups: BTreeMap<(usize, Code), Group>,
}

#[derive(Default)]
struct Group {
    first: Option<ObjectId>,
    count: usize,
    produced: Vec<ObjectId>,
    /// The IDs in `produced`, so a ring note made from several source notes is listed once.
    listed: std::collections::HashSet<ObjectId>,
}

impl Groups {
    fn add(&mut self, line: usize, code: Code, source: ObjectId, produced: &[ObjectId]) {
        let group = self.groups.entry((line, code)).or_default();
        group.first.get_or_insert(source);
        group.count += 1;
        for &id in produced {
            if group.listed.insert(id) {
                group.produced.push(id);
            }
        }
    }
}

/// A source note with its place on screen.
struct Placed<'a> {
    line: usize,
    note: &'a LineNote,
    /// The position on the row of lanes, from 0 (left edge of lane 1) to 8 (right edge of lane 8).
    u: f64,
}

enum Shape {
    Tap(TapStyle),
    Hold(Rational),
    Slide { legs: Vec<Leg>, has_head: bool },
}

/// Something to place on the ring.
struct Item {
    beat: Rational,
    /// The row position it wants.
    u: f64,
    shape: Shape,
    modifiers: NoteModifiers,
    /// It only asks for its key to be touched: a press or hold already there covers it.
    soft: bool,
    /// The source notes, as indexes into the placed notes. The first one decides the line it is reported under.
    sources: Vec<usize>,
    /// How it was rewritten, if it was.
    code: Option<Code>,
}

impl Item {
    fn end(&self) -> Rational {
        match self.shape {
            Shape::Hold(length) => self.beat.checked_add(length).unwrap_or(self.beat),
            _ => self.beat,
        }
    }

    /// At one beat: slides with stars first, then holds, then taps, then slides without a star.
    fn rank(&self) -> u8 {
        match self.shape {
            Shape::Slide { has_head: true, .. } => 0,
            Shape::Hold(_) => 1,
            Shape::Tap(_) => 2,
            Shape::Slide { has_head: false, .. } => 3,
        }
    }
}

/// The keys in use over time.
///
/// Each key's spans are kept sorted, and they never overlap because a key is only claimed while it is free, so a
/// lookup is a binary search: a chart's length does not slow each lookup down.
#[derive(Default)]
struct Busy {
    spans: [Vec<(Rational, Rational)>; 8],
}

impl Busy {
    fn is_free(&self, lane: u8, start: Rational, end: Rational) -> bool {
        let spans = &self.spans[usize::from(lane)];
        // The first span that has not ended before `start` is the only one that can reach into `start..=end`.
        let first = spans.partition_point(|&(_, to)| to < start);
        spans.get(first).is_none_or(|&(from, _)| end < from)
    }

    fn covers(&self, lane: u8, start: Rational, end: Rational) -> bool {
        let spans = &self.spans[usize::from(lane)];
        // Only the last span that starts by `start` can cover it.
        let after = spans.partition_point(|&(from, _)| from <= start);
        after > 0 && end <= spans[after - 1].1
    }

    /// Takes the free key nearest to row position `u` for `start..=end`, preferring the lane under `u`.
    fn claim(&mut self, u: f64, start: Rational, end: Rational) -> Option<u8> {
        let wanted = lane_of(u);
        let mut order: Vec<u8> = (0..8).collect();
        order.sort_by(|&a, &b| {
            (b == wanted).cmp(&(a == wanted)).then(
                (f64::from(a) + 0.5 - u)
                    .abs()
                    .total_cmp(&(f64::from(b) + 0.5 - u).abs()),
            )
        });
        let lane = order.into_iter().find(|&lane| self.is_free(lane, start, end))?;
        let spans = &mut self.spans[usize::from(lane)];
        let at = spans.partition_point(|&(from, _)| from < start);
        spans.insert(at, (start, end));
        Some(lane)
    }
}

/// Joins drags that trail one another into paths. Returns the paths as indexes into `placed`, in beat order.
fn chain_drags(placed: &[Placed<'_>], drags: &[usize]) -> Vec<Vec<usize>> {
    let mut chains: Vec<Vec<usize>> = Vec::new();
    let mut open: Vec<usize> = Vec::new();
    for &drag in drags {
        let beat = placed[drag].note.beat;
        open.retain(|&chain| {
            let last = placed[*chains[chain].last().unwrap_or(&drag)].note.beat;
            beat.checked_sub(last).is_ok_and(|gap| gap <= half_beat())
        });
        let best = open
            .iter()
            .copied()
            .filter_map(|chain| {
                let last = &placed[*chains[chain].last()?];
                let distance = (last.u - placed[drag].u).abs();
                (last.note.beat < beat && distance <= CHAIN_STEP).then_some((chain, distance))
            })
            .min_by(|a, b| a.1.total_cmp(&b.1));
        if let Some((chain, _)) = best {
            chains[chain].push(drag);
        } else {
            open.push(chains.len());
            chains.push(vec![drag]);
        }
    }
    chains
}

/// Finds the tap where a path starts: the nearest one at most half a beat before it, or one at the same beat
/// and close by. `taps` is sorted by beat, so only the taps in that half beat are looked at.
fn head_of(placed: &[Placed<'_>], taps: &[usize], taken: &[bool], first: usize) -> Option<usize> {
    let start = &placed[first];
    let earliest = start.note.beat.checked_sub(half_beat()).ok();
    let from = earliest.map_or(0, |earliest| {
        taps.partition_point(|&tap| placed[tap].note.beat < earliest)
    });
    let to = taps.partition_point(|&tap| placed[tap].note.beat <= start.note.beat);
    taps[from..to.max(from)]
        .iter()
        .copied()
        .filter(|&tap| !taken[tap])
        .filter_map(|tap| {
            let candidate = &placed[tap];
            let gap = start.note.beat.checked_sub(candidate.note.beat).ok()?;
            let distance = (candidate.u - start.u).abs();
            let reach = if gap.is_positive() {
                CHAIN_STEP
            } else {
                CHAIN_STEP / 2.0
            };
            (!gap.is_negative() && gap <= half_beat() && distance <= reach).then_some((tap, distance, gap))
        })
        .min_by(|a, b| a.1.total_cmp(&b.1).then(a.2.cmp(&b.2)))
        .map(|(tap, ..)| tap)
}

fn slide_note(id: ObjectId, beat: Rational, from: Leg, to: Leg, head: SlideHead) -> RingNote {
    let wait = from.beat.checked_sub(beat).unwrap_or(Rational::ZERO);
    let length = to.beat.checked_sub(from.beat).unwrap_or(Rational::ZERO);
    RingNote {
        id,
        beat,
        kind: RingNoteKind::Slide {
            key: key_of(from.lane),
            head,
            tracks: vec![SlideTrack {
                segments: vec![SlideSegment {
                    shape: SlideShape::Arc {
                        clockwise: to.lane > from.lane,
                    },
                    end: key_of(to.lane),
                    via: None,
                }],
                wait: Span::Beats(wait),
                duration: SlideDuration::Total(Span::Beats(length)),
                modifiers: NoteModifiers::default(),
            }],
        },
        modifiers: NoteModifiers::default(),
        extensions: Extensions::new(),
    }
}

/// Builds the items to place from the placed notes.
fn items_of(placed: &[Placed<'_>], options: &Options) -> Vec<Item> {
    let mut items = Vec::new();
    let mut taps = Vec::new();
    let mut drags = Vec::new();
    for (index, entry) in placed.iter().enumerate() {
        match entry.note.kind {
            LineNoteKind::Tap => taps.push(index),
            LineNoteKind::Drag => drags.push(index),
            LineNoteKind::Hold => items.push(Item {
                beat: entry.note.beat,
                u: entry.u,
                // A hold that ends before it starts, which validation reports, is as long as none.
                shape: Shape::Hold(
                    entry
                        .note
                        .end_beat
                        .checked_sub(entry.note.beat)
                        .unwrap_or(Rational::ZERO)
                        .max(Rational::ZERO),
                ),
                modifiers: NoteModifiers::default(),
                soft: false,
                sources: vec![index],
                code: None,
            }),
            LineNoteKind::Flick => items.push(Item {
                beat: entry.note.beat,
                u: entry.u,
                shape: Shape::Tap(TapStyle::Ring),
                modifiers: NoteModifiers {
                    is_break: matches!(options.flicks, FlickMapping::BreakEx | FlickMapping::Break),
                    is_ex: matches!(options.flicks, FlickMapping::BreakEx | FlickMapping::Ex),
                    is_mine: false,
                },
                soft: false,
                sources: vec![index],
                code: Some(Code::Flick),
            }),
        }
    }
    drags.sort_by_key(|&drag| placed[drag].note.beat);
    // Sorting keeps taps at one beat in source order, which is how ties between equally good heads are settled.
    taps.sort_by_key(|&tap| placed[tap].note.beat);
    let mut taken = vec![false; placed.len()];
    let chains = match options.drags {
        DragMapping::Slide => chain_drags(placed, &drags),
        DragMapping::Tap => drags.iter().map(|&drag| vec![drag]).collect(),
    };
    for chain in chains {
        if chain.len() < 2 {
            let entry = &placed[chain[0]];
            items.push(Item {
                beat: entry.note.beat,
                u: entry.u,
                shape: Shape::Tap(TapStyle::Ring),
                modifiers: NoteModifiers {
                    is_ex: true,
                    ..NoteModifiers::default()
                },
                soft: true,
                sources: chain,
                code: Some(Code::LoneDrag),
            });
            continue;
        }
        let head = head_of(placed, &taps, &taken, chain[0]);
        let mut members = Vec::with_capacity(chain.len() + 1);
        if let Some(head) = head {
            taken[head] = true;
            members.push(head);
        }
        members.extend(chain.iter().copied());
        let points: Vec<(Rational, f64)> = members
            .iter()
            .map(|&member| (placed[member].note.beat, placed[member].u))
            .collect();
        let legs = legs_of(&points);
        let start = points[0].0;
        if legs.len() > 1 {
            items.push(Item {
                beat: start,
                u: placed[members[0]].u,
                shape: Shape::Slide {
                    legs,
                    has_head: head.is_some(),
                },
                modifiers: NoteModifiers::default(),
                soft: false,
                sources: members,
                code: Some(Code::DragsToSlide),
            });
            continue;
        }
        // It never leaves its lane: a hold, or a tap if it is over at once.
        let end = points[points.len() - 1].0;
        let length = end.checked_sub(start).unwrap_or(Rational::ZERO);
        items.push(Item {
            beat: start,
            u: placed[members[0]].u,
            shape: if length >= half_beat() {
                Shape::Hold(length)
            } else {
                Shape::Tap(TapStyle::Ring)
            },
            modifiers: NoteModifiers {
                is_ex: head.is_none(),
                ..NoteModifiers::default()
            },
            soft: head.is_none(),
            sources: members,
            code: Some(Code::DragsToHold),
        });
    }
    for tap in taps {
        if !taken[tap] {
            items.push(Item {
                beat: placed[tap].note.beat,
                u: placed[tap].u,
                shape: Shape::Tap(TapStyle::Ring),
                modifiers: NoteModifiers::default(),
                soft: false,
                sources: vec![tap],
                code: None,
            });
        }
    }
    items.sort_by(|a, b| {
        a.beat
            .cmp(&b.beat)
            .then(a.rank().cmp(&b.rank()))
            .then(a.sources[0].cmp(&b.sources[0]))
    });
    items
}

/// Reports what happens to every line as a whole, before its notes are placed.
fn report_line(
    report: &mut Report,
    strategy: Strategy,
    chart_id: &str,
    line: &urg_urc::line::JudgeLine,
    name: &str,
) -> Result<(), ConversionError> {
    let moving = line
        .events()
        .filter(|event| event.from != event.to && !matches!(event.from, EventValue::Text(_)))
        .count();
    if moving > 0 {
        report.push(
            ReportEntry::new(
                ChangeKind::Lost,
                "convert.line_animation_lost",
                format!(
                    "line {name} has {moving} moving animation event(s); ring charts have no moving lines, so its \
                     notes were placed where they are on screen when they are judged"
                ),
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
    if !line.controls.is_empty() && !line.notes.is_empty() {
        report.push(
            ReportEntry::new(
                ChangeKind::Cosmetic,
                "convert.line_controls_lost",
                format!(
                    "line {name} changes how its notes look by their distance from it; ring charts have no such \
                     curves, so the notes keep one look"
                ),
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
    Ok(())
}

/// The places kept in a note speed multiplier: Simai writes it as a decimal.
const SPEED_PLACES: f64 = 10_000.0;

/// The note speed changes of the ring, read from the line that holds the most real notes (D273).
///
/// The line's speed is the sum of its layers' speed animations. Every start and end of a speed event begins a step,
/// and a step takes the speed at its start, or at its middle when the speed changes during it, since a ring's speed
/// changes are steps. Speeds are divided by the speed at which the line's first note comes, so the chart starts at
/// the player's own speed. A step whose speed is not positive is left out, as a ring note cannot come backwards.
fn note_speeds(
    report: &mut Report,
    strategy: Strategy,
    chart_id: &str,
    lines: &LinePlayfield,
    names: &[String],
) -> Result<Vec<SpeedChange>, ConversionError> {
    let real = |line: &urg_urc::line::JudgeLine| line.notes.iter().filter(|note| !note.is_fake).count();
    let Some((main, line)) = lines
        .lines
        .iter()
        .enumerate()
        .filter(|(_, line)| real(line) > 0)
        .min_by_key(|&(index, line)| (std::cmp::Reverse(real(line)), index))
    else {
        return Ok(Vec::new());
    };
    let tracks: Vec<Track<'_>> = line
        .layers
        .iter()
        .filter(|layer| !layer.speed.is_empty())
        .map(|layer| Track::new(&layer.speed))
        .collect();
    if tracks.is_empty() {
        return Ok(Vec::new());
    }
    let speed_at = |beat: Rational| -> f64 { tracks.iter().filter_map(|track| track.value(beat, false)).sum() };
    let first = line
        .notes
        .iter()
        .filter(|note| !note.is_fake)
        .map(|note| note.beat)
        .min();
    let base = first.map_or(0.0, speed_at);
    if !(base.is_finite() && base > 0.0) {
        return Ok(Vec::new());
    }
    let mut steps: Vec<Rational> = std::iter::once(Rational::ZERO)
        .chain(
            line.layers
                .iter()
                .flat_map(|layer| &layer.speed)
                .flat_map(|event| [event.start, event.end]),
        )
        .filter(|beat| !beat.is_negative())
        .collect();
    steps.sort();
    steps.dedup();
    let (mut eased, mut backwards) = (false, false);
    let mut changes: Vec<SpeedChange> = Vec::new();
    let mut current = Rational::ONE;
    for (index, &beat) in steps.iter().enumerate() {
        let mut speed = speed_at(beat);
        if let Some(&next) = steps.get(index + 1) {
            let ending = tracks.iter().filter_map(|track| track.value(next, true)).sum::<f64>();
            if (ending - speed).abs() > 1e-9 {
                eased = true;
                let middle = beat
                    .checked_add(next)
                    .and_then(|sum| sum.checked_div(Rational::from(2)));
                speed = middle.map_or(speed, speed_at);
            }
        }
        let multiplier = (speed / base * SPEED_PLACES).round() / SPEED_PLACES;
        let Ok(multiplier) = Rational::from_f64_decimal(multiplier) else {
            backwards = true;
            continue;
        };
        if !multiplier.is_positive() {
            backwards = true;
            continue;
        }
        if multiplier != current {
            changes.push(SpeedChange {
                beat,
                target: SpeedTarget::Notes,
                multiplier,
            });
            current = multiplier;
        }
    }
    let others = lines
        .lines
        .iter()
        .enumerate()
        .filter(|&(index, other)| index != main && real(other) > 0)
        .any(|(_, other)| {
            other
                .layers
                .iter()
                .flat_map(|layer| &layer.speed)
                .ne(line.layers.iter().flat_map(|layer| &layer.speed))
        });
    if changes.is_empty() && !eased && !backwards {
        return Ok(changes);
    }
    let mut notes = Vec::new();
    if eased {
        notes.push("speeds that change during an event became one step each");
    }
    if backwards {
        notes.push("steps where the notes stop or come backwards were left out");
    }
    if others {
        notes.push("other lines with notes have speeds of their own, which the ring does not keep");
    }
    let kind = if notes.is_empty() {
        ChangeKind::Cosmetic
    } else {
        ChangeKind::Approximated
    };
    let mut message = format!(
        "the note speed of line {} became {} note speed change(s)",
        names[main],
        changes.len()
    );
    for note in notes {
        message.push_str("; ");
        message.push_str(note);
    }
    report.push(
        ReportEntry::new(kind, "convert.line_speed_mapped", message, object(chart_id, line.id)),
        strategy,
    )?;
    Ok(changes)
}

/// Converts a judgment line playfield to a ring playfield.
///
/// # Errors
///
/// Returns an error for inexact strict conversions or exhausted object IDs.
#[allow(clippy::too_many_lines)]
pub fn lines_to_ring(
    chart: &Chart,
    lines: &LinePlayfield,
    options: &Options,
) -> Result<(RingPlayfield, Report), ConversionError> {
    let preview = preview_ring(chart, lines, options, RingGestures::default())?;
    Ok((preview.field, preview.report))
}

/// Whether a gesture on a falling chart becomes a ring note or stays a separate action in a preview.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum GesturePlacement {
    /// Use the normal export mapping and occupancy rules.
    #[default]
    Convert,
    /// Follow a ring lane to its key. A gesture may share the landing with a held key.
    Key,
    /// Remain on the original moving line and use its position, appearance and visibility.
    Line,
}

/// Independent choices for retaining gestures. These do not change any export option.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RingGestures {
    /// How to preview Flicks.
    pub flicks: GesturePlacement,
    /// How to preview Drags.
    pub drags: GesturePlacement,
}

/// Correspondence between an original gesture and its single visible representation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KeptGesture {
    /// Original note identifier.
    pub source: ObjectId,
    /// ID to use for drawing, demo feedback and sound scheduling.
    pub target: ObjectId,
    /// Original line index, including parent lines.
    pub line: usize,
    /// Original gesture kind.
    pub kind: LineNoteKind,
    /// The temporary ring carrier's key, or `None` for the unchanged line note.
    pub key: Option<Key>,
}

/// A preview-only combination of a ring and retained gestures.
pub struct RingPreview {
    /// Ordinary notes and a single Tap carrier for each gesture placed on a key.
    pub field: RingPlayfield,
    /// Locations and source IDs, including identity links for actions kept on their lines.
    pub report: Report,
    /// Gestures which keep their original action and sound, in source order.
    pub gestures: Vec<KeptGesture>,
}

/// Project the notes of a falling chart onto a ring for auto play, optionally preserving gestures.
/// All notes participate in lane fitting. Only converted notes compete for unoccupied keys.
///
/// # Errors
///
/// Returns the same strict conversion and object ID errors as [`lines_to_ring`].
pub fn preview_ring(
    chart: &Chart,
    lines: &LinePlayfield,
    options: &Options,
    retain: RingGestures,
) -> Result<RingPreview, ConversionError> {
    let strategy = options.strategy;
    let last_source = lines
        .lines
        .iter()
        .flat_map(|line| std::iter::once(line.id).chain(line.notes.iter().map(|n| n.id)))
        .max();
    let mut ids = IdAllocator::after(last_source.max(chart.max_object_id()));
    let mut report = Report::default();
    let mut groups = Groups::default();
    let chart_id = chart.id.as_str();
    let poser = Poser::new(lines);

    // Where every note is on screen when it is judged.
    let mut names = Vec::with_capacity(lines.lines.len());
    let mut screen: Vec<(usize, &LineNote, f64)> = Vec::new();
    for (index, line) in lines.lines.iter().enumerate() {
        let name = if line.name.is_empty() {
            format!("{}", line.id)
        } else {
            format!("`{}`", line.name)
        };
        report_line(&mut report, strategy, chart_id, line, &name)?;
        names.push(name);
        for note in &line.notes {
            report.summary.source_objects += 1;
            if note.is_fake {
                groups.add(index, Code::Fake, note.id, &[]);
                continue;
            }
            let x = match options.lanes {
                LaneSource::Screen => poser.judge_pose(index, note.beat).point_along(note.position_x).0,
                LaneSource::Line => note.position_x,
            };
            screen.push((index, note, x));
        }
    }

    // Fit the lanes: the outermost notes sit in the middle of lanes 1 and 8, seven lane widths apart.
    let scale = lines.canvas_width / DEFAULT_CANVAS_WIDTH;
    let narrowest = 3.5 * LANE_SPACING * scale;
    let widest = (lines.canvas_width / 2.0).max(narrowest);
    let reach = screen
        .iter()
        .map(|entry| entry.2.abs())
        .fold(0.0, f64::max)
        .clamp(narrowest, widest);
    let lane_width = options
        .lane_width
        .filter(|width| width.is_finite() && *width > 0.0)
        .unwrap_or(2.0 * reach / 7.0);
    let mut placed = Vec::with_capacity(screen.len());
    let mut gestures = Vec::new();
    let mut notes: Vec<RingNote> = Vec::new();
    for (line, note, x) in screen {
        let u = (x / lane_width + 4.0).clamp(0.0, 8.0);
        let placement = match note.kind {
            LineNoteKind::Flick => retain.flicks,
            LineNoteKind::Drag => retain.drags,
            _ => GesturePlacement::Convert,
        };
        let (target, key) = match placement {
            GesturePlacement::Convert => {
                placed.push(Placed { line, note, u });
                continue;
            }
            GesturePlacement::Key => {
                let id = ids.allocate()?;
                let key = key_of(lane_of(u));
                notes.push(RingNote {
                    id,
                    beat: note.beat,
                    kind: RingNoteKind::Tap {
                        key,
                        style: TapStyle::Ring,
                    },
                    modifiers: NoteModifiers::default(),
                    extensions: Extensions::new(),
                });
                groups.add(line, Code::GestureKey, note.id, &[id]);
                (id, Some(key))
            }
            GesturePlacement::Line => {
                report.summary.exact += 1;
                (note.id, None)
            }
        };
        gestures.push(KeptGesture {
            source: note.id,
            target,
            line,
            kind: note.kind,
            key,
        });
        report.origins.push(Origin {
            chart: chart_id.to_owned(),
            note: target,
            source: note.id,
        });
    }

    let mut busy = Busy::default();
    for item in items_of(&placed, options) {
        let first = &placed[item.sources[0]];
        let start = item.beat;
        let end = item.end();
        let wanted = lane_of(item.u);
        let mut produced = Vec::new();
        let mut moved = false;
        match &item.shape {
            Shape::Tap(_) | Shape::Hold(_) => {
                if item.soft && busy.covers(wanted, start, end) {
                    for &source in &item.sources {
                        groups.add(placed[source].line, Code::Covered, placed[source].note.id, &[]);
                    }
                    continue;
                }
                let Some(lane) = busy.claim(item.u, start, end) else {
                    for &source in &item.sources {
                        groups.add(placed[source].line, Code::NoFreeKey, placed[source].note.id, &[]);
                    }
                    continue;
                };
                moved = lane != wanted;
                let id = ids.allocate()?;
                let key = key_of(lane);
                let kind = match item.shape {
                    Shape::Hold(length) => RingNoteKind::Hold {
                        key,
                        duration: Span::Beats(length),
                    },
                    Shape::Tap(style) => RingNoteKind::Tap { key, style },
                    Shape::Slide { .. } => unreachable!("handled below"),
                };
                notes.push(RingNote {
                    id,
                    beat: start,
                    kind,
                    modifiers: item.modifiers,
                    extensions: Extensions::new(),
                });
                produced.push(id);
            }
            Shape::Slide { legs, has_head } => {
                let mut legs = legs.clone();
                let mut star = false;
                if *has_head && let Some(lane) = busy.claim(f64::from(legs[0].lane) + 0.5, start, start) {
                    moved = lane != legs[0].lane;
                    if moved {
                        legs[0].lane = lane;
                        legs = tidy(&legs);
                    }
                    star = true;
                }
                if legs.len() < 2 {
                    // With its star moved to a free key the path no longer goes anywhere: keep the star alone.
                    let id = ids.allocate()?;
                    notes.push(RingNote {
                        id,
                        beat: start,
                        kind: RingNoteKind::Tap {
                            key: key_of(legs[0].lane),
                            style: TapStyle::Star,
                        },
                        modifiers: NoteModifiers::default(),
                        extensions: Extensions::new(),
                    });
                    produced.push(id);
                }
                // A path that turns round becomes one slide per stretch, each with its own length. The first
                // keeps the star; the others have none and are written the usual wait before they move.
                for (index, pair) in legs.windows(2).enumerate() {
                    let id = ids.allocate()?;
                    let (beat, head) = if index == 0 && star {
                        (start, SlideHead::Star)
                    } else {
                        let shown = pair[0]
                            .beat
                            .checked_sub(DEFAULT_WAIT)
                            .ok()
                            .filter(|beat| !beat.is_negative())
                            .unwrap_or(Rational::ZERO)
                            .min(pair[0].beat);
                        (shown, SlideHead::Hidden { fade_in: true })
                    };
                    notes.push(slide_note(id, beat, pair[0], pair[1], head));
                    produced.push(id);
                }
            }
        }

        report.origins.extend(produced.iter().map(|&id| Origin {
            chart: chart_id.to_owned(),
            note: id,
            source: first.note.id,
        }));
        for &source in &item.sources[1..] {
            report.merged.extend(produced.iter().map(|&id| Origin {
                chart: chart_id.to_owned(),
                note: id,
                source: placed[source].note.id,
            }));
        }
        let mut exact = item.code.is_none() && !moved;
        if let Some(code) = item.code {
            for &source in &item.sources {
                let produced: &[ObjectId] = if source == item.sources[0] { &produced } else { &[] };
                groups.add(placed[source].line, code, placed[source].note.id, produced);
            }
        }
        if moved {
            groups.add(first.line, Code::KeyTaken, first.note.id, &produced);
        }
        if matches!(item.shape, Shape::Tap(_) | Shape::Hold(_))
            && item.code.is_none()
            && (first.u - (f64::from(wanted) + 0.5)).abs() > 1e-6
        {
            exact = false;
            groups.add(first.line, Code::Position, first.note.id, &produced);
        }
        for &source in &item.sources {
            if !looks_default(placed[source].note) {
                groups.add(placed[source].line, Code::Looks, placed[source].note.id, &produced);
            }
        }
        if exact {
            report.summary.exact += 1;
        }
    }

    let lane_span = lane_width * 8.0;
    for ((line, code), group) in groups.groups {
        let Some(first) = group.first else { continue };
        let (kind, message) = code.message(group.count, &names[line], options, lane_span);
        report.push(
            ReportEntry::new(kind, code.as_str(), message, object(chart_id, first)).produced(group.produced),
            strategy,
        )?;
    }

    notes.sort_by_key(|note| note.beat);
    report.summary.target_objects = notes.len() + gestures.iter().filter(|action| action.key.is_none()).count();
    let speed_changes = note_speeds(&mut report, strategy, chart_id, lines, &names)?;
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
    Ok(RingPreview {
        field: RingPlayfield { notes, speed_changes },
        report,
        gestures,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn beat(value: i64) -> Rational {
        Rational::from(value)
    }

    fn lanes(legs: &[Leg]) -> Vec<u8> {
        legs.iter().map(|leg| leg.lane).collect()
    }

    #[test]
    fn paths_turn_round_once_they_come_back_half_a_lane() {
        let there_and_back = [(beat(0), 0.5), (beat(1), 3.5), (beat(2), 3.3), (beat(3), 1.5)];
        assert_eq!(lanes(&legs_of(&there_and_back)), [0, 3, 1]);
        let wobble = [(beat(0), 0.5), (beat(1), 3.5), (beat(2), 3.2), (beat(3), 3.6)];
        assert_eq!(lanes(&legs_of(&wobble)), [0, 3]);
        let still = [(beat(0), 2.4), (beat(1), 2.6), (beat(2), 2.5)];
        assert_eq!(lanes(&legs_of(&still)), [2]);
    }

    #[test]
    fn a_short_crossing_stays_in_its_lane() {
        // 2.9 to 3.1 crosses into lane 3 but moves less than half a lane.
        assert_eq!(lanes(&legs_of(&[(beat(0), 2.9), (beat(1), 3.1)])), [2]);
    }

    #[test]
    fn a_reversed_hold_becomes_a_hold_of_no_length() {
        let note = LineNote {
            tint: None,
            hit_effect_tint: None,
            id: ObjectId(1),
            kind: LineNoteKind::Hold,
            beat: beat(4),
            end_beat: beat(2),
            position_x: 0.0,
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
        };
        let placed = [Placed {
            line: 0,
            note: &note,
            u: 4.5,
        }];
        let items = items_of(&placed, &Options::default());
        assert!(matches!(items[0].shape, Shape::Hold(length) if length == Rational::ZERO));
        assert_eq!(items[0].end(), beat(4));
    }

    #[test]
    fn taken_keys_give_way_to_the_nearest_free_one() {
        let mut busy = Busy::default();
        assert_eq!(busy.claim(4.5, beat(0), beat(2)), Some(4));
        assert_eq!(busy.claim(4.2, beat(1), beat(1)), Some(3));
        assert_eq!(busy.claim(4.8, beat(1), beat(1)), Some(5));
        assert!(busy.covers(4, beat(1), beat(2)));
        assert!(!busy.covers(4, beat(1), beat(3)));
        assert_eq!(busy.claim(4.5, beat(3), beat(3)), Some(4));
    }

    #[test]
    fn key_lookups_match_a_scan_of_every_span() {
        // Spans claimed out of order, so the sorted insertion and both binary searches are exercised.
        let mut busy = Busy::default();
        let mut state = 7_u32;
        let mut next = |limit: u32| {
            state = state.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            i64::from((state >> 16) % limit)
        };
        for _ in 0..400 {
            let start = next(200);
            let end = start + next(6);
            let lane = u8::try_from(next(8)).unwrap();
            let (start, end) = (beat(start), beat(end));
            let spans = busy.spans[usize::from(lane)].clone();
            let free = spans.iter().all(|&(from, to)| to < start || end < from);
            let covered = spans.iter().any(|&(from, to)| from <= start && end <= to);
            assert_eq!(busy.is_free(lane, start, end), free);
            assert_eq!(busy.covers(lane, start, end), covered);
            if free {
                assert_eq!(busy.claim(f64::from(lane) + 0.5, start, end), Some(lane));
            }
        }
        for spans in &busy.spans {
            assert!(spans.windows(2).all(|pair| pair[0].1 < pair[1].0));
        }
    }
}
