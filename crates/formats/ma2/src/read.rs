//! Reading MA2 text into a ring playfield.

use std::collections::BTreeMap;

use serde_json::{Map, Value};
use urg_core::{Diagnostic, Location, Rational, Span, TempoChange, TempoMap, TextPosition};
use urg_urc::meter::Meter;
use urg_urc::ring::{
    Key, NoteModifiers, RingNote, RingNoteKind, RingPlayfield, SlideDuration, SlideHead, SlideSegment, SlideTrack,
    TapStyle, TouchArea, TouchGroup,
};
use urg_urc::{Chart, Extensions, FormatError, IdAllocator, ImportOutput, ObjectId, SourceMap};

use crate::{BEATS_PER_BAR, DEFAULT_RESOLUTION, EXTENSION_VERSION, FORMAT_ID, MAX_RESOLUTION, Shape};

/// One line of the file, split at tabs.
struct Record<'a> {
    line: u32,
    fields: Vec<&'a str>,
}

impl Record<'_> {
    fn name(&self) -> &str {
        self.fields[0]
    }

    fn location(&self) -> Location {
        Location::Text {
            section: None,
            position: TextPosition {
                line: self.line,
                column: 1,
            },
        }
    }
}

/// Lines that only summarize the notes. The game derives them, so they are not read.
const SUMMARY_PREFIXES: [&str; 4] = ["T_REC_", "T_NUM_", "T_JUDGE_", "TTM_"];

/// Header lines whose values are derived from the rest of the file.
const DERIVED_HEADERS: [&str; 2] = ["BPM_DEF", "CLK"];

/// The modifier prefix of a note record in version 1.04 and later.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Prefix {
    Normal,
    Break,
    Ex,
    BreakEx,
    Connection,
}

impl Prefix {
    fn parse(text: &str) -> Option<Self> {
        Some(match text {
            "NM" => Self::Normal,
            "BR" => Self::Break,
            "EX" => Self::Ex,
            "BX" => Self::BreakEx,
            "CN" => Self::Connection,
            _ => return None,
        })
    }

    fn modifiers(self) -> NoteModifiers {
        NoteModifiers {
            is_break: matches!(self, Self::Break | Self::BreakEx),
            is_ex: matches!(self, Self::Ex | Self::BreakEx),
            is_mine: false,
        }
    }
}

/// Splits a note record name into its prefix and base name. Versions before 1.04 have no prefix and spell the
/// flags into the name instead.
fn note_type(name: &str) -> Option<(Prefix, &str)> {
    let legacy = match name {
        "TAP" | "STR" | "HLD" | "TTP" | "THO" => Some((Prefix::Normal, name)),
        "BRK" => Some((Prefix::Break, "TAP")),
        "BST" => Some((Prefix::Break, "STR")),
        "XTP" => Some((Prefix::Ex, "TAP")),
        "XST" => Some((Prefix::Ex, "STR")),
        "XHO" => Some((Prefix::Ex, "HLD")),
        _ if Shape::from_code(name).is_some() => Some((Prefix::Normal, name)),
        _ => None,
    };
    legacy.or_else(|| {
        let (prefix, base) = (name.get(..2)?, name.get(2..)?);
        let prefix = Prefix::parse(prefix)?;
        matches!(base, "TAP" | "STR" | "HLD" | "TTP" | "THO")
            .then_some(())
            .or_else(|| Shape::from_code(base).map(|_| ()))?;
        Some((prefix, base))
    })
}

/// A note as it stands in the file, before slides are joined to their heads.
#[derive(Debug, Clone)]
enum Item {
    Tap {
        key: Key,
        star: bool,
    },
    Hold {
        key: Key,
        length: i128,
    },
    Touch {
        area: TouchArea,
        firework: bool,
        size: Option<String>,
    },
    TouchHold {
        area: TouchArea,
        length: i128,
        firework: bool,
        size: Option<String>,
    },
    Slide {
        start: Key,
        end: Key,
        shape: Shape,
        wait: i128,
        length: i128,
    },
}

