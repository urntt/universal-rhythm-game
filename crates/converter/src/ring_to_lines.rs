//! Ring playfield to judgment line playfield (for example Simai to RPE).
//!
//! The layout follows the falling mode of [mai-falling-mode](https://github.com/urntt/mai-falling-mode) and the
//! parameters that the earlier [universal-rhythm-chart](https://github.com/urntt/universal-rhythm-chart) project
//! tuned over six rounds of play in Phira: one static horizontal line with eight lanes, key `n` in lane `n` from the
//! left, touch notes hovering above the lane with their area number, and slides drawn as drags along the judgment
//! areas they pass.

mod drags;
mod preview;

pub use preview::{LanePoint, LaneTrack, LineFirework, LinePreview, SlideTarget, preview_lines};

use std::collections::{HashMap, HashSet};

use urg_core::{Location, Rational, TempoMap};
use urg_urc::animation::Poser;
use urg_urc::geometry::{self, Path, SlideTiming};
use urg_urc::line::{
    Easing, Event, EventLayer, EventValue, ExtendedEvents, JudgeLine, LineNote, LineNoteKind, LinePlayfield, LineSide,
};
use urg_urc::noise::NoiseArea;
use urg_urc::ring::{
    Key, RingNoteKind, RingPlayfield, SlideHead, SlideSegment, SlideShape, SlideTrack, SpeedTarget, TapStyle,
    TouchArea, TouchGroup,
};
use urg_urc::{Chart, Extensions, IdAllocator, ObjectId};

use crate::presentation::{self, Burst, Star, Touch};
use crate::{
    BreakLayout, ChangeKind, ConversionError, FireworkLayout, MINE_TINT, MineLayout, Options, Origin, Report,
    ReportEntry, SlideFlickLayout, SlidePoints, StarLayout, Strategy, TouchLayout, object,
};

/// The distance between neighboring lanes, in canvas units. Eight lanes span 1080 of the canvas's 1350.
pub const LANE_SPACING: f64 = 135.0;
/// The height of the judgment line, in canvas units from the center.
pub const LINE_Y: f64 = -300.0;
/// The top edge of the canvas, in canvas units from the center.
pub(crate) const CANVAS_TOP: f64 = 450.0;
/// The line's speed value, in RPE speed units.
pub(crate) const BASE_SPEED: f64 = 10.0;
/// The width of a note of size 1 in Phira: `NOTE_WIDTH_RATIO_BASE` (0.13175) of the canvas width.
pub(crate) const PHIRA_NOTE_WIDTH: f64 = 0.131_75 * 1350.0;
/// The note size that fills 95% of a lane, so that neighboring lanes do not overlap (about 0.72).
pub const NOTE_SIZE: f64 = 0.95 * LANE_SPACING / PHIRA_NOTE_WIDTH;
/// How far Phira judges a touch from a note with `judge_area` 1, along the line, in canvas units on each side.
const PHIRA_JUDGE_REACH: f64 = 159.5;
/// How long before and after its time, and after the end of a mine Hold, a mine on a key covers its spot (D830):
/// MajdataPlay's 3 frames at 60 frames a second, the window in which a press sets off a Tap or Hold mine.
const KEY_MINE_WINDOW: f64 = 3.0 / 60.0;
/// How long before its time a Touch mine covers its spot (D830): MajdataPlay's 9 early frames for a Touch. A Touch
/// mine is not set off after its time, and a Touch Hold mine is set off until its end.
const TOUCH_MINE_EARLY: f64 = 9.0 / 60.0;
/// How long after its time or end a Touch mine still covers its spot: one frame, since an area stops blocking at
/// the start of its disable time and the mine's own time has to be covered (D830).
const TOUCH_MINE_LATE: f64 = 1.0 / 60.0;
/// How long a mine's noise area shows before it blocks: half a second fading in and half a second of the warning
/// that Phigros shows before an area turns on (D830).
const MINE_NOISE_LEAD: f64 = 1.0;
/// The grid that the times of generated drags are rounded to, in steps per beat.
const DRAG_TIME_STEPS: i128 = 1920;
/// How far above the line a break's marker sits, per unit of note size.
const BREAK_MARKER_OFFSET: f64 = 21.0;

/// Returns the `judge_area` that judges `lanes` lanes in total, centered on the note.
pub fn judge_area(lanes: f64) -> f64 {
    lanes * LANE_SPACING / 2.0 / PHIRA_JUDGE_REACH
}

/// Returns the lane position of lane `number` (1 to 8, left to right).
fn lane_number_x(number: u8) -> f64 {
    (f64::from(number) - 4.5) * LANE_SPACING
}

/// Returns the lane position of a key.
pub fn lane_x(key: Key) -> f64 {
    lane_number_x(key.number())
}

