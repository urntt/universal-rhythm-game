//! Writing PEC text from a judgment line chart, the reverse of the reader in the crate root.
//!
//! PEC has one event layer per line and sets x and y together, so the writer reads the summed layers at every
//! point where any event starts or ends, and writes the values in between as tweens. Splitting a tween this way is
//! exact for linear easing; other easings are kept only when one event covers the whole stretch, and are otherwise
//! cut into [`PIECES`] linear pieces and reported, as PEC's linear fades and instant speed changes are (D821).

use std::collections::BTreeMap;
use std::fmt::Write as _;

use urg_core::{Diagnostic, Location, Rational, TempoChange};
use urg_format_rpe::curve_to_id;
use urg_urc::animation::{ExportLine, Track, appearance_lines};
use urg_urc::line::{Easing, EasingCurve, Event, EventLayer, LineNote, LineNoteKind, LineSide};
use urg_urc::{Chart, FormatError};

use crate::{NOTE_UNIT, OFFSET_SHIFT, Property, RPE_HALF_WIDTH};

/// How many pieces a stretch that PEC cannot write as one curve is cut into.
const PIECES: i64 = 16;

/// Usual precision for visual values and repeating beat fractions.
const DECIMALS: usize = 6;
const SCALE: i128 = 10_i128.pow(DECIMALS as u32);

/// One stretch of a line's animation, as PEC writes it.
#[derive(Debug, Clone, PartialEq)]
enum Step {
    /// Values set at a beat.
    Set { beat: Rational, values: Vec<f64> },
    /// Values reached at `end`, starting from the previous step's values at `start`.
    Tween {
        start: Rational,
        end: Rational,
        values: Vec<f64>,
        curve: EasingCurve,
    },
}

/// The result of sampling one or more properties.
struct Steps {
    steps: Vec<Step>,
    /// How many stretches had an easing that PEC cannot write there, and were cut into linear pieces.
    approximated: usize,
    /// How many stretches change a value.
    changing: usize,
}

/// What a PEC command can do between two of its keys.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Tweens {
    /// Follow an easing curve: positions and rotations. Pieces stay within this many RPE units or degrees.
    Curved(f64),
    /// Move in a straight line: fades. Pieces stay within this much of 255.
    Linear(f64),
    /// Jump: speeds, whose every change is instant.
    Instant,
}

/// The finest a stretch is cut: a 1024th of it.
const FINEST: i128 = 1024;

/// Whether an easing is a plain curve with no range or Bézier handles.
fn plain(easing: &Easing) -> Option<EasingCurve> {
    (easing.range.is_none() && easing.bezier.is_none()).then_some(easing.curve)
}

/// Turns the summed event lists of each property into PEC steps.
///
/// `properties[i]` holds the event lists, one per layer, whose values add up to property `i`; `defaults[i]` is the
/// property's value where it has no events. A stretch between two breakpoints keeps the curve of the events that
/// cover exactly that stretch when they share a plain curve; otherwise it is linear, which is exact when the
/// covering events are linear too. Only speed tracks need extra cuts at tempo changes.
fn sample(properties: &[Vec<&[Event]>], defaults: &[f64], tempo_changes: &[TempoChange], tweens: Tweens) -> Steps {
    let tracks: Vec<Vec<Track<'_>>> = properties
        .iter()
        .map(|layers| layers.iter().map(|events| Track::new(events)).collect())
        .collect();
    let mut breaks: Vec<Rational> = tracks
        .iter()
        .flatten()
        .flat_map(|track| track.events().iter().flat_map(|(event, _, _)| [event.start, event.end]))
        .collect();
    // Phira needs a speed entry and nonempty animation tracks on every PEC line, including empty
    // indices between active lines. Emit the URC default once through the regular coordinate mapping.
    if breaks.is_empty() {
        breaks.push(Rational::ZERO);
    }
    breaks.sort();
    breaks.dedup();
    let values = |beat: Rational, before: bool| -> Vec<f64> {
        tracks
            .iter()
            .zip(defaults)
            .map(|(layers, default)| {
                let values: Vec<f64> = layers.iter().filter_map(|track| track.value(beat, before)).collect();
                if values.is_empty() {
                    *default
                } else {
                    values.iter().sum()
                }
            })
            .collect()
    };
    let mut steps = Vec::new();
    let mut approximated = 0;
    let mut changing = 0;
    let mut current: Option<Vec<f64>> = None;
    // A jump at the first breakpoint needs the preceding value set at beat zero.
    // The writer also anchors constant speeds there, since Phira integrates from the first cv.
    if let Some(&first) = breaks.first()
        && first.is_positive()
    {
        let before = values(first, true);
        if before != values(first, false) {
            steps.push(Step::Set {
                beat: Rational::ZERO,
                values: before.clone(),
            });
            current = Some(before);
        }
    }
    for (index, &beat) in breaks.iter().enumerate() {
        let at = values(beat, false);
        if current.as_ref() != Some(&at) {
            steps.push(Step::Set {
                beat,
                values: at.clone(),
            });
            current = Some(at);
        }
        let Some(&next) = breaks.get(index + 1) else { break };
        // The events that change a value between this breakpoint and the next.
        let covering: Vec<&Event> = tracks
            .iter()
            .flatten()
            .filter_map(|track| track.current(beat, false))
            .filter(|(event, from, to)| event.start <= beat && event.end >= next && from != to)
            .map(|(event, _, _)| *event)
            .collect();
        if covering.is_empty() {
            continue;
        }
        changing += 1;
        let shared = covering
            .iter()
            .all(|event| event.start == beat && event.end == next)
            .then(|| {
                covering
                    .iter()
                    .map(|event| plain(&event.easing))
                    .collect::<Option<Vec<_>>>()
            })
            .flatten()
            .filter(|curves| curves.iter().all(|curve| *curve == curves[0]))
            .map(|curves| curves[0]);
        let linear = covering
            .iter()
            .all(|event| plain(&event.easing) == Some(EasingCurve::Linear));
        let curve = match tweens {
            Tweens::Curved(_) => shared.or(linear.then_some(EasingCurve::Linear)),
            Tweens::Linear(_) => linear.then_some(EasingCurve::Linear),
            Tweens::Instant => None,
        };
        if curve.is_none() && !linear {
            approximated += 1;
        }
        // Speed ramps interpolate in beats but scroll distance integrates over seconds. Only
        // average each constant-tempo stretch. Skip unrelated changes on short helper lines.
        let first = tempo_changes.partition_point(|change| change.beat <= beat);
        let mut cuts: Vec<Rational> = tempo_changes[first..]
            .iter()
            .take_while(|change| change.beat < next)
            .map(|change| change.beat)
            .collect();
        // A stretch PEC cannot follow becomes short pieces that each take the true value at their end: sixteen,
        // each halved while its middle strays from the true values by more than the tolerance.
        if curve.is_none()
            && let Ok(length) = next.checked_sub(beat)
        {
            let at = |share: i128| {
                Rational::new(share, FINEST)
                    .and_then(|share| length.checked_mul(share))
                    .and_then(|offset| beat.checked_add(offset))
                    .ok()
            };
            let step = FINEST / i128::from(PIECES);
            let mut shares: Vec<i128> = (0..=i128::from(PIECES)).map(|piece| piece * step).collect();
            let tolerance = match tweens {
                Tweens::Curved(tolerance) | Tweens::Linear(tolerance) => tolerance,
                Tweens::Instant => f64::INFINITY,
            };
            let mut index = 0;
            while tolerance.is_finite() && index + 1 < shares.len() {
                let (low, high) = (shares[index], shares[index + 1]);
                let middle = (low + high) / 2;
                let strays = match (at(low), at(middle), at(high)) {
                    (Some(low), Some(middle), Some(high)) => {
                        let (low, middle, high) = (values(low, false), values(middle, false), values(high, true));
                        low.iter()
                            .zip(&middle)
                            .zip(&high)
                            .any(|((low, middle), high)| (middle - f64::midpoint(*low, *high)).abs() > tolerance)
                    }
                    _ => false,
                };
                if high - low > 1 && strays {
                    shares.insert(index + 1, middle);
                } else {
                    index += 1;
                }
            }
            cuts.extend(
                shares
                    .into_iter()
                    .filter(|share| *share > 0 && *share < FINEST)
                    .filter_map(at),
            );
            cuts.sort();
            cuts.dedup();
        }
        let curve = curve.unwrap_or(EasingCurve::Linear);
        let mut start = beat;
        for end in cuts.into_iter().chain(std::iter::once(next)) {
            // An event starting at the endpoint may jump. The next breakpoint writes that jump.
            let before = values(end, true);
            steps.push(Step::Tween {
                start,
                end,
                values: before.clone(),
                curve,
            });
            current = Some(before);
            start = end;
        }
    }
    Steps {
        steps,
        approximated,
        changing,
    }
}

