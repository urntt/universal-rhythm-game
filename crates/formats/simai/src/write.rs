//! Writing the note text of one difficulty.
//!
//! The writer produces canonical text: one `(bpm)` per tempo change, the coarsest division that reaches each
//! timing point, one line per measure, and a fixed order of note modifiers. Reading the output gives back the same
//! notes, but not necessarily the same characters as the original file.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use urg_core::{Diagnostic, Location, Rational, Span, TempoMap};
use urg_urc::ring::{
    Key, NoteModifiers, PathStep, RingNote, RingNoteKind, RingPlayfield, SlideDuration, SlideHead, SlideShape,
    SlideTrack, SpeedTarget, TapStyle, TouchGroup,
};

use crate::FORMAT_ID;
use crate::parse::{Comment, Signature};

fn gcd(mut a: i128, mut b: i128) -> i128 {
    a = a.abs();
    b = b.abs();
    while b != 0 {
        (a, b) = (b, a % b);
    }
    a
}

/// The largest number MajSimai 3.0 reads in `{division}` and `[division:count]`. A larger one makes it skip the note
/// without a word, so the writer rounds instead.
const MAX_NUMBER: i128 = i32::MAX as i128;
/// The grid, in steps per beat, that times and lengths are rounded to when their numbers would be too large: one
/// 1536th note.
const ROUNDING_STEPS: i128 = 384;

struct Writer<'a> {
    tempo: &'a TempoMap,
    chart: &'a str,
    diagnostics: Vec<Diagnostic>,
    rounded: usize,
}