/// Returns the lane of a touch area: the lane with the same number, and the middle of the line for C.
pub fn area_x(area: TouchArea) -> f64 {
    if area.group() == TouchGroup::C {
        0.0
    } else {
        lane_number_x(area.index())
    }
}

/// Returns how far above the line a touch note hovers. From low to high: A, D, E, B, C, as in falling mode.
pub fn hover_height(area: TouchArea) -> f64 {
    let share = match area.group() {
        TouchGroup::A => 0.12,
        TouchGroup::D => 0.20,
        TouchGroup::E => 0.28,
        TouchGroup::B => 0.36,
        TouchGroup::C => 0.45,
    };
    (CANVAS_TOP - LINE_Y) * share
}

fn constant(start: Rational, end: Rational, value: f64) -> Event {
    Event {
        start,
        end,
        from: EventValue::Number(value),
        to: EventValue::Number(value),
        easing: Easing::LINEAR,
        extensions: Extensions::new(),
    }
}

fn line_note(id: ObjectId, kind: LineNoteKind, beat: Rational, end_beat: Rational, x: f64) -> LineNote {
    LineNote {
        tint: None,
        hit_effect_tint: None,
        id,
        kind,
        beat,
        end_beat,
        position_x: x,
        side: LineSide::Above,
        is_fake: false,
        speed: 1.0,
        size: NOTE_SIZE,
        judge_area: judge_area(2.0),
        y_offset: 0.0,
        visible_time: 999_999.0,
        alpha: 255.0,
        hitsound: None,
        extensions: Extensions::new(),
    }
}

/// Returns the paths of a track. A fan (Simai `w`) has three: straight lines to its end and the keys on either side.
fn track_paths(
    start: Key,
    head: Rational,
    track: &SlideTrack,
    tempo: &TempoMap,
) -> Result<Vec<(Path, SlideTiming)>, urg_core::TempoError> {
    let segments = &track.segments;
    let prepare = |line: &[SlideSegment]| {
        let timing = SlideTiming::new(start, line, track, head, tempo)?;
        Ok((geometry::slide_path(start, line), timing))
    };
    if !segments.iter().any(|segment| segment.shape == SlideShape::Fan) {
        return Ok(vec![prepare(segments)?]);
    }
    [-1, 0, 1]
        .into_iter()
        .map(|steps| {
            let spread: Vec<SlideSegment> = segments
                .iter()
                .map(|segment| match segment.shape {
                    SlideShape::Fan => SlideSegment {
                        shape: SlideShape::Straight,
                        end: segment.end.rotate(steps),
                        via: None,
                    },
                    _ => segment.clone(),
                })
                .collect();
            prepare(&spread)
        })
        .collect()
}

struct Context<'a> {
    chart: &'a Chart,
    tempo: &'a TempoMap,
    ids: IdAllocator,
    notes: Vec<LineNote>,
    report: Report,
    strategy: Strategy,
    stars: Vec<Star>,
    touches: Vec<Touch>,
    bursts: Vec<Burst>,
}

