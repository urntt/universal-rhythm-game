//! Extra judgment lines that recreate ring effects when converting to judgment lines.
//!
//! [`Strategy::Presentation`](crate::Strategy::Presentation) turns these on: star-shaped taps that spin as they fall,
//! touches whose four pieces close in from four sides, and rainbow lines for fireworks. The timings and sizes come
//! from the rounds of play in Phira that the earlier universal-rhythm-chart project ran (see
//! `docs/compatibility/conversion.md`). Phira gives notes no rotation and no motion of their own, so every effect is
//! a line of its own that carries the note or is the effect. Lines whose uses do not overlap in time are reused, and
//! jump to the next position when they are free.

use urg_core::{Rational, RationalError, TempoError, TempoMap};
use urg_urc::line::{
    Easing, EasingCurve, Event, EventLayer, EventValue, ExtendedEvents, JudgeLine, LineNote, LineSide,
};
use urg_urc::{Extensions, ObjectId};

use crate::ring_to_lines::{BASE_SPEED, CANVAS_TOP, LANE_SPACING, LINE_Y, PHIRA_NOTE_WIDTH};

/// How far a note travels per second at line speed 1 in Phira, in canvas units.
pub(crate) const PHIRA_SPEED_UNIT: f64 = urg_urc::scroll::SPEED_UNIT;
/// The note size of a converging touch piece, which fills 60% of a lane.
pub(crate) const TOUCH_SIZE: f64 = 0.6 * LANE_SPACING / PHIRA_NOTE_WIDTH;
/// The side of a touch's square, as a share of a piece's width: a little narrower, so landed pieces overlap.
const SQUARE_SIDE: f64 = 0.9;
/// How far outside its side of the square a touch piece appears, as a share of the piece's width.
const TOUCH_REACH: f64 = 0.2;
/// Seconds before its time a converging touch appears.
const TOUCH_LEAD: f64 = 0.8;
/// Straight pieces the speed curve of a converging touch is drawn with, since speed events are linear.
const RAMP_STEPS: u8 = 8;
/// Seconds a helper line waits after its last use before it moves on, so a late hit is not dragged along.
const SETTLE: f64 = 0.25;
/// How fast a star spins, in degrees per second: about 0.4 of a turn while it falls at the default speed.
const SPIN_RATE: f64 = 360.0;
/// Seconds before its time a star stops spinning and lies level. Phira judges along the note's line, so the line must
/// be level for the whole judgment window, which is 0.22 seconds at most (prpr `judge.rs`).
const SPIN_SETTLE: f64 = 0.25;
/// How far above the top of the canvas a star starts falling.
const SPIN_ABOVE: f64 = 40.0;
/// The colors of the fireworks lines, one line each.
const BURST_COLORS: [[u8; 3]; 6] = [
    [0xff, 0x40, 0x40],
    [0xff, 0xa0, 0x20],
    [0xff, 0xe6, 0x28],
    [0x40, 0xdc, 0x60],
    [0x40, 0x8c, 0xff],
    [0xb4, 0x5a, 0xff],
];
/// The opacity a fireworks line reaches, out of 255.
const BURST_ALPHA: f64 = 128.0;
/// Seconds a fireworks line takes to appear.
const BURST_IN: f64 = 0.06;
/// Seconds a fireworks line then takes to turn and fade away.
const BURST_OUT: f64 = 0.6;
/// Degrees a fireworks line turns counter-clockwise while it fades.
const BURST_TURN: f64 = 90.0;
/// The grid that the times of helper line events snap to, in steps per beat.
const GRID: i128 = 192;

/// A star-shaped tap to put on a spinning line. The note is at position 0 of that line.
pub(crate) struct Star {
    pub beat: Rational,
    pub x: f64,
    pub note: LineNote,
}

/// A touch to show as four converging pieces. Each note is at position 0 of its line.
pub(crate) struct Touch {
    pub beat: Rational,
    pub end_beat: Rational,
    pub x: f64,
    /// How far above the judgment line the touch is.
    pub height: f64,
    /// The judged piece, on the top side.
    pub judged: LineNote,
    /// The fake pieces on the bottom, left and right sides.
    pub fakes: [LineNote; 3],
}