/// Formats a number with at most [`DECIMALS`] digits after the point, without trailing zeros.
fn number(value: f64) -> String {
    let scale = SCALE as f64;
    let rounded = (value * scale).round() / scale;
    let text = format!("{rounded:.DECIMALS$}");
    let text = text.trim_end_matches('0').trim_end_matches('.');
    if text == "-0" { "0".to_owned() } else { text.to_owned() }
}

// The reader parses a double, then reconstructs its shortest decimal. Check that same decimal
// before emitting it. Rounding a small positive BPM to six places could otherwise write zero.
fn decimal(value: Rational, field: &str) -> Result<(String, Rational), FormatError> {
    let text = value.to_f64().to_string();
    let read = Rational::parse_decimal(&text)
        .map_err(|error| FormatError::Overflow(format!("PEC {field} {value} cannot be read back: {error}")))?;
    Ok((text, read))
}

fn compact(beat: Rational) -> bool {
    // Within i32 the double precision grid is finer than a millionth of a beat.
    i32::try_from(beat.floor()).is_ok() && SCALE % beat.denom() == 0
}

/// Only final commands contribute keys. A constant event need not write its end, and the
/// first speed can be moved to zero. Sample each line once for both timing and output.
struct Motion {
    position: Steps,
    rotation: Steps,
    opacity: Steps,
    speeds: Vec<(Rational, f64)>,
}

impl Motion {
    fn new(line: &ExportLine<'_>, changes: &[TempoChange], losses: &mut Losses) -> Self {
        let pick = |get: fn(&EventLayer) -> &Vec<Event>| -> Vec<&[Event]> {
            line.layers.iter().map(|layer| get(layer).as_slice()).collect()
        };
        let position = sample(
            &[pick(|layer| &layer.move_x), pick(|layer| &layer.move_y)],
            &[0.0, 0.0],
            &[],
            Tweens::Curved(0.5),
        );
        let rotation = sample(&[pick(|layer| &layer.rotate)], &[0.0], &[], Tweens::Curved(0.1));
        let opacity = sample(&[pick(|layer| &layer.alpha)], &[0.0], &[], Tweens::Linear(0.5));
        let speed = sample(&[pick(|layer| &layer.speed)], &[0.0], changes, Tweens::Instant);
        for _ in 0..speed.changing {
            // Each is a run of instant steps to the average speed over a sixteenth of the change.
            losses.add("pec.export.speed_tween", line.source.id.0);
        }
        let mut speeds = Vec::new();
        let mut last = None;
        for step in speed.steps {
            match step {
                Step::Set { beat, values } => {
                    // URC extends the first speed backwards. Phira freezes until the first cv.
                    let start = if speeds.is_empty() {
                        beat.min(Rational::ZERO)
                    } else {
                        beat
                    };
                    speeds.push((start, values[0]));
                    last = Some(values[0]);
                }
                Step::Tween { start, end, values, .. } => {
                    // An instantaneous step to the average covers a linear ramp's distance.
                    let average = f64::midpoint(last.unwrap_or(values[0]), values[0]);
                    speeds.extend([(start, average), (end, values[0])]);
                    last = Some(values[0]);
                }
            }
        }
        // A speed at the same beat supersedes the previous command.
        speeds.dedup_by(|later, earlier| {
            if later.0 != earlier.0 {
                return false;
            }
            earlier.1 = later.1;
            true
        });
        Self {
            position,
            rotation,
            opacity,
            speeds,
        }
    }

    fn beats(&self) -> impl Iterator<Item = Rational> + '_ {
        [&self.position, &self.rotation, &self.opacity]
            .into_iter()
            .flat_map(|track| &track.steps)
            .flat_map(|step| match step {
                Step::Set { beat, .. } => [Some(*beat), None],
                Step::Tween { start, end, .. } => [Some(*start), Some(*end)],
            })
            .flatten()
            .chain(self.speeds.iter().map(|&(beat, _)| beat))
    }
}