#[derive(Debug, Clone)]
struct Placed {
    tick: i128,
    line: u32,
    prefix: Prefix,
    item: Item,
}

/// A slide path being built from its first record and the connection records after it.
struct Track {
    tick: i128,
    line: u32,
    start: Key,
    segments: Vec<SlideSegment>,
    wait: i128,
    lengths: Vec<i128>,
    modifiers: NoteModifiers,
}

impl Track {
    fn end_tick(&self) -> i128 {
        self.tick + self.wait + self.lengths.iter().sum::<i128>()
    }

    fn end_key(&self) -> Key {
        self.segments.last().map_or(self.start, |segment| segment.end)
    }
}

pub(crate) struct Reader {
    diagnostics: Vec<Diagnostic>,
    resolution: i128,
}

impl Reader {
    fn warn(&mut self, code: &str, message: impl Into<String>, record: &Record<'_>) {
        self.diagnostics
            .push(Diagnostic::warning(code, message).at(record.location()));
    }

    fn invalid(&mut self, record: &Record<'_>, what: &str) {
        self.warn(
            "ma2.invalid_record",
            format!("`{}` has {what}; the line is skipped", record.name()),
            record,
        );
    }

    /// Reads a whole number that is not negative.
    fn count(record: &Record<'_>, index: usize) -> Option<i128> {
        record.fields.get(index)?.parse::<u32>().ok().map(i128::from)
    }

    fn tick(&self, record: &Record<'_>) -> Option<i128> {
        Some(Self::count(record, 1)? * self.resolution + Self::count(record, 2)?)
    }

    fn key(record: &Record<'_>, index: usize) -> Option<Key> {
        let number = record.fields.get(index)?.parse::<u8>().ok()?;
        Key::new(number.checked_add(1)?).ok()
    }

    fn area(record: &Record<'_>, key: usize, group: usize) -> Option<TouchArea> {
        let index = record.fields.get(key)?.parse::<u8>().ok()?;
        let group = match *record.fields.get(group)? {
            "A" => TouchGroup::A,
            "B" => TouchGroup::B,
            "C" => return Some(TouchArea::CENTER),
            "D" => TouchGroup::D,
            "E" => TouchGroup::E,
            _ => return None,
        };
        TouchArea::new(group, index.checked_add(1)?).ok()
    }

    fn flag(record: &Record<'_>, index: usize) -> Option<bool> {
        match record.fields.get(index).copied() {
            Some("1") => Some(true),
            Some("0") | None => Some(false),
            Some(_) => None,
        }
    }

    fn size(record: &Record<'_>, index: usize) -> Option<String> {
        record
            .fields
            .get(index)
            .filter(|size| !size.is_empty() && **size != "M1")
            .map(|size| (*size).to_owned())
    }

    fn item(&mut self, record: &Record<'_>, prefix: Prefix, base: &str) -> Option<Item> {
        if prefix == Prefix::Connection && Shape::from_code(base).is_none() {
            self.invalid(record, "a connection prefix on a note that is not a slide");
            return None;
        }
        let item = match base {
            "TAP" | "STR" => Self::key(record, 3).map(|key| Item::Tap {
                key,
                star: base == "STR",
            }),
            "HLD" => (|| {
                Some(Item::Hold {
                    key: Self::key(record, 3)?,
                    length: Self::count(record, 4)?,
                })
            })(),
            "TTP" => (|| {
                Some(Item::Touch {
                    area: Self::area(record, 3, 4)?,
                    firework: Self::flag(record, 5)?,
                    size: Self::size(record, 6),
                })
            })(),
            "THO" => (|| {
                Some(Item::TouchHold {
                    area: Self::area(record, 3, 5)?,
                    length: Self::count(record, 4)?,
                    firework: Self::flag(record, 6)?,
                    size: Self::size(record, 7),
                })
            })(),
            code => (|| {
                Some(Item::Slide {
                    start: Self::key(record, 3)?,
                    wait: Self::count(record, 4)?,
                    length: Self::count(record, 5)?,
                    end: Self::key(record, 6)?,
                    shape: Shape::from_code(code)?,
                })
            })(),
        };
        if item.is_none() {
            self.invalid(record, "a missing or invalid value");
        }
        item
    }