/// A firework at `beat`, centered on a point of the canvas.
pub(crate) struct Burst {
    pub beat: Rational,
    pub x: f64,
    pub y: f64,
}

/// What can go wrong while building helper lines: times too large to compute exactly.
#[derive(Debug)]
pub(crate) struct Overflow;

impl From<TempoError> for Overflow {
    fn from(_: TempoError) -> Self {
        Self
    }
}

impl From<RationalError> for Overflow {
    fn from(_: RationalError) -> Self {
        Self
    }
}

/// Converts between beats and seconds, and snaps to the event grid.
struct Clock<'a> {
    tempo: &'a TempoMap,
}

impl Clock<'_> {
    fn seconds(&self, beat: Rational) -> Result<f64, Overflow> {
        Ok(self.tempo.seconds_at(beat)?.to_f64())
    }

    /// The beat `offset` seconds after `beat` (before it when negative), with the offset rounded to microseconds.
    fn shifted(&self, beat: Rational, offset: f64) -> Result<Rational, Overflow> {
        let offset = Rational::new((offset * 1e6).round() as i128, 1_000_000)?;
        let seconds = self.tempo.seconds_at(beat)?.checked_add(offset)?;
        if seconds.is_negative() {
            return Ok(Rational::ZERO);
        }
        Ok(self.tempo.beat_at(seconds)?)
    }

    /// Writes motion measured in seconds as beat-based events. The two progress fractions agree
    /// only within a constant tempo. Keep the original curve's subrange on each side of a change
    /// so a firework, for example, does not start easing out again at every new BPM.
    fn push_timed(
        &self,
        events: &mut Vec<Event>,
        start: Rational,
        end: Rational,
        from: f64,
        to: f64,
        curve: EasingCurve,
    ) -> Result<(), Overflow> {
        let changes = self.tempo.changes();
        let first = changes.partition_point(|change| change.beat <= start);
        let last = changes.partition_point(|change| change.beat < end);
        if first >= last {
            events.push(event(start, end, from, to, curve));
            return Ok(());
        }

        let origin = self.tempo.seconds_at(start)?;
        let duration = self.tempo.seconds_at(end)?.checked_sub(origin)?.to_f64();
        let mut previous = start;
        let mut previous_value = from;
        let mut left = 0.0;
        let cuts = changes[first..last].iter().map(|change| change.beat);
        for beat in cuts.chain(std::iter::once(end)) {
            let (right, value) = if beat == end {
                (1.0, to)
            } else {
                let elapsed = self.tempo.seconds_at(beat)?.checked_sub(origin)?.to_f64();
                let fraction = elapsed / duration;
                (fraction, from + (to - from) * urg_urc::animation::ease(curve, fraction))
            };
            let mut part = event(previous, beat, previous_value, value, curve);
            if curve != EasingCurve::Linear {
                part.easing.range = Some([left, right]);
            }
            events.push(part);
            (previous, previous_value, left) = (beat, value, right);
        }
        Ok(())
    }

    fn floor(beat: Rational) -> Result<Rational, Overflow> {
        let steps = beat.checked_mul(Rational::from_integer(GRID as i64))?.floor();
        Ok(Rational::new(steps, GRID)?.max(Rational::ZERO))
    }

    fn ceil(beat: Rational) -> Result<Rational, Overflow> {
        let steps = beat.checked_mul(Rational::from_integer(GRID as i64))?.ceil();
        Ok(Rational::new(steps, GRID)?)
    }
}

fn step() -> Rational {
    Rational::new(1, GRID).unwrap_or(Rational::ONE)
}

fn event(start: Rational, end: Rational, from: f64, to: f64, curve: EasingCurve) -> Event {
    Event {
        start,
        end,
        from: EventValue::Number(from),
        to: EventValue::Number(to),
        easing: Easing {
            curve,
            ..Easing::LINEAR
        },
        extensions: Extensions::new(),
    }
}