/// Keep exact decimal keys and use full precision wherever rounding could reorder two keys.
fn printed_beats(
    changes: &[TempoChange],
    lines: &[ExportLine<'_>],
    motion: &[Motion],
    diagnostics: &mut Vec<Diagnostic>,
) -> Result<BTreeMap<Rational, (String, bool)>, FormatError> {
    let notes = lines.iter().flat_map(|line| line.notes).flat_map(|note| {
        let end = (note.kind == LineNoteKind::Hold).then_some(note.end_beat);
        std::iter::once(note.beat).chain(end)
    });
    let mut keys: Vec<_> = changes
        .iter()
        .map(|change| change.beat)
        .chain(motion.iter().flat_map(Motion::beats))
        .chain(notes)
        .collect();
    keys.sort_unstable();
    keys.dedup();
    let mut result: BTreeMap<Rational, (String, bool)> = BTreeMap::new();
    let mut previous = None;
    let mut previous_phira = None;
    let mut warned = false;
    for (i, &beat) in keys.iter().enumerate() {
        let value = beat.to_f64();
        let next = keys.get(i + 1).map(|beat| beat.to_f64());
        if next.is_some_and(|other| other <= value) {
            return Err(FormatError::Overflow(format!(
                "PEC cannot distinguish beat {beat} from {}",
                keys[i + 1]
            )));
        }
        let (text, exact) = if compact(beat) {
            (number(value), true)
        } else {
            let (text, read) = decimal(beat, "beat")?;
            // One rounding step on either side also covers rounding the scaled double itself.
            // Outside i32 the double grid can be coarser than the six-place grid.
            let close = |other: f64| (other - value).abs() * SCALE as f64 <= 2.0;
            if read == beat
                || i32::try_from(beat.floor()).is_err()
                || previous.is_some_and(close)
                || next.is_some_and(close)
            {
                (text, read == beat)
            } else {
                (number(value), false)
            }
        };
        // Phira reads the written decimal directly into f32. Preserve the full PEC text
        // even when that player would merge neighboring commands.
        if !warned {
            let phira = text
                .parse::<f32>()
                .map_err(|error| FormatError::Overflow(format!("PEC beat {text}: {error}")))?;
            if previous_phira == Some(phira)
                && let Some((_, (prior, _))) = result.last_key_value()
            {
                diagnostics.push(Diagnostic::warning(
                    "pec.export.phira_beat_collision",
                    format!("Phira reads beats {prior} and {text} as the same beat {phira}"),
                ));
                warned = true;
            }
            previous_phira = Some(phira);
        }
        result.insert(beat, (text, exact));
        previous = Some(value);
    }
    Ok(result)
}

/// Turns an RPE-unit value back into the PEC value the reader turns into it.
fn from_rpe(property: Property, value: f64) -> f64 {
    match property {
        Property::X => (value / crate::RPE_HALF_WIDTH + 1.0) * NOTE_UNIT,
        Property::Y => (value / crate::RPE_HALF_HEIGHT + 1.0) * crate::CANVAS_HEIGHT / 2.0,
        Property::Rotate => value,
        Property::Alpha if value >= 0.0 => value,
        Property::Alpha => value / 255.0,
        Property::Speed => value / crate::SPEED_TO_RPE,
    }
}

/// Counts of content that PEC cannot hold, reported once each after writing.
#[derive(Default)]
struct Losses {
    counts: BTreeMap<&'static str, (usize, Option<u64>)>,
}

impl Losses {
    fn add(&mut self, code: &'static str, object: u64) {
        let entry = self.counts.entry(code).or_insert((0, Some(object)));
        entry.0 += 1;
    }
}

fn loss_message(code: &str, count: usize) -> String {
    match code {
        "pec.export.beat_rounded" => format!("{count} beat(s) were rounded to PEC decimals"),
        "pec.export.bpm_rounded" => format!("{count} BPM value(s) were rounded to PEC decimals"),
        "pec.export.layers" => {
            format!("{count} line(s) have several event layers; PEC has one, so their values were added together")
        }
        "pec.export.easing" => format!(
            "{count} line animation(s) had easings that PEC cannot write where they overlap other events, or partial \
             easings; each such stretch became at least {PIECES} linear pieces, more where it bends"
        ),
        "pec.export.fade_curve" => {
            format!(
                "{count} opacity fade(s) had a curve; PEC fades are always linear, so each became at least {PIECES} \
                 pieces"
            )
        }
        "pec.export.speed_tween" => format!(
            "{count} gradual speed change(s) became {PIECES} steps, each to the average speed over its part, since \
             PEC speed changes are instant"
        ),
        "pec.export.parent" => {
            format!("{count} line(s) had a parent line; PEC lines move on their own, so they no longer follow it")
        }
        "pec.export.extended" => format!("{count} line(s) lost scale, color, text or incline events"),
        "pec.export.controls" => format!("{count} line(s) lost their position-based note controls"),
        "pec.export.line_looks" => {
            format!(
                concat!(
                    "{count} line(s) lost their name, texture, carried screen element, drawing order, cover ",
                    "setting, BPM factor or extensions"
                ),
                count = count
            )
        }
        "pec.export.line_length" => "the judgment lines have their own length; PEC lines are always drawn at \
                                      Phira's length for them"
            .into(),
        "pec.export.note_looks" => format!(
            "{count} note(s) lost their judgment width, height offset, visible time, opacity, hit sound, tints or \
             extensions"
        ),
        _ => format!("{count} item(s) could not be written"),
    }
}

/// Writes one chart as PEC text.
pub(crate) fn write_chart(chart: &Chart) -> Result<(String, Vec<Diagnostic>), FormatError> {
    let Some(playfield) = &chart.lines else {
        return Err(FormatError::NothingToExport(format!(
            "chart `{}` has no judgment line playfield",
            chart.id
        )));
    };
    let mut diagnostics = Vec::new();
    let mut losses = Losses::default();
    if !playfield.has_line_length(crate::LINE_LENGTH) {
        losses.counts.insert("pec.export.line_length", (1, None));
    }
    let mut text = String::new();
    let shift =
        Rational::new(OFFSET_SHIFT.0, OFFSET_SHIFT.1).map_err(|error| FormatError::Overflow(error.to_string()))?;
    let offset = chart
        .timing
        .offset
        .checked_add(shift)
        .and_then(|seconds| seconds.checked_mul(Rational::from_integer(1000)))
        .map_err(|error| FormatError::Overflow(format!("offset: {error}")))?;
    let (lines, appearance) = appearance_lines(chart, crate::FORMAT_ID, crate::MAX_LINES, true);
    // The initial BPM extends into negative beats and is not a speed ramp cut.
    let changes = chart.timing.tempo.changes();
    let motion: Vec<_> = lines
        .iter()
        .map(|line| Motion::new(line, &changes[1..], &mut losses))
        .collect();
    let printed = printed_beats(changes, &lines, &motion, &mut diagnostics)?;
    let mut beats = Beats {
        losses: &mut losses,
        object: 0,
        printed: &printed,
    };
    let (milliseconds, read) = decimal(offset, "offset")?;
    let restored = read
        .checked_div(Rational::from_integer(1000))
        .and_then(|seconds| seconds.checked_sub(shift))
        .map_err(|error| FormatError::Overflow(format!("PEC offset: {error}")))?;
    if restored != chart.timing.offset {
        diagnostics.push(Diagnostic::warning(
            "pec.export.offset_rounded",
            format!("the offset was rounded from {} s to {restored} s", chart.timing.offset),
        ));
    }
    let _ = writeln!(text, "{milliseconds}");
    for change in changes {
        let beat = beats.write(change.beat);
        let (bpm, read) = decimal(change.bpm, "BPM")?;
        if read != change.bpm {
            beats.losses.add("pec.export.bpm_rounded", 0);
        }
        let _ = writeln!(text, "bp {beat} {bpm}");
    }
    diagnostics.extend(appearance);
    for (index, (line, commands)) in lines.iter().zip(motion).enumerate() {
        beats.object = line.source.id.0;
        write_line(&mut text, index, line, commands, &mut beats);
    }
    for (index, line) in lines.iter().enumerate() {
        let mut notes: Vec<&LineNote> = line.notes.iter().collect();
        notes.sort_by_key(|note| note.beat);
        for note in notes {
            beats.object = note.id.0;
            write_note(&mut text, index, note, line.has_appearance(), &mut beats);
        }
    }
    for (code, (count, object)) in losses.counts {
        let mut diagnostic = Diagnostic::warning(code, loss_message(code, count));
        if let Some(object) = object {
            diagnostic = diagnostic.at(Location::Object {
                chart: chart.id.clone(),
                object,
            });
        }
        diagnostics.push(diagnostic);
    }
    Ok((text, diagnostics))
}

/// Writes beats, counting the ones that had to be rounded.
struct Beats<'a> {
    losses: &'a mut Losses,
    /// The object the beats belong to, for the report.
    object: u64,
    printed: &'a BTreeMap<Rational, (String, bool)>,
}

