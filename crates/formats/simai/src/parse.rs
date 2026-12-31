//! Reading the note text of one difficulty (`&inote_N`).
//!
//! The text is a sequence of timing points separated by commas. Each comma moves the cursor forward by one
//! division of a whole note, `(bpm)` changes the tempo, `{n}` changes the division, and the text between commas
//! holds the notes that start at the cursor.

use std::collections::BTreeMap;

use serde_json::{Map, Value};
use urg_core::{Diagnostic, Location, Rational, Span, TempoChange, TextPosition};
use urg_urc::geometry::code_problem;
use urg_urc::meter::Meter;
use urg_urc::ring::{
    Key, NoteModifiers, PathStep, RingNote, RingNoteKind, SlideDuration, SlideHead, SlideSegment, SlideShape,
    SlideTrack, SpeedChange, SpeedTarget, TapStyle, TouchArea, TouchGroup,
};
use urg_urc::{Extensions, IdAllocator};

use crate::{EXTENSION_VERSION, FORMAT_ID};

/// The tempo for notes before a chart's first `(bpm)` when the file has no usable `&wholebpm` either.
pub(crate) const FALLBACK_BPM: i64 = 120;

/// A parsed difficulty.
#[derive(Debug, Clone, Default)]
pub struct ParsedChart {
    /// Tempo changes in the order they appear, at most one per beat.
    pub tempo: Vec<TempoChange>,
    /// The notes with the position of their text.
    pub notes: Vec<(RingNote, TextPosition)>,
    /// Visual speed changes.
    pub speed_changes: Vec<SpeedChange>,
    /// The beat of the `E` end marker, if the chart has one.
    pub end_beat: Option<Rational>,
    /// Time signatures from `||s3/4` comments, in text order.
    pub signatures: Vec<Signature>,
    /// Other `||` comments, including the text of repaired signatures, in text order.
    pub comments: Vec<Comment>,
    /// Comments following the end marker, without `||` or trailing whitespace. They have no beat.
    pub trailing_comments: Vec<String>,
    /// Problems found.
    pub diagnostics: Vec<Diagnostic>,
}

/// A time signature written as a `||s3/4` comment. It changes how editors draw bar lines, not the timing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Signature {
    /// The beat at which the signature starts.
    pub beat: Rational,
    /// The number of beats in a bar.
    pub numerator: u32,
    /// The note value of one beat.
    pub denominator: u32,
}

impl Signature {
    /// The signature as a URC time signature.
    pub fn meter(&self) -> Meter {
        Meter {
            beat: self.beat,
            numerator: self.numerator,
            denominator: self.denominator,
        }
    }
}

impl From<Meter> for Signature {
    fn from(meter: Meter) -> Self {
        Self {
            beat: meter.beat,
            numerator: meter.numerator,
            denominator: meter.denominator,
        }
    }
}

/// A `||` comment other than a time signature. It is kept so that writing the chart back does not drop the author's
/// notes; it has no effect on play.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Comment {
    /// The beat the text has reached where the comment starts.
    pub beat: Rational,
    /// What follows `||` up to the end of the line, without trailing whitespace.
    pub text: String,
}

/// The value MajSimai uses for a part of a `||s` signature that cannot be read.
const DEFAULT_SIGNATURE_PART: u32 = 4;

/// MajSimai 3.0.1 ignores labels without a slash and parses two whole signed integer fields.
/// Extra fields still leave the first two in effect in lenient mode. URC needs positive parts.
pub(crate) fn signature(comment: &str) -> Option<(u32, u32, bool)> {
    let mut parts = comment.strip_prefix('s')?.split('/');
    let read = |part: &str| part.trim().parse::<i32>().ok().filter(|&n| n > 0).map(|n| n as u32);
    let numerator = read(parts.next()?);
    let denominator = read(parts.next()?);
    let valid = numerator.is_some() && denominator.is_some() && parts.next().is_none();
    Some((
        numerator.unwrap_or(DEFAULT_SIGNATURE_PART),
        denominator.unwrap_or(DEFAULT_SIGNATURE_PART),
        valid,
    ))
}

struct Cursor<'a> {
    chars: Vec<(char, TextPosition)>,
    index: usize,
    section: &'a str,
}

impl Cursor<'_> {
    fn peek(&self, offset: usize) -> Option<char> {
        self.chars.get(self.index + offset).map(|&(c, _)| c)
    }

    /// The next character from `offset` on that is not whitespace. Line breaks are not in the list at all.
    fn peek_visible(&self, offset: usize) -> Option<char> {
        self.chars
            .get(self.index + offset..)?
            .iter()
            .map(|&(c, _)| c)
            .find(|c| !c.is_whitespace())
    }

    fn position(&self) -> TextPosition {
        self.chars
            .get(self.index)
            .map_or(TextPosition { line: 0, column: 0 }, |&(_, p)| p)
    }

    fn location(&self, position: TextPosition) -> Location {
        Location::Text {
            section: Some(self.section.to_owned()),
            position,
        }
    }

    /// The cursor omits line breaks, but a comment marker must consist of two adjacent bars on one line.
    fn starts_comment(&self) -> bool {
        self.peek(0) == Some('|')
            && self
                .chars
                .get(self.index + 1)
                .is_some_and(|&(c, p)| c == '|' && p.line == self.position().line)
    }

    /// Reads past a pair of bars and to the end of this line.
    fn comment(&mut self) -> String {
        let line = self.position().line;
        self.index += 2;
        let start = self.index;
        while self.index < self.chars.len() && self.position().line == line {
            self.index += 1;
        }
        let mut text: String = self.chars[start..self.index].iter().map(|&(c, _)| c).collect();
        text.truncate(text.trim_end().len());
        text
    }

    /// After E even a signature-like line is an inert comment. Never feed this text into the note parser.
    fn read_trailing_comments(&mut self, chart: &mut ParsedChart) {
        let mut ignored = None;
        while let Some(c) = self.peek(0) {
            if self.starts_comment() {
                chart.trailing_comments.push(self.comment());
            } else {
                if !c.is_whitespace() {
                    ignored.get_or_insert(self.position());
                }
                self.index += 1;
            }
        }
        if let Some(position) = ignored {
            chart.diagnostics.push(
                Diagnostic::info(
                    "simai.text_after_end",
                    "non-comment text after the end marker `E` is ignored",
                )
                .at(self.location(position)),
            );
        }
    }

    /// Reads up to (not including) `close`, and moves past it. Returns `None` when `close` never comes.
    fn read_until(&mut self, close: char) -> Option<String> {
        let mut text = String::new();
        while let Some(c) = self.peek(0) {
            self.index += 1;
            if c == close {
                return Some(text);
            }
            if !c.is_whitespace() {
                text.push(c);
            }
        }
        None
    }
}