impl Context<'_> {
    fn overflow(&self) -> ConversionError {
        ConversionError::Overflow {
            chart: self.chart.id.clone(),
        }
    }

    fn add(
        &mut self,
        kind: LineNoteKind,
        beat: Rational,
        end_beat: Rational,
        x: f64,
    ) -> Result<ObjectId, ConversionError> {
        let id = self.ids.allocate()?;
        self.notes.push(line_note(id, kind, beat, end_beat, x));
        Ok(id)
    }

    /// Turns the tap `id`, on the judgment line or on a star's line, into a flick. Returns whether it found the tap.
    fn flick(&mut self, id: ObjectId) -> bool {
        self.flick_kind(id, LineNoteKind::Tap)
    }

    /// Turns the note `id` of kind `kind`, on the judgment line or on a star's line, into a flick. Returns whether it
    /// found the note.
    fn flick_kind(&mut self, id: ObjectId, kind: LineNoteKind) -> bool {
        // Both lists are append-only in allocator order until conversion finishes. They can have
        // holes (detached touches, or stars on their own lines), so look up IDs before sorting by beat.
        let note = if let Ok(i) = self.notes.binary_search_by_key(&id, |note| note.id) {
            &mut self.notes[i]
        } else if let Ok(i) = self.stars.binary_search_by_key(&id, |star| star.note.id) {
            &mut self.stars[i].note
        } else {
            return false;
        };
        if note.kind != kind {
            return false;
        }
        note.kind = LineNoteKind::Flick;
        true
    }

    /// Makes a note for a helper line, outside the notes of the judgment line.
    fn detached(
        &mut self,
        kind: LineNoteKind,
        beat: Rational,
        end_beat: Rational,
    ) -> Result<LineNote, ConversionError> {
        Ok(line_note(self.ids.allocate()?, kind, beat, end_beat, 0.0))
    }

    /// Puts a star on a spinning line of its own, at lane position `x`.
    fn spin(
        &mut self,
        beat: Rational,
        x: f64,
        note: LineNote,
        source: Location,
        produced: &[ObjectId],
    ) -> Result<(), ConversionError> {
        self.stars.push(Star { beat, x, note });
        self.entry(
            ReportEntry::new(
                ChangeKind::Cosmetic,
                "convert.star_spin",
                "a star became a tap that spins as it falls on a line of its own, level again before it can be judged",
                source,
            )
            .produced(produced.to_vec()),
        )
    }

    fn entry(&mut self, entry: ReportEntry) -> Result<(), ConversionError> {
        self.report.push(entry, self.strategy)
    }

    fn track_times(
        &self,
        beat: Rational,
        track: &SlideTrack,
    ) -> Result<(Rational, Rational, Rational), ConversionError> {
        let hit = self.tempo.seconds_at(beat).map_err(|_| self.overflow())?;
        let (wait, length) = track.seconds(beat, self.tempo).map_err(|_| self.overflow())?;
        let begin = hit.checked_add(wait).map_err(|_| self.overflow())?;
        let finish = begin.checked_add(length).map_err(|_| self.overflow())?;
        Ok((begin, finish, length))
    }

    /// Adds one track's drags and returns their IDs and whether the track needed thinning.
    /// The first area is reached when the slide starts moving, the last when it ends, and the others when the
    /// star is halfway through them. Short steps keep even the sweep across lanes 8 and 1 continuous.
    fn slide_drags(
        &mut self,
        start_key: Key,
        beat: Rational,
        track: &SlideTrack,
        head: Option<(Rational, f64)>,
    ) -> Result<(Vec<ObjectId>, bool), ConversionError> {
        let tempo = self.tempo;
        let (begin, finish, length) = self.track_times(beat, track)?;
        let first_beat = tempo.beat_at(begin).map_err(|_| self.overflow())?;
        let last_beat = tempo.beat_at(finish).map_err(|_| self.overflow())?;
        let beat_of = |fraction: f64| -> Result<Rational, ConversionError> {
            if fraction <= 0.0 {
                return Ok(first_beat);
            }
            if fraction >= 1.0 {
                return Ok(last_beat);
            }
            let millionths = (fraction * 1e6).round() as i128;
            Rational::new(millionths, 1_000_000)
                .and_then(|fraction| length.checked_mul(fraction))
                .and_then(|offset| begin.checked_add(offset))
                .ok()
                .and_then(|seconds| tempo.beat_at(seconds).ok())
                .and_then(|beat| beat.round_to(DRAG_TIME_STEPS).ok())
                // A track can be shorter than one grid interval and need not start on the grid.
                .map(|beat| beat.max(first_beat).min(last_beat))
                .ok_or_else(|| self.overflow())
        };

        let paths = track_paths(start_key, beat, track, tempo).map_err(|_| self.overflow())?;
        let mut changes = Vec::new();
        let tempos = tempo.changes();
        let start = tempos.partition_point(|change| change.beat <= first_beat);
        for pair in tempos[start.saturating_sub(1)..].windows(2) {
            let change = pair[1];
            if change.beat >= last_beat {
                break;
            }
            if pair[0].bpm == change.bpm {
                continue;
            }
            let elapsed = tempo
                .seconds_at(change.beat)
                .and_then(|at| Ok(at.checked_sub(begin)?))
                .map_err(|_| self.overflow())?;
            changes.push(drags::TempoCut {
                fraction: elapsed.to_f64() / length.to_f64(),
                beat: change.beat.to_f64(),
            });
        }
        let drags::Samples { mut points, thinned } = drags::sample(start_key, &paths, &changes, beat_of)?;
        if let Some(head) = head {
            points.retain(|point| !(point.beat == head.0 && (point.x - head.1).abs() < 1e-6));
        }
        let ids = points
            .into_iter()
            .map(|point| {
                let id = self.add(LineNoteKind::Drag, point.beat, point.beat, point.x)?;
                if let Some(note) = self.notes.last_mut() {
                    note.judge_area = judge_area(5.0);
                }
                Ok(id)
            })
            .collect::<Result<_, ConversionError>>()?;
        Ok((ids, thinned))
    }
}

/// Converts a ring playfield to judgment lines: one static line with every note, and with
/// [`Options::touches`], [`Options::stars`] and [`Options::fireworks`] the helper lines of the chosen effects. Also
/// returns the noise areas that stand for the mines when [`Options::mines`] is [`MineLayout::Block`] (D830).
///
/// # Errors
///
/// Returns an error for inexact strict conversions, unrepresentable times or exhausted object IDs.
pub fn ring_to_lines(
    chart: &Chart,
    ring: &RingPlayfield,
    options: &Options,
) -> Result<(LinePlayfield, Report, Vec<NoiseArea>), ConversionError> {
    let preview = prepare_lines(chart, ring, options, None, false)?;
    Ok((preview.field, preview.report, preview.areas))
}