impl Writer<'_> {
    fn inexact(&mut self, what: &str, value: Rational, object: Option<u64>) -> String {
        let text = format!("{}", value.to_f64());
        let diagnostic = Diagnostic::warning(
            "simai.export.inexact_number",
            format!("{what} {value} has no exact decimal form; wrote {text}"),
        );
        self.diagnostics.push(match object {
            Some(object) => diagnostic.at(Location::Object {
                chart: self.chart.to_owned(),
                object,
            }),
            None => diagnostic,
        });
        text
    }

    fn decimal(&mut self, what: &str, value: Rational, object: Option<u64>) -> String {
        value
            .to_decimal_string()
            .unwrap_or_else(|| self.inexact(what, value, object))
    }

    /// Writes beats as `division:count`, rounding to the nearest 1/[`ROUNDING_STEPS`] beat when a number would be too
    /// large for MajSimai.
    fn ratio(&mut self, beats: Rational) -> String {
        let parts = |beats: Rational| {
            let (p, q) = (beats.numer(), beats.denom());
            // A denominator too large to quadruple is too large to write, so it is rounded below.
            let Some(division) = q.checked_mul(4) else {
                return (i128::MAX, 1);
            };
            let g = gcd(division, p).max(1);
            (division / g, p / g)
        };
        let (mut division, mut count) = parts(beats);
        if division > MAX_NUMBER || count > MAX_NUMBER {
            let step = Rational::new(1, ROUNDING_STEPS).unwrap_or(Rational::ONE);
            let rounded = beats.round_to(ROUNDING_STEPS).unwrap_or(beats).max(step);
            (division, count) = parts(rounded);
            self.rounded += 1;
        }
        format!("{division}:{count}")
    }

    /// Turns a length that follows the tempo map into one Simai can write.
    fn normalize(&self, span: Span, start: Rational) -> Span {
        match span {
            Span::Beats(beats) => {
                let bpm = self.tempo.bpm_at(start);
                let end = start.checked_add(beats).unwrap_or(start);
                let changes_inside = self
                    .tempo
                    .changes()
                    .iter()
                    .any(|change| change.beat > start && change.beat < end);
                if changes_inside {
                    span.seconds_from(start, self.tempo)
                        .map_or(Span::FixedTempo { beats, bpm }, Span::Seconds)
                } else {
                    Span::FixedTempo { beats, bpm }
                }
            }
            other => other,
        }
    }

    fn hold_bracket(&mut self, span: Span, beat: Rational, object: u64) -> String {
        if span.is_zero() {
            return String::new();
        }
        let here = self.tempo.bpm_at(beat);
        match self.normalize(span, beat) {
            Span::FixedTempo { beats, bpm } if bpm == here => format!("[{}]", self.ratio(beats)),
            Span::FixedTempo { beats, bpm } => {
                format!("[{}#{}]", self.decimal("BPM", bpm, Some(object)), self.ratio(beats))
            }
            Span::Seconds(seconds) | Span::Beats(seconds) => {
                format!("[#{}]", self.decimal("length", seconds, Some(object)))
            }
        }
    }

    /// Writes a movement time for a bracket whose wait is given separately or ignored.
    fn duration_part(&mut self, span: Span, here: Rational, object: u64) -> String {
        match span {
            Span::FixedTempo { beats, bpm } if bpm == here => self.ratio(beats),
            Span::FixedTempo { beats, bpm } => {
                format!("{}#{}", self.decimal("BPM", bpm, Some(object)), self.ratio(beats))
            }
            Span::Seconds(seconds) | Span::Beats(seconds) => self.decimal("length", seconds, Some(object)),
        }
    }

    fn slide_bracket(&mut self, wait: Span, duration: Span, beat: Rational, object: u64) -> String {
        let here = self.tempo.bpm_at(beat);
        let wait = self.normalize(wait, beat);
        let moving = wait.end_beat(beat, self.tempo).unwrap_or(beat);
        let duration = self.normalize(duration, moving);
        match (wait, duration) {
            (
                Span::FixedTempo { beats, bpm },
                Span::FixedTempo {
                    beats: length,
                    bpm: same,
                },
            ) if beats == Rational::ONE && bpm == same => {
                if bpm == here {
                    format!("[{}]", self.ratio(length))
                } else {
                    format!("[{}#{}]", self.decimal("BPM", bpm, Some(object)), self.ratio(length))
                }
            }
            (Span::FixedTempo { beats, bpm }, Span::Seconds(seconds)) if beats == Rational::ONE => {
                format!(
                    "[{}#{}]",
                    self.decimal("BPM", bpm, Some(object)),
                    self.decimal("length", seconds, Some(object))
                )
            }
            (wait, duration) => {
                let seconds = wait.seconds_from(beat, self.tempo).unwrap_or(Rational::ZERO);
                let wait = self.decimal("wait", seconds, Some(object));
                let part = self.duration_part(duration, here, object);
                format!("[{wait}##{part}]")
            }
        }
    }

    fn shape(from: Key, shape: &SlideShape) -> String {
        let text = match shape {
            SlideShape::Straight => "-",
            SlideShape::ThroughCenter => "v",
            SlideShape::Arc { clockwise } => {
                if *clockwise == from.is_upper_half() {
                    ">"
                } else {
                    "<"
                }
            }
            SlideShape::CenterLoop { clockwise: true } => "q",
            SlideShape::CenterLoop { clockwise: false } => "p",
            SlideShape::WideLoop { clockwise: true } => "qq",
            SlideShape::WideLoop { clockwise: false } => "pp",
            SlideShape::Zigzag { mirrored: false } => "s",
            SlideShape::Zigzag { mirrored: true } => "z",
            SlideShape::ViaKey => "V",
            SlideShape::Fan => "w",
            SlideShape::Code { steps } => return Self::code(steps),
        };
        text.to_owned()
    }

    /// Writes Slide Code up to and including its `K`. A digit after another one repeats the letter before it, so
    /// `A3A5` is written `A35`.
    fn code(steps: &[PathStep]) -> String {
        let mut text = String::new();
        let mut letter = None;
        for step in steps {
            let (mark, number) = match *step {
                PathStep::Node { area } => match area.group() {
                    TouchGroup::A => ('A', Some(area.index())),
                    TouchGroup::B => ('B', Some(area.index())),
                    _ => ('C', None),
                },
                PathStep::Turn { circle, clockwise } => (if clockwise { 'Q' } else { 'P' }, Some(circle)),
            };
            if letter != Some(mark) || number.is_none() {
                text.push(mark);
            }
            if let Some(number) = number {
                let _ = write!(text, "{number}");
            }
            letter = number.map(|_| mark);
        }
        text.push('K');
        text
    }

    fn modifiers(modifiers: NoteModifiers, ignore_speed: bool) -> String {
        let mut text = String::new();
        for (set, mark) in [
            (modifiers.is_break, 'b'),
            (modifiers.is_ex, 'x'),
            (modifiers.is_mine, 'm'),
            (ignore_speed, 'c'),
        ] {
            if set {
                text.push(mark);
            }
        }
        text
    }

    fn track(&mut self, start: Key, track: &SlideTrack, ignore_speed: bool, beat: Rational, object: u64) -> String {
        let mut text = String::new();
        let mut from = start;
        let marks = Self::modifiers(track.modifiers, ignore_speed);
        let last = track.segments.len().saturating_sub(1);
        let wait = self.normalize(track.wait, beat);
        let mut segment_start = wait.end_beat(beat, self.tempo).unwrap_or(beat);
        for (index, segment) in track.segments.iter().enumerate() {
            text.push_str(&Self::shape(from, &segment.shape));
            if let Some(via) = segment.via {
                let _ = write!(text, "{via}");
            }
            let _ = write!(text, "{}", segment.end);
            if index == last {
                text.push_str(&marks);
            }
            match &track.duration {
                SlideDuration::Total(span) if index == last => {
                    text.push_str(&self.slide_bracket(track.wait, *span, beat, object));
                }
                SlideDuration::PerSegment(spans) => {
                    let span = spans.get(index).copied().unwrap_or(Span::ZERO);
                    let start = segment_start;
                    segment_start = span.end_beat(start, self.tempo).unwrap_or(start);
                    if index == 0 {
                        text.push_str(&self.slide_bracket(track.wait, span, beat, object));
                    } else {
                        let here = self.tempo.bpm_at(beat);
                        let span = self.normalize(span, start);
                        let bracket = match span {
                            Span::FixedTempo { beats, bpm } if bpm == here => self.ratio(beats),
                            Span::FixedTempo { beats, bpm } => {
                                format!("{}#{}", self.decimal("BPM", bpm, Some(object)), self.ratio(beats))
                            }
                            Span::Seconds(seconds) | Span::Beats(seconds) => {
                                format!(
                                    "{}#{}",
                                    self.decimal("BPM", here, Some(object)),
                                    self.decimal("length", seconds, Some(object))
                                )
                            }
                        };
                        let _ = write!(text, "[{bracket}]");
                    }
                }
                SlideDuration::Total(_) => {}
            }
            from = segment.end;
        }
        text
    }

    fn note(&mut self, note: &RingNote) -> String {
        let ignore_speed = note
            .extensions
            .object(FORMAT_ID)
            .and_then(|data| data.get("ignore_speed"))
            .and_then(serde_json::Value::as_bool)
            .unwrap_or(false);
        let marks = Self::modifiers(note.modifiers, ignore_speed);
        let ignore_speed_tracks: Vec<u64> = note
            .extensions
            .object(FORMAT_ID)
            .and_then(|data| data.get("ignore_speed_tracks"))
            .and_then(serde_json::Value::as_array)
            .map(|tracks| tracks.iter().filter_map(serde_json::Value::as_u64).collect())
            .unwrap_or_default();
        match &note.kind {
            RingNoteKind::Tap { key, style } => {
                let style = match style {
                    TapStyle::Ring => "",
                    TapStyle::Star => "$",
                    TapStyle::RotatingStar => "$$",
                };
                format!("{key}{marks}{style}")
            }
            RingNoteKind::Hold { key, duration } => {
                format!("{key}{marks}h{}", self.hold_bracket(*duration, note.beat, note.id.0))
            }
            RingNoteKind::Touch { area, firework } => format!("{area}{marks}{}", if *firework { "f" } else { "" }),
            RingNoteKind::TouchHold {
                area,
                duration,
                firework,
            } => format!(
                "{area}{marks}{}h{}",
                if *firework { "f" } else { "" },
                self.hold_bracket(*duration, note.beat, note.id.0)
            ),
            RingNoteKind::Slide { key, head, tracks } => {
                let head = match head {
                    SlideHead::Star => "",
                    SlideHead::Tap => "@",
                    SlideHead::Hidden { fade_in: true } => "?",
                    SlideHead::Hidden { fade_in: false } => "!",
                };
                let tracks: Vec<String> = tracks
                    .iter()
                    .enumerate()
                    .map(|(index, track)| {
                        let ignore_speed = ignore_speed_tracks.contains(&(index as u64));
                        self.track(*key, track, ignore_speed, note.beat, note.id.0)
                    })
                    .collect();
                format!("{key}{head}{marks}{}", tracks.join("*"))
            }
            RingNoteKind::Raw { format, text } if format == FORMAT_ID => text.clone(),
            RingNoteKind::Raw { format, .. } => {
                self.diagnostics.push(
                    Diagnostic::warning(
                        "simai.export.foreign_raw",
                        format!("skipped a note kept as raw `{format}` text"),
                    )
                    .at(Location::Object {
                        chart: self.chart.to_owned(),
                        object: note.id.0,
                    }),
                );
                String::new()
            }
        }
    }
}

