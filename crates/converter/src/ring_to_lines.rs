//! Ring playfield to judgment line playfield (for example Simai to RPE).
//!
//! The ring is unrolled onto one static horizontal line. Each key gets a lane, numbered left to right, and points
//! between keys are placed by their angle around the ring, so a slide's drags start at its head's lane and move
//! the way the slide turns.

use urg_core::{Rational, TempoMap};
use urg_urc::geometry::{self, Point};
use urg_urc::line::{
    Easing, Event, EventLayer, EventValue, ExtendedEvents, JudgeLine, LineNote, LineNoteKind, LinePlayfield, LineSide,
};
use urg_urc::ring::{Key, RingNoteKind, RingPlayfield, SlideHead, SlideTrack, SpeedTarget, TapStyle};
use urg_urc::{Chart, Extensions, IdAllocator, ObjectId};

use crate::{ChangeKind, ConversionError, Report, ReportEntry, Strategy, object};

/// The distance between neighboring lanes, in canvas units.
pub const LANE_SPACING: f64 = 150.0;
/// The height of the judgment line, in canvas units from the center.
pub const LINE_Y: f64 = -250.0;
/// The line's speed value, in RPE speed units.
const BASE_SPEED: f64 = 10.0;
/// How many drags a slide gets per beat of movement.
const DRAGS_PER_BEAT: i128 = 4;
/// The most drags one slide track gets. Longer slides space their drags further apart.
const MAX_DRAGS_PER_TRACK: i128 = 64;

/// Returns the lane position of a key.
pub fn lane_x(key: Key) -> f64 {
    (f64::from(key.number()) - 4.5) * LANE_SPACING
}

/// Returns the lane position of any point on the ring, by its angle. Points near the center go to the middle.
fn point_x(point: Point) -> f64 {
    if point.x.hypot(point.y) < 0.25 {
        return 0.0;
    }
    let angle = point.x.atan2(point.y).to_degrees().rem_euclid(360.0);
    (angle / 45.0 + 0.5 - 4.5) * LANE_SPACING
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
        id,
        kind,
        beat,
        end_beat,
        position_x: x,
        side: LineSide::Above,
        is_fake: false,
        speed: 1.0,
        size: 1.0,
        y_offset: 0.0,
        visible_time: 999_999.0,
        alpha: 255.0,
        hitsound: None,
        extensions: Extensions::new(),
    }
}

struct Context<'a> {
    chart: &'a Chart,
    tempo: &'a TempoMap,
    ids: IdAllocator,
    notes: Vec<LineNote>,
    report: Report,
    strategy: Strategy,
}

impl Context<'_> {
    fn overflow(&self) -> ConversionError {
        ConversionError::Overflow {
            chart: self.chart.id.clone(),
        }
    }

    fn add(&mut self, kind: LineNoteKind, beat: Rational, end_beat: Rational, x: f64) -> ObjectId {
        let id = self.ids.allocate();
        self.notes.push(line_note(id, kind, beat, end_beat, x));
        id
    }

    fn entry(&mut self, entry: ReportEntry) -> Result<(), ConversionError> {
        self.report.push(entry, self.strategy)
    }

    fn drags(
        &mut self,
        start_key: Key,
        beat: Rational,
        track: &SlideTrack,
        from_zero: bool,
    ) -> Result<Vec<ObjectId>, ConversionError> {
        let tempo = self.tempo;
        let hit = tempo.seconds_at(beat).map_err(|_| self.overflow())?;
        let begin = hit
            .checked_add(track.wait.seconds_from(beat, tempo).map_err(|_| self.overflow())?)
            .map_err(|_| self.overflow())?;
        let length = track.duration.total_seconds(beat, tempo).map_err(|_| self.overflow())?;
        let finish = begin.checked_add(length).map_err(|_| self.overflow())?;
        let first_beat = tempo.beat_at(begin).map_err(|_| self.overflow())?;
        let last_beat = tempo.beat_at(finish).map_err(|_| self.overflow())?;
        let span = last_beat.checked_sub(first_beat).map_err(|_| self.overflow())?;
        let count = span
            .checked_mul(Rational::from_integer(DRAGS_PER_BEAT as i64))
            .map_err(|_| self.overflow())?
            .ceil()
            .clamp(1, MAX_DRAGS_PER_TRACK);
        let path = geometry::slide_path(start_key, &track.segments);
        let mut ids = Vec::new();
        for index in i128::from(!from_zero)..=count {
            let fraction = Rational::new(index, count).map_err(|_| self.overflow())?;
            let seconds = length
                .checked_mul(fraction)
                .and_then(|offset| begin.checked_add(offset))
                .map_err(|_| self.overflow())?;
            let drag_beat = tempo.beat_at(seconds).map_err(|_| self.overflow())?;
            let x = point_x(path.point_at(fraction.to_f64()));
            ids.push(self.add(LineNoteKind::Drag, drag_beat, drag_beat, x));
        }
        Ok(ids)
    }
}