fn number(text: &str) -> Result<Rational, String> {
    Rational::parse_decimal(text.trim()).map_err(|_| format!("`{text}` is not a number"))
}

fn ratio(text: &str) -> Result<Rational, String> {
    let (division, count) = text
        .split_once(':')
        .ok_or_else(|| format!("`{text}` is not a `division:count` length"))?;
    let division = number(division)?;
    let count = number(count)?;
    if !division.is_positive() || count.is_negative() {
        return Err(format!("`{text}` is not a valid length"));
    }
    Rational::from_integer(4)
        .checked_mul(count)
        .and_then(|beats| beats.checked_div(division))
        .map_err(|_| format!("`{text}` is too large"))
}

/// Parses the length of a hold, such as `8:3`, `#1.5` or `150#8:3`.
fn hold_span(text: &str, bpm: Rational) -> Result<Span, String> {
    match text.split_once('#') {
        Some(("", seconds)) => Ok(Span::Seconds(length_seconds(seconds)?)),
        Some((custom, length)) => Ok(Span::FixedTempo {
            beats: ratio(length)?,
            bpm: positive_bpm(custom)?,
        }),
        None => Ok(Span::FixedTempo {
            beats: ratio(text)?,
            bpm,
        }),
    }
}

/// A length in seconds, which cannot be negative, as a `division:count` length cannot (D373).
fn length_seconds(text: &str) -> Result<Rational, String> {
    let seconds = number(text)?;
    if seconds.is_negative() {
        return Err(format!("`{text}` is not a valid length"));
    }
    Ok(seconds)
}

fn positive_bpm(text: &str) -> Result<Rational, String> {
    let bpm = number(text)?;
    if bpm.is_positive() {
        Ok(bpm)
    } else {
        Err(format!("BPM `{text}` is not positive"))
    }
}

/// Parses a slide bracket into its wait and its movement time.
fn slide_spans(text: &str, bpm: Rational) -> Result<(Span, Span), String> {
    let one_beat = |bpm| Span::FixedTempo {
        beats: Rational::ONE,
        bpm,
    };
    if let Some((wait, rest)) = text.split_once("##") {
        let wait = Span::Seconds(length_seconds(wait)?);
        let duration = match rest.split_once('#') {
            Some((custom, length)) if length.contains(':') => Span::FixedTempo {
                beats: ratio(length)?,
                bpm: positive_bpm(custom)?,
            },
            Some((_, seconds)) => Span::Seconds(length_seconds(seconds)?),
            None if rest.contains(':') => Span::FixedTempo {
                beats: ratio(rest)?,
                bpm,
            },
            None => Span::Seconds(length_seconds(rest)?),
        };
        return Ok((wait, duration));
    }
    if let Some((custom, rest)) = text.split_once('#') {
        let custom = positive_bpm(custom)?;
        let duration = if rest.contains(':') {
            Span::FixedTempo {
                beats: ratio(rest)?,
                bpm: custom,
            }
        } else {
            Span::Seconds(length_seconds(rest)?)
        };
        return Ok((one_beat(custom), duration));
    }
    Ok((
        one_beat(bpm),
        Span::FixedTempo {
            beats: ratio(text)?,
            bpm,
        },
    ))
}

/// A note before it gets an ID and a beat.
struct Draft {
    kind: RingNoteKind,
    modifiers: NoteModifiers,
    ignore_speed: bool,
    /// The slide tracks, by index, that carry their own `c` mark.
    ignore_speed_tracks: Vec<usize>,
}

struct PieceParser<'a> {
    chars: Vec<char>,
    index: usize,
    bpm: Rational,
    text: &'a str,
}