fn pseudo_each(note: &RingNote) -> usize {
    note.extensions
        .object(FORMAT_ID)
        .and_then(|data| data.get("pseudo_each"))
        .and_then(serde_json::Value::as_u64)
        .and_then(|value| usize::try_from(value).ok())
        .unwrap_or(0)
}

/// The longest run of commas the writer keeps in the current division before it switches to a coarser one.
const MAX_GAP_COMMAS: i128 = 64;

/// The most commas one chart may have. A chart that needs more is not written, so that a damaged chart with a note
/// far in the future cannot make the writer run out of memory.
pub const MAX_COMMAS: i128 = 1 << 20;

/// Picks the division for a gap: the current one if it lands exactly, otherwise the coarsest that does.
fn division_for(gap: Rational, current: i128) -> (i128, i128) {
    let fits = |division: i128| {
        let count = gap
            .checked_mul(Rational::new(division, 4).unwrap_or(Rational::ZERO))
            .ok()?;
        count.is_integer().then(|| count.numer())
    };
    if let Some(count) = fits(current).filter(|count| *count <= MAX_GAP_COMMAS) {
        return (current, count);
    }
    let (a, b) = (gap.numer(), gap.denom());
    // A denominator too large to quadruple gives a division the caller rounds.
    let Some(whole) = b.checked_mul(4) else {
        return (i128::MAX, 1);
    };
    let division = whole / gcd(a, whole).max(1);
    (division, fits(division).unwrap_or(1))
}