fn hold(start: Rational, value: f64) -> Event {
    event(
        start,
        start.checked_add(step()).unwrap_or(start),
        value,
        value,
        EasingCurve::Linear,
    )
}

/// Makes every event list of a finished helper line start at beat 0, so the line has a value from the start: the first
/// event's starting value, or 0 for a list with no events (an invisible line with no speed and no turn).
fn finish(mut line: JudgeLine) -> JudgeLine {
    for list in line.layers.iter_mut().flat_map(|layer| {
        [
            &mut layer.move_x,
            &mut layer.move_y,
            &mut layer.rotate,
            &mut layer.alpha,
            &mut layer.speed,
        ]
    }) {
        match list.first() {
            None => list.push(hold(Rational::ZERO, 0.0)),
            Some(first) if first.start.is_positive() => {
                let mut lead = first.clone();
                lead.end = lead.start;
                lead.start = Rational::ZERO;
                lead.to = lead.from.clone();
                lead.easing = Easing::LINEAR;
                list.insert(0, lead);
            }
            Some(_) => {}
        }
    }
    line
}

/// A helper line that starts invisible and still, with no notes.
fn helper_line(name: String) -> JudgeLine {
    JudgeLine {
        attach_ui: None,
        // Allocate IDs in output order after pooling. A reused helper needs only one ID.
        id: ObjectId(0),
        name,
        texture: None,
        parent: None,
        rotate_with_parent: false,
        offset_axes: Default::default(),
        z_order: 0,
        is_cover: false,
        bpm_factor: 1.0,
        layers: vec![EventLayer::default()],
        judge_layers: None,
        extended: ExtendedEvents::default(),
        controls: Default::default(),
        notes: Vec::new(),
        extensions: Extensions::new(),
    }
}

fn layer(line: &mut JudgeLine) -> &mut EventLayer {
    if line.layers.is_empty() {
        line.layers.push(EventLayer::default());
    }
    &mut line.layers[0]
}

/// A pool of helper lines (or sets of lines) that are reused once free.
struct Pool<T> {
    /// Each entry with the time in seconds from which it is free.
    entries: Vec<(f64, T)>,
}

impl<T> Pool<T> {
    /// Returns the index of an entry free at `seconds`, making a new one with `make` when none is.
    fn take(&mut self, seconds: f64, make: impl FnOnce(usize) -> T) -> usize {
        if let Some(index) = self.entries.iter().position(|entry| entry.0 <= seconds) {
            return index;
        }
        let index = self.entries.len();
        self.entries.push((f64::NEG_INFINITY, make(index)));
        index
    }
}

/// Puts every star on a line of its own that falls from above the canvas in step with the judgment line's notes and
/// turns clockwise as it goes, then lies level before the star can be judged. The line does not scroll, so the star
/// sits on it.
pub(crate) fn spin_lines(mut stars: Vec<Star>, tempo: &TempoMap) -> Result<Vec<JudgeLine>, Overflow> {
    let clock = Clock { tempo };
    let fall = BASE_SPEED * PHIRA_SPEED_UNIT;
    stars.sort_by_key(|star| star.beat);
    let mut pool = Pool { entries: Vec::new() };
    for star in stars {
        let t = star.beat;
        let t_seconds = clock.seconds(t)?;
        let start = Clock::floor(clock.shifted(t, -(CANVAS_TOP + SPIN_ABOVE - LINE_Y) / fall)?)?.min(t);
        let start_seconds = clock.seconds(start)?;
        let run_up = t_seconds - start_seconds;
        let stop = Clock::floor(clock.shifted(t, -SPIN_SETTLE)?)?.max(start);
        let turn = SPIN_RATE * (clock.seconds(stop)? - start_seconds);
        let index = pool.take(start_seconds, |n| helper_line(format!("star spin {n}")));
        let (free, line) = &mut pool.entries[index];
        let events = layer(line);
        events.move_x.push(hold(start, star.x));
        clock.push_timed(
            &mut events.move_y,
            start,
            t,
            LINE_Y + run_up * fall,
            LINE_Y,
            EasingCurve::Linear,
        )?;
        // Clockwise is positive: winding up from a negative angle to 0 spins it clockwise.
        clock.push_timed(&mut events.rotate, start, stop, -turn, 0.0, EasingCurve::Linear)?;
        let mut note = star.note;
        note.position_x = 0.0;
        note.visible_time = (run_up * 1000.0).round() / 1000.0;
        line.notes.push(note);
        *free = t_seconds + SETTLE;
    }
    Ok(pool.entries.into_iter().map(|(_, line)| finish(line)).collect())
}