    fn beats(&self, ticks: i128) -> Result<Rational, FormatError> {
        ticks
            .checked_mul(BEATS_PER_BAR)
            .ok_or_else(|| FormatError::Overflow("a time is too large".into()))
            .and_then(|beats| {
                Rational::new(beats, self.resolution).map_err(|error| FormatError::Overflow(error.to_string()))
            })
    }

    fn span(&self, ticks: i128) -> Result<Span, FormatError> {
        Ok(Span::Beats(self.beats(ticks)?))
    }
}

fn records(text: &str) -> Vec<Record<'_>> {
    text.lines()
        .enumerate()
        .filter_map(|(index, line)| {
            let fields: Vec<&str> = line.split('\t').map(str::trim).collect();
            let line = u32::try_from(index + 1).unwrap_or(u32::MAX);
            (!fields[0].is_empty()).then_some(Record { line, fields })
        })
        .collect()
}

/// Returns `true` when the first record of the text is `VERSION`, as in every MA2 file.
pub(crate) fn looks_like_ma2(text: &str) -> bool {
    records(text).first().is_some_and(|record| record.name() == "VERSION")
}

fn strings(fields: &[&str]) -> Value {
    Value::Array(fields.iter().map(|field| Value::from(*field)).collect())
}

pub(crate) fn read(text: &str, mut diagnostics: Vec<Diagnostic>) -> Result<ImportOutput, FormatError> {
    let records = records(text);
    if !looks_like_ma2(text) {
        return Err(FormatError::Unreadable {
            message: "an MA2 chart starts with a VERSION line".into(),
            location: None,
        });
    }
    let mut reader = Reader {
        diagnostics: Vec::new(),
        resolution: DEFAULT_RESOLUTION,
    };
    let mut data = Map::new();
    match records.iter().find(|record| record.name() == "RESOLUTION") {
        Some(record) => match Reader::count(record, 1) {
            Some(resolution) if (1..=MAX_RESOLUTION).contains(&resolution) => reader.resolution = resolution,
            _ => reader.warn(
                "ma2.invalid_resolution",
                format!("the resolution is not a number from 1 to {MAX_RESOLUTION}; {DEFAULT_RESOLUTION} is used"),
                record,
            ),
        },
        None => reader.diagnostics.push(Diagnostic::warning(
            "ma2.missing_resolution",
            format!("the file gives no resolution; {DEFAULT_RESOLUTION} ticks a bar are used"),
        )),
    }
    if reader.resolution != DEFAULT_RESOLUTION {
        data.insert("resolution".into(), Value::from(reader.resolution as u64));
    }

    let mut tempo: BTreeMap<Rational, Rational> = BTreeMap::new();
    let mut meters = Vec::new();
    let mut unknown = Vec::new();
    let mut placed = Vec::new();
    for record in &records {
        let name = record.name();
        match name {
            "VERSION" => {
                data.insert("version".into(), strings(&record.fields[1..]));
            }
            "FES_MODE" => {
                if record.fields.get(1) == Some(&"1") {
                    data.insert("fesMode".into(), Value::from(true));
                }
            }
            "MET_DEF" => {
                if record.fields[1..] != ["4", "4"] {
                    data.insert("meterDefault".into(), strings(&record.fields[1..]));
                }
            }
            "CLK_DEF" => {
                if Reader::count(record, 1) != Some(reader.resolution) {
                    data.insert("clock".into(), strings(&record.fields[1..]));
                }
            }
            "COMPATIBLE_CODE" => {
                if record.fields[1..] != ["MA2"] {
                    data.insert("compatibleCode".into(), strings(&record.fields[1..]));
                }
            }
            "RESOLUTION" => {}
            _ if DERIVED_HEADERS.contains(&name) => {}
            _ if SUMMARY_PREFIXES.iter().any(|prefix| name.starts_with(prefix)) => {}
            "BPM" => {
                let value = record
                    .fields
                    .get(3)
                    .and_then(|text| text.parse::<Rational>().ok())
                    .filter(|bpm| bpm.is_positive());
                match (reader.tick(record), value) {
                    (Some(tick), Some(bpm)) => {
                        if tempo.insert(reader.beats(tick)?, bpm).is_some() {
                            reader.warn(
                                "ma2.duplicate_bpm",
                                "two BPM lines share a time; the later one is used",
                                record,
                            );
                        }
                    }
                    _ => reader.invalid(record, "a missing or invalid value"),
                }
            }
            "MET" => match (
                reader.tick(record),
                Reader::count(record, 3).filter(|n| *n > 0),
                Reader::count(record, 4).filter(|n| *n > 0),
            ) {
                (Some(tick), Some(numerator), Some(denominator)) => {
                    // `count` reads a `u32`, so both parts fit.
                    meters.push(Meter {
                        beat: reader.beats(tick)?,
                        numerator: u32::try_from(numerator).unwrap_or(u32::MAX),
                        denominator: u32::try_from(denominator).unwrap_or(u32::MAX),
                    });
                }
                _ => reader.invalid(record, "a missing or invalid value"),
            },
            _ => match note_type(name) {
                Some((prefix, base)) => {
                    let Some(tick) = reader.tick(record) else {
                        reader.invalid(record, "a missing or invalid time");
                        continue;
                    };
                    if let Some(item) = reader.item(record, prefix, base) {
                        placed.push(Placed {
                            tick,
                            line: record.line,
                            prefix,
                            item,
                        });
                    }
                }
                None => {
                    reader.warn(
                        "ma2.unknown_record",
                        format!("`{name}` is not a record this reader knows; it is kept and written back"),
                        record,
                    );
                    unknown.push(Value::from(record.fields.join("\t")));
                }
            },
        }
    }
    // Meter lines become the chart's time signatures (D232); a lone 4/4 at the start says no more than none.
    if meters == [Meter::COMMON] {
        meters.clear();
    }
    if !unknown.is_empty() {
        data.insert("records".into(), Value::Array(unknown));
    }

    let tempo = tempo_map(tempo, &mut reader)?;
    let mut chart = Chart::new("chart", tempo.changes()[0].bpm);
    chart.timing.tempo = tempo;
    chart.timing.meters = meters;
    let (notes, source_map) = notes(&mut reader, placed, &chart.id)?;
    chart.ring = Some(RingPlayfield {
        notes,
        speed_changes: Vec::new(),
    });
    if !data.is_empty() {
        chart.extensions.insert_object(FORMAT_ID, EXTENSION_VERSION, data);
    }
    let mut document = urg_urc::Document::new();
    document.charts.push(chart);
    diagnostics.append(&mut reader.diagnostics);
    Ok(ImportOutput {
        document,
        diagnostics,
        source_map,
    })
}