impl<'a> Beats<'a> {
    fn write(&mut self, beat: Rational) -> &'a str {
        // The only callers iterate the same tempo, motion and notes used to build this table.
        let (text, exact) = &self.printed[&beat];
        if !*exact {
            self.losses.add("pec.export.beat_rounded", self.object);
        }
        text
    }
}

fn write_line(text: &mut String, index: usize, prepared: &ExportLine<'_>, motion: Motion, beats: &mut Beats<'_>) {
    let line = prepared.source;
    let id = line.id.0;
    let non_empty = line.layers.iter().filter(|layer| !is_empty(layer)).count();
    if non_empty > 1 {
        beats.losses.add("pec.export.layers", id);
    }
    if line.parent.is_some() {
        beats.losses.add("pec.export.parent", id);
    }
    let extended = &line.extended;
    if !(extended.scale_x.is_empty()
        && extended.scale_y.is_empty()
        && extended.color.is_empty()
        && extended.text.is_empty()
        && extended.incline.is_empty()
        && extended.gif.is_none()
        && extended.paint.is_none())
    {
        beats.losses.add("pec.export.extended", id);
    }
    if line.controls != Default::default() {
        beats.losses.add("pec.export.controls", id);
    }
    if !line.name.is_empty()
        || line.texture.is_some()
        || line.attach_ui.is_some()
        || line.z_order != 0
        || !line.is_cover
        || line.bpm_factor != 1.0
        || !line.extensions.is_empty()
    {
        beats.losses.add("pec.export.line_looks", id);
    }
    let Motion {
        position,
        rotation,
        opacity,
        speeds,
    } = motion;
    if position.approximated > 0 {
        beats.losses.add("pec.export.easing", id);
    }
    for step in position.steps {
        match step {
            Step::Set { beat, values } => {
                let beat = beats.write(beat);
                let (x, y) = (from_rpe(Property::X, values[0]), from_rpe(Property::Y, values[1]));
                let _ = writeln!(text, "cp {index} {beat} {} {}", number(x), number(y));
            }
            Step::Tween {
                start,
                end,
                values,
                curve,
            } => {
                let (start, end) = (beats.write(start), beats.write(end));
                let (x, y) = (from_rpe(Property::X, values[0]), from_rpe(Property::Y, values[1]));
                let curve = curve_to_id(curve);
                let _ = writeln!(text, "cm {index} {start} {end} {} {} {curve}", number(x), number(y));
            }
        }
    }

    if rotation.approximated > 0 {
        beats.losses.add("pec.export.easing", id);
    }
    for _ in 0..opacity.approximated {
        beats.losses.add("pec.export.fade_curve", id);
    }
    for (property, sampled, set, tween) in [
        (Property::Rotate, rotation, "cd", "cr"),
        (Property::Alpha, opacity, "ca", "cf"),
    ] {
        for step in sampled.steps {
            match step {
                Step::Set { beat, values } => {
                    let beat = beats.write(beat);
                    let _ = writeln!(text, "{set} {index} {beat} {}", number(from_rpe(property, values[0])));
                }
                Step::Tween {
                    start,
                    end,
                    values,
                    curve,
                } => {
                    let (start, end) = (beats.write(start), beats.write(end));
                    let value = number(from_rpe(property, values[0]));
                    if property == Property::Rotate {
                        let _ = writeln!(text, "{tween} {index} {start} {end} {value} {}", curve_to_id(curve));
                    } else {
                        let _ = writeln!(text, "{tween} {index} {start} {end} {value}");
                    }
                }
            }
        }
    }
    for (beat, value) in speeds {
        let beat = beats.write(beat);
        let _ = writeln!(text, "cv {index} {beat} {}", number(from_rpe(Property::Speed, value)));
    }
}

fn is_empty(layer: &EventLayer) -> bool {
    layer.move_x.is_empty()
        && layer.move_y.is_empty()
        && layer.rotate.is_empty()
        && layer.alpha.is_empty()
        && layer.speed.is_empty()
}