/// Shows every touch as four pieces on four invisible lines that form a square around its position. The pieces sit
/// still, just outside their sides, then fall onto them faster and faster: the acceleration grows linearly from zero
/// over the run-up, so the speed grows with the square of the time. The top piece is the judged note; the others are
/// fake.
pub(crate) fn converge_lines(mut touches: Vec<Touch>, tempo: &TempoMap) -> Result<Vec<JudgeLine>, Overflow> {
    let clock = Clock { tempo };
    let piece = TOUCH_SIZE * PHIRA_NOTE_WIDTH;
    let half = SQUARE_SIDE * piece / 2.0;
    let distance = TOUCH_REACH * piece;
    // The area under the speed curve drawn in straight pieces, for a peak speed of 1 over a run-up of 1 second.
    let steps = f64::from(RAMP_STEPS);
    let area: f64 = (0..RAMP_STEPS)
        .map(|k| {
            let (a, b) = (f64::from(k) / steps, f64::from(k + 1) / steps);
            (a * a + b * b) / 2.0 / steps
        })
        .sum();
    touches.sort_by_key(|touch| touch.beat);
    let mut pool: Pool<[JudgeLine; 4]> = Pool { entries: Vec::new() };
    for touch in touches {
        let t = touch.beat;
        let t_seconds = clock.seconds(t)?;
        let end_seconds = clock.seconds(touch.end_beat)?;
        let start = Clock::floor(clock.shifted(t, -TOUCH_LEAD)?)?.min(t);
        let start_seconds = clock.seconds(start)?;
        let run_up = (t_seconds - start_seconds).max(0.05);
        let peak = distance / (run_up * area * PHIRA_SPEED_UNIT);
        // The area above assumes equal durations. Equal beat intervals would shrink or stretch
        // the approach when the tempo changes, moving the pieces away from their starting square.
        let begin = tempo.seconds_at(start)?;
        let duration = tempo.seconds_at(t)?.checked_sub(begin)?;
        let mut ramp = Vec::with_capacity(usize::from(RAMP_STEPS));
        let mut previous = start;
        for k in 1..=RAMP_STEPS {
            let fraction = Rational::new(i128::from(k), i128::from(RAMP_STEPS))?;
            let next = tempo.beat_at(begin.checked_add(duration.checked_mul(fraction)?)?)?;
            let (a, b) = (f64::from(k - 1) / steps, f64::from(k) / steps);
            clock.push_timed(
                &mut ramp,
                previous,
                next,
                peak * a * a,
                peak * b * b,
                EasingCurve::Linear,
            )?;
            previous = next;
        }
        let index = pool.take(start_seconds, |n| {
            ["top", "bottom", "left", "right"].map(|side| {
                let mut line = helper_line(format!("touch {n} {side}"));
                // Phira keeps fake notes past their time on an uncovered line. These lines stop scrolling
                // and move to later touches, so each decorative piece must disappear when it arrives.
                line.is_cover = side != "top";
                if side == "left" || side == "right" {
                    // A quarter turn counter-clockwise, so that the line's "above" points left.
                    layer(&mut line).rotate = vec![hold(Rational::ZERO, -90.0)];
                }
                line
            })
        });
        let (free, lines) = &mut pool.entries[index];
        let y = LINE_Y + touch.height;
        let positions = [
            (touch.x, y + half),
            (touch.x, y - half),
            (touch.x - half, y),
            (touch.x + half, y),
        ];
        // Pieces come from outside the square: from above on top, below on the bottom, and, on the turned lines,
        // from the left on the left and the right on the right.
        let sides = [LineSide::Above, LineSide::Below, LineSide::Above, LineSide::Below];
        let notes = std::iter::once(touch.judged).chain(touch.fakes);
        for (((line, (x, y)), side), mut note) in lines.iter_mut().zip(positions).zip(sides).zip(notes) {
            let events = layer(line);
            events.move_x.push(hold(start, x));
            events.move_y.push(hold(start, y));
            events.speed.extend_from_slice(&ramp);
            if touch.end_beat > t {
                events
                    .speed
                    .push(event(t, touch.end_beat, peak, peak, EasingCurve::Linear));
            }
            events.speed.push(hold(touch.end_beat, 0.0));
            note.position_x = 0.0;
            note.side = side;
            note.size = TOUCH_SIZE;
            note.visible_time = (run_up * 1000.0).round() / 1000.0;
            line.notes.push(note);
        }
        *free = t_seconds.max(end_seconds) + SETTLE;
    }
    Ok(pool
        .entries
        .into_iter()
        .flat_map(|(_, lines)| lines)
        .map(finish)
        .collect())
}