/// Converts a ring playfield to a single judgment line.
///
/// # Errors
///
/// Returns an error when strict conversion meets inexact content, or when times are too large to convert.
#[allow(clippy::too_many_lines)]
pub fn ring_to_lines(
    chart: &Chart,
    ring: &RingPlayfield,
    strategy: Strategy,
) -> Result<(LinePlayfield, Report), ConversionError> {
    let last_source = ring.notes.iter().map(|note| note.id).max();
    let mut ids = IdAllocator::after(last_source.max(chart.max_object_id()));
    let line_id = ids.allocate();
    let mut context = Context {
        chart,
        tempo: &chart.timing.tempo,
        ids,
        notes: Vec::new(),
        report: Report::default(),
        strategy,
    };
    context.report.summary.source_objects = ring.notes.len();
    let chart_id = chart.id.as_str();

    for note in &ring.notes {
        let source = object(chart_id, note.id);
        let mut exact = true;
        let mut produced = Vec::new();
        if note.modifiers.is_mine {
            context.entry(ReportEntry::new(
                ChangeKind::Lost,
                "convert.mine_dropped",
                "mines have no judgment line equivalent; the note was dropped",
                source,
            ))?;
            continue;
        }
        match &note.kind {
            RingNoteKind::Tap { key, style } => {
                produced.push(context.add(LineNoteKind::Tap, note.beat, note.beat, lane_x(*key)));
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
                produced.push(context.add(LineNoteKind::Hold, note.beat, end.max(note.beat), lane_x(*key)));
            }
            RingNoteKind::Touch { area, .. } | RingNoteKind::TouchHold { area, .. } => {
                let x = point_x(geometry::touch_position(*area));
                let (kind, end, what) = match &note.kind {
                    RingNoteKind::TouchHold { duration, .. } => {
                        let end = duration
                            .end_beat(note.beat, context.tempo)
                            .map_err(|_| context.overflow())?;
                        (LineNoteKind::Hold, end.max(note.beat), "touch hold became a hold")
                    }
                    _ => (LineNoteKind::Tap, note.beat, "touch became a tap"),
                };
                produced.push(context.add(kind, note.beat, end, x));
                exact = false;
                context.entry(
                    ReportEntry::new(
                        ChangeKind::Approximated,
                        "convert.touch_to_line_note",
                        format!("a {what} at the lane nearest to area {area}"),
                        source.clone(),
                    )
                    .produced(produced.clone()),
                )?;
            }
            RingNoteKind::Slide { key, head, tracks } => {
                let hidden = matches!(head, SlideHead::Hidden { .. });
                if !hidden {
                    produced.push(context.add(LineNoteKind::Tap, note.beat, note.beat, lane_x(*key)));
                }
                let mut approximate_shape = false;
                for track in tracks {
                    approximate_shape |= geometry::slide_path(*key, &track.segments).approximate;
                    let drags = context.drags(*key, note.beat, track, hidden)?;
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
                let shape = if approximate_shape {
                    " (curved shapes were simplified)"
                } else {
                    ""
                };
                context.entry(
                    ReportEntry::new(
                        ChangeKind::Approximated,
                        "convert.slide_to_drags",
                        format!(
                            "a slide with {} track(s) became {} note(s): {}drags along its path{shape}",
                            tracks.len(),
                            produced.len(),
                            if hidden { "" } else { "a tap for the head and " }
                        ),
                        source.clone(),
                    )
                    .produced(produced.clone()),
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
            let what = if note.modifiers.is_break { "break" } else { "EX" };
            context.entry(
                ReportEntry::new(
                    ChangeKind::Lost,
                    "convert.break_lost",
                    format!("the {what} flag has no judgment line equivalent"),
                    source.clone(),
                )
                .produced(produced.clone()),
            )?;
        }
        if let RingNoteKind::Touch { firework: true, .. } | RingNoteKind::TouchHold { firework: true, .. } = note.kind {
            context.entry(
                ReportEntry::new(
                    ChangeKind::Cosmetic,
                    "convert.firework_lost",
                    "the firework effect was dropped",
                    source,
                )
                .produced(produced),
            )?;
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

    let mut notes = context.notes;
    notes.sort_by_key(|note| note.beat);
    context.report.summary.target_objects = notes.len();
    let line = JudgeLine {
        id: line_id,
        name: "ring".into(),
        texture: None,
        parent: None,
        rotate_with_parent: false,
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
        extended: ExtendedEvents::default(),
        notes,
        extensions: Extensions::new(),
    };
    Ok((
        LinePlayfield {
            lines: vec![line],
            ..LinePlayfield::default()
        },
        context.report,
    ))
}