#[allow(clippy::too_many_lines)]
fn prepare_lines(
    chart: &Chart,
    ring: &RingPlayfield,
    options: &Options,
    preview: Option<SlideTarget>,
    is_preview: bool,
) -> Result<LinePreview, ConversionError> {
    let mut paths = Vec::new();
    let mut fireworks = Vec::new();
    let last_source = ring.notes.iter().map(|note| note.id).max();
    let mut ids = IdAllocator::after(last_source.max(chart.max_object_id()));
    let line_id = ids.allocate()?;
    let mut context = Context {
        chart,
        tempo: &chart.timing.tempo,
        ids,
        notes: Vec::new(),
        report: Report::default(),
        strategy: options.strategy,
        stars: Vec::new(),
        touches: Vec::new(),
        bursts: Vec::new(),
    };
    context.report.summary.source_objects = ring.notes.len();
    let chart_id = chart.id.as_str();
    let mut mines = Vec::new();
    let mut occupancy = (is_preview && options.touches == TouchLayout::Line).then(|| preview::TouchLanes::new(ring));

    for note in &ring.notes {
        let source = object(chart_id, note.id);
        let mut exact = true;
        let mut produced = Vec::new();
        // The head tap or the last drags of a slide that `Options::slide_flicks` turns into flicks.
        let mut slide_flicks = Vec::new();
        if note.modifiers.is_mine && options.mines == MineLayout::Drop {
            context.entry(ReportEntry::new(
                ChangeKind::Lost,
                "convert.mine_dropped",
                "mines have no judgment line equivalent; the note was dropped",
                source,
            ))?;
            continue;
        }
        if note.modifiers.is_mine {
            // Made like any note, then turned into gray fakes once every note it becomes exists (D828), or
            // replaced by noise areas where they are judged (D830).
            mines.push(note.id);
            exact = false;
        }
        match &note.kind {
            RingNoteKind::Tap { key, style } if *style != TapStyle::Ring && options.stars == StarLayout::Spin => {
                let star = context.detached(LineNoteKind::Tap, note.beat, note.beat)?;
                produced.push(star.id);
                context.spin(note.beat, lane_x(*key), star, source.clone(), &produced)?;
            }
            RingNoteKind::Tap { key, style } => {
                produced.push(context.add(LineNoteKind::Tap, note.beat, note.beat, lane_x(*key))?);
                if *style != TapStyle::Ring {
                    context.entry(
                        ReportEntry::new(
                            ChangeKind::Cosmetic,
                            "convert.star_tap",
                            "a star-shaped tap became a plain tap",
                            source.clone(),
                        )
                        .produced(produced.clone()),
                    )?;
                }
            }
            RingNoteKind::Hold { key, duration } => {
                let end = duration
                    .end_beat(note.beat, context.tempo)
                    .map_err(|_| context.overflow())?;
                produced.push(context.add(LineNoteKind::Hold, note.beat, end.max(note.beat), lane_x(*key))?);
            }
            RingNoteKind::Touch { area, .. } | RingNoteKind::TouchHold { area, .. } => {
                let x = area_x(*area);
                let touch_lanes = if area.group() == TouchGroup::C { 4.0 } else { 3.0 };
                let is_hold = matches!(note.kind, RingNoteKind::TouchHold { .. });
                let end = match &note.kind {
                    RingNoteKind::TouchHold { duration, .. } => duration
                        .end_beat(note.beat, context.tempo)
                        .map_err(|_| context.overflow())?
                        .max(note.beat),
                    _ => note.beat,
                };
                let height = match options.touches {
                    TouchLayout::Line => 0.0,
                    TouchLayout::Hover | TouchLayout::Converge => hover_height(*area),
                };
                let marked = matches!(
                    note.kind,
                    RingNoteKind::Touch { firework: true, .. } | RingNoteKind::TouchHold { firework: true, .. }
                );
                if !note.modifiers.is_mine
                    && let Some(lanes) = &mut occupancy
                    && !lanes.reserve(note.beat, *area)
                {
                    context.entry(ReportEntry::new(
                        ChangeKind::Lost,
                        "convert.touch_lane_occupied",
                        format!("a simultaneous press already occupies the lane of area {area}"),
                        source,
                    ))?;
                    if marked {
                        fireworks.push(LineFirework {
                            target: note.id,
                            beat: end,
                            x,
                            y: LINE_Y,
                        });
                    }
                    continue;
                }
                let (code, message) = match options.touches {
                    TouchLayout::Hover => {
                        let kind = if is_hold {
                            LineNoteKind::Hold
                        } else {
                            LineNoteKind::Drag
                        };
                        produced.push(context.add(kind, note.beat, end, x)?);
                        if let Some(added) = context.notes.last_mut() {
                            added.y_offset = height;
                            added.judge_area = judge_area(touch_lanes);
                        }
                        let what = if is_hold {
                            "touch hold became a hold"
                        } else {
                            "touch became a drag"
                        };
                        (
                            "convert.touch_to_line_note",
                            format!("a {what} hovering above the lane of area {area}"),
                        )
                    }
                    TouchLayout::Line => {
                        let kind = if is_hold { LineNoteKind::Hold } else { LineNoteKind::Tap };
                        produced.push(context.add(kind, note.beat, end, x)?);
                        let what = if is_hold {
                            "touch hold became a hold"
                        } else {
                            "touch became a tap"
                        };
                        (
                            "convert.touch_to_line_note",
                            format!("a {what} on the line, in the lane of area {area}"),
                        )
                    }
                    TouchLayout::Converge => {
                        let kind = if is_hold {
                            LineNoteKind::Hold
                        } else {
                            LineNoteKind::Drag
                        };
                        let mut judged = context.detached(kind, note.beat, end)?;
                        judged.judge_area = judge_area(touch_lanes);
                        let mut make_fake = || -> Result<LineNote, ConversionError> {
                            let mut fake = context.detached(LineNoteKind::Drag, note.beat, note.beat)?;
                            fake.is_fake = true;
                            Ok(fake)
                        };
                        let fakes = [make_fake()?, make_fake()?, make_fake()?];
                        produced.push(judged.id);
                        produced.extend(fakes.iter().map(|fake| fake.id));
                        context.touches.push(Touch {
                            beat: note.beat,
                            end_beat: end,
                            x,
                            height,
                            judged,
                            fakes,
                        });
                        let what = if is_hold {
                            "a touch hold became a hold"
                        } else {
                            "a touch became a drag"
                        };
                        (
                            "convert.touch_converge",
                            format!(
                                "{what} on one side of a square around the position of area {area}, with three fake \
                                 drags closing in on the other sides"
                            ),
                        )
                    }
                };
                if marked {
                    let y = LINE_Y + height;
                    if is_preview && !note.modifiers.is_mine {
                        if let Some(&target) = produced.first() {
                            fireworks.push(LineFirework {
                                target,
                                beat: end,
                                x,
                                y,
                            });
                        }
                    } else if !is_preview && options.fireworks == FireworkLayout::Lines {
                        context.bursts.push(Burst { beat: end, x, y });
                    }
                }
                exact = false;
                context.entry(
                    ReportEntry::new(ChangeKind::Approximated, code, message, source.clone())
                        .produced(produced.clone()),
                )?;
            }
            RingNoteKind::Slide { key, head, tracks } => {
                let hidden = matches!(head, SlideHead::Hidden { .. });
                let head_point = (!hidden).then(|| (note.beat, lane_x(*key)));
                if let Some((beat, x)) = head_point {
                    if *head == SlideHead::Star && options.stars == StarLayout::Spin {
                        let star = context.detached(LineNoteKind::Tap, beat, beat)?;
                        produced.push(star.id);
                        context.spin(beat, x, star, source.clone(), &produced)?;
                    } else {
                        produced.push(context.add(LineNoteKind::Tap, beat, beat, x)?);
                    }
                    if options.slide_flicks == SlideFlickLayout::Head {
                        slide_flicks.extend(produced.first().map(|&id| (id, LineNoteKind::Tap)));
                    }
                }
                let preview = preview.filter(|_| !note.modifiers.is_mine);
                let head_id = produced.first().copied();
                for (index, track) in tracks.iter().enumerate() {
                    if let Some(mode) = preview {
                        let path = context.track_preview(note, *key, head_id, index, track, mode)?;
                        produced.push(path.target);
                        paths.push(path);
                        continue;
                    }
                    let (drags, thinned) = context.slide_drags(*key, note.beat, track, head_point)?;
                    if thinned {
                        context.entry(
                            ReportEntry::new(
                                ChangeKind::Approximated,
                                "convert.slide_thinned",
                                format!(
                                    "slide track {} was sampled more sparsely to fit the limit of {} drags",
                                    index + 1,
                                    drags::MAX_DRAGS_PER_TRACK,
                                ),
                                source.clone(),
                            )
                            .produced(drags.clone()),
                        )?;
                    }
                    context.report.slide_points.push(SlidePoints {
                        chart: chart_id.to_owned(),
                        source: note.id,
                        track: index,
                        points: drags.clone(),
                    });
                    if options.slide_flicks == SlideFlickLayout::End {
                        slide_flicks.extend(drags.last().map(|&id| (id, LineNoteKind::Drag)));
                    }
                    produced.extend(drags);
                    if track.modifiers.is_break || track.modifiers.is_ex {
                        context.entry(ReportEntry::new(
                            ChangeKind::Lost,
                            "convert.break_lost",
                            "a break or EX slide path became plain drags",
                            source.clone(),
                        ))?;
                    }
                }
                exact = false;
                let (code, detail) = match preview {
                    Some(SlideTarget::Track) => {
                        ("convert.slide_path", "each slide track settles once at its end".into())
                    }
                    Some(SlideTarget::StartFlick) => {
                        ("convert.path_start", "one flick as each track starts moving".into())
                    }
                    Some(SlideTarget::EndFlick) => ("convert.path_end", "one flick at the end of each track".into()),
                    None => (
                        "convert.slide_to_drags",
                        format!(
                            "a slide with {} track(s) became {} note(s): {}drags through its judgment areas",
                            tracks.len(),
                            produced.len(),
                            if hidden { "" } else { "a tap for the head and " }
                        ),
                    ),
                };
                context.entry(
                    ReportEntry::new(ChangeKind::Approximated, code, detail, source.clone()).produced(produced.clone()),
                )?;
            }
            RingNoteKind::Raw { format, text } => {
                context.entry(ReportEntry::new(
                    ChangeKind::Lost,
                    "convert.raw_dropped",
                    format!("unreadable {format} note `{text}` was dropped"),
                    source,
                ))?;
                continue;
            }
        }
        if note.modifiers.is_break || note.modifiers.is_ex {
            exact = false;
            // A break tap or star head gets a fake drag just above it, so that it still stands out. The marker is
            // never judged, so the note counts once, as before.
            let marked = note.modifiers.is_break
                && matches!(note.kind, RingNoteKind::Tap { .. } | RingNoteKind::Slide { .. })
                && !matches!(
                    note.kind,
                    RingNoteKind::Slide {
                        head: SlideHead::Hidden { .. },
                        ..
                    }
                );
            // In the player a Touch sent to the line is a Tap before Break-to-Flick
            // is applied (MajdataPlay's lane mode). Export keeps the original mapping.
            let line_touch = is_preview
                && options.touches == TouchLayout::Line
                && note.modifiers.is_break
                && matches!(note.kind, RingNoteKind::Touch { .. });
            if (marked || line_touch)
                && (!is_preview || !note.modifiers.is_mine)
                && options.breaks == BreakLayout::Flick
                && context.flick(produced[0])
            {
                let what = match note.kind {
                    RingNoteKind::Slide { .. } => "the break head of a slide became a flick",
                    RingNoteKind::Touch { .. } => "a break touch on the judgment line became a flick",
                    _ => "a break tap became a flick",
                };
                context.entry(
                    ReportEntry::new(ChangeKind::Approximated, "convert.break_to_flick", what, source.clone())
                        .produced(produced.clone()),
                )?;
                if note.modifiers.is_ex {
                    context.entry(
                        ReportEntry::new(
                            ChangeKind::Lost,
                            "convert.break_lost",
                            "the EX flag has no judgment line equivalent",
                            source.clone(),
                        )
                        .produced(produced.clone()),
                    )?;
                }
            } else {
                let marker = match (&note.kind, marked) {
                    (RingNoteKind::Tap { key, .. } | RingNoteKind::Slide { key, .. }, true) => {
                        let id = context.add(LineNoteKind::Drag, note.beat, note.beat, lane_x(*key))?;
                        if let Some(added) = context.notes.last_mut() {
                            added.is_fake = true;
                            added.y_offset = BREAK_MARKER_OFFSET * NOTE_SIZE;
                        }
                        produced.push(id);
                        ", so a fake drag above it marks it instead"
                    }
                    _ => "",
                };
                let what = if note.modifiers.is_break { "break" } else { "EX" };
                context.entry(
                    ReportEntry::new(
                        ChangeKind::Lost,
                        "convert.break_lost",
                        format!("the {what} flag has no judgment line equivalent{marker}"),
                        source.clone(),
                    )
                    .produced(produced.clone()),
                )?;
            }
        }
        let flicked = slide_flicks
            .into_iter()
            .filter(|&(id, kind)| context.flick_kind(id, kind))
            .count();
        if flicked > 0 {
            exact = false;
            let what = match options.slide_flicks {
                SlideFlickLayout::Head => "the head of a slide became a flick".to_owned(),
                _ => format!("the end of {flicked} slide track(s) became a flick"),
            };
            context.entry(
                ReportEntry::new(ChangeKind::Approximated, "convert.slide_flick", what, source.clone())
                    .produced(produced.clone()),
            )?;
        }
        context.report.origins.extend(produced.iter().map(|&id| Origin {
            chart: chart_id.to_owned(),
            note: id,
            source: note.id,
        }));
        if !is_preview
            && matches!(
                note.kind,
                RingNoteKind::Touch { firework: true, .. } | RingNoteKind::TouchHold { firework: true, .. }
            )
        {
            let (code, message) = match options.fireworks {
                FireworkLayout::None => ("convert.firework_lost", "the firework effect was dropped"),
                FireworkLayout::Lines => (
                    "convert.firework_lines",
                    "the firework effect became six rainbow lines that flash through the touch, whether or not it is \
                     hit",
                ),
            };
            context.entry(ReportEntry::new(ChangeKind::Cosmetic, code, message, source).produced(produced))?;
        }
        if exact {
            context.report.summary.exact += 1;
        }
    }

    // The line itself: static, with the note speed following the ring's note speed changes.
    let one = Rational::ONE;
    let mut speed_points = vec![(Rational::ZERO, 1.0)];
    for (index, change) in ring.speed_changes.iter().enumerate() {
        match change.target {
            SpeedTarget::Notes => speed_points.push((change.beat, change.multiplier.to_f64())),
            SpeedTarget::Slides => context.entry(ReportEntry::new(
                ChangeKind::Lost,
                "convert.slide_speed_lost",
                format!("slide speed change {index} has no judgment line equivalent"),
                urg_core::Location::Path(format!("ring.speed_changes[{index}]")),
            ))?,
        }
    }
    speed_points.sort_by_key(|(beat, _)| *beat);
    speed_points.dedup_by(|later, earlier| {
        if later.0 == earlier.0 {
            earlier.1 = later.1;
            true
        } else {
            false
        }
    });
    let speed = speed_points
        .iter()
        .enumerate()
        .map(|(index, &(beat, multiplier))| {
            let end = speed_points
                .get(index + 1)
                .map_or_else(|| beat.checked_add(one).unwrap_or(beat), |next| next.0);
            constant(beat, end, BASE_SPEED * multiplier)
        })
        .collect();
    if ring
        .speed_changes
        .iter()
        .any(|change| change.target == SpeedTarget::Notes)
    {
        context.entry(ReportEntry::new(
            ChangeKind::Cosmetic,
            "convert.note_speed_mapped",
            "note speed changes became line speed events",
            urg_core::Location::Path("ring.speed_changes".into()),
        ))?;
    }

    // Every note a shown mine became, before the deferred notes are moved out of the context (D828).
    let mine_ids: HashSet<ObjectId> = mines.iter().copied().collect();
    let made: HashSet<ObjectId> = context
        .report
        .origins
        .iter()
        .filter(|origin| origin.chart == chart_id && mine_ids.contains(&origin.source))
        .map(|origin| origin.note)
        .collect();
    for &id in &mines {
        let produced: Vec<_> = context
            .report
            .origins
            .iter()
            .filter(|origin| origin.chart == chart_id && origin.source == id)
            .map(|origin| origin.note)
            .collect();
        let entry = if options.mines == MineLayout::Block {
            ReportEntry::new(
                ChangeKind::Approximated,
                "convert.mine_blocked",
                "mines have no judgment line equivalent; a noise area covers the spot where it is judged instead, \
                 which only some Phira builds read; touching it is not a miss, the finger just stops judging until \
                 it lifts",
                object(chart_id, id),
            )
        } else {
            ReportEntry::new(
                ChangeKind::Lost,
                "convert.mine_shown",
                "mines have no judgment line equivalent; the note is shown in gray and never judged",
                object(chart_id, id),
            )
            .produced(produced)
        };
        context.entry(entry)?;
    }
    let mut notes = context.notes;
    notes.sort_by_key(|note| note.beat);
    let overflow = ConversionError::Overflow {
        chart: chart.id.clone(),
    };
    let mut helpers = presentation::spin_lines(context.stars, context.tempo, chart.timing.offset)
        .and_then(|mut lines| {
            lines.extend(presentation::converge_lines(
                context.touches,
                context.tempo,
                chart.timing.offset,
            )?);
            lines.extend(presentation::burst_lines(context.bursts, context.tempo)?);
            Ok(lines)
        })
        .map_err(|_| overflow)?;
    for helper in &mut helpers {
        helper.id = context.ids.allocate()?;
        helper.notes.sort_by_key(|note| note.beat);
    }
    for note in notes
        .iter_mut()
        .chain(helpers.iter_mut().flat_map(|line| line.notes.iter_mut()))
        .filter(|note| options.mines == MineLayout::Fake && made.contains(&note.id))
    {
        note.is_fake = true;
        note.tint = Some(MINE_TINT);
    }
    context.report.summary.target_objects = notes.len() + helpers.iter().map(|line| line.notes.len()).sum::<usize>();
    let line = JudgeLine {
        attach_ui: None,
        id: line_id,
        name: "ring".into(),
        texture: None,
        parent: None,
        rotate_with_parent: false,
        offset_axes: Default::default(),
        z_order: 0,
        is_cover: true,
        bpm_factor: 1.0,
        layers: vec![EventLayer {
            move_x: vec![constant(Rational::ZERO, one, 0.0)],
            move_y: vec![constant(Rational::ZERO, one, LINE_Y)],
            rotate: vec![constant(Rational::ZERO, one, 0.0)],
            alpha: vec![constant(Rational::ZERO, one, 255.0)],
            speed,
        }],
        judge_layers: None,
        extended: ExtendedEvents::default(),
        controls: Default::default(),
        notes,
        extensions: Extensions::new(),
    };
    let mut field = LinePlayfield {
        lines: std::iter::once(line).chain(helpers).collect(),
        ..LinePlayfield::default()
    };
    let mut areas = Vec::new();
    if options.mines == MineLayout::Block && !made.is_empty() {
        areas = mine_areas(chart, ring, context.tempo, &field, &context.report.origins, &made)?;
        for line in &mut field.lines {
            line.notes.retain(|note| !made.contains(&note.id));
        }
        context.report.origins.retain(|origin| !made.contains(&origin.note));
        // What the mines' notes went through no longer applies: only the noise area entries stay.
        let summary = &mut context.report.summary;
        context.report.entries.retain(|entry| {
            let from_mine = matches!(
                &entry.diagnostic.location,
                Some(Location::Object { chart, object }) if chart == chart_id && mine_ids.contains(&ObjectId(*object))
            );
            let stays = !from_mine || entry.diagnostic.code == "convert.mine_blocked";
            if !stays {
                match entry.kind {
                    ChangeKind::Approximated => summary.approximated -= 1,
                    ChangeKind::Lost => summary.lost -= 1,
                    ChangeKind::Cosmetic => summary.cosmetic -= 1,
                }
            }
            stays
        });
        context.report.summary.target_objects = context.report.summary.target_objects.saturating_sub(made.len());
    }
    Ok(LinePreview {
        field,
        report: context.report,
        areas,
        tracks: paths,
        fireworks,
    })
}