impl PieceParser<'_> {
    fn peek(&self) -> Option<char> {
        self.chars.get(self.index).copied()
    }

    fn peek_at(&self, offset: usize) -> Option<char> {
        self.chars.get(self.index + offset).copied()
    }

    fn fail<T>(&self, reason: &str) -> Result<T, String> {
        Err(format!("cannot read note `{}`: {reason}", self.text))
    }

    fn key(&mut self) -> Result<Key, String> {
        let digit = self.peek().and_then(|c| c.to_digit(10));
        match digit.and_then(|d| Key::new(u8::try_from(d).ok()?).ok()) {
            Some(key) => {
                self.index += 1;
                Ok(key)
            }
            None => self.fail("expected a key from 1 to 8"),
        }
    }

    fn bracket(&mut self) -> Result<String, String> {
        // Called with the cursor on `[`.
        self.index += 1;
        let mut text = String::new();
        while let Some(c) = self.peek() {
            self.index += 1;
            if c == ']' {
                return Ok(text);
            }
            text.push(c);
        }
        self.fail("a `[` is never closed")
    }

    fn shape(&mut self, from: Key) -> Result<Option<(SlideShape, bool)>, String> {
        let shape = match self.peek() {
            Some('-') => SlideShape::Straight,
            Some('v') => SlideShape::ThroughCenter,
            Some('s') => SlideShape::Zigzag { mirrored: false },
            Some('z') => SlideShape::Zigzag { mirrored: true },
            Some('w') => SlideShape::Fan,
            Some('V') => SlideShape::ViaKey,
            Some('^') => SlideShape::Arc { clockwise: true },
            Some('>') => SlideShape::Arc {
                clockwise: from.is_upper_half(),
            },
            Some('<') => SlideShape::Arc {
                clockwise: !from.is_upper_half(),
            },
            // MajSimai Slide Code; in a note without `K` these letters are not slide marks.
            Some('A' | 'B' | 'C' | 'P' | 'Q' | 'K') if self.text.contains('K') => {
                return Ok(Some((SlideShape::Code { steps: self.code()? }, false)));
            }
            Some(c @ ('p' | 'q')) => {
                let clockwise = c == 'q';
                if self.peek_at(1) == Some(c) {
                    self.index += 2;
                    return Ok(Some((SlideShape::WideLoop { clockwise }, false)));
                }
                SlideShape::CenterLoop { clockwise }
            }
            _ => return Ok(None),
        };
        let shortest = self.peek() == Some('^');
        self.index += 1;
        Ok(Some((shape, shortest)))
    }

    /// Reads Slide Code such as `A357` in `1A357K1`, up to and including the `K`. A digit after another one repeats
    /// the letter before it.
    fn code(&mut self) -> Result<Vec<PathStep>, String> {
        let mut steps = Vec::new();
        let mut letter: Option<char> = None;
        let mut needs_number = false;
        loop {
            let c = self.peek();
            if needs_number && !c.is_some_and(|c| c.is_ascii_digit()) {
                return self.fail(&format!("Slide Code `{}` needs a number", letter.unwrap_or('?')));
            }
            match c {
                Some('K') => {
                    self.index += 1;
                    return Ok(steps);
                }
                Some(mark @ ('A' | 'B' | 'P' | 'Q')) => {
                    letter = Some(mark);
                    needs_number = true;
                }
                Some('C') => {
                    letter = Some('C');
                    steps.push(PathStep::Node {
                        area: TouchArea::CENTER,
                    });
                }
                Some(digit @ '0'..='9') => {
                    let number = u8::try_from(digit.to_digit(10).unwrap_or(0)).unwrap_or(0);
                    let step = match letter {
                        Some(mark @ ('A' | 'B')) => {
                            let group = if mark == 'A' { TouchGroup::A } else { TouchGroup::B };
                            match TouchArea::new(group, number) {
                                Ok(area) if number >= 1 => PathStep::Node { area },
                                _ => return self.fail(&format!("there is no Slide Code node `{mark}{number}`")),
                            }
                        }
                        Some(mark @ ('P' | 'Q')) => PathStep::Turn {
                            circle: number,
                            clockwise: mark == 'Q',
                        },
                        _ => return self.fail("a number cannot follow `C` in Slide Code"),
                    };
                    steps.push(step);
                    needs_number = false;
                }
                _ => return self.fail("Slide Code must end with `K` and a key"),
            }
            self.index += 1;
        }
    }

    fn parse(&mut self) -> Result<Draft, String> {
        let first = self.peek();
        match first {
            Some('1'..='8') => self.key_note(),
            Some('A'..='E') => self.touch_note(),
            _ => self.fail("a note starts with a key from 1 to 8 or a touch area from A to E"),
        }
    }

    fn modifier(&mut self, modifiers: &mut NoteModifiers, ignore_speed: &mut bool) -> bool {
        match self.peek() {
            Some('b') => modifiers.is_break = true,
            Some('x') => modifiers.is_ex = true,
            Some('m') => modifiers.is_mine = true,
            Some('c') => *ignore_speed = true,
            _ => return false,
        }
        self.index += 1;
        true
    }

    fn key_note(&mut self) -> Result<Draft, String> {
        let key = self.key()?;
        let mut modifiers = NoteModifiers::default();
        let mut ignore_speed = false;
        let mut style = TapStyle::Ring;
        let mut head = SlideHead::Star;
        let mut hold = false;
        let mut duration = None;
        loop {
            if self.modifier(&mut modifiers, &mut ignore_speed) {
                continue;
            }
            match self.peek() {
                None => break,
                Some('$') => {
                    self.index += 1;
                    style = if self.peek() == Some('$') {
                        self.index += 1;
                        TapStyle::RotatingStar
                    } else {
                        TapStyle::Star
                    };
                }
                Some('@') if !hold => {
                    self.index += 1;
                    head = SlideHead::Tap;
                }
                Some('?') if !hold => {
                    self.index += 1;
                    head = SlideHead::Hidden { fade_in: true };
                }
                Some('!') if !hold => {
                    self.index += 1;
                    head = SlideHead::Hidden { fade_in: false };
                }
                Some('h') if !hold => {
                    self.index += 1;
                    hold = true;
                }
                Some('[') if hold && duration.is_none() => {
                    let text = self.bracket()?;
                    duration = Some(hold_span(&text, self.bpm)?);
                }
                Some(_) if !hold && head_allows_slide(style) => {
                    return self.slide(key, head, modifiers, ignore_speed);
                }
                Some(c) => return self.fail(&format!("unexpected `{c}`")),
            }
        }
        if hold {
            let duration = duration.unwrap_or(Span::ZERO);
            return Ok(Draft {
                kind: RingNoteKind::Hold { key, duration },
                modifiers,
                ignore_speed,
                ignore_speed_tracks: Vec::new(),
            });
        }
        if head != SlideHead::Star {
            return self.fail("`@`, `?` and `!` only apply to slides");
        }
        Ok(Draft {
            kind: RingNoteKind::Tap { key, style },
            modifiers,
            ignore_speed,
            ignore_speed_tracks: Vec::new(),
        })
    }

    fn slide(
        &mut self,
        key: Key,
        head: SlideHead,
        modifiers: NoteModifiers,
        ignore_speed: bool,
    ) -> Result<Draft, String> {
        let mut tracks = Vec::new();
        let mut ignore_speed_tracks = Vec::new();
        loop {
            let (track, ignored) = self.track(key)?;
            if ignored {
                ignore_speed_tracks.push(tracks.len());
            }
            tracks.push(track);
            match self.peek() {
                Some('*') => self.index += 1,
                None => break,
                Some(c) => return self.fail(&format!("unexpected `{c}`")),
            }
        }
        Ok(Draft {
            kind: RingNoteKind::Slide { key, head, tracks },
            modifiers,
            ignore_speed,
            ignore_speed_tracks,
        })
    }

    /// Parses one track of a slide, and whether it carries a `c` mark.
    fn track(&mut self, start: Key) -> Result<(SlideTrack, bool), String> {
        let mut segments = Vec::new();
        let mut brackets: Vec<Option<String>> = Vec::new();
        let mut modifiers = NoteModifiers::default();
        let mut ignored = false;
        let mut from = start;
        while let Some((shape, shortest)) = self.shape(from)? {
            let (end, via) = if shape == SlideShape::ViaKey {
                let via = self.key()?;
                (self.key()?, Some(via))
            } else {
                (self.key()?, None)
            };
            let shape = if shortest {
                match from.clockwise_distance(end) {
                    1..=3 => SlideShape::Arc { clockwise: true },
                    5..=7 => SlideShape::Arc { clockwise: false },
                    _ => return self.fail("`^` needs an end key that is not the start key or opposite to it"),
                }
            } else {
                shape
            };
            if let SlideShape::Code { steps } = &shape
                && let Some(problem) = code_problem(from, steps, end)
            {
                return self.fail(&format!("{problem}, so MajdataPlay cannot draw it"));
            }
            segments.push(SlideSegment { shape, end, via });
            let mut bracket = None;
            loop {
                if self.modifier(&mut modifiers, &mut ignored) {
                    continue;
                }
                if self.peek() == Some('[') && bracket.is_none() {
                    bracket = Some(self.bracket()?);
                    continue;
                }
                break;
            }
            brackets.push(bracket);
            from = end;
        }
        if segments.is_empty() {
            return self.fail("expected a slide shape");
        }
        let given: Vec<&String> = brackets.iter().flatten().collect();
        let (wait, duration) = if given.len() == brackets.len() && brackets.len() > 1 {
            let (wait, _) = slide_spans(given[0], self.bpm)?;
            let mut spans = Vec::with_capacity(given.len());
            for text in &given {
                // Later brackets only add their movement time; the wait comes from the first one.
                let (_, span) = slide_spans(text, self.bpm)?;
                spans.push(span);
            }
            (wait, SlideDuration::PerSegment(spans))
        } else if given.len() == 1 && brackets.last().is_some_and(Option::is_some) {
            let (wait, span) = slide_spans(given[0], self.bpm)?;
            (wait, SlideDuration::Total(span))
        } else {
            return self.fail("a slide needs one length at its end or one length per segment");
        };
        Ok((
            SlideTrack {
                segments,
                wait,
                duration,
                modifiers,
            },
            ignored,
        ))
    }

    fn touch_note(&mut self) -> Result<Draft, String> {
        let group = match self.peek() {
            Some('A') => TouchGroup::A,
            Some('B') => TouchGroup::B,
            Some('C') => TouchGroup::C,
            Some('D') => TouchGroup::D,
            _ => TouchGroup::E,
        };
        self.index += 1;
        let area = if group == TouchGroup::C {
            if matches!(self.peek(), Some('1' | '2')) {
                self.index += 1;
            }
            TouchArea::CENTER
        } else {
            let index = self
                .peek()
                .and_then(|c| c.to_digit(10))
                .and_then(|d| u8::try_from(d).ok());
            match index.and_then(|index| TouchArea::new(group, index).ok()) {
                Some(area) => {
                    self.index += 1;
                    area
                }
                None => return self.fail("expected a touch area number from 1 to 8"),
            }
        };
        let mut modifiers = NoteModifiers::default();
        let mut ignore_speed = false;
        let mut firework = false;
        let mut hold = false;
        let mut duration = None;
        loop {
            if self.modifier(&mut modifiers, &mut ignore_speed) {
                continue;
            }
            match self.peek() {
                None => break,
                Some('f') => {
                    self.index += 1;
                    firework = true;
                }
                Some('h') if !hold => {
                    self.index += 1;
                    hold = true;
                }
                Some('[') if hold && duration.is_none() => {
                    let text = self.bracket()?;
                    duration = Some(hold_span(&text, self.bpm)?);
                }
                Some(c) => return self.fail(&format!("unexpected `{c}`")),
            }
        }
        let kind = if hold {
            RingNoteKind::TouchHold {
                area,
                duration: duration.unwrap_or(Span::ZERO),
                firework,
            }
        } else {
            RingNoteKind::Touch { area, firework }
        };
        Ok(Draft {
            kind,
            modifiers,
            ignore_speed,
            ignore_speed_tracks: Vec::new(),
        })
    }
}