/// Adds six semi-transparent rainbow lines through each firework's position, 30 degrees apart. They fade in, then
/// turn a quarter turn counter-clockwise, quickly at first, while they fade out. They play whether or not the touch is
/// hit, since judgment line charts cannot react to judgments.
pub(crate) fn burst_lines(mut bursts: Vec<Burst>, tempo: &TempoMap) -> Result<Vec<JudgeLine>, Overflow> {
    let clock = Clock { tempo };
    bursts.sort_by_key(|burst| burst.beat);
    let mut pool: Pool<[JudgeLine; 6]> = Pool { entries: Vec::new() };
    for burst in bursts {
        let t = burst.beat;
        let t_seconds = clock.seconds(t)?;
        let later = |seconds: f64, after: Rational| -> Result<Rational, Overflow> {
            let beat = Clock::ceil(clock.shifted(t, seconds)?)?;
            Ok(if beat > after { beat } else { after.checked_add(step())? })
        };
        let fade_in = later(BURST_IN, t)?;
        let fade_out = later(BURST_IN + BURST_OUT, fade_in)?;
        let set = pool.take(t_seconds, |n| {
            let mut number = 0;
            BURST_COLORS.map(|color| {
                let mut line = helper_line(format!("firework {n} {number}"));
                line.extended.color.push(Event {
                    from: EventValue::Color(color),
                    to: EventValue::Color(color),
                    ..hold(Rational::ZERO, 0.0)
                });
                number += 1;
                line
            })
        });
        let (free, lines) = &mut pool.entries[set];
        for (number, line) in lines.iter_mut().enumerate() {
            let from = -(180.0 / BURST_COLORS.len() as f64) * number as f64;
            let events = layer(line);
            events.move_x.push(hold(t, burst.x));
            events.move_y.push(hold(t, burst.y));
            events.rotate.push(event(t, fade_in, from, from, EasingCurve::Linear));
            // Counter-clockwise is negative.
            clock.push_timed(
                &mut events.rotate,
                fade_in,
                fade_out,
                from,
                from - BURST_TURN,
                EasingCurve::SineOut,
            )?;
            clock.push_timed(&mut events.alpha, t, fade_in, 0.0, BURST_ALPHA, EasingCurve::Linear)?;
            clock.push_timed(
                &mut events.alpha,
                fade_in,
                fade_out,
                BURST_ALPHA,
                0.0,
                EasingCurve::Linear,
            )?;
        }
        *free = clock.seconds(fade_out)? + SETTLE;
    }
    Ok(pool
        .entries
        .into_iter()
        .flat_map(|(_, lines)| lines)
        .map(finish)
        .collect())
}