fn tempo_map(tempo: BTreeMap<Rational, Rational>, reader: &mut Reader) -> Result<TempoMap, FormatError> {
    let mut changes: Vec<TempoChange> = tempo.into_iter().map(|(beat, bpm)| TempoChange { beat, bpm }).collect();
    match changes.first_mut() {
        None => {
            reader.diagnostics.push(Diagnostic::warning(
                "ma2.missing_bpm",
                "the file has no BPM line; 120 BPM is used",
            ));
            changes.push(TempoChange {
                beat: Rational::ZERO,
                bpm: Rational::from_integer(120),
            });
        }
        Some(first) if !first.beat.is_zero() => {
            reader.diagnostics.push(Diagnostic::warning(
                "ma2.late_bpm",
                "the first BPM line is not at the start; its BPM is used from the start",
            ));
            first.beat = Rational::ZERO;
        }
        Some(_) => {}
    }
    TempoMap::new(changes).map_err(|error| FormatError::Unreadable {
        message: format!("invalid tempo: {error}"),
        location: None,
    })
}

/// Joins slides to their heads and connections to the slides they continue, then builds the notes.
fn notes(reader: &mut Reader, mut placed: Vec<Placed>, chart: &str) -> Result<(Vec<RingNote>, SourceMap), FormatError> {
    // Stable, so records at the same time keep the order of the file.
    placed.sort_by_key(|placed| placed.tick);

    let mut tracks: Vec<Track> = Vec::new();
    let mut connections = Vec::new();
    let mut others = Vec::new();
    for placed in placed {
        match placed.item {
            Item::Slide {
                start,
                end,
                shape,
                wait,
                length,
            } => {
                let segment = shape.segment(start, end);
                if placed.prefix == Prefix::Connection {
                    connections.push((placed.tick, placed.line, start, segment, wait, length));
                    continue;
                }
                tracks.push(Track {
                    tick: placed.tick,
                    line: placed.line,
                    start,
                    segments: vec![segment],
                    wait,
                    lengths: vec![length],
                    modifiers: placed.prefix.modifiers(),
                });
            }
            item => others.push(Placed { item, ..placed }),
        }
    }
    // Where each track ends, first track first, so a connection finds the slide it continues without a scan.
    let mut ends: BTreeMap<(i128, Key), std::collections::BTreeSet<usize>> = BTreeMap::new();
    for (index, track) in tracks.iter().enumerate() {
        ends.entry((track.end_tick(), track.end_key()))
            .or_default()
            .insert(index);
    }
    for (tick, line, start, segment, wait, length) in connections {
        let continued = (wait == 0).then(|| ends.get_mut(&(tick, start))?.pop_first()).flatten();
        match continued {
            Some(index) => {
                let track = &mut tracks[index];
                track.segments.push(segment);
                track.lengths.push(length);
                ends.entry((track.end_tick(), track.end_key()))
                    .or_default()
                    .insert(index);
            }
            None => {
                reader.diagnostics.push(
                    Diagnostic::warning(
                        "ma2.unattached_connection",
                        "a connected slide does not continue another slide; it is read as a slide without a head",
                    )
                    .at(Location::Text {
                        section: None,
                        position: TextPosition { line, column: 1 },
                    }),
                );
                let track = Track {
                    tick,
                    line,
                    start,
                    segments: vec![segment],
                    wait,
                    lengths: vec![length],
                    modifiers: NoteModifiers::default(),
                };
                ends.entry((track.end_tick(), track.end_key()))
                    .or_default()
                    .insert(tracks.len());
                tracks.push(track);
            }
        }
    }

    // Each group of tracks that start on the same key at the same time shares one head.
    let mut groups: BTreeMap<(i128, Key), Vec<Track>> = BTreeMap::new();
    for track in tracks {
        groups.entry((track.tick, track.start)).or_default().push(track);
    }
    let mut built: Vec<(i128, u32, RingNote)> = Vec::new();
    let mut heads: BTreeMap<(i128, Key), (u32, NoteModifiers, SlideHead)> = BTreeMap::new();
    let mut taken = vec![false; others.len()];
    // The taps at each time, key and look, first in the file first, so a head is found without scanning every note.
    let mut taps: BTreeMap<(i128, Key, bool), std::collections::VecDeque<usize>> = BTreeMap::new();
    for (index, placed) in others.iter().enumerate() {
        if let Item::Tap { key, star } = placed.item {
            taps.entry((placed.tick, key, star)).or_default().push_back(index);
        }
    }
    for (tick, key) in groups.keys() {
        // A star is the usual head; a plain tap there is a tap-shaped head.
        let candidate = [true, false]
            .into_iter()
            .find_map(|star| taps.get_mut(&(*tick, *key, star))?.pop_front());
        let head = match candidate {
            Some(index) => {
                taken[index] = true;
                let placed = &others[index];
                let shape = match placed.item {
                    Item::Tap { star: true, .. } => SlideHead::Star,
                    _ => SlideHead::Tap,
                };
                (placed.line, placed.prefix.modifiers(), shape)
            }
            None => (u32::MAX, NoteModifiers::default(), SlideHead::Hidden { fade_in: true }),
        };
        heads.insert((*tick, *key), head);
    }
    for ((tick, key), group) in groups {
        let (head_line, modifiers, head) = heads[&(tick, key)];
        let line = head_line.min(group.iter().map(|track| track.line).min().unwrap_or(u32::MAX));
        let mut tracks = Vec::with_capacity(group.len());
        for track in group {
            let duration = match track.lengths.as_slice() {
                [length] => SlideDuration::Total(reader.span(*length)?),
                lengths => SlideDuration::PerSegment(
                    lengths
                        .iter()
                        .map(|length| reader.span(*length))
                        .collect::<Result<_, _>>()?,
                ),
            };
            tracks.push(SlideTrack {
                segments: track.segments,
                wait: reader.span(track.wait)?,
                duration,
                modifiers: track.modifiers,
            });
        }
        built.push((
            tick,
            line,
            RingNote {
                id: ObjectId(0),
                beat: reader.beats(tick)?,
                kind: RingNoteKind::Slide { key, head, tracks },
                modifiers,
                extensions: Extensions::new(),
            },
        ));
    }
    for (placed, taken) in others.into_iter().zip(taken) {
        if taken {
            continue;
        }
        let mut extensions = Extensions::new();
        let mut sized = |size: Option<String>| {
            if let Some(size) = size {
                let mut data = Map::new();
                data.insert("size".into(), Value::from(size));
                extensions.insert_object(FORMAT_ID, EXTENSION_VERSION, data);
            }
        };
        let kind = match placed.item {
            Item::Tap { key, star } => RingNoteKind::Tap {
                key,
                style: if star { TapStyle::Star } else { TapStyle::Ring },
            },
            Item::Hold { key, length } => RingNoteKind::Hold {
                key,
                duration: reader.span(length)?,
            },
            Item::Touch { area, firework, size } => {
                sized(size);
                RingNoteKind::Touch { area, firework }
            }
            Item::TouchHold {
                area,
                length,
                firework,
                size,
            } => {
                sized(size);
                RingNoteKind::TouchHold {
                    area,
                    duration: reader.span(length)?,
                    firework,
                }
            }
            Item::Slide { .. } => unreachable!("slides were taken out above"),
        };
        built.push((
            placed.tick,
            placed.line,
            RingNote {
                id: ObjectId(0),
                beat: reader.beats(placed.tick)?,
                kind,
                modifiers: placed.prefix.modifiers(),
                extensions,
            },
        ));
    }
    built.sort_by_key(|(tick, line, _)| (*tick, *line));

    let mut ids = IdAllocator::new();
    let mut source_map = SourceMap::new();
    let notes = built
        .into_iter()
        .map(|(_, line, mut note)| {
            note.id = ids.allocate()?;
            if line != u32::MAX {
                source_map.insert(
                    chart,
                    note.id.0,
                    Location::Text {
                        section: None,
                        position: TextPosition { line, column: 1 },
                    },
                );
            }
            Ok::<_, FormatError>(note)
        })
        .collect::<Result<Vec<_>, _>>()?;
    Ok((notes, source_map))
}