fn head_allows_slide(style: TapStyle) -> bool {
    style != TapStyle::RotatingStar
}

/// Parses one note such as `1b`, `2h[4:1]`, `B3f` or `1-5[8:1]*-3[8:1]`.
fn parse_piece(text: &str, bpm: Rational) -> Result<Draft, String> {
    PieceParser {
        chars: text.chars().collect(),
        index: 0,
        bpm,
        text,
    }
    .parse()
}

fn note_extensions(draft: &Draft, pseudo_each: usize) -> Extensions {
    let mut data = Map::new();
    if draft.ignore_speed {
        data.insert("ignore_speed".into(), Value::Bool(true));
    }
    if !draft.ignore_speed_tracks.is_empty() {
        data.insert(
            "ignore_speed_tracks".into(),
            Value::from(draft.ignore_speed_tracks.clone()),
        );
    }
    if pseudo_each > 0 {
        data.insert("pseudo_each".into(), Value::from(pseudo_each));
    }
    let mut extensions = Extensions::new();
    if !data.is_empty() {
        extensions.insert_object(FORMAT_ID, EXTENSION_VERSION, data);
    }
    extensions
}

/// The beat offset of each part of a backtick group: 1.875 / BPM seconds, which is a 1/32 beat.
fn pseudo_each_step() -> Rational {
    Rational::new(1, 32).unwrap_or(Rational::ZERO)
}

struct State<'a> {
    beat: Rational,
    bpm: Option<Rational>,
    step: Rational,
    chart: ParsedChart,
    ids: &'a mut IdAllocator,
    fallback_bpm: Rational,
    warned_missing_bpm: bool,
}

impl State<'_> {
    fn bpm_or_fallback(&mut self, position: Location) -> Rational {
        if let Some(bpm) = self.bpm {
            return bpm;
        }
        if !self.warned_missing_bpm {
            self.warned_missing_bpm = true;
            self.chart.diagnostics.push(
                Diagnostic::warning(
                    "simai.missing_bpm",
                    format!(
                        "notes come before the first `(bpm)`; assuming {} BPM",
                        self.fallback_bpm
                    ),
                )
                .at(position),
            );
        }
        let bpm = self.fallback_bpm;
        self.set_bpm(bpm);
        bpm
    }

    fn set_bpm(&mut self, bpm: Rational) {
        self.bpm = Some(bpm);
        match self.chart.tempo.last_mut() {
            Some(last) if last.beat == self.beat => last.bpm = bpm,
            _ => self.chart.tempo.push(TempoChange { beat: self.beat, bpm }),
        }
    }

    fn flush(&mut self, token: &[(char, TextPosition)], cursor: &Cursor<'_>) -> bool {
        if token.is_empty() {
            return true;
        }
        let bpm = self.bpm_or_fallback(cursor.location(token[0].1));
        let mut part_index = 0;
        for part in token.split(|&(c, _)| c == '`') {
            for piece in part.split(|&(c, _)| c == '/') {
                let Some(&(_, position)) = piece.first() else {
                    continue;
                };
                let text: String = piece.iter().map(|&(c, _)| c).collect();
                let offset = pseudo_each_step().checked_mul(Rational::from_integer(part_index as i64));
                let beat = offset
                    .and_then(|offset| self.beat.checked_add(offset))
                    .unwrap_or(self.beat);
                let drafts = if text.len() >= 2 && text.chars().all(|c| ('1'..='8').contains(&c)) {
                    text.chars()
                        .filter_map(|c| Key::new(u8::try_from(c.to_digit(10)?).ok()?).ok())
                        .map(|key| Draft {
                            kind: RingNoteKind::Tap {
                                key,
                                style: TapStyle::Ring,
                            },
                            modifiers: NoteModifiers::default(),
                            ignore_speed: false,
                            ignore_speed_tracks: Vec::new(),
                        })
                        .collect()
                } else {
                    match parse_piece(&text, bpm) {
                        Ok(draft) => vec![draft],
                        Err(message) => {
                            self.chart.diagnostics.push(
                                Diagnostic::warning("simai.unreadable_note", format!("{message}; kept as raw text"))
                                    .at(cursor.location(position)),
                            );
                            vec![Draft {
                                kind: RingNoteKind::Raw {
                                    format: FORMAT_ID.into(),
                                    text: text.clone(),
                                },
                                modifiers: NoteModifiers::default(),
                                ignore_speed: false,
                                ignore_speed_tracks: Vec::new(),
                            }]
                        }
                    }
                };
                for draft in drafts {
                    let extensions = note_extensions(&draft, part_index);
                    let Ok(id) = self.ids.allocate() else {
                        self.chart.diagnostics.push(
                            Diagnostic::error("simai.ids_exhausted", "no object ID remains for this note")
                                .at(cursor.location(position)),
                        );
                        return false;
                    };
                    let note = RingNote {
                        id,
                        beat,
                        kind: draft.kind,
                        modifiers: draft.modifiers,
                        extensions,
                    };
                    self.chart.notes.push((note, position));
                }
            }
            part_index += 1;
        }
        true
    }
}