/// The noise areas that stand for the mines (D830): one square, a lane wide, centered where each judged note made
/// from a mine is judged, blocking over the window in which MajdataPlay sets the mine off.
fn mine_areas(
    chart: &Chart,
    ring: &RingPlayfield,
    tempo: &TempoMap,
    field: &LinePlayfield,
    origins: &[Origin],
    made: &HashSet<ObjectId>,
) -> Result<Vec<NoiseArea>, ConversionError> {
    let overflow = || ConversionError::Overflow {
        chart: chart.id.clone(),
    };
    let sources: HashMap<ObjectId, ObjectId> = origins
        .iter()
        .filter(|origin| origin.chart == chart.id)
        .map(|origin| (origin.note, origin.source))
        .collect();
    let notes: HashMap<ObjectId, _> = ring.notes.iter().map(|note| (note.id, note)).collect();
    let poser = Poser::new(field);
    let seconds = |beat: Rational| -> Result<f64, ConversionError> {
        let at = tempo.seconds_at(beat).map_err(|_| overflow())?;
        Ok(chart.timing.offset.checked_add(at).map_err(|_| overflow())?.to_f64())
    };
    let mut areas = Vec::new();
    for (index, line) in field.lines.iter().enumerate() {
        for note in line
            .notes
            .iter()
            .filter(|note| made.contains(&note.id) && !note.is_fake)
        {
            let Some(mine) = sources.get(&note.id).and_then(|id| notes.get(id)) else {
                continue;
            };
            let touch = matches!(mine.kind, RingNoteKind::Touch { .. } | RingNoteKind::TouchHold { .. });
            let pose = poser.judge_pose(index, note.beat);
            let above = match note.side {
                LineSide::Above => note.y_offset,
                LineSide::Below => -note.y_offset,
            };
            let (x, y) = pose.point(note.position_x, above);
            let (start, end) = (seconds(note.beat)?, seconds(note.end_beat.max(note.beat))?);
            let (enable, disable) = if touch {
                (start - TOUCH_MINE_EARLY, end + TOUCH_MINE_LATE)
            } else {
                (start - KEY_MINE_WINDOW, end + KEY_MINE_WINDOW)
            };
            areas.push(NoiseArea {
                x,
                y,
                width: LANE_SPACING,
                height: LANE_SPACING,
                appear: enable - MINE_NOISE_LEAD,
                enable,
                disable,
                disappear: disable,
            });
        }
    }
    areas.sort_by(|a, b| a.enable.total_cmp(&b.enable));
    Ok(areas)
}