fn write_note(text: &mut String, index: usize, note: &LineNote, has_appearance: bool, beats: &mut Beats<'_>) {
    let command = match note.kind {
        LineNoteKind::Tap => "n1",
        LineNoteKind::Hold => "n2",
        LineNoteKind::Flick => "n3",
        LineNoteKind::Drag => "n4",
    };
    let beat = beats.write(note.beat);
    let end = if note.kind == LineNoteKind::Hold {
        format!(" {}", beats.write(note.end_beat))
    } else {
        String::new()
    };
    let x = number(note.position_x / RPE_HALF_WIDTH * NOTE_UNIT);
    let above = u8::from(note.side == LineSide::Above);
    let fake = u8::from(note.is_fake);
    let _ = writeln!(text, "{command} {index} {beat}{end} {x} {above} {fake}");
    let _ = writeln!(text, "# {}", number(note.speed));
    let _ = writeln!(text, "& {}", number(note.size));
    if note.judge_area != 1.0
        || note.y_offset != 0.0
        || (!has_appearance && note.visible_time < 999_999.0)
        || note.alpha != 255.0
        || note.hitsound.is_some()
        || note.tint.is_some()
        || note.hit_effect_tint.is_some()
        || !note.extensions.is_empty()
    {
        beats.losses.add("pec.export.note_looks", note.id.0);
    }
}

#[cfg(test)]
mod tests {
    use urg_urc::line::{EventValue, JudgeLine, LinePlayfield};
    use urg_urc::{ChartFormat, Document, ExportOptions, Extensions, ObjectId};

    use super::*;
    use crate::Pec;

    const SAMPLE: &str = include_str!("../../../../tests/samples/pec/features/chart.pec");

    fn beat(value: i64) -> Rational {
        Rational::from_integer(value)
    }

    fn event(start: i64, end: i64, from: f64, to: f64, curve: EasingCurve) -> Event {
        Event {
            start: beat(start),
            end: beat(end),
            from: EventValue::Number(from),
            to: EventValue::Number(to),
            easing: Easing {
                curve,
                range: None,
                bezier: None,
                expression: None,
            },
            extensions: Extensions::new(),
        }
    }

    fn line(layers: Vec<EventLayer>) -> JudgeLine {
        JudgeLine {
            attach_ui: None,
            id: ObjectId(1),
            name: String::new(),
            texture: None,
            parent: None,
            rotate_with_parent: false,
            offset_axes: Default::default(),
            z_order: 0,
            is_cover: true,
            bpm_factor: 1.0,
            layers,
            judge_layers: None,
            extended: Default::default(),
            controls: Default::default(),
            notes: Vec::new(),
            extensions: Extensions::new(),
        }
    }

    fn write(lines: Vec<JudgeLine>) -> (String, Vec<String>) {
        let mut chart = Chart::new("chart", beat(120));
        chart.lines = Some(LinePlayfield {
            lines,
            line_length: crate::LINE_LENGTH,
            ..LinePlayfield::default()
        });
        let (text, diagnostics) = write_chart(&chart).expect("the chart writes");
        (
            text,
            diagnostics.into_iter().map(|diagnostic| diagnostic.code).collect(),
        )
    }

    /// The commands after the offset and BPM lines.
    fn commands(text: &str) -> Vec<&str> {
        text.lines().skip(2).collect()
    }

    #[test]
    fn the_sample_reads_back_the_same_and_writes_the_same_text() {
        let first = Pec.import(SAMPLE.as_bytes()).unwrap().document;
        let written = Pec.export(&first, &ExportOptions::default()).unwrap();
        assert!(written.diagnostics.is_empty(), "{:?}", written.diagnostics);
        let second = Pec.import(&written.bytes).unwrap();
        assert!(second.diagnostics.is_empty(), "{:?}", second.diagnostics);
        let again = Pec.export(&second.document, &ExportOptions::default()).unwrap();
        assert_eq!(
            String::from_utf8(again.bytes).unwrap(),
            String::from_utf8(written.bytes).unwrap()
        );
        let (a, b) = (&first.charts[0], &second.document.charts[0]);
        assert_eq!(a.timing, b.timing);
        let (a, b) = (&a.lines.as_ref().unwrap().lines, &b.lines.as_ref().unwrap().lines);
        assert_eq!(a.len(), b.len());
        for (a, b) in a.iter().zip(b) {
            let ids = |line: &JudgeLine| -> Vec<LineNote> {
                line.notes
                    .iter()
                    .map(|note| LineNote {
                        id: ObjectId(0),
                        ..note.clone()
                    })
                    .collect()
            };
            assert_eq!(ids(a), ids(b));
            assert_eq!(a.layers, b.layers);
        }
    }

    #[test]
    fn phira_gets_all_required_tracks_for_stationary_and_moving_lines() {
        let moving = EventLayer {
            speed: vec![event(0, 0, 10.0, 10.0, EasingCurve::Linear)],
            ..EventLayer::default()
        };
        let (text, codes) = write(vec![
            line(Vec::new()),
            line(vec![EventLayer::default()]),
            line(vec![moving]),
        ]);
        for i in 0..3 {
            for (key, default) in [("cp", "1024 700"), ("cd", "0"), ("ca", "0")] {
                assert!(
                    commands(&text).contains(&format!("{key} {i} 0 {default}").as_str()),
                    "{text}"
                );
            }
        }
        let speeds: Vec<_> = commands(&text).into_iter().filter(|s| s.starts_with("cv ")).collect();
        let speed = number(from_rpe(Property::Speed, 10.0));
        assert_eq!(speeds, ["cv 0 0 0", "cv 1 0 0", &format!("cv 2 0 {speed}")]);
        assert!(codes.is_empty());
        let read = Pec.import(text.as_bytes()).unwrap().document;
        assert_eq!(write_chart(&read.charts[0]).unwrap().0, text);
    }

    #[test]
    fn offset_and_tempo_are_written_back() {
        let mut chart = Chart::new("chart", beat(150));
        chart.timing.offset = Rational::new(1, 4).unwrap();
        chart.lines = Some(LinePlayfield::default());
        let (text, _) = write_chart(&chart).unwrap();
        // Phira plays PEC 0.15 seconds early, so 0.25 seconds is written as 400 milliseconds.
        assert_eq!(text, "400\nbp 0 150\n");
        assert!(write_chart(&Chart::new("ring", beat(120))).is_err());
    }

    #[test]
    fn x_and_y_events_that_do_not_line_up_are_split() {
        let layer = EventLayer {
            move_x: vec![event(0, 4, 0.0, 675.0, EasingCurve::Linear)],
            move_y: vec![event(2, 6, 0.0, 450.0, EasingCurve::Linear)],
            ..EventLayer::default()
        };
        let (text, codes) = write(vec![line(vec![layer])]);
        assert_eq!(
            commands(&text),
            [
                "cp 0 0 1024 700",
                "cm 0 0 2 1536 700 1",
                "cm 0 2 4 2048 1050 1",
                "cm 0 4 6 2048 1400 1",
                "cd 0 0 0",
                "ca 0 0 0",
                "cv 0 0 0"
            ]
        );
        // Splitting linear changes is exact.
        assert!(codes.is_empty(), "{codes:?}");
    }