/// Parses the text of one difficulty. `start` is where the text begins in the file, used for diagnostics, and
/// `fallback_bpm` is the tempo of notes that come before the first `(bpm)`. If the supplied ID allocator runs
/// out, returns the notes up to that point with a `simai.ids_exhausted` error at the first omitted note.
pub fn parse_chart(
    text: &str,
    start: TextPosition,
    section: &str,
    ids: &mut IdAllocator,
    fallback_bpm: Rational,
) -> ParsedChart {
    let mut chars = Vec::with_capacity(text.len());
    let mut position = start;
    for c in text.chars() {
        if c == '\n' {
            position = TextPosition {
                line: position.line + 1,
                column: 1,
            };
            continue;
        }
        chars.push((c, position));
        position.column += 1;
    }
    let mut cursor = Cursor {
        chars,
        index: 0,
        section,
    };
    let mut state = State {
        beat: Rational::ZERO,
        bpm: None,
        step: Rational::ONE,
        chart: ParsedChart::default(),
        ids,
        fallback_bpm,
        warned_missing_bpm: false,
    };
    let mut token: Vec<(char, TextPosition)> = Vec::new();

    while let Some(c) = cursor.peek(0) {
        let position = cursor.position();
        match c {
            c if c.is_whitespace() => cursor.index += 1,
            '|' if cursor.starts_comment() => {
                let comment = cursor.comment();
                if let Some((numerator, denominator, valid)) = signature(&comment) {
                    if !valid {
                        state.chart.diagnostics.push(
                            Diagnostic::warning(
                                "simai.invalid_signature",
                                format!(
                                    "`||{comment}` is not a time signature such as `||s3/4`; \
                                     read as {numerator}/{denominator} and kept the text as a comment"
                                ),
                            )
                            .at(cursor.location(position)),
                        );
                        // Preserve the author's label without triggering a second signature on re-import.
                        state.chart.comments.push(Comment {
                            beat: state.beat,
                            text: format!(" {comment}"),
                        });
                    }
                    state.chart.signatures.push(Signature {
                        beat: state.beat,
                        numerator,
                        denominator,
                    });
                } else {
                    state.chart.comments.push(Comment {
                        beat: state.beat,
                        text: comment,
                    });
                }
            }
            '(' => {
                cursor.index += 1;
                match cursor.read_until(')').map(|text| positive_bpm(&text)) {
                    Some(Ok(bpm)) => state.set_bpm(bpm),
                    Some(Err(message)) => state
                        .chart
                        .diagnostics
                        .push(Diagnostic::error("simai.invalid_bpm", message).at(cursor.location(position))),
                    None => state.chart.diagnostics.push(
                        Diagnostic::error("simai.unclosed", "a `(` is never closed").at(cursor.location(position)),
                    ),
                }
            }
            '{' => {
                cursor.index += 1;
                let Some(text) = cursor.read_until('}') else {
                    state.chart.diagnostics.push(
                        Diagnostic::error("simai.unclosed", "a `{` is never closed").at(cursor.location(position)),
                    );
                    break;
                };
                let step = if let Some(seconds) = text.strip_prefix('#') {
                    let bpm = state.bpm_or_fallback(cursor.location(position));
                    number(seconds).and_then(|seconds| {
                        bpm.checked_mul(seconds)
                            .and_then(|beats| beats.checked_div(Rational::from_integer(60)))
                            .map_err(|_| "the step is too large".to_owned())
                    })
                } else {
                    number(&text).and_then(|division| {
                        Rational::from_integer(4)
                            .checked_div(division)
                            .map_err(|_| format!("`{{{text}}}` is not a division"))
                    })
                };
                match step {
                    Ok(step) if step.is_positive() => state.step = step,
                    Ok(_) => state.chart.diagnostics.push(
                        Diagnostic::error(
                            "simai.invalid_division",
                            format!("`{{{text}}}` is not a positive division"),
                        )
                        .at(cursor.location(position)),
                    ),
                    Err(message) => state
                        .chart
                        .diagnostics
                        .push(Diagnostic::error("simai.invalid_division", message).at(cursor.location(position))),
                }
            }
            '<' if token.is_empty()
                && matches!(
                    (cursor.peek(1), cursor.peek(2), cursor.peek(3)),
                    (Some('H'), Some('S'), Some('*')) | (Some('S'), Some('V'), Some('*'))
                ) =>
            {
                let target = if cursor.peek(1) == Some('H') {
                    SpeedTarget::Notes
                } else {
                    SpeedTarget::Slides
                };
                cursor.index += 4;
                match cursor.read_until('>').map(|text| number(&text)) {
                    Some(Ok(multiplier)) => {
                        state.chart.speed_changes.push(SpeedChange {
                            beat: state.beat,
                            target,
                            multiplier,
                        });
                    }
                    Some(Err(message)) => state
                        .chart
                        .diagnostics
                        .push(Diagnostic::error("simai.invalid_speed", message).at(cursor.location(position))),
                    None => state.chart.diagnostics.push(
                        Diagnostic::error("simai.unclosed", "a `<` is never closed").at(cursor.location(position)),
                    ),
                }
            }
            ',' => {
                cursor.index += 1;
                let complete = state.flush(&token, &cursor);
                token.clear();
                if !complete {
                    break;
                }
                match state.beat.checked_add(state.step) {
                    Ok(beat) => state.beat = beat,
                    Err(_) => {
                        state.chart.diagnostics.push(
                            Diagnostic::error("simai.overflow", "the chart is too long").at(cursor.location(position)),
                        );
                        break;
                    }
                }
            }
            // Whitespace is skipped as everywhere else, so `E 3` and `E` at the end of a line before `3` are sensor E3.
            'E' if token.is_empty() && !cursor.peek_visible(1).is_some_and(|c| c.is_ascii_digit()) => {
                state.chart.end_beat = Some(state.beat);
                cursor.index += 1;
                cursor.read_trailing_comments(&mut state.chart);
                break;
            }
            '[' => {
                // Brackets may hold characters that are separators elsewhere, so copy them whole. No duration holds
                // a comma, so a bracket still open at the next comma ends there: a missing `]` then costs one note,
                // not the rest of the chart, and the note's raw text writes back the same way.
                token.push((c, position));
                cursor.index += 1;
                while let Some(inner) = cursor.peek(0) {
                    if inner == ',' {
                        state.chart.diagnostics.push(
                            Diagnostic::warning("simai.unclosed_bracket", "`[` is not closed before the next `,`")
                                .at(cursor.location(position)),
                        );
                        break;
                    }
                    let inner_position = cursor.position();
                    cursor.index += 1;
                    if !inner.is_whitespace() {
                        token.push((inner, inner_position));
                    }
                    if inner == ']' {
                        break;
                    }
                }
            }
            _ => {
                token.push((c, position));
                cursor.index += 1;
            }
        }
    }
    state.flush(&token, &cursor);
    let mut chart = state.chart;
    if let Some(first) = chart.tempo.first_mut()
        && !first.beat.is_zero()
    {
        chart.diagnostics.push(Diagnostic::warning(
            "simai.late_first_bpm",
            format!("the first `(bpm)` is at beat {}; it is used from beat 0", first.beat),
        ));
        first.beat = Rational::ZERO;
    }
    dedupe_tempo(&mut chart.tempo);
    chart
}