/// Writes the note text for one chart.
pub fn write_chart(
    chart_id: &str,
    tempo: &TempoMap,
    ring: &RingPlayfield,
    end_beat: Option<Rational>,
    signatures: &[Signature],
    comments: &[Comment],
) -> (String, Vec<Diagnostic>) {
    write_chart_with_trailing_comments(chart_id, tempo, ring, end_beat, signatures, comments, &[])
}

/// Writes a single difficulty and keeps its trailing comments after the end marker.
///
/// The extra lines have no timing. An absent end marker is supplied if needed, so even a trailing
/// `||s3/4` cannot change the meter of the exported chart.
pub fn write_chart_with_trailing_comments(
    chart_id: &str,
    tempo: &TempoMap,
    ring: &RingPlayfield,
    end_beat: Option<Rational>,
    signatures: &[Signature],
    comments: &[Comment],
    trailing_comments: &[String],
) -> (String, Vec<Diagnostic>) {
    let mut writer = Writer {
        tempo,
        chart: chart_id,
        diagnostics: Vec::new(),
        rounded: 0,
    };
    let step = Rational::new(1, 32).unwrap_or(Rational::ZERO);

    let base_beats: BTreeSet<Rational> = ring
        .notes
        .iter()
        .filter(|note| pseudo_each(note) == 0)
        .map(|note| note.beat)
        .collect();
    // beat -> parts (index -> note texts)
    let mut groups: BTreeMap<Rational, BTreeMap<usize, Vec<String>>> = BTreeMap::new();
    for note in &ring.notes {
        if note.beat.is_negative() {
            writer.diagnostics.push(
                Diagnostic::warning("simai.export.negative_beat", "skipped a note before beat 0").at(
                    Location::Object {
                        chart: chart_id.to_owned(),
                        object: note.id.0,
                    },
                ),
            );
            continue;
        }
        let part = pseudo_each(note);
        let base = Rational::from_integer(i64::try_from(part).unwrap_or(0))
            .checked_mul(step)
            .and_then(|offset| note.beat.checked_sub(offset))
            .ok()
            .filter(|base| part > 0 && base_beats.contains(base));
        let text = writer.note(note);
        if text.is_empty() {
            continue;
        }
        match base {
            Some(base) => groups.entry(base).or_default().entry(part).or_default().push(text),
            None => groups.entry(note.beat).or_default().entry(0).or_default().push(text),
        }
    }

    let mut speed: BTreeMap<Rational, Vec<String>> = BTreeMap::new();
    for change in &ring.speed_changes {
        let multiplier = writer.decimal("speed", change.multiplier, None);
        let name = match change.target {
            SpeedTarget::Notes => "HS",
            SpeedTarget::Slides => "SV",
        };
        speed
            .entry(change.beat)
            .or_default()
            .push(format!("<{name}*{multiplier}>"));
    }

    let tempo_at: BTreeMap<Rational, Rational> = tempo.changes().iter().map(|c| (c.beat, c.bpm)).collect();
    let mut positions: BTreeSet<Rational> = groups.keys().copied().collect();
    positions.extend(tempo_at.keys().copied());
    positions.extend(speed.keys().copied().filter(|beat| !beat.is_negative()));
    // An end mark before something else in the chart is out of date, as after an edit that moved notes past it
    // (D241). Rather than drop what lies after it, the end goes right after the last of it.
    let last = positions
        .iter()
        .copied()
        .chain(signatures.iter().map(|signature| signature.beat))
        .chain(comments.iter().map(|comment| comment.beat))
        .max();
    // A bare E terminates a chart only at the start of a token. Appending E directly to a note at
    // the same beat would change e.g. a tap into the unreadable token "1E".
    let is_end_stale = end_beat
        .zip(last)
        .is_some_and(|(end, last)| end < last || groups.contains_key(&end));
    let end_beat = if is_end_stale {
        writer.diagnostics.push(Diagnostic::warning(
            "simai.export.end_moved",
            "the end mark E overlapped a note or came too early and was moved past the last item",
        ));
        None
    } else {
        end_beat
    };
    let mut signature_at: BTreeMap<Rational, Signature> = BTreeMap::new();
    let in_chart =
        |signature: &&Signature| !signature.beat.is_negative() && end_beat.is_none_or(|end| signature.beat <= end);
    for signature in signatures.iter().filter(in_chart) {
        // A later signature at the same beat replaces an earlier one, as it does when MajSimai reads them in order.
        signature_at.insert(signature.beat, *signature);
    }
    positions.extend(signature_at.keys().copied());
    let mut comments_at: BTreeMap<Rational, Vec<&str>> = BTreeMap::new();
    for comment in comments
        .iter()
        .filter(|comment| !comment.beat.is_negative() && end_beat.is_none_or(|end| comment.beat <= end))
    {
        comments_at.entry(comment.beat).or_default().push(&comment.text);
    }
    positions.extend(comments_at.keys().copied());
    if let Some(end) = end_beat {
        positions.insert(end);
    }
    let positions: Vec<Rational> = positions.into_iter().collect();

    let mut text = String::new();
    let mut division: i128 = 0;
    let mut cursor = Rational::ZERO;
    // Where the text has actually reached. It differs from the timing point only after a rounded gap.
    let mut written = Rational::ZERO;
    let mut total: i128 = 0;
    let measure = Rational::from_integer(4);
    for (index, &position) in positions.iter().enumerate() {
        if let Some(signature) = signature_at.get(&position) {
            // The signature is a comment, which runs to the end of its line.
            if !text.is_empty() && !text.ends_with('\n') {
                text.push('\n');
            }
            let _ = writeln!(text, "||s{}/{}", signature.numerator, signature.denominator);
        }
        for comment in comments_at.get(&position).into_iter().flatten() {
            if !text.is_empty() && !text.ends_with('\n') {
                text.push('\n');
            }
            // Protect literal signature-like comments without changing labels such as `||sabi`.
            let comment = comment.replace(['\r', '\n'], " ");
            let space = if crate::parse::signature(&comment).is_some() {
                " "
            } else {
                ""
            };
            let _ = writeln!(text, "||{space}{comment}");
        }
        if let Some(bpm) = tempo_at.get(&position) {
            let bpm = writer.decimal("BPM", *bpm, None);
            let _ = write!(text, "({bpm})");
        }
        let next = positions.get(index + 1).copied();
        let gap = match next {
            Some(next) => next.checked_sub(written).unwrap_or(Rational::ONE),
            None if end_beat == Some(position) => Rational::ZERO,
            None => Rational::from_integer(4)
                .checked_div(Rational::from_integer(division.max(4) as i64))
                .unwrap_or(Rational::ONE),
        };
        let (mut new_division, mut count) = if !gap.is_positive() {
            (division.max(4), 0)
        } else {
            division_for(gap, division.max(1))
        };
        let mut gap = gap;
        // A rounded gap can overshoot the next timing point by a fraction of a step; the next gap then starts there.
        let overshot = next.is_some_and(|next| next > position) && !gap.is_positive();
        // A gap that lands only on a grid finer than the rounding grid and still needs many commas, such as a
        // time from an RPE chart with a denominator in the millions, would fill the chart with commas.
        let crowded = count > MAX_GAP_COMMAS && new_division > 4 * ROUNDING_STEPS;
        if new_division > MAX_NUMBER || overshot || crowded {
            let step = Rational::new(1, ROUNDING_STEPS).unwrap_or(Rational::ONE);
            gap = gap.round_to(ROUNDING_STEPS).unwrap_or(gap).max(step);
            (new_division, count) = division_for(gap, division.max(1));
            writer.rounded += 1;
        }
        written = written.checked_add(gap).unwrap_or(written);
        if new_division != division {
            let _ = write!(text, "{{{new_division}}}");
            division = new_division;
        }
        if let Some(changes) = speed.get(&position) {
            text.push_str(&changes.concat());
        }
        if let Some(parts) = groups.get(&position) {
            let parts: Vec<String> = parts.values().map(|notes| notes.join("/")).collect();
            text.push_str(&parts.join("`"));
        }
        if end_beat == Some(position) && next.is_none() {
            text.push('E');
            break;
        }
        total = total.saturating_add(count);
        if total > MAX_COMMAS {
            writer.diagnostics.push(Diagnostic::error(
                "simai.export.too_long",
                format!("the chart would need more than {MAX_COMMAS} commas; a note or event is probably far too late"),
            ));
            break;
        }
        let comma_step = Rational::from_integer(4)
            .checked_div(Rational::from_integer(division as i64))
            .unwrap_or(Rational::ONE);
        for _ in 0..count {
            text.push(',');
            cursor = cursor.checked_add(comma_step).unwrap_or(cursor);
            if cursor.checked_div(measure).is_ok_and(Rational::is_integer) {
                text.push('\n');
            }
        }
    }
    let needs_end = end_beat.is_none() && !is_end_stale && !trailing_comments.is_empty();
    if needs_end {
        writer.diagnostics.push(Diagnostic::warning(
            "simai.export.end_added",
            "an end mark E was added before the trailing comments",
        ));
    }
    if is_end_stale || needs_end {
        text.push('E');
    }
    if !text.ends_with('\n') {
        text.push('\n');
    }
    for comment in trailing_comments {
        let comment = comment.trim_end().replace(['\r', '\n'], " ");
        let _ = writeln!(text, "||{comment}");
    }
    if writer.rounded > 0 {
        writer.diagnostics.push(Diagnostic::warning(
            "simai.export.rounded",
            format!(
                "{} time(s) or length(s) needed numbers above 2147483647, which MajSimai skips, or many commas on a \
                 grid finer than 1/{ROUNDING_STEPS} beat, and were rounded to the nearest 1/{ROUNDING_STEPS} beat",
                writer.rounded
            ),
        ));
    }
    (text, writer.diagnostics)
}