    #[test]
    fn curves_stay_when_one_event_covers_a_stretch_and_are_reported_when_split() {
        let curved = |curve| EventLayer {
            move_x: vec![event(0, 4, 0.0, 675.0, curve)],
            move_y: vec![event(0, 4, 0.0, 450.0, curve)],
            rotate: vec![event(0, 4, 0.0, 90.0, curve)],
            ..EventLayer::default()
        };
        let (text, codes) = write(vec![line(vec![curved(EasingCurve::SineOut)])]);
        let id = curve_to_id(EasingCurve::SineOut);
        assert!(
            commands(&text).contains(&format!("cm 0 0 4 2048 1400 {id}").as_str()),
            "{text}"
        );
        assert!(
            commands(&text).contains(&format!("cr 0 0 4 90 {id}").as_str()),
            "{text}"
        );
        assert!(codes.is_empty(), "{codes:?}");

        let mut split = curved(EasingCurve::SineOut);
        split.move_y = vec![event(2, 4, 0.0, 450.0, EasingCurve::Linear)];
        let (_, codes) = write(vec![line(vec![split])]);
        assert_eq!(codes, ["pec.export.easing"]);
    }

    #[test]
    fn layers_are_added_together() {
        let first = EventLayer {
            move_x: vec![event(0, 0, 100.0, 100.0, EasingCurve::Linear)],
            alpha: vec![event(0, 0, 200.0, 200.0, EasingCurve::Linear)],
            ..EventLayer::default()
        };
        let second = EventLayer {
            move_x: vec![event(0, 0, 50.0, 50.0, EasingCurve::Linear)],
            ..EventLayer::default()
        };
        let (text, codes) = write(vec![line(vec![first, second])]);
        let x = number(from_rpe(Property::X, 150.0));
        assert_eq!(
            commands(&text),
            [format!("cp 0 0 {x} 700").as_str(), "cd 0 0 0", "ca 0 0 200", "cv 0 0 0"]
        );
        assert_eq!(codes, ["pec.export.layers"]);
    }

    #[test]
    fn scrolling_starts_at_zero_even_when_the_first_speed_key_is_later() {
        let speed = |value| number(from_rpe(Property::Speed, value));
        let layer = |start, end, from, to| EventLayer {
            speed: vec![event(start, end, from, to, EasingCurve::Linear)],
            ..EventLayer::default()
        };
        let (text, codes) = write(vec![
            line(vec![layer(3, 3, 8.0, 8.0), layer(4, 4, 2.0, 2.0)]),
            line(vec![layer(2, 4, 4.0, 10.0)]),
            line(vec![layer(-1, -1, 6.0, 6.0)]),
        ]);
        let speeds: Vec<_> = commands(&text).into_iter().filter(|s| s.starts_with("cv ")).collect();
        let mut expected = vec![format!("cv 0 0 {}", speed(10.0)), format!("cv 1 0 {}", speed(4.0))];
        for piece in 0..16 {
            let at = number(2.0 + f64::from(piece) / 8.0);
            expected.push(format!(
                "cv 1 {at} {}",
                speed(4.0 + 6.0 * f64::from(2 * piece + 1) / 32.0)
            ));
        }
        expected.extend([format!("cv 1 4 {}", speed(10.0)), format!("cv 2 -1 {}", speed(6.0))]);
        assert_eq!(speeds, expected);
        assert!(codes.iter().any(|code| code == "pec.export.speed_tween"));
        let read = Pec.import(text.as_bytes()).unwrap().document;
        assert_eq!(write_chart(&read.charts[0]).unwrap().0, text);
    }

    #[test]
    fn a_delayed_speed_ramp_keeps_its_scroll_distance_across_tempo_changes() {
        use urg_urc::scroll::Scroll;

        let input = b"650\nbp 0 120\nbp 4 240\nbp 6 180\nbp 8 60\nn2 0 2 7 0 1 0\n";
        let scroll = |chart: &Chart| {
            let line = &chart.lines.as_ref().unwrap().lines[0];
            Scroll::new(&line.layers, &chart.timing.tempo)
        };
        for (from, to) in [(5.85, 17.55), (17.55, 5.85), (-11.7, 11.7)] {
            let mut document = Pec.import(input).unwrap().document;
            let chart = &mut document.charts[0];
            let layer = &mut chart.lines.as_mut().unwrap().lines[0].layers[0];
            let speed = |value| Property::Speed.to_rpe(value);
            layer.speed = vec![
                event(2, 6, speed(from), speed(to), EasingCurve::Linear),
                event(6, 6, 0.0, 0.0, EasingCurve::Linear),
            ];
            let source = scroll(chart);
            let (written, diagnostics) = write_chart(chart).unwrap();
            assert_eq!(diagnostics.len(), 1);
            assert_eq!(diagnostics[0].code, "pec.export.speed_tween");
            let restored = Pec.import(written.as_bytes()).unwrap().document;
            let target = &restored.charts[0];
            assert_eq!(target.timing, chart.timing);
            assert_eq!(
                target.lines.as_ref().unwrap().lines[0].notes,
                chart.lines.as_ref().unwrap().lines[0].notes
            );
            let actual = scroll(target);
            // The two halves of the ramp take one second and half a second respectively.
            for at in [1, 2, 4, 6, 7, 8] {
                let distance = actual.distance(beat(at));
                let expected = source.distance(beat(at));
                assert!(
                    (distance - expected).abs() < 1e-8,
                    "beat {at}: {distance} vs {expected}"
                );
            }
            assert_eq!(write_chart(target).unwrap().0, written);
        }
    }

    #[test]
    fn gradual_speed_and_curved_fades_are_approximated() {
        let layer = EventLayer {
            speed: vec![event(0, 2, 0.0, 10.0, EasingCurve::Linear)],
            alpha: vec![event(0, 2, 0.0, 255.0, EasingCurve::QuadIn)],
            ..EventLayer::default()
        };
        let (text, codes) = write(vec![line(vec![layer])]);
        let speed = |value| number(from_rpe(Property::Speed, value));
        // Both become sixteen pieces: the fade follows its curve at each piece's end, and each speed step is the
        // average over its piece (D821).
        let beat = |piece: i32| number(f64::from(piece) / 8.0);
        let mut expected = vec![
            "cp 0 0 1024 700".to_owned(),
            "cd 0 0 0".to_owned(),
            "ca 0 0 0".to_owned(),
        ];
        for piece in 1..=16 {
            let alpha = 255.0 * (f64::from(piece) / 16.0).powi(2);
            expected.push(format!("cf 0 {} {} {}", beat(piece - 1), beat(piece), number(alpha)));
        }
        for piece in 0..16 {
            expected.push(format!(
                "cv 0 {} {}",
                beat(piece),
                speed(10.0 * f64::from(2 * piece + 1) / 32.0)
            ));
        }
        expected.push(format!("cv 0 2 {}", speed(10.0)));
        assert_eq!(commands(&text), expected);
        assert_eq!(codes, ["pec.export.fade_curve", "pec.export.speed_tween"]);
    }