fn dedupe_tempo(tempo: &mut Vec<TempoChange>) {
    let mut by_beat: BTreeMap<Rational, Rational> = BTreeMap::new();
    for change in tempo.iter() {
        by_beat.insert(change.beat, change.bpm);
    }
    *tempo = by_beat
        .into_iter()
        .map(|(beat, bpm)| TempoChange { beat, bpm })
        .collect();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exhausted_ids_stop_at_the_first_missing_note() {
        for text in ["(120){4}1/2/3,4,E", "(120){4}1,2"] {
            let mut ids = IdAllocator::after(Some(urg_urc::ObjectId(u64::MAX - 1)));
            let chart = parse_chart(
                text,
                TextPosition { line: 1, column: 1 },
                "inote_2",
                &mut ids,
                Rational::from_integer(FALLBACK_BPM),
            );
            assert_eq!(chart.notes.len(), 1);
            assert_eq!(chart.notes[0].0.id.0, u64::MAX);
            assert_eq!(chart.diagnostics.len(), 1);
            assert_eq!(chart.diagnostics[0].code, "simai.ids_exhausted");
            assert_eq!(
                chart.diagnostics[0].location,
                Some(Location::Text {
                    section: Some("inote_2".into()),
                    position: TextPosition { line: 1, column: 11 },
                })
            );
        }
    }

    fn parse(text: &str) -> ParsedChart {
        let mut ids = IdAllocator::new();
        parse_chart(
            text,
            TextPosition { line: 1, column: 1 },
            "inote_1",
            &mut ids,
            Rational::from_integer(FALLBACK_BPM),
        )
    }

    fn r(num: i128, den: i128) -> Rational {
        Rational::new(num, den).unwrap()
    }

    fn key(number: u8) -> Key {
        Key::new(number).unwrap()
    }

    #[test]
    fn timing_points_advance_by_division() {
        let chart = parse("(120){4}1,2,{8}3,4,(150)5,E");
        let beats: Vec<_> = chart.notes.iter().map(|(note, _)| note.beat).collect();
        assert_eq!(beats, [r(0, 1), r(1, 1), r(2, 1), r(5, 2), r(3, 1)]);
        assert_eq!(chart.tempo.len(), 2);
        assert_eq!(
            chart.tempo[1],
            TempoChange {
                beat: r(3, 1),
                bpm: r(150, 1)
            }
        );
        assert_eq!(chart.end_beat, Some(r(7, 2)));
        assert!(chart.diagnostics.is_empty(), "{:?}", chart.diagnostics);
    }

    #[test]
    fn steps_in_seconds_follow_the_bpm_or_the_fallback_before_any() {
        // At 120 BPM a quarter of a second is half a beat.
        let chart = parse("(120){#0.25}1,2,3,E");
        let beats: Vec<_> = chart.notes.iter().map(|(note, _)| note.beat).collect();
        assert_eq!(beats, [r(0, 1), r(1, 2), r(1, 1)]);
        assert!(chart.diagnostics.is_empty(), "{:?}", chart.diagnostics);
        // Before any `(bpm)` the fallback is used once, with one warning, and becomes the chart's tempo.
        let chart = parse("{#0.5}1,2,{#0.5}3,E");
        let beats: Vec<_> = chart.notes.iter().map(|(note, _)| note.beat).collect();
        let fallback = Rational::from_integer(FALLBACK_BPM);
        let step = fallback.checked_div(Rational::from_integer(120)).unwrap();
        assert_eq!(beats, [r(0, 1), step, step.checked_add(step).unwrap()]);
        let codes: Vec<&str> = chart.diagnostics.iter().map(|d| d.code.as_str()).collect();
        assert_eq!(codes, ["simai.missing_bpm"]);
        assert_eq!(chart.tempo.len(), 1);
        assert_eq!(chart.tempo[0].bpm, fallback);
    }

    #[test]
    fn seconds_division_uses_current_bpm() {
        // At 120 BPM, a step of 0.25 seconds is half a beat.
        let chart = parse("(120){#0.25}1,2,");
        assert_eq!(chart.notes[1].0.beat, r(1, 2));
    }

    #[test]
    fn reads_note_kinds_and_modifiers() {
        let chart = parse("(120){4}1bx/2h[4:1]/B3f/Ch[#1.5]/4$,8$$/5m/C1,");
        let kinds: Vec<_> = chart
            .notes
            .iter()
            .map(|(note, _)| (&note.kind, note.modifiers))
            .collect();
        assert_eq!(
            *kinds[0].0,
            RingNoteKind::Tap {
                key: key(1),
                style: TapStyle::Ring
            },
        );
        assert!(kinds[0].1.is_break && kinds[0].1.is_ex);
        assert_eq!(
            *kinds[1].0,
            RingNoteKind::Hold {
                key: key(2),
                duration: Span::FixedTempo {
                    beats: r(1, 1),
                    bpm: r(120, 1)
                }
            }
        );
        assert_eq!(
            *kinds[2].0,
            RingNoteKind::Touch {
                area: "B3".parse().unwrap(),
                firework: true
            }
        );
        assert_eq!(
            *kinds[3].0,
            RingNoteKind::TouchHold {
                area: TouchArea::CENTER,
                duration: Span::Seconds(r(3, 2)),
                firework: false
            }
        );
        assert_eq!(
            *kinds[4].0,
            RingNoteKind::Tap {
                key: key(4),
                style: TapStyle::Star
            }
        );
        assert_eq!(
            *kinds[5].0,
            RingNoteKind::Tap {
                key: key(8),
                style: TapStyle::RotatingStar
            }
        );
        assert!(kinds[6].1.is_mine);
        assert_eq!(
            *kinds[7].0,
            RingNoteKind::Touch {
                area: TouchArea::CENTER,
                firework: false
            }
        );
        assert!(chart.diagnostics.is_empty(), "{:?}", chart.diagnostics);
    }

    #[test]
    fn reads_slides() {
        let chart = parse("(120){4}1-5[8:1]*>3[160#2],2bq7-4[3##8:3],7?^5b[8:1],1V35[4:1],3-6[8:1]p1[8:1],");
        let RingNoteKind::Slide {
            key: start,
            head,
            tracks,
        } = &chart.notes[0].0.kind
        else {
            panic!()
        };
        assert_eq!((*start, *head), (key(1), SlideHead::Star));
        assert_eq!(tracks.len(), 2);
        assert_eq!(
            tracks[0].segments[0],
            SlideSegment {
                shape: SlideShape::Straight,
                end: key(5),
                via: None
            }
        );
        assert_eq!(
            tracks[0].wait,
            Span::FixedTempo {
                beats: r(1, 1),
                bpm: r(120, 1)
            }
        );
        assert_eq!(
            tracks[0].duration,
            SlideDuration::Total(Span::FixedTempo {
                beats: r(1, 2),
                bpm: r(120, 1)
            })
        );
        // `>` from key 1 (upper half) turns clockwise.
        assert_eq!(tracks[1].segments[0].shape, SlideShape::Arc { clockwise: true });
        assert_eq!(
            tracks[1].wait,
            Span::FixedTempo {
                beats: r(1, 1),
                bpm: r(160, 1)
            }
        );
        assert_eq!(tracks[1].duration, SlideDuration::Total(Span::Seconds(r(2, 1))));

        let second = &chart.notes[1].0;
        assert!(second.modifiers.is_break);
        let RingNoteKind::Slide { tracks, .. } = &second.kind else {
            panic!()
        };
        assert_eq!(tracks[0].segments.len(), 2);
        assert_eq!(tracks[0].segments[0].shape, SlideShape::CenterLoop { clockwise: true });
        assert_eq!(tracks[0].wait, Span::Seconds(r(3, 1)));

        let third = &chart.notes[2].0;
        assert!(!third.modifiers.is_break);
        let RingNoteKind::Slide { head, tracks, .. } = &third.kind else {
            panic!()
        };
        assert_eq!(*head, SlideHead::Hidden { fade_in: true });
        assert!(tracks[0].modifiers.is_break);
        // 7 to 5 is two steps counter-clockwise.
        assert_eq!(tracks[0].segments[0].shape, SlideShape::Arc { clockwise: false });

        let RingNoteKind::Slide { tracks, .. } = &chart.notes[3].0.kind else {
            panic!()
        };
        assert_eq!(
            tracks[0].segments[0],
            SlideSegment {
                shape: SlideShape::ViaKey,
                end: key(5),
                via: Some(key(3))
            }
        );

        let RingNoteKind::Slide { tracks, .. } = &chart.notes[4].0.kind else {
            panic!()
        };
        assert!(matches!(&tracks[0].duration, SlideDuration::PerSegment(spans) if spans.len() == 2));
        assert!(chart.diagnostics.is_empty(), "{:?}", chart.diagnostics);
    }

    #[test]
    fn pseudo_each_offsets_by_a_32nd_beat() {
        let chart = parse("(120){4}1`2`3,");
        let beats: Vec<_> = chart.notes.iter().map(|(note, _)| note.beat).collect();
        assert_eq!(beats, [r(0, 1), r(1, 32), r(2, 32)]);
    }

    #[test]
    fn two_digits_are_two_taps() {
        let chart = parse("(120){4}18,");
        assert_eq!(chart.notes.len(), 2);
    }

    #[test]
    fn unreadable_notes_are_kept_with_a_location() {
        let chart = parse("(120){4}1,\n  9x,2,");
        assert_eq!(chart.notes.len(), 3);
        assert_eq!(
            chart.notes[1].0.kind,
            RingNoteKind::Raw {
                format: "simai".into(),
                text: "9x".into()
            }
        );
        let diagnostic = &chart.diagnostics[0];
        assert_eq!(diagnostic.code, "simai.unreadable_note");
        assert_eq!(
            diagnostic.location,
            Some(Location::Text {
                section: Some("inote_1".into()),
                position: TextPosition { line: 2, column: 3 }
            })
        );
    }

    #[test]
    fn comments_and_speed_changes() {
        let chart = parse("(120){4}|| a comment, with commas\n<HS*1.5>1,<SV*0.5>,E");
        assert_eq!(chart.notes.len(), 1);
        assert_eq!(chart.speed_changes.len(), 2);
        assert_eq!(
            chart.speed_changes[1],
            SpeedChange {
                beat: r(1, 1),
                target: SpeedTarget::Slides,
                multiplier: r(1, 2)
            }
        );
    }

    #[test]
    fn touch_e_is_not_the_end_marker() {
        let chart = parse("(120){4}E1,E");
        assert_eq!(chart.notes.len(), 1);
        assert_eq!(chart.end_beat, Some(r(1, 1)));
    }

    #[test]
    fn touch_e_skips_whitespace_before_its_number() {
        let chart = parse("(120){4}E \t\n 3,E");
        assert_eq!(chart.notes.len(), 1);
        assert_eq!(chart.end_beat, Some(r(1, 1)));
    }

    #[test]
    fn reads_time_signatures() {
        let chart = parse("(120){4}||s3/4\n1,2,||s7/8 verse\n3,||sabi\n4,E");
        assert_eq!(chart.notes.len(), 4);
        let signatures: Vec<(Rational, u32, u32)> = chart
            .signatures
            .iter()
            .map(|signature| (signature.beat, signature.numerator, signature.denominator))
            .collect();
        assert_eq!(signatures, [(r(0, 1), 3, 4), (r(2, 1), 7, 4)]);
        assert_eq!(chart.comments[0].text, " s7/8 verse");
        assert_eq!(chart.comments[1].text, "sabi");
        let codes: Vec<&str> = chart.diagnostics.iter().map(|d| d.code.as_str()).collect();
        assert_eq!(codes, ["simai.invalid_signature"]);
    }

    #[test]
    fn signature_parts_match_majsimai_except_for_nonpositive_meters() {
        let chart = parse("(120){4}||s5/8\n1,||s7\n2,||s7 / 8\n3,||s3/4/2\n4,||s/8\n5,||s2147483648/8\n6,||s0/-1\n7,E");
        let values: Vec<_> = chart.signatures.iter().map(|s| (s.numerator, s.denominator)).collect();
        assert_eq!(values, [(5, 8), (7, 8), (3, 4), (4, 8), (4, 8), (4, 4)]);
        assert_eq!(chart.comments[0].text, "s7");
        assert_eq!(chart.diagnostics.len(), 4);
    }

    fn slide_segments(text: &str) -> Vec<SlideSegment> {
        let chart = parse(&format!("(120){{4}}{text},E"));
        assert!(chart.diagnostics.is_empty(), "{:?}", chart.diagnostics);
        let RingNoteKind::Slide { tracks, .. } = &chart.notes[0].0.kind else {
            panic!("{:?}", chart.notes[0].0.kind)
        };
        tracks[0].segments.clone()
    }

    fn area(group: TouchGroup, index: u8) -> PathStep {
        PathStep::Node {
            area: TouchArea::new(group, index).unwrap(),
        }
    }

    #[test]
    fn reads_slide_code() {
        let segments = slide_segments("1A357K1[2:1]");
        assert_eq!(segments.len(), 1);
        assert_eq!(segments[0].end, key(1));
        let SlideShape::Code { steps } = &segments[0].shape else {
            panic!()
        };
        let expected: Vec<PathStep> = [3, 5, 7].map(|index| area(TouchGroup::A, index)).to_vec();
        assert_eq!(steps, &expected);

        let segments = slide_segments("1B3Q05K6[2:1]");
        assert_eq!(
            segments[0].shape,
            SlideShape::Code {
                steps: vec![
                    area(TouchGroup::B, 3),
                    PathStep::Turn {
                        circle: 0,
                        clockwise: true
                    },
                    PathStep::Turn {
                        circle: 5,
                        clockwise: true
                    },
                ]
            }
        );
        let segments = slide_segments("1CB57K3[2:1]");
        assert_eq!(
            segments[0].shape,
            SlideShape::Code {
                steps: vec![
                    PathStep::Node {
                        area: TouchArea::CENTER
                    },
                    area(TouchGroup::B, 5),
                    area(TouchGroup::B, 7),
                ]
            }
        );
        // Slide Code chains with ordinary segments, and `K` alone is a straight path.
        let segments = slide_segments("1-3A5K7K2[8:1]");
        assert_eq!(segments.len(), 3);
        assert_eq!(segments[0].shape, SlideShape::Straight);
        assert_eq!(segments[2].shape, SlideShape::Code { steps: Vec::new() });
        assert_eq!(segments[2].end, key(2));
    }

    #[test]
    fn an_unclosed_bracket_ends_at_the_next_comma() {
        let chart = parse("(120){4}1h[4:1,2,3");
        let beats: Vec<Rational> = chart.notes.iter().map(|(note, _)| note.beat).collect();
        assert_eq!(beats, [Rational::ZERO, Rational::ONE, Rational::from(2)]);
        assert!(
            chart
                .diagnostics
                .iter()
                .any(|diagnostic| diagnostic.code == "simai.unclosed_bracket")
        );
    }

    #[test]
    fn broken_slide_code_is_kept_as_raw_text() {
        for text in [
            "1AK3[2:1]",
            "1C2K3[2:1]",
            "1A9K3[2:1]",
            "1A3[2:1]K",
            "1P3Q4K5[2:1]",
            "1B1P1K5[2:1]",
            // MajdataPlay finds no path in one that never leaves its start key (D822).
            "1A1K1[2:1]",
        ] {
            let chart = parse(&format!("(120){{4}}{text},E"));
            assert!(
                matches!(chart.notes[0].0.kind, RingNoteKind::Raw { .. }),
                "{text}: {:?}",
                chart.notes[0].0.kind
            );
            assert_eq!(chart.diagnostics[0].code, "simai.unreadable_note", "{text}");
        }
    }

    #[test]
    fn lengths_in_seconds_below_zero_are_kept_as_raw_text() {
        for text in ["1h[#-1]", "Ch[#-0.5]", "1-5[-1##0.5]", "1-5[1##-0.5]", "1-5[120#-2]"] {
            let chart = parse(&format!("(120){{4}}{text},E"));
            assert!(
                matches!(chart.notes[0].0.kind, RingNoteKind::Raw { .. }),
                "{text}: {:?}",
                chart.notes[0].0.kind
            );
            assert!(chart.diagnostics[0].message.contains("not a valid length"), "{text}");
        }
        let chart = parse("(120){4}1h[#0],1-5[0##0.5],E");
        assert!(
            chart
                .notes
                .iter()
                .all(|(note, _)| !matches!(note.kind, RingNoteKind::Raw { .. }))
        );
    }

    #[test]
    fn lengths_that_cannot_be_read_are_kept_as_raw_text() {
        for (text, message) in [
            ("1h[150#x:1]", "`x` is not a number"),
            ("1h[0:1]", "not a valid length"),
            ("1h[8]", "not a `division:count` length"),
            ("1h[1:99999999999999999999999999999999999999]", "is too large"),
            ("1-5[0.5##120#-1]", "not a valid length"),
            ("1-5[0.5##-120#8:1]", "BPM `-120` is not positive"),
        ] {
            let chart = parse(&format!("(120){{4}}{text},E"));
            assert!(matches!(chart.notes[0].0.kind, RingNoteKind::Raw { .. }), "{text}");
            assert!(
                chart.diagnostics[0].message.contains(message),
                "{text}: {}",
                chart.diagnostics[0].message
            );
        }
    }

    #[test]
    fn unusable_divisions_keep_the_previous_step() {
        for (text, message) in [
            ("{0}", "not a division"),
            ("{-4}", "not a positive division"),
            ("{#0}", "not a positive division"),
        ] {
            let chart = parse(&format!("(120){{4}}1,{text}2,3,"));
            let beats: Vec<_> = chart.notes.iter().map(|(note, _)| note.beat).collect();
            assert_eq!(beats, [r(0, 1), r(1, 1), r(2, 1)], "{text}");
            assert_eq!(chart.diagnostics.len(), 1, "{text}: {:?}", chart.diagnostics);
            assert_eq!(chart.diagnostics[0].code, "simai.invalid_division", "{text}");
            assert!(chart.diagnostics[0].message.contains(message), "{text}");
        }
    }

    #[test]
    fn a_late_first_bpm_is_used_from_beat_0() {
        let chart = parse("{4},,(150)1,");
        let codes: Vec<&str> = chart.diagnostics.iter().map(|d| d.code.as_str()).collect();
        assert_eq!(codes, ["simai.late_first_bpm"]);
        assert_eq!(
            chart.tempo,
            [TempoChange {
                beat: Rational::ZERO,
                bpm: r(150, 1)
            }]
        );
        assert_eq!(chart.notes[0].0.beat, r(2, 1));
    }
}