    #[test]
    fn a_speed_set_where_the_next_one_begins_is_left_out_and_the_chart_reads_back_the_same() {
        let layer = EventLayer {
            speed: vec![
                event(0, 2, 10.0, 10.0, EasingCurve::Linear),
                event(2, 4, 10.0, 5.0, EasingCurve::Linear),
                event(4, 4, 0.0, 0.0, EasingCurve::Linear),
            ],
            ..EventLayer::default()
        };
        let (text, _) = write(vec![line(vec![layer])]);
        let speed = |value| number(from_rpe(Property::Speed, value));
        let mut expected = vec![
            "cp 0 0 1024 700".to_owned(),
            "cd 0 0 0".to_owned(),
            "ca 0 0 0".to_owned(),
            format!("cv 0 0 {}", speed(10.0)),
        ];
        for piece in 0..16 {
            let at = number(2.0 + f64::from(piece) / 8.0);
            expected.push(format!(
                "cv 0 {at} {}",
                speed(10.0 - 5.0 * f64::from(2 * piece + 1) / 32.0)
            ));
        }
        expected.push(format!("cv 0 4 {}", speed(0.0)));
        assert_eq!(commands(&text), expected);
        let read = Pec.import(text.as_bytes()).unwrap().document;
        assert_eq!(write_chart(&read.charts[0]).unwrap().0, text);
    }

    #[test]
    fn notes_are_written_after_the_lines_with_their_speed_and_size() {
        let mut target = line(Vec::new());
        let note = |id, kind, beat_value: Rational| LineNote {
            tint: None,
            hit_effect_tint: None,
            id: ObjectId(id),
            kind,
            beat: beat_value,
            end_beat: beat_value,
            position_x: 337.5,
            side: LineSide::Below,
            is_fake: false,
            speed: 1.5,
            size: 1.0,
            judge_area: 1.0,
            y_offset: 0.0,
            visible_time: 999_999.0,
            alpha: 255.0,
            hitsound: None,
            extensions: Extensions::new(),
        };
        let mut hold = note(3, LineNoteKind::Hold, beat(1));
        hold.end_beat = beat(2);
        hold.is_fake = true;
        hold.alpha = 0.0;
        target.notes = vec![hold, note(2, LineNoteKind::Drag, Rational::new(1, 3).unwrap())];
        let (text, codes) = write(vec![target]);
        assert_eq!(
            commands(&text),
            [
                "cp 0 0 1024 700",
                "cd 0 0 0",
                "ca 0 0 0",
                "cv 0 0 0",
                "n4 0 0.333333 512 0 0",
                "# 1.5",
                "& 1",
                "n2 0 1 2 512 0 1",
                "# 1.5",
                "& 1"
            ]
        );
        assert_eq!(codes, ["pec.export.beat_rounded", "pec.export.note_looks"]);
    }

    #[test]
    fn lost_line_features_are_reported() {
        let mut child = line(Vec::new());
        child.parent = Some(ObjectId(1));
        child.name = "child".into();
        child.extended.scale_x = vec![event(0, 1, 1.0, 2.0, EasingCurve::Linear)];
        let (_, codes) = write(vec![line(Vec::new()), child]);
        assert_eq!(
            codes,
            ["pec.export.extended", "pec.export.line_looks", "pec.export.parent"]
        );
        let mut rpe = Chart::new("chart", beat(120));
        rpe.lines = Some(LinePlayfield {
            lines: vec![line(Vec::new())],
            ..LinePlayfield::default()
        });
        let (_, diagnostics) = write_chart(&rpe).expect("the chart writes");
        let codes: Vec<_> = diagnostics.iter().map(|diagnostic| diagnostic.code.as_str()).collect();
        assert_eq!(codes, ["pec.export.line_length"], "RPE's shorter lines cannot be kept");
    }

    #[test]
    fn only_emitted_beats_can_collide_with_a_note() {
        let mut source = Pec.import(b"150\nbp 0 120\ncv 0 0 1\nn1 0 1 0 1 0\n").unwrap();
        let chart = &mut source.document.charts[0];
        let (expected, _) = write_chart(chart).unwrap();
        let after_one = Rational::new(1_000_000_000_000_000_001, 1_000_000_000_000_000_000).unwrap();
        let layer = &mut chart.lines.as_mut().unwrap().lines[0].layers[0];
        // A constant has no end command, and the first positive cv moves to beat zero.
        layer.speed[0].start = after_one;
        layer.speed[0].end = beat(4);
        for track in [
            &mut layer.move_x,
            &mut layer.move_y,
            &mut layer.rotate,
            &mut layer.alpha,
        ] {
            let mut constant = event(0, 1, 0.0, 0.0, EasingCurve::Linear);
            constant.end = after_one;
            *track = vec![constant];
        }
        let (text, diagnostics) = write_chart(chart).unwrap();
        assert_eq!(text, expected);
        assert!(diagnostics.is_empty(), "{diagnostics:?}");
        let layer = &mut chart.lines.as_mut().unwrap().lines[0].layers[0];
        layer.move_x[0].to = EventValue::Number(5.0);
        assert!(matches!(write_chart(chart), Err(FormatError::Overflow(_))));
    }

    #[test]
    fn phira_precision_is_checked_on_distinct_written_keys_only() {
        for source in [
            "150\nbp 0 120\nbp 64 0.00012\nbp 64.000001 120\nn1 0 65 0 1 0\n",
            "150\nbp 0 120\nn2 0 -64.000001 -64 0 1 0\nn2 0 64 64.000001 0 1 0\n",
            "150\nbp 0 120\ncp 0 64 1024 700\ncm 0 64 64.000001 1025 700 1\nn1 0 65 0 1 0\n",
        ] {
            let chart = &Pec.import(source.as_bytes()).unwrap().document.charts[0];
            let (text, diagnostics) = write_chart(chart).unwrap();
            assert!(text.contains("64.000001 "), "{text}");
            assert_eq!(diagnostics.len(), 1, "{diagnostics:?}");
            assert_eq!(diagnostics[0].code, "pec.export.phira_beat_collision");
            let restored = Pec.import(text.as_bytes()).unwrap();
            assert_eq!(write_chart(&restored.document.charts[0]).unwrap().0, text);
        }
        let source = b"150\nbp 0 120\nbp 64.1 130\nn2 0 64.1 64.2 0 1 0\nn1 0 64.1 0 1 0\n";
        let (_, diagnostics) = write_chart(&Pec.import(source).unwrap().document.charts[0]).unwrap();
        assert!(diagnostics.is_empty(), "{diagnostics:?}");
    }

    #[test]
    fn phira_reads_the_printed_decimal_without_an_intermediate_double() {
        // The double rounds to an exact f32 midpoint. Its shortest decimal is above that midpoint.
        let source = b"150\nbp 0 120\nn2 0 64.00000381469727 64.000004 0 1 0\n";
        let chart = &Pec.import(source).unwrap().document.charts[0];
        let (text, diagnostics) = write_chart(chart).unwrap();
        assert!(text.contains("n2 0 64.00000381469727 64.000004 "), "{text}");
        assert_eq!(diagnostics.len(), 1, "{diagnostics:?}");
        assert_eq!(diagnostics[0].code, "pec.export.phira_beat_collision");
        assert!(diagnostics[0].message.contains("64.00000381469727 and 64.000004"));
    }

    #[test]
    fn close_tempo_keys_hold_ends_and_motion_stay_distinct_on_readback() {
        let source = b"150.0000001\nbp 0 120\nbp 0.0000001 240.0000002\n\
            cp 0 0 1024 700\ncm 0 0.3333332 0.3333334 1025 700 1\n\
            n2 0 0.3333332 0.3333334 0 1 1\nn1 0 4 0 1 0\n";
        let first = Pec.import(source).unwrap();
        assert!(first.diagnostics.is_empty(), "{:?}", first.diagnostics);
        let (text, diagnostics) = write_chart(&first.document.charts[0]).unwrap();
        let restored = Pec.import(text.as_bytes()).unwrap();
        let chart = &restored.document.charts[0];
        assert_eq!(chart.timing.tempo, first.document.charts[0].timing.tempo, "{text}");
        assert_eq!(chart.timing.offset, first.document.charts[0].timing.offset);
        assert!(diagnostics.is_empty(), "{diagnostics:?}");
        assert!(restored.diagnostics.is_empty(), "{:?}", restored.diagnostics);
        let line = &chart.lines.as_ref().unwrap().lines[0];
        let hold = &line.notes[0];
        assert!(hold.is_fake && hold.end_beat > hold.beat);
        let motion = line.layers[0].move_x.iter().find(|e| e.start == hold.beat).unwrap();
        assert_eq!(motion.end, hold.end_beat);
        assert_eq!(write_chart(chart).unwrap().0, text);
    }

    #[test]
    fn a_repeating_fraction_cannot_cross_a_nearby_exact_decimal() {
        let mut source = Pec.import(b"150\nbp 0 120\nn2 0 0.3333332 1 0 1 0\n").unwrap();
        let chart = &mut source.document.charts[0];
        chart.lines.as_mut().unwrap().lines[0].notes[0].end_beat = Rational::new(1, 3).unwrap();
        let (text, diagnostics) = write_chart(chart).unwrap();
        assert!(text.contains("n2 0 0.3333332 0.3333333333333333 "), "{text}");
        assert_eq!(diagnostics.len(), 1);
        assert_eq!(diagnostics[0].code, "pec.export.beat_rounded");
        let restored = Pec.import(text.as_bytes()).unwrap();
        assert!(restored.diagnostics.is_empty());
        assert_eq!(write_chart(&restored.document.charts[0]).unwrap().0, text);
    }

    #[test]
    fn a_positive_bpm_below_half_a_micro_unit_never_becomes_zero() {
        let first = Pec.import(b"150\nbp 0 0.0000001\nn1 0 1 0 1 0\n").unwrap();
        let (text, diagnostics) = write_chart(&first.document.charts[0]).unwrap();
        assert!(diagnostics.is_empty());
        assert!(text.contains("bp 0 0.0000001\n"), "{text}");
        let restored = Pec.import(text.as_bytes()).unwrap();
        assert_eq!(first.document.charts[0].timing, restored.document.charts[0].timing);
    }

    #[test]
    fn tempo_and_offset_losses_are_visible_to_strict_export() {
        let mut chart = Chart::new("chart", Rational::new(360, 7).unwrap());
        chart.lines = Some(LinePlayfield {
            line_length: crate::LINE_LENGTH,
            ..LinePlayfield::default()
        });
        chart.timing.offset = Rational::new(-1, 3).unwrap();
        let (_, diagnostics) = write_chart(&chart).unwrap();
        let codes: Vec<_> = diagnostics.iter().map(|item| item.code.as_str()).collect();
        assert_eq!(codes, ["pec.export.offset_rounded", "pec.export.bpm_rounded"]);
    }

    #[test]
    fn unreadable_tempos_and_indistinguishable_beats_fail_before_export() {
        let mut source = Pec.import(b"150\nbp 0 120\nn2 0 1 2 0 1 0\n").unwrap();
        let chart = &mut source.document.charts[0];
        let hold = &mut chart.lines.as_mut().unwrap().lines[0].notes[0];
        hold.beat = Rational::new(3_333_333_333_333_333, 10_000_000_000_000_000).unwrap();
        hold.end_beat = Rational::new(1, 3).unwrap();
        assert!(matches!(write_chart(chart), Err(FormatError::Overflow(_))));
        let mut tiny = Chart::new("tiny", Rational::new(1, i128::MAX).unwrap());
        tiny.lines = Some(LinePlayfield::default());
        assert!(matches!(write_chart(&tiny), Err(FormatError::Overflow(_))));
    }

    #[test]
    fn numbers_have_at_most_six_decimals() {
        assert_eq!(number(1_500.000_000_000_2), "1500");
        assert_eq!(number(-0.000_000_1), "0");
        assert_eq!(number(0.125), "0.125");
        assert_eq!(number(-2.5), "-2.5");
        assert_eq!(number(1.0 / 3.0), "0.333333");
        let document = Document::new();
        assert!(Pec.export(&document, &ExportOptions::default()).is_err());
        let options = ExportOptions {
            chart: Some("missing".into()),
        };
        assert!(matches!(
            Pec.export(&document, &options),
            Err(FormatError::UnknownChart(_))
        ));
    }
}
